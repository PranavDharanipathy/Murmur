//! How busy the processor and the graphics card are, and with what.

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Program {
    pub name: String,
    pub parent: u32,
    /// Processor time used so far, in the unit of `Snapshot::total`.
    pub used: u64,
}

/// Processor time since the start, of all cores together, and what each program had of it.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub total: u64,
    pub idle: u64,
    pub programs: HashMap<u32, Program>,
}

/// What happened between two snapshots, in percent of the whole processor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub all: f64,
    /// Without the benchmark and what it started.
    pub others: f64,
    /// Other programs with at least 2%, the busiest first.
    pub programs: Vec<(String, f64)>,
}

impl Snapshot {
    /// A program and everything it started.
    pub fn family(&self, pid: u32) -> Vec<u32> {
        let mut out = vec![pid];
        let mut at = 0;
        while let Some(&parent) = out.get(at) {
            let children = self.programs.iter().filter(|(p, x)| x.parent == parent && **p != 0);
            let new: Vec<u32> = children.map(|c| *c.0).filter(|p| !out.contains(p)).collect();
            out.extend(new);
            at += 1;
        }
        out
    }

    pub fn since(&self, before: &Snapshot, own: u32) -> Busy {
        let total = self.total.saturating_sub(before.total).max(1) as f64;
        let share = |ticks: u64| 100.0 * ticks as f64 / total;
        let used = |pid: &u32| {
            let old = before.programs.get(pid).map_or(0, |p| p.used);
            self.programs.get(pid).map_or(0, |p| p.used.saturating_sub(old))
        };
        let family = self.family(own);
        let all = 100.0 - share(self.idle.saturating_sub(before.idle));
        let ours = share(family.iter().map(used).sum());
        let mut programs: Vec<(String, f64)> = vec![];
        for (pid, program) in &self.programs {
            if *pid == 0 || family.contains(pid) || !before.programs.contains_key(pid) {
                continue;
            }
            match programs.iter_mut().find(|p| p.0 == program.name) {
                Some(same) => same.1 += share(used(pid)),
                None => programs.push((program.name.clone(), share(used(pid)))),
            }
        }
        // on a busy computer the programs are read a little later than the whole
        programs.iter_mut().for_each(|p| p.1 = p.1.min(all));
        programs.retain(|p| p.1 >= 2.0);
        programs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Busy { all: all.max(0.0), others: (all - ours).max(0.0), programs }
    }
}

/// The processor may be this busy with other work before a test under load.
const BUSY: f64 = 35.0;
/// One program may use this much of it.
const HEAVY: f64 = 15.0;

/// Why a test under load must not start now. `avoided`: a program that has to be left alone is
/// working (see `works`).
pub fn why_not(busy: &Busy, avoided: Option<&str>) -> Option<String> {
    if let Some(name) = avoided {
        return Some(format!("{name} is working"));
    }
    let heavy: Vec<&str> = busy.programs.iter().filter(|p| p.1 > HEAVY).map(|p| &p.0[..]).collect();
    if !heavy.is_empty() {
        return Some(format!("already busy with {}", heavy.join(", ")));
    }
    (busy.others > BUSY).then(|| format!("the processor is already {:.0}% busy", busy.others))
}

/// Looks at the computer for 3 seconds. `avoid`: words in the command line of programs that no
/// test may disturb.
pub fn others(avoid: &[String]) -> Option<String> {
    let before = sys::snapshot();
    std::thread::sleep(Duration::from_secs(3));
    let after = sys::snapshot();
    let own = std::process::id();
    let (family, total) = (after.family(own), after.total.saturating_sub(before.total).max(1));
    let works = |pid: &u32| {
        let used = |s: &Snapshot| s.programs.get(pid).map_or(0, |p| p.used);
        100.0 * used(&after).saturating_sub(used(&before)) as f64 / total as f64 > 1.0
    };
    let is_avoided = |pid: &u32| {
        let line = sys::command_line(*pid).unwrap_or_default().to_lowercase();
        avoid.iter().any(|word| line.contains(&word.to_lowercase()))
    };
    let mut avoided = None;
    if !avoid.is_empty() {
        let mut working = after.programs.keys().filter(|p| !family.contains(p) && works(p));
        avoided = working.find(|p| is_avoided(p)).map(|p| after.programs[p].name.clone());
    }
    why_not(&after.since(&before, own), avoided.as_deref())
}

/// The most memory a program and everything it started have used, in MB.
pub fn peak_memory(pid: u32) -> Option<u64> {
    let most = sys::snapshot().family(pid).into_iter().filter_map(sys::peak_memory).max()?;
    Some(most >> 20)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub used: f64,
    pub memory_mb: f64,
    pub mhz: f64,
    /// P0 is awake, P8 is asleep.
    pub state: String,
    pub watts: f64,
}

const ASK: &str = "--query-gpu=utilization.gpu,memory.used,clocks.sm,pstate,power.draw";

fn read_card(line: &str) -> Option<Card> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    let [used, memory, mhz, state, watts] = fields[..] else { return None };
    let number = |x: &str| x.parse::<f64>().ok();
    Some(Card {
        used: number(used)?,
        memory_mb: number(memory)?,
        mhz: number(mhz)?,
        state: state.to_string(),
        watts: number(watts).unwrap_or(f64::NAN), // some cards do not tell
    })
}

#[derive(Default)]
struct Latest {
    busy: Busy,
    card: Option<(Instant, Card)>,
    /// Every program that was seen with 2% or more, and its highest share.
    seen: HashMap<String, f64>,
}

/// Looks at the computer once a second and at the card twice, until dropped.
pub struct Watch {
    latest: Arc<Mutex<Latest>>,
    over: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    smi: Option<Child>,
}

impl Watch {
    /// `card`: whether to ask NVIDIA's tool about the card.
    pub fn start(card: bool) -> Watch {
        let (latest, over) = (Arc::new(Mutex::new(Latest::default())), Arc::default());
        let mut watch = Watch { latest, over, threads: vec![], smi: None };
        let (latest, over) = (watch.latest.clone(), watch.over.clone());
        watch.threads.push(std::thread::spawn(move || {
            let mut before = sys::snapshot();
            while !over.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_secs(1));
                let after = sys::snapshot();
                let busy = after.since(&before, std::process::id());
                let mut latest = latest.lock().unwrap();
                for (name, share) in &busy.programs {
                    let most = latest.seen.entry(name.clone()).or_default();
                    *most = most.max(*share);
                }
                latest.busy = busy;
                before = after;
            }
        }));
        if card {
            let mut smi = Command::new("nvidia-smi");
            smi.args([ASK, "--format=csv,noheader,nounits", "-lms", "500"]);
            smi.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
            watch.smi = smi.spawn().ok();
        }
        if let Some(out) = watch.smi.as_mut().and_then(|smi| smi.stdout.take()) {
            let latest = watch.latest.clone();
            watch.threads.push(std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if let Some(card) = read_card(&line) {
                        latest.lock().unwrap().card = Some((Instant::now(), card));
                    }
                }
            }));
        }
        watch
    }

    pub fn now(&self) -> (Busy, Option<Card>) {
        let latest = self.latest.lock().unwrap();
        // an old reading is no reading
        let fresh = |(at, _): &&(Instant, Card)| at.elapsed() < Duration::from_secs(3);
        (latest.busy.clone(), latest.card.as_ref().filter(fresh).map(|c| c.1.clone()))
    }

    /// Memory in use on the card, from a reading that begins now.
    pub fn card_memory(&self) -> Option<f64> {
        self.smi.as_ref()?;
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(250));
            if let Some((at, card)) = &self.latest.lock().unwrap().card
                && at.duration_since(began) > Duration::from_millis(200)
            {
                return Some(card.memory_mb);
            }
        }
        None
    }

    /// Other programs that were busy since the start, and those that use the card now.
    pub fn programs(&self) -> (Vec<(String, f64)>, Vec<String>) {
        let mut seen: Vec<(String, f64)> =
            self.latest.lock().unwrap().seen.iter().map(|(n, x)| (n.clone(), *x)).collect();
        seen.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        (seen, if self.smi.is_some() { card_programs() } else { vec![] })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
        if let Some(smi) = &mut self.smi {
            let _ = smi.kill();
            let _ = smi.wait();
        }
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn card_programs() -> Vec<String> {
    let ask = ["--query-compute-apps=pid,process_name", "--format=csv,noheader"];
    let Ok(out) = Command::new("nvidia-smi").args(ask).output() else { return vec![] };
    let own = sys::snapshot().family(std::process::id());
    let text = String::from_utf8_lossy(&out.stdout);
    let mut names: Vec<String> = text
        .lines()
        .filter_map(|line| line.split_once(','))
        .filter(|(pid, _)| pid.trim().parse().is_ok_and(|pid| !own.contains(&pid)))
        .filter_map(|(_, path)| path.trim().rsplit(['/', '\\']).next())
        .map(String::from) // the file name only, folders may be personal
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Windows' own functions; there is no crate for them here.
#[cfg(windows)]
mod sys {
    use super::{Program, Snapshot};
    use std::ffi::c_void;

    type Handle = *mut c_void;

    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        file: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak: usize,
        others: [usize; 7],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
        fn CreateToolhelp32Snapshot(what: u32, pid: u32) -> Handle;
        fn Process32FirstW(list: Handle, entry: *mut Entry) -> i32;
        fn Process32NextW(list: Handle, entry: *mut Entry) -> i32;
        fn OpenProcess(rights: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetProcessTimes(
            process: Handle,
            begin: *mut u64,
            end: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: Handle, out: *mut Memory, size: u32) -> i32;
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: Handle,
            what: u32,
            out: *mut c_void,
            size: u32,
            needed: *mut u32,
        ) -> i32;
    }

    /// Runs `ask` with a program that may be looked at.
    fn with<T>(pid: u32, ask: impl FnOnce(Handle) -> Option<T>) -> Option<T> {
        const LIMITED: u32 = 0x1000;
        // SAFETY: the handle is checked, and closed once after its only use
        unsafe {
            let process = OpenProcess(LIMITED, 0, pid);
            if process.is_null() {
                return None;
            }
            let out = ask(process);
            CloseHandle(process);
            out
        }
    }

    fn used(pid: u32) -> Option<u64> {
        with(pid, |process| {
            let [mut begin, mut end, mut kernel, mut user] = [0; 4];
            // SAFETY: a FILETIME is 64 bits, and all four pointers are valid
            let known =
                unsafe { GetProcessTimes(process, &mut begin, &mut end, &mut kernel, &mut user) };
            (known != 0).then_some(kernel + user)
        })
    }

    pub fn peak_memory(pid: u32) -> Option<u64> {
        with(pid, |process| {
            let size = size_of::<Memory>() as u32;
            let mut memory = Memory { size, ..Memory::default() };
            // SAFETY: `memory` has the size it states
            let known = unsafe { K32GetProcessMemoryInfo(process, &mut memory, size) };
            (known != 0).then_some(memory.peak as u64)
        })
    }

    pub fn command_line(pid: u32) -> Option<String> {
        const COMMAND_LINE: u32 = 60;
        with(pid, |process| {
            // The text follows a header of its length in bytes, padding and a pointer.
            const HEADER: usize = 8;
            let (mut buffer, mut needed) = (vec![0u64; 9000], 0);
            // SAFETY: the buffer is as long as stated, and aligned for the pointer in it
            let status = unsafe {
                let size = 8 * buffer.len() as u32;
                NtQueryInformationProcess(
                    process,
                    COMMAND_LINE,
                    buffer.as_mut_ptr().cast(),
                    size,
                    &mut needed,
                )
            };
            let units: Vec<u16> = buffer
                .iter()
                .flat_map(|x| [*x as u16, (x >> 16) as u16, (x >> 32) as u16, (x >> 48) as u16])
                .collect();
            let length = usize::from(units[0]) / 2;
            (status >= 0)
                .then(|| String::from_utf16_lossy(units.get(HEADER..HEADER + length)?).into())?
        })
    }

    pub fn snapshot() -> Snapshot {
        const PROCESSES: u32 = 2;
        let [mut idle, mut kernel, mut user] = [0; 3];
        let mut out = Snapshot::default();
        // SAFETY: the pointers are valid, the entry states its size, and the list is closed
        unsafe {
            GetSystemTimes(&mut idle, &mut kernel, &mut user);
            let list = CreateToolhelp32Snapshot(PROCESSES, 0);
            if list as isize == -1 {
                return out;
            }
            let mut entry: Entry = std::mem::zeroed();
            entry.size = size_of::<Entry>() as u32;
            let mut more = Process32FirstW(list, &mut entry);
            while more != 0 {
                let end = entry.file.iter().position(|&c| c == 0).unwrap_or(260);
                let name = String::from_utf16_lossy(&entry.file[..end]);
                let program = Program { name, parent: entry.parent, used: 0 };
                out.programs.insert(entry.pid, program);
                more = Process32NextW(list, &mut entry);
            }
            CloseHandle(list);
        }
        (out.idle, out.total) = (idle, kernel + user); // the kernel's time has the idle time in it
        for (&pid, program) in &mut out.programs {
            program.used = if pid == 0 { 0 } else { used(pid).unwrap_or(0) };
        }
        out
    }
}

/// Only the benchmark computer is watched, and it has Windows.
#[cfg(not(windows))]
mod sys {
    pub fn snapshot() -> super::Snapshot {
        super::Snapshot::default()
    }

    pub fn peak_memory(_: u32) -> Option<u64> {
        None
    }

    pub fn command_line(_: u32) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(idle: u64, used: [u64; 4]) -> Snapshot {
        let program = |(i, used): (usize, u64)| {
            let (name, parent) = [("me", 9), ("engine", 1), ("editor", 9), ("editor", 9)][i];
            (i as u32 + 1, Program { name: name.into(), parent, used })
        };
        let programs = used.into_iter().enumerate().map(program).collect();
        Snapshot { total: idle + used.iter().sum::<u64>(), idle, programs }
    }

    #[test]
    fn tells_own_work_from_other_work() {
        let (before, after) = (snapshot(0, [0; 4]), snapshot(500, [10, 290, 150, 50]));
        assert_eq!(after.family(1), [1, 2]);
        let busy = after.since(&before, 1);
        let editor = vec![("editor".to_string(), 20.0)];
        assert_eq!(busy, Busy { all: 50.0, others: 20.0, programs: editor });
        let late = snapshot(500, [10, 290, 900, 50]);
        let late = Snapshot { total: after.total, ..late }.since(&before, 1);
        assert_eq!(late.programs, [("editor".to_string(), 50.0)]);
        assert_eq!(why_not(&busy, None).unwrap(), "already busy with editor");
        assert_eq!(why_not(&busy, Some("x")).unwrap(), "x is working");
        let many = Busy { others: 36.0, programs: vec![], ..busy };
        assert_eq!(why_not(&many, None).unwrap(), "the processor is already 36% busy");
        assert_eq!(why_not(&Busy { others: 30.0, ..many }, None), None);
    }

    #[test]
    fn reads_the_card() {
        let card = read_card("37, 1950, 1200, P4, 21.55").unwrap();
        assert_eq!((card.used, card.memory_mb, &card.state[..]), (37.0, 1950.0, "P4"));
        assert!(read_card("37, 1950, 1200, P4, [N/A]").unwrap().watts.is_nan());
        assert!(read_card("No devices were found").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn ends_a_program_and_what_it_started() {
        let mut command = Command::new("cmd");
        command.args(["/c", "ping -n 60 localhost"]).stdout(Stdio::null());
        let mut child = command.spawn().unwrap();
        let mut family = vec![];
        for _ in 0..500 {
            std::thread::sleep(Duration::from_millis(20));
            let now = sys::snapshot();
            family = now.family(child.id());
            if family.iter().any(|pid| now.programs[pid].name.eq_ignore_ascii_case("ping.exe")) {
                break;
            }
        }
        assert!(family.len() > 1);
        crate::engines::stop(&mut child);
        let ended = || {
            let now = sys::snapshot();
            let runs = |pid: &u32| {
                let p = now.programs.get(pid);
                p.is_some_and(|p| ["cmd.exe", "PING.EXE"].contains(&&p.name[..]))
            };
            !family.iter().any(runs)
        };
        // Windows may take a moment to forget them
        let began = std::time::Instant::now();
        while !ended() {
            assert!(began.elapsed() < Duration::from_secs(3), "something still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(windows)]
    #[test]
    fn sees_this_program() {
        let own = std::process::id();
        let now = sys::snapshot();
        assert!(now.total > now.idle && now.programs.len() > 5);
        assert!(now.programs[&own].name.starts_with("bench"));
        assert!(peak_memory(own).unwrap() < 4000);
        assert!(sys::command_line(own).unwrap().contains("bench"));
    }
}
