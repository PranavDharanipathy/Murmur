//! Gets a file whose size and checksum are known. It is written to NAME.part, goes on there after
//! a break, and only gets its name when all of it is right. So a file with its own name is whole.

use crate::end::{Code, Result, Stop, of_file};
use crate::files::Wanted;
use crate::http::{Reply, Url, Web};
use crate::sha::{self, Sha};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tries in a row that bring nothing new, and the seconds to wait before each.
const WAITS: [u64; 5] = [1, 2, 4, 8, 16];
/// Other addresses that one request may lead to.
const HOPS: usize = 5;
/// No page of a proxy is longer.
const PAGE: u64 = 1 << 20;

pub struct Download<'a> {
    pub web: &'a dyn Web,
    /// Told the bytes that are there after every piece.
    pub progress: &'a mut dyn FnMut(u64),
    /// Told why it has to try again.
    pub trouble: &'a mut dyn FnMut(&str),
    pub wait: &'a dyn Fn(Duration),
}

/// Why one try ended before the file was complete.
enum Broke {
    /// It may work the next time.
    Again(String),
    /// Not the file, or not the part that was asked for. Asking for all of it may help.
    Strange(String),
    Never(Stop),
}

pub fn part_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

fn network(what: String) -> Stop {
    Stop::new(
        Code::Network,
        what,
        "check your connection, then run `murmur setup` again to continue",
    )
}

impl Download<'_> {
    /// Fetches `address` as `folder`/`file.name`.
    pub fn get(&mut self, address: &str, file: &Wanted, folder: &Path) -> Result<()> {
        let url = Url::read(address).map_err(|e| {
            Stop::new(Code::Arguments, e, "correct MURMUR_DOWNLOADS, or remove that variable")
        })?;
        let path = folder.join(&file.name);
        let aside = part_of(&path);
        let mut open = OpenOptions::new();
        let to = open.read(true).write(true).create(true).truncate(false).open(&aside);
        let mut to = to.map_err(|e| of_file("writing", &aside, &e))?;
        let mut again = false;
        loop {
            self.fill(&url, file, &mut to, &aside)?;
            // What was written, not what was sent: the disk may have lost some of it
            let mut sha = Sha::new();
            let read = to.seek(SeekFrom::Start(0)).and_then(|_| sha::read(&mut sha, &to));
            read.map_err(|e| of_file("reading", &aside, &e))?;
            if sha.hex() == file.sha {
                break;
            }
            to.set_len(0).map_err(|e| of_file("writing", &aside, &e))?;
            if std::mem::replace(&mut again, true) {
                drop(to);
                let _ = std::fs::remove_file(&aside);
                let what = format!("{} from {} is not the expected file", file.name, url.host);
                return Err(Stop::new(
                    Code::Network,
                    what,
                    "run `murmur setup` again later. If that does not help, get the newest version of Murmur",
                ));
            }
            (self.trouble)(&format!("{} was damaged during the download", file.name));
        }
        to.sync_all().map_err(|e| of_file("writing", &aside, &e))?;
        drop(to); // Windows renames no open file
        std::fs::rename(&aside, &path).map_err(|e| of_file("renaming", &path, &e))
    }

    /// Makes the file as long as it must be.
    fn fill(&mut self, url: &Url, file: &Wanted, to: &mut File, aside: &Path) -> Result<()> {
        let there = |to: &File| Ok(to.metadata().map_err(|e| of_file("reading", aside, &e))?.len());
        let (mut tries, mut whole) = (0, false);
        if there(to)? > file.size {
            to.set_len(0).map_err(|e| of_file("writing", aside, &e))?;
        }
        loop {
            let before = there(to)?;
            if before == file.size {
                return Ok(());
            }
            let why;
            (why, whole) = match self.one(url, file, to, before, whole) {
                Ok(()) => continue,
                Err(Broke::Never(stop)) => return Err(stop),
                Err(Broke::Again(why)) => (why, false),
                Err(Broke::Strange(why)) => (why, !whole),
            };
            if there(to)? > before {
                tries = 0;
            }
            let Some(&seconds) = WAITS.get(tries) else {
                return Err(network(format!("{} could not be downloaded: {why}", file.name)));
            };
            tries += 1;
            (self.trouble)(&format!("{why}. Trying again in {seconds} s"));
            (self.wait)(Duration::from_secs(seconds));
        }
    }

    /// The answer after all changes of address.
    fn ask(&self, url: &Url, from: u64) -> std::result::Result<Reply, Broke> {
        let mut url = url.clone();
        for _ in 0..=HOPS {
            let reply = self.web.get(&url, from).map_err(Broke::Again)?;
            if !matches!(reply.status, 301 | 302 | 303 | 307 | 308) {
                return Ok(reply);
            }
            let next = reply.location.as_deref().ok_or("the server gave no address".into());
            url = next.and_then(|l| url.follow(l)).map_err(|e: String| Broke::Never(network(e)))?;
        }
        Err(Broke::Never(network(format!("{} redirected too many times", url.host))))
    }

    /// One request, whose answer goes to the end of the file. What is there already, up to a
    /// gigabyte, stays when the answer is something else. `whole`: asks for all of the file again, and
    /// only takes what is still missing. Only then, and only if the server sends a file of exactly the
    /// right size that differs, what is there counts as damaged from the first difference on.
    fn one(
        &mut self,
        url: &Url,
        file: &Wanted,
        to: &mut File,
        mut have: u64,
        whole: bool,
    ) -> std::result::Result<(), Broke> {
        let write = |e: std::io::Error| Broke::Never(of_file("writing", Path::new(&file.name), &e));
        let from = if whole { 0 } else { have };
        let mut reply = self.ask(url, from)?;
        let strange = || {
            let what = format!("{} sent something other than {}", url.host, file.name);
            Err(Broke::Strange(what))
        };
        let another_size = || {
            let what = format!("{} from {} has the wrong size", file.name, url.host);
            let next = "run `murmur setup` again later, or get the newest version of Murmur";
            Err(Broke::Never(Stop::new(Code::Network, what, next)))
        };
        let of_length = |all: u64| reply.length.is_none_or(|l| l == all);
        // where the answer begins
        let mut at = match (reply.status, reply.range) {
            (206, Some((start, all)))
                if from > 0 && start == from && all == file.size && of_length(all - from) =>
            {
                from
            }
            (200, _) if of_length(file.size) => 0,
            (200 | 206 | 416, _) if have > 0 => return strange(),
            (200 | 206, _) => return another_size(),
            (408 | 425 | 429 | 500..=599, _) => {
                return Err(Broke::Again(format!("the server is busy ({})", reply.status)));
            }
            (status, _) => {
                let what = format!("{} answered {status} for {}", url.host, file.name);
                let next = "run `murmur setup` again later, or get the newest version of Murmur";
                return Err(Broke::Never(Stop::new(Code::Network, what, next)));
            }
        };
        to.seek(SeekFrom::Start(at)).map_err(write)?;
        let mut part = vec![0; 256 << 10];
        let mut there = vec![0; if at < have { part.len() } else { 0 }];
        if at < have {
            // that brings nothing new for a while
            let what = format!("{} is sending the whole file again", url.host);
            (self.trouble)(&what);
        }
        loop {
            let count = match reply.body.read(&mut part) {
                Ok(0) if at == file.size => return Ok(()),
                // The page of a proxy or a filter, sent without its length, is not a beginning
                Ok(0) if reply.length.is_none() && at < PAGE => {
                    to.set_len(have).map_err(write)?;
                    return strange();
                }
                Ok(0) => return Err(Broke::Again("the connection was interrupted".into())),
                Ok(count) => count,
                Err(e) => return Err(Broke::Again(e.to_string())),
            };
            if at + count as u64 > file.size {
                to.set_len(have).map_err(write)?;
                return another_size();
            }
            // what is there already must come again as it was
            let old = have.saturating_sub(at).min(count as u64) as usize;
            if old > 0 {
                to.read_exact(&mut there[..old]).map_err(write)?;
                if let Some(other) = (0..old).find(|&i| part[i] != there[i]) {
                    if !whole || reply.length.is_none() {
                        return strange();
                    }
                    // Asked for all of it, the server sends another file of the right size: then
                    // what is there was damaged
                    have = at + other as u64;
                    to.set_len(have).map_err(write)?;
                    to.seek(SeekFrom::Start(have)).map_err(write)?;
                }
            }
            let new = have.saturating_sub(at).min(count as u64) as usize;
            to.write_all(&part[new..count]).map_err(write)?;
            at += count as u64;
            (self.progress)(at.max(have));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folder;
    use std::cell::{Cell, RefCell};

    /// What a server on paper does with each request, in turn. The last one stays.
    #[derive(Clone, Copy, Debug)]
    enum Does {
        /// Sends what was asked for.
        Well,
        /// Breaks off after so many bytes.
        Breaks(usize),
        /// Always sends everything.
        NoRanges,
        Status(u16),
        Silent,
        To(&'static str),
        /// Something else of the right size.
        Other,
        /// The right start, then too much.
        TooLong,
        WrongPart,
        /// Always sends everything, without saying how much that is.
        NoLength,
        /// The page of a proxy, with its length or without.
        Page(bool),
        /// The same without an end.
        Endless,
    }

    struct Paper {
        file: Vec<u8>,
        does: RefCell<Vec<Does>>,
        asked: RefCell<Vec<u64>>,
    }

    struct Breaks(std::io::Cursor<Vec<u8>>);
    impl Read for Breaks {
        fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(to)? {
                0 => Err(std::io::Error::other("the connection broke off")),
                n => Ok(n),
            }
        }
    }

    impl Web for Paper {
        fn get(&self, _: &Url, from: u64) -> std::result::Result<Reply, String> {
            self.asked.borrow_mut().push(from);
            let mut does = self.does.borrow_mut();
            let now = if does.len() > 1 { does.remove(0) } else { does[0] };
            let whole = self.file.len() as u64;
            let rest = self.file[(from as usize).min(self.file.len())..].to_vec();
            let part = (from > 0).then_some((from, whole));
            let reply = |status, range, body: Vec<u8>| Reply {
                status,
                location: None,
                range,
                length: Some(body.len() as u64),
                body: Box::new(std::io::Cursor::new(body)),
            };
            let status = if from > 0 { 206 } else { 200 };
            Ok(match now {
                Does::Well => reply(status, part, rest),
                Does::NoRanges => reply(200, None, self.file.clone()),
                Does::NoLength => Reply { length: None, ..reply(200, None, self.file.clone()) },
                Does::Page(true) => reply(200, None, b"<html>Please sign in</html>".to_vec()),
                Does::Page(false) => {
                    Reply { length: None, ..reply(200, None, b"<html>Please sign in".to_vec()) }
                }
                Does::Endless => {
                    let body = Box::new(std::io::repeat(b'x'));
                    Reply { length: None, body, ..reply(200, None, vec![]) }
                }
                Does::Breaks(n) => {
                    let body = Breaks(std::io::Cursor::new(rest[..n.min(rest.len())].to_vec()));
                    Reply { body: Box::new(body), ..reply(status, part, rest) }
                }
                Does::Status(status) => reply(status, None, b"<html>".to_vec()),
                Does::Silent => return Err("the server does not answer".into()),
                Does::To(there) => {
                    Reply { location: Some(there.into()), ..reply(302, None, vec![]) }
                }
                Does::Other => reply(status, part, vec![b'?'; rest.len()]),
                Does::TooLong => {
                    Reply { length: None, ..reply(status, part, [&rest[..], b"!"].concat()) }
                }
                Does::WrongPart => reply(206, Some((from + 1, whole)), rest),
            })
        }
    }

    struct Did {
        result: Result<()>,
        asked: Vec<u64>,
        waited: u64,
        troubles: usize,
        there: Option<Vec<u8>>,
        part: Option<Vec<u8>>,
    }

    /// `part`: what an earlier try has left.
    fn run(name: &str, does: &[Does], part: Option<&[u8]>) -> Did {
        let folder = folder(name);
        let file: Vec<u8> = (0..1_000_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8).collect();
        let wanted = Wanted { name: "a.bin".into(), size: file.len() as u64, sha: sha::hex(&file) };
        if let Some(part) = part {
            std::fs::write(folder.join("a.bin.part"), part).unwrap();
        }
        let paper = Paper { file, does: RefCell::new(does.to_vec()), asked: RefCell::default() };
        let (waited, mut troubles) = (Cell::new(0), 0);
        let result = Download {
            web: &paper,
            progress: &mut |_| {},
            trouble: &mut |_| troubles += 1,
            wait: &|d| waited.set(waited.get() + d.as_secs()),
        }
        .get("https://a.com/a.bin", &wanted, &folder);
        let there = std::fs::read(folder.join("a.bin")).ok();
        // whatever happens, a file with its own name is whole
        assert!(there.as_ref().is_none_or(|t| *t == paper.file));
        assert_eq!(there.is_some(), result.is_ok());
        Did {
            result,
            asked: paper.asked.take(),
            waited: waited.get(),
            troubles,
            there,
            part: std::fs::read(folder.join("a.bin.part")).ok(),
        }
    }

    fn whole() -> Vec<u8> {
        run("whole", &[Does::Well], None).there.unwrap()
    }

    #[test]
    fn a_calm_network() {
        let did = run("calm", &[Does::Well], None);
        assert_eq!((did.asked, did.waited, did.troubles), (vec![0], 0, 0));
        assert!(did.result.is_ok() && did.part.is_none());
        let did = run("sent-on", &[Does::To("https://b.com/x"), Does::To("/y"), Does::Well], None);
        assert!(did.result.is_ok());
    }

    #[test]
    fn it_goes_on_after_a_break() {
        let did = run("break", &[Does::Breaks(300_000), Does::Breaks(300_000), Does::Well], None);
        assert_eq!((did.asked, did.waited), (vec![0, 300_000, 600_000], 2));
        assert!(did.result.is_ok());
        // also in another run, whose part may already be complete
        let whole = whole();
        assert_eq!(run("later", &[Does::Well], Some(&whole[..77])).asked, [77]);
        assert_eq!(run("done", &[Does::Silent], Some(&whole)).asked, [0u64; 0]);
        // many breaks are fine as long as something arrives in between
        let many: Vec<Does> =
            [Does::Breaks(20_000)].repeat(49).into_iter().chain([Does::Well]).collect();
        assert!(run("many", &many, None).result.is_ok());
    }

    #[test]
    fn a_server_without_ranges() {
        let whole = whole();
        let did = run("ranges", &[Does::Breaks(300_000), Does::NoRanges], None);
        assert!(did.result.is_ok());
        assert_eq!(did.asked, [0, 300_000]);
        for does in [Does::Status(416), Does::WrongPart] {
            let did = run("range", &[does, Does::Well], Some(&whole[..500]));
            assert!(did.result.is_ok(), "{does:?}");
            assert_eq!(did.asked, [500, 0], "{does:?}");
        }
    }

    #[test]
    fn a_strange_answer_never_costs_what_is_there() {
        let whole = whole();
        let part = &whole[..600_000];
        let strange = [
            Does::Page(true),
            Does::Page(false),
            Does::Endless,
            Does::WrongPart,
            Does::Status(416),
            Does::Other,
        ];
        for does in strange {
            // once, then the right server again
            let did = run("once", &[does, Does::Well], Some(part));
            assert!(did.result.is_ok(), "{does:?}");
            // `Other` cannot be told from the file before all of it is there
            if matches!(does, Does::Other) {
                continue;
            }
            // and for ever
            let did = run("ever", &[does], Some(part));
            assert_eq!(did.result.unwrap_err().code, Code::Network, "{does:?}");
            assert!(did.part.unwrap() == part, "{does:?}");
        }
        // a server that always sends everything only brings what is missing, also if it breaks off
        for does in [Does::NoRanges, Does::NoLength] {
            let did = run("all", &[does], Some(part));
            assert!(did.result.is_ok() && did.asked == [600_000], "{does:?} {:?}", did.asked);
        }
        // at the very beginning a page is no beginning of the file
        let did = run("page", &[Does::Page(false), Does::Well], None);
        assert!(did.result.is_ok() && did.asked == [0, 0], "{:?}", did.asked);
        // a damaged part and a server without ranges
        let mut spoilt = part.to_vec();
        spoilt[300_000] ^= 1;
        assert!(run("spoilt", &[Does::NoRanges], Some(&spoilt)).result.is_ok());
    }

    #[test]
    fn damaged_parts_are_fetched_again() {
        let mut spoilt = whole();
        spoilt[5] ^= 1;
        for part in [&spoilt[..], &spoilt[..400_000], &[&spoilt[..], b"more"].concat()] {
            let did = run("spoilt", &[Does::Well], Some(part));
            assert!(did.result.is_ok());
            assert_eq!(did.asked.last(), Some(&0));
        }
    }

    #[test]
    fn a_wrong_file_is_never_kept() {
        let did = run("other", &[Does::Other], None);
        assert_eq!(did.result.unwrap_err().code, Code::Network);
        assert_eq!(did.asked, [0, 0]); // it tries once more
        assert!(did.part.is_none());
        let did = run("long", &[Does::TooLong], None);
        assert_eq!(did.result.unwrap_err().code, Code::Network);
        assert_eq!(did.part.unwrap().len(), 0);
    }

    #[test]
    fn it_gives_up_at_last_and_keeps_what_it_has() {
        let did = run("gone", &[Does::Breaks(1000), Does::Silent], None);
        let stop = did.result.unwrap_err();
        assert_eq!(stop.code, Code::Network);
        assert!(stop.next.contains("murmur setup"));
        assert_eq!((did.waited, did.part.unwrap().len()), (1 + 2 + 4 + 8 + 16, 1000));
        let did = run("busy", &[Does::Status(503), Does::Status(429), Does::Well], None);
        assert!(did.result.is_ok());
        // there is nothing to wait for
        for does in
            [Does::Status(404), Does::Status(403), Does::To("http://a.com/"), Does::To("/x")]
        {
            let did = run("never", &[does], None);
            assert_eq!(did.result.unwrap_err().code, Code::Network, "{does:?}");
            assert_eq!(did.waited, 0, "{does:?}");
        }
    }
}
