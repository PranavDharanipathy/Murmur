//! Starts programs, ends them with all they started, and sees who uses the graphics card.

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

type Handle = *mut c_void;

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    id: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    file: [u16; 260],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(security: *const c_void, name: *const u16) -> Handle;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn TerminateJobObject(job: Handle, code: u32) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> Handle;
    fn Process32FirstW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn Process32NextW(snapshot: Handle, entry: *mut ProcessEntry) -> i32;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn QueryFullProcessImageNameW(p: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(process: Handle) -> i32;
}

const SUSPENDED: u32 = 4;

/// All that a check is told about the computer. Anything else could change what it finds without
/// a trace: PYTEST_ADDOPTS alone can make a run without any test look fine.
const KNOWN: [&str; 23] = [
    "CARGO_HOME",
    "COMPUTERNAME",
    "COMSPEC",
    "HOMEDRIVE",
    "HOMEPATH",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PATH",
    "PATHEXT",
    "PROCESSOR_ARCHITECTURE",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "PROGRAMW6432",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "SYSTEMDRIVE",
    "SYSTEMROOT",
    "TEMP",
    "TMP",
    "USERNAME",
    "USERPROFILE",
    "WINDIR",
];

/// A program with these variables and no others.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    let known = |n: &std::ffi::OsString| KNOWN.contains(&&*n.to_string_lossy().to_uppercase());
    c.env_clear().envs(std::env::vars_os().filter(|(n, _)| known(n)));
    c
}

/// A program together with everything it starts, so that all of it can be ended at once.
/// Starting `taskkill` for this can take seconds on a busy laptop.
struct Family(Handle);

impl Family {
    /// Takes a program that was started SUSPENDED, and lets it go.
    fn of(child: &Child) -> Family {
        let process = child.as_raw_handle();
        // SAFETY: plain calls with a live process handle; a failed job only means `end` does
        // nothing, and the caller also ends the program itself.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            AssignProcessToJobObject(job, process);
            NtResumeProcess(process);
            Family(job)
        }
    }

    fn end(&self) {
        // SAFETY: the handle is open until drop
        unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        // SAFETY: opened in `of`, closed only here
        unsafe { CloseHandle(self.0) };
    }
}

pub struct Ended {
    pub good: bool,
    /// Its standard output, and its errors.
    pub out: String,
    pub err: String,
    /// Why it is not good.
    pub why: String,
}

impl Ended {
    /// The end of what it wrote, for a person to read.
    pub fn tail(&self) -> String {
        let text = [self.out.trim_end(), self.err.trim_end()].join("\n");
        // what cargo says to programs is not for people
        let lines = text.trim().lines().filter(|l| !l.starts_with("{\"reason\""));
        let lines: Vec<&str> = lines.collect();
        format!("{}\n({})", lines[lines.len().saturating_sub(40)..].join("\n"), self.why)
    }

    /// What it says it left out.
    pub fn skipped(&self) -> Vec<String> {
        let lines = self.out.lines().chain(self.err.lines());
        // pytest ends with a line such as "20 passed, 2 skipped in 3.1s"
        let is_count = |l: &str| {
            l.contains(" in ")
                && l.split([',', ' ', '=']).any(|w| w == "skipped" || w == "deselected")
                && l.contains(|c: char| c.is_ascii_digit())
        };
        let last = self.out.lines().rfind(|l| !l.trim().is_empty()).filter(|l| is_count(l));
        lines.filter(|l| l.starts_with("skipped:")).chain(last).map(Into::into).collect()
    }
}

pub fn run(command: Command, limit: Duration) -> Result<Ended, String> {
    run_and_read(command, limit, |_| {})
}

/// Gives each line of its standard output to `line` as soon as it is there.
pub fn run_and_read(
    mut command: Command,
    limit: Duration,
    mut line: impl FnMut(&str),
) -> Result<Ended, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(SUSPENDED)
        .spawn()
        .map_err(|e| format!("{}: {e}", command.get_program().display()))?;
    let family = Family::of(&child);
    let (a, b) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    // Both are read while the program runs, or a full pipe would stop it
    let read = |from: Box<dyn Read + Send>| {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut lines = BufReader::new(from).split(b'\n');
            while let Some(Ok(l)) = lines.next() {
                if send.send(String::from_utf8_lossy(&l).into_owned() + "\n").is_err() {
                    return;
                }
            }
        });
        receive
    };
    let out = read(Box::new(a));
    let err = read(Box::new(b));
    let (mut all_out, mut all_err) = (String::new(), String::new());
    let mut hear = |l: String| {
        line(l.trim_end());
        all_out.push_str(&l);
    };
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() > limit => {
                family.end();
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => match out.recv_timeout(Duration::from_millis(2)) {
                Ok(l) => {
                    hear(l);
                    out.try_iter().take(10_000).for_each(&mut hear);
                }
                // it closed its output but still runs
                Err(RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(RecvTimeoutError::Timeout) => {}
            },
            Err(e) => return Err(e.to_string()),
        }
    };
    // a program left behind may hold the pipes open, so don't wait for them forever
    let until = Instant::now() + Duration::from_secs(2);
    let rest = |from: &Receiver<String>, hear: &mut dyn FnMut(String)| loop {
        match from.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(l) => hear(l),
            Err(e) => return e == RecvTimeoutError::Timeout,
        }
    };
    let lost = [rest(&out, &mut hear), rest(&err, &mut |l| all_err.push_str(&l))].contains(&true);
    // What is not read may hold a "skipped:"
    let why = match status {
        None => format!("stopped after {} s", limit.as_secs_f64()),
        Some(_) if lost => "something it started still runs".into(),
        Some(s) => s.to_string(),
    };
    let good = !lost && status.is_some_and(|s| s.success());
    Ok(Ended { good, out: all_out, err: all_err, why })
}

/// The files of all running programs with this name. Without its path if Windows keeps it.
fn running(name: &str) -> Vec<String> {
    let mut found = vec![];
    // SAFETY: the entry has its size set, names are read up to the size Windows reports, and
    // every handle that was opened is closed.
    unsafe {
        let all = CreateToolhelp32Snapshot(2, 0);
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = size_of::<ProcessEntry>() as u32;
        let mut more = Process32FirstW(all, &mut e);
        while more != 0 {
            let end = e.file.iter().position(|&c| c == 0).unwrap_or(260);
            let file = String::from_utf16_lossy(&e.file[..end]);
            if file.eq_ignore_ascii_case(name) {
                let process = OpenProcess(0x1000, 0, e.id);
                let (mut path, mut size) = ([0; 1024], 1024);
                if !process.is_null() {
                    if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size) == 0 {
                        size = 0;
                    }
                    CloseHandle(process);
                } else {
                    size = 0;
                }
                let path = String::from_utf16_lossy(&path[..size as usize]);
                found.push(if path.is_empty() { file } else { path });
            }
            more = Process32NextW(all, &mut e);
        }
        CloseHandle(all);
    }
    found
}

/// Tests start debug builds of the benchmark with invented engines; those leave the card alone.
fn measures(path: &str) -> bool {
    !path.to_lowercase().replace('\\', "/").contains("/debug/")
}

/// Whether a benchmark runs, whose times other work on the card would spoil.
pub fn benchmark_runs() -> bool {
    running("bench.exe").iter().any(|p| measures(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sees_running_programs() {
        let own = std::env::current_exe().unwrap();
        let found = running(&own.file_name().unwrap().to_string_lossy());
        let own = own.to_string_lossy().to_lowercase();
        assert!(found.iter().any(|f| f.to_lowercase() == own), "{found:?}");
        assert!(running("no-such-program.exe").is_empty());
    }

    #[test]
    fn what_was_left_out_is_seen() {
        let skipped = |out: &str| {
            let end = Ended { good: true, out: out.into(), err: String::new(), why: String::new() };
            end.skipped().len()
        };
        assert_eq!(skipped("fine\nskipped: no card\n"), 1);
        assert_eq!(skipped("..s  [100%]\n20 passed, 2 skipped in 3.10s\n"), 1);
        assert_eq!(skipped("== 1 passed, 1 deselected in 0.10s ==\n\n"), 1);
        assert_eq!(skipped("20 passed in 3.10s\n") + skipped("it was not skipped: fine"), 0);
    }

    #[test]
    fn only_real_benchmarks_count() {
        assert!(measures("D:\\x\\target\\release\\bench.exe") && measures("bench.exe"));
        assert!(!measures("D:\\x\\target\\debug\\bench.exe"));
    }
}
