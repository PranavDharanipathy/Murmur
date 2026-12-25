//! The names of the user and the computer, from the system and from the environment.
//!
//! Python's `getpass` takes the first of four variables. All of them count here, and also what
//! the system says, so that a changed environment can't hide the real name.
use std::env;

pub struct Who {
    pub users: Vec<String>,
    pub computers: Vec<String>,
}

pub fn who() -> Result<Who, String> {
    let from_env = |names: &[&str]| -> Vec<String> {
        names.iter().filter_map(|n| env::var_os(n)?.into_string().ok()).collect()
    };
    let mut users = from_env(&["LOGNAME", "USER", "LNAME", "USERNAME"]);
    let mut computers = system::computers();
    users.extend(system::user());
    computers.extend(from_env(&["COMPUTERNAME"]));
    for names in [&mut users, &mut computers] {
        names.retain(|n| !n.trim().is_empty());
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Err("the system does not tell the names of user and computer".into());
        }
    }
    Ok(Who { users, computers })
}

#[cfg(windows)]
mod system {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetUserNameW(buffer: *mut u16, size: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetComputerNameExW(kind: i32, buffer: *mut u16, size: *mut u32) -> i32;
    }

    fn read(call: impl Fn(*mut u16, *mut u32) -> i32) -> Option<String> {
        let mut buffer = [0u16; 512];
        let mut size = buffer.len() as u32;
        let ok = call(buffer.as_mut_ptr(), &mut size) != 0;
        let text = buffer.split(|c| *c == 0).next()?;
        ok.then(|| String::from_utf16_lossy(text))
    }

    pub fn user() -> Option<String> {
        // SAFETY: the buffer is as long as `size` says
        read(|buffer, size| unsafe { GetUserNameW(buffer, size) })
    }

    /// The short name and the full one
    pub fn computers() -> Vec<String> {
        // SAFETY: the buffer is as long as `size` says
        let name = |kind| read(|buffer, size| unsafe { GetComputerNameExW(kind, buffer, size) });
        [name(4), name(5)].into_iter().flatten().collect()
    }
}

#[cfg(not(windows))]
mod system {
    use std::ffi::{c_char, c_int};

    unsafe extern "C" {
        fn gethostname(name: *mut c_char, size: usize) -> c_int;
    }

    pub fn user() -> Option<String> {
        None
    }

    pub fn computers() -> Vec<String> {
        let mut buffer = [0u8; 512];
        // SAFETY: the last byte stays zero
        let ok = unsafe { gethostname(buffer.as_mut_ptr().cast(), buffer.len() - 1) } == 0;
        let text = buffer.split(|b| *b == 0).next().filter(|_| ok);
        text.map(|t| String::from_utf8_lossy(t).into_owned()).into_iter().collect()
    }
}
