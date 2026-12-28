//! Remembers what was proved. One small file for each proof, named by its key, in a folder that
//! all copies of the project on this computer share: what was proved in one holds in all.

use crate::sha::{Id, from_hex, hex, sha};
use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Proof {
    /// The check, for a person who looks.
    pub name: String,
    /// How many tests ran.
    pub tests: usize,
    /// How many are marked to be ignored.
    pub ignored: usize,
    pub ms: u128,
    /// Proofs that this one rests on. Without one of them it is none either.
    pub on: Vec<Id>,
    /// Anything else to tell.
    pub note: String,
}

#[derive(Clone)]
pub struct Store(pub PathBuf);

impl Store {
    /// In the home folder of the person, or where MURMUR_PROOFS says.
    pub fn open() -> Result<Store, String> {
        let folder = |name, below| {
            let set = std::env::var_os(name).filter(|v| !v.is_empty());
            set.map(|f| PathBuf::from(f).join(below))
        };
        let dir = folder("MURMUR_PROOFS", "").or_else(|| folder("USERPROFILE", ".murmur/proofs"));
        let dir = dir.ok_or("no place for proofs: set MURMUR_PROOFS to a folder")?;
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Store(dir))
    }

    fn file(&self, key: &Id) -> PathBuf {
        let name = hex(key);
        self.0.join(&name[..2]).join(&name[2..])
    }

    /// The last line of a proof: a file that was cut, changed or renamed proves nothing.
    fn seal(key: &Id, body: &str) -> String {
        hex(&sha(format!("{} {body}", hex(key)).as_bytes()))
    }

    pub fn get(&self, key: &Id) -> Option<Proof> {
        let p = self.read(key)?;
        p.on.iter().all(|k| self.get(k).is_some()).then_some(p)
    }

    fn read(&self, key: &Id) -> Option<Proof> {
        let text = fs::read_to_string(self.file(key)).ok()?;
        let (body, seal) = text.rsplit_once('\n')?;
        if seal != Store::seal(key, body) {
            return None;
        }
        let mut lines = body.splitn(6, '\n');
        let mut next = || lines.next();
        Some(Proof {
            name: next()?.into(),
            tests: next()?.parse().ok()?,
            ignored: next()?.parse().ok()?,
            ms: next()?.parse().ok()?,
            on: next()?.split_whitespace().map(from_hex).collect::<Option<_>>()?,
            note: next()?.into(),
        })
    }

    pub fn put(&self, key: &Id, p: &Proof) -> Result<(), String> {
        let file = self.file(key);
        let on = p.on.iter().map(hex).collect::<Vec<_>>().join(" ");
        let numbers = format!("{}\n{}\n{}\n{on}", p.tests, p.ignored, p.ms);
        let body = format!("{}\n{numbers}\n{}", p.name.replace('\n', " "), p.note);
        let text = format!("{body}\n{}", Store::seal(key, &body));
        // Written aside first, so that another run never reads half a proof
        let aside = file.with_extension(std::process::id().to_string());
        fs::create_dir_all(file.parent().unwrap())
            .and_then(|()| fs::write(&aside, text))
            .and_then(|()| fs::rename(&aside, &file))
            .map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Ends a proof that was found wrong, and those it rests on: the same program was wrong
    /// there. All others that rest on them end with them. Returns whether there was one.
    pub fn refute(&self, key: &Id) -> Result<bool, String> {
        let Some(p) = self.read(key) else { return Ok(false) };
        for k in &p.on {
            self.refute(k)?;
        }
        let file = self.file(key);
        fs::remove_file(&file).map_err(|e| format!("a wrong proof stays: {e}"))?;
        Ok(true)
    }
}

/// Held by one run at a time, until it is dropped or its program ends in any way.
pub struct Lock {
    _file: fs::File,
}

impl Lock {
    pub fn wait(file: PathBuf, what: &str) -> Result<Lock, String> {
        let say = |e: std::io::Error| format!("{}: {e}", file.display());
        fs::create_dir_all(file.parent().unwrap()).map_err(say)?;
        let (start, mut told) = (Instant::now(), false);
        let mut open = fs::OpenOptions::new();
        // nobody else may open the file meanwhile
        open.write(true).create(true).truncate(false).share_mode(0);
        loop {
            match open.open(&file) {
                Ok(f) => return Ok(Lock { _file: f }),
                Err(e) if e.raw_os_error() != Some(32) => return Err(say(e)),
                Err(_) => {}
            }
            if !told && start.elapsed() > Duration::from_millis(500) {
                println!("waiting for another run that uses {what}");
                told = true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A store that is deleted with this, also if the test fails.
    struct Own(Store);
    impl std::ops::Deref for Own {
        type Target = Store;
        fn deref(&self) -> &Store {
            &self.0
        }
    }
    impl Drop for Own {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.0);
        }
    }

    fn store(name: &str) -> Own {
        let dir = std::env::temp_dir().join(format!("proofs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Own(Store(dir))
    }

    #[test]
    fn only_whole_proofs_with_their_own_name_count() {
        let (s, a, b) = (store("whole"), sha(b"a"), sha(b"b"));
        assert_eq!(s.get(&a), None);
        let p = Proof {
            name: "x".into(),
            tests: 3,
            ignored: 1,
            ms: 40,
            on: vec![],
            note: "one\ntwo\n".into(),
        };
        s.put(&a, &p).unwrap();
        assert_eq!(s.get(&a), Some(p));
        assert_eq!(s.get(&b), None);
        // renamed
        fs::create_dir_all(s.file(&b).parent().unwrap()).unwrap();
        fs::copy(s.file(&a), s.file(&b)).unwrap();
        assert_eq!(s.get(&b), None);
        // cut at any place, or changed
        let text = fs::read_to_string(s.file(&a)).unwrap();
        for n in 0..text.len() {
            fs::write(s.file(&a), &text[..n]).unwrap();
            assert_eq!(s.get(&a), None, "{n} bytes");
        }
        fs::write(s.file(&a), text.replace("3\n", "4\n")).unwrap();
        assert_eq!(s.get(&a), None);
        fs::write(s.file(&a), &text).unwrap();
        assert!(s.get(&a).is_some());
        assert_eq!((s.refute(&a), s.refute(&a)), (Ok(true), Ok(false)));
        assert_eq!(s.get(&a), None);
    }

    #[test]
    fn a_proof_ends_with_those_it_rests_on() {
        let (s, [a, b, c]) = (store("on"), ["a", "b", "c"].map(|x| sha(x.as_bytes())));
        let on = |on: &[Id]| Proof { on: on.to_vec(), ..Proof::default() };
        s.put(&a, &on(&[])).unwrap();
        s.put(&b, &on(&[a])).unwrap();
        s.put(&c, &on(&[a, b])).unwrap();
        assert!([a, b, c].iter().all(|k| s.get(k).is_some()));
        // c is found wrong: with it goes what it rests on, and so does b, which rests on that
        s.put(&c, &on(&[a])).unwrap();
        assert_eq!(s.refute(&c), Ok(true));
        assert!([a, b, c].iter().all(|k| s.get(k).is_none()));
    }

    #[test]
    fn a_lock_has_one_holder() {
        let s = store("lock");
        let held = Lock::wait(s.0.0.join("lock"), "this").unwrap();
        let (file, start) = (s.0.0.join("lock"), Instant::now());
        let other = std::thread::spawn(move || {
            let _lock = Lock::wait(file, "this").unwrap();
            start.elapsed()
        });
        std::thread::sleep(Duration::from_millis(60));
        drop(held);
        assert!(other.join().unwrap() >= Duration::from_millis(60));
    }
}
