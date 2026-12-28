//! Asks a server for a file, or for the rest of one. Through WinHTTP, which is part of Windows: it
//! checks certificates as Windows does, knows the proxy that Windows uses, and gives the bytes to
//! this program directly, so that they can be checked on their way and nothing goes on after it
//! ends. curl.exe would be another process to watch, and is missing on some computers.

use std::io::Read;

/// What a server answered.
pub struct Reply {
    pub status: u16,
    /// Where another address was given.
    pub location: Option<String>,
    /// `Content-Range`: the first byte of the body, and the size of the whole file.
    pub range: Option<(u64, u64)>,
    pub length: Option<u64>,
    pub body: Box<dyn Read>,
}

pub trait Web {
    /// Asks for a file from this byte on. Err: no answer came.
    fn get(&self, url: &Url, from: u64) -> Result<Reply, String>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Url {
    pub secure: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

impl Url {
    /// Only https, but for this computer itself.
    pub fn read(text: &str) -> Result<Url, String> {
        let wrong = |why: &str| Err(format!("{text}: {why}"));
        let (secure, rest) = match text.split_once("://") {
            Some((s, rest)) if s.eq_ignore_ascii_case("https") => (true, rest),
            Some((s, rest)) if s.eq_ignore_ascii_case("http") => (false, rest),
            _ => return wrong("the address must begin with https://"),
        };
        let rest = rest.split('#').next().unwrap_or_default();
        let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if text.contains(|c: char| c.is_control() || c.is_whitespace()) || host.contains('@') {
            return wrong("this is not an address that Murmur can use");
        }
        let (host, port) = match host.rsplit_once(':') {
            Some((host, port)) => match port.parse() {
                Ok(port) => (host, port),
                Err(_) => return wrong("the port is not a number"),
            },
            None => (host, if secure { 443 } else { 80 }),
        };
        if host.is_empty() {
            return wrong("the address has no server name");
        }
        let here = ["127.0.0.1", "localhost"].iter().any(|h| host.eq_ignore_ascii_case(h));
        if !secure && !here {
            return wrong("the address must begin with https://");
        }
        let path = if path.starts_with('/') { path.into() } else { format!("/{path}") };
        Ok(Url { secure, host: host.into(), port, path })
    }

    /// The address that a server sends us on to. Never from https to anything less.
    pub fn follow(&self, location: &str) -> Result<Url, String> {
        if location.starts_with('/') && !location.starts_with("//") {
            return Ok(Url { path: location.into(), ..self.clone() });
        }
        let next = Url::read(location)?;
        if self.secure && !next.secure {
            return Err(format!("{location}: the server redirected to this address without https"));
        }
        Ok(next)
    }
}

/// `bytes 5-9/10`
pub fn read_range(text: &str) -> Option<(u64, u64)> {
    let (part, whole) = text.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    let (from, _) = part.split_once('-')?;
    Some((from.trim().parse().ok()?, whole.trim().parse().ok()?))
}

#[cfg(not(windows))]
pub struct System;

#[cfg(not(windows))]
impl Web for System {
    fn get(&self, _: &Url, _: u64) -> Result<Reply, String> {
        Err("Murmur can only download files on Windows".into())
    }
}

#[cfg(windows)]
pub use windows::System;

#[cfg(windows)]
mod windows {
    use super::{Reply, Url, Web, read_range};
    use std::ffi::c_void;
    use std::io::Read;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetTimeouts(of: Handle, name: i32, connect: i32, send: i32, get: i32) -> i32;
        fn WinHttpSetOption(of: Handle, option: u32, value: *const c_void, size: u32) -> i32;
        fn WinHttpConnect(of: Handle, host: *const u16, port: u16, none: u32) -> Handle;
        fn WinHttpOpenRequest(
            of: Handle,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            types: *const *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSendRequest(
            of: Handle,
            headers: *const u16,
            length: u32,
            body: *const c_void,
            size: u32,
            all: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(of: Handle, none: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            of: Handle,
            what: u32,
            name: *const u16,
            to: *mut c_void,
            size: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(of: Handle, to: *mut c_void, size: u32, got: *mut u32) -> i32;
        fn WinHttpCloseHandle(of: Handle) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// Why the last call failed.
    fn why() -> String {
        let e = std::io::Error::last_os_error();
        match e.raw_os_error().unwrap_or(0) {
            12002 => "the server does not answer".into(),
            12007 => "the server was not found (is this computer online?)".into(),
            12029 => "no connection to the server".into(),
            12030 => "the connection was interrupted".into(),
            12044 | 12045 | 12037 | 12038 | 12169 | 12170 | 12175 | 12179 => {
                "the server's certificate could not be verified".into()
            }
            code => format!("the network failed with Windows error {code}"),
        }
    }

    struct Open(Handle);

    impl Open {
        fn new(handle: Handle) -> Result<Open, String> {
            if handle.is_null() { Err(why()) } else { Ok(Open(handle)) }
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: closed once.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }

    /// The fields end in this order: what depends on the others first.
    struct Body {
        request: Open,
        _server: Open,
        _session: Open,
    }

    impl Read for Body {
        fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
            let (size, mut got) = (to.len().min(1 << 20) as u32, 0);
            // SAFETY: there is room for `size` bytes, and the call ends before it returns.
            let done =
                unsafe { WinHttpReadData(self.request.0, to.as_mut_ptr().cast(), size, &mut got) };
            if done == 0 { Err(std::io::Error::other(why())) } else { Ok(got as usize) }
        }
    }

    impl Body {
        fn header(&self, name: &str) -> Option<String> {
            const BY_NAME: u32 = 65_535;
            let (name, mut text) = (wide(name), vec![0u16; 8192]);
            let mut size = 2 * text.len() as u32;
            // SAFETY: the name ends with 0, and `size` is the room in bytes.
            let found = unsafe {
                let to = text.as_mut_ptr().cast();
                WinHttpQueryHeaders(
                    self.request.0,
                    BY_NAME,
                    name.as_ptr(),
                    to,
                    &mut size,
                    null_mut(),
                )
            };
            (found != 0).then(|| String::from_utf16_lossy(&text[..size as usize / 2]))
        }

        fn status(&self) -> Result<u16, String> {
            const STATUS_AS_NUMBER: u32 = 19 | 0x2000_0000;
            let (mut status, mut size) = (0u32, 4);
            // SAFETY: there is room for the 4 bytes of a number.
            let found = unsafe {
                let to = (&raw mut status).cast();
                let of = self.request.0;
                WinHttpQueryHeaders(of, STATUS_AS_NUMBER, null(), to, &mut size, null_mut())
            };
            if found == 0 { Err(why()) } else { Ok(status as u16) }
        }
    }

    /// Windows' own way into the network.
    pub struct System;

    impl Web for System {
        fn get(&self, url: &Url, from: u64) -> Result<Reply, String> {
            const SYSTEM_PROXY: u32 = 4;
            const NO_PROXY: u32 = 1;
            const DISABLE: u32 = 63;
            static REDIRECTS: u32 = 2;
            const SECURE: u32 = 0x0080_0000;
            let agent = wide(concat!("murmur/", env!("CARGO_PKG_VERSION")));
            let access = if url.secure { SYSTEM_PROXY } else { NO_PROXY };
            let (host, path, verb) = (wide(&url.host), wide(&url.path), wide("GET"));
            let range = if from > 0 { format!("Range: bytes={from}-\r\n") } else { String::new() };
            let headers: Vec<u16> = range.encode_utf16().collect();
            // SAFETY: all texts end with 0 or are given with their length, and outlive the calls.
            unsafe {
                let session = Open::new(WinHttpOpen(agent.as_ptr(), access, null(), null(), 0))?;
                WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000);
                let server = Open::new(WinHttpConnect(session.0, host.as_ptr(), url.port, 0))?;
                let flags = if url.secure { SECURE } else { 0 };
                let (verb, path) = (verb.as_ptr(), path.as_ptr());
                let request =
                    WinHttpOpenRequest(server.0, verb, path, null(), null(), null(), flags);
                let request = Open::new(request)?;
                // `download` follows other addresses itself, by its own rules
                let never = (&raw const REDIRECTS).cast();
                if WinHttpSetOption(request.0, DISABLE, never, 4) == 0 {
                    return Err(why());
                }
                let length = headers.len() as u32;
                // Windows reads from the address even if the length is 0
                let headers = if length > 0 { headers.as_ptr() } else { null() };
                if WinHttpSendRequest(request.0, headers, length, null(), 0, 0, 0) == 0
                    || WinHttpReceiveResponse(request.0, null_mut()) == 0
                {
                    return Err(why());
                }
                let body = Body { request, _server: server, _session: session };
                Ok(Reply {
                    status: body.status()?,
                    location: body.header("Location"),
                    range: body.header("Content-Range").and_then(|r| read_range(&r)),
                    length: body.header("Content-Length").and_then(|l| l.trim().parse().ok()),
                    body: Box::new(body),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let url = Url::read("https://github.com/a/b?c=d#e").unwrap();
        assert_eq!(
            (url.secure, &*url.host, url.port, &*url.path),
            (true, "github.com", 443, "/a/b?c=d")
        );
        let url = Url::read("http://127.0.0.1:8080").unwrap();
        assert_eq!((url.secure, url.port, &*url.path), (false, 8080, "/"));
        assert!(Url::read("http://LOCALHOST/x").is_ok());
        for wrong in [
            "http://example.com/",
            "http://127.0.0.1.example.com/",
            "http://127.0.0.1@example.com/",
            "ftp://x/",
            "https://",
            "https:///x",
            "https://x:y/",
            "https://x/a b",
            "file:///C:/x",
            "x",
        ] {
            assert!(Url::read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_server_cannot_send_us_to_less_safe_places() {
        let from = Url::read("https://a.com/x").unwrap();
        assert_eq!(from.follow("/y").unwrap(), Url::read("https://a.com/y").unwrap());
        assert_eq!(from.follow("https://b.com/y").unwrap().host, "b.com");
        for wrong in ["http://b.com/y", "http://localhost/y", "//b.com/y", "file:///x"] {
            assert!(from.follow(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(read_range("bytes 5-9/10"), Some((5, 10)));
        assert_eq!(read_range("bytes */10"), None);
        assert_eq!(read_range("5-9"), None);
    }

    /// One answer of a server on this computer. Returns the request.
    #[cfg(windows)]
    fn ask(from: u64, answer: &'static [u8]) -> (Result<Reply, String>, String) {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut to, _) = server.accept().unwrap();
            let (mut all, mut part) = (vec![], [0; 1024]);
            while !all.ends_with(b"\r\n\r\n") {
                let n = to.read(&mut part).unwrap();
                all.extend(&part[..n]);
            }
            to.write_all(answer).unwrap();
            String::from_utf8(all).unwrap()
        });
        let url = Url::read(&format!("http://127.0.0.1:{port}/a%20b")).unwrap();
        let reply = System.get(&url, from);
        (reply, thread.join().unwrap())
    }

    #[cfg(windows)]
    #[test]
    fn talks_to_a_server() {
        let answer = b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 7-9/10\r\n\
            Content-Length: 3\r\n\r\nxyz";
        let (reply, request) = ask(7, answer);
        let mut reply = reply.unwrap();
        assert!(request.starts_with("GET /a%20b HTTP/1.1\r\n"), "{request}");
        assert!(request.contains("Range: bytes=7-\r\n"), "{request}");
        assert!(request.contains(concat!("murmur/", env!("CARGO_PKG_VERSION"))), "{request}");
        assert_eq!((reply.status, reply.range, reply.length), (206, Some((7, 10)), Some(3)));
        let mut body = String::new();
        reply.body.read_to_string(&mut body).unwrap();
        assert_eq!(body, "xyz");
        // sent elsewhere: told, not followed
        let answer = b"HTTP/1.1 302 Found\r\nLocation: https://example.com/x\r\n\
            Content-Length: 0\r\n\r\n";
        let (reply, request) = ask(0, answer);
        let reply = reply.unwrap();
        assert!(!request.contains("Range"), "{request}");
        assert_eq!((reply.status, reply.location.as_deref()), (302, Some("https://example.com/x")));
        // cut off in the middle
        let (reply, _) = ask(0, b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc");
        let mut body = vec![];
        let got = reply.unwrap().body.read_to_end(&mut body);
        assert!(got.is_err() || body.len() < 10);
        // nothing that listens
        assert!(System.get(&Url::read("http://127.0.0.1:1/").unwrap(), 0).is_err());
    }
}
