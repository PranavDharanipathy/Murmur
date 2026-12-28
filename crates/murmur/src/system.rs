//! Small questions to Windows. On other systems there are no answers.

use crate::end::{Code, Stop};
use std::path::PathBuf;
use std::sync::Mutex;

/// A file that is still being written when the person presses Ctrl-C.
pub struct Unfinished {
    pub path: PathBuf,
    /// Whether a text is in it. Then it stays, and its place is told; otherwise it goes.
    pub worth: bool,
    /// Whether the place is also told as JSON.
    pub json: bool,
}

static UNFINISHED: Mutex<Option<Unfinished>> = Mutex::new(None);

pub fn unfinished(file: Option<Unfinished>) {
    if let Ok(mut u) = UNFINISHED.lock() {
        *u = file;
    }
}

/// From here on a text is in the unfinished file.
pub fn unfinished_has_text() {
    if let Ok(mut u) = UNFINISHED.lock()
        && let Some(u) = &mut *u
    {
        u.worth = true;
    }
}

/// What happens to the unfinished file when the program is stopped.
#[cfg_attr(not(windows), allow(dead_code))]
fn leave(file: &Unfinished) -> Option<Stop> {
    if !file.worth {
        let _ = std::fs::remove_file(&file.path);
        return None;
    }
    let what = "stopped with Ctrl-C. The text written so far was kept";
    let stop = Stop::new(Code::Stopped, what, "run the command again to get the whole text");
    Some(Stop { kept: std::path::absolute(&file.path).ok(), ..stop })
}

#[cfg(windows)]
mod windows {
    use super::UNFINISHED;
    use crate::say;
    use std::ffi::{CStr, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    type Handle = *mut c_void;

    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        more: [u16; 128],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            folder: *const u16,
            ours: *mut u64,
            all: *mut u64,
            free: *mut u64,
        ) -> i32;
        fn SetConsoleCtrlHandler(f: extern "system" fn(u32) -> i32, add: i32) -> i32;
        fn GetCurrentProcess() -> Handle;
        fn TerminateProcess(process: Handle, code: u32) -> i32;
        fn GetConsoleProcessList(list: *mut u32, room: u32) -> u32;
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetProcAddress(library: Handle, name: *const c_char) -> *mut c_void;
        fn SetDefaultDllDirectories(flags: u32) -> i32;
    }

    pub fn wide(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain([0]).collect()
    }

    /// Such as 10.0.26100. Windows 11 also begins with 10; its builds begin at 22000.
    pub fn version() -> Option<(u32, u32, u32)> {
        let size = size_of::<Version>() as u32;
        let mut v = Version { size, major: 0, minor: 0, build: 0, platform: 0, more: [0; 128] };
        // SAFETY: the struct is as Windows describes it, with its size.
        (unsafe { RtlGetVersion(&mut v) } == 0).then_some((v.major, v.minor, v.build))
    }

    /// Bytes that this person may still write on the disk of this folder.
    pub fn free_space(folder: &Path) -> Option<u64> {
        // the folder may not be there yet
        let there = folder.ancestors().find(|f| f.is_dir())?;
        let (name, mut ours, mut all, mut free) = (wide(there.as_os_str()), 0, 0, 0);
        // SAFETY: the name ends with 0, and the numbers outlive the call.
        let known =
            unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut ours, &mut all, &mut free) != 0 };
        known.then_some(ours)
    }

    extern "system" fn stopped(_: u32) -> i32 {
        if let Ok(file) = UNFINISHED.try_lock()
            && let Some(file) = &*file
            && let Some(stop) = super::leave(file)
        {
            if file.json {
                say::out(say::json(&stop.json()));
            }
            say::err(&stop);
        }
        end_now(130)
    }

    /// Without the usual goodbyes of libraries: the card's driver may be in the middle of work.
    /// Windows closes everything, also the microphone.
    pub fn end_now(code: u8) -> ! {
        // SAFETY: ends this process.
        unsafe { TerminateProcess(GetCurrentProcess(), code.into()) };
        std::process::abort()
    }

    /// Ctrl-C, and a closed window, end the program with 130.
    pub fn end_on_ctrl_c() {
        // SAFETY: the function is there as long as the program.
        unsafe { SetConsoleCtrlHandler(stopped, 1) };
    }

    /// Whether the console window opened only for this program, as after a double click, and closes
    /// with it.
    pub fn has_own_window() -> bool {
        let mut list = [0u32; 2];
        // SAFETY: there is room for two numbers.
        unsafe { GetConsoleProcessList(list.as_mut_ptr(), 2) == 1 }
    }

    const SYSTEM_FOLDER: u32 = 0x800;

    /// Libraries that are loaded by their name alone, also by other libraries, come from Windows' own
    /// folder and never from the folder of the program, the current one or PATH. For those that the
    /// program itself names, build.rs says the same.
    pub fn only_windows_own_libraries() {
        // SAFETY: only changes where Windows looks.
        unsafe { SetDefaultDllDirectories(SYSTEM_FOLDER) };
    }

    /// A function of a library in Windows' own folder.
    pub fn find(library: &str, name: &CStr) -> Option<*mut c_void> {
        let library: Vec<u16> = library.encode_utf16().chain([0]).collect();
        // SAFETY: both names end with 0. The library stays loaded.
        unsafe {
            let library = LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), SYSTEM_FOLDER);
            if library.is_null() {
                return None;
            }
            let f = GetProcAddress(library, name.as_ptr());
            (!f.is_null()).then_some(f)
        }
    }

    /// The version of the graphics driver, such as 580.88.
    pub fn driver() -> Option<String> {
        type Init = unsafe extern "C" fn() -> i32;
        type Read = unsafe extern "C" fn(*mut u8, u32) -> i32;
        let mut text = [0u8; 81];
        // SAFETY: the types are those of the library's documentation, and `text` has this room.
        unsafe {
            let init: Init = std::mem::transmute(find("nvml.dll", c"nvmlInit_v2")?);
            let read: Read = std::mem::transmute(find("nvml.dll", c"nvmlSystemGetDriverVersion")?);
            if init() != 0 || read(text.as_mut_ptr(), 80) != 0 {
                return None;
            }
        }
        Some(CStr::from_bytes_until_nul(&text).ok()?.to_string_lossy().into_owned())
    }
}

#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other {
    use std::path::Path;

    pub fn version() -> Option<(u32, u32, u32)> {
        None
    }
    pub fn free_space(_: &Path) -> Option<u64> {
        None
    }
    pub fn end_on_ctrl_c() {}
    pub fn end_now(code: u8) -> ! {
        std::process::exit(code.into())
    }
    pub fn only_windows_own_libraries() {}
    pub fn has_own_window() -> bool {
        false
    }
    pub fn driver() -> Option<String> {
        None
    }
}

#[cfg(not(windows))]
pub use other::*;

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_text_stays_after_ctrl_c_and_an_empty_file_goes() {
        let folder = crate::made::tests::folder("stopped");
        for worth in [false, true] {
            let path = folder.join("a.part");
            std::fs::write(&path, "text").unwrap();
            let stop = leave(&Unfinished { path: path.clone(), worth, json: false });
            assert_eq!((path.exists(), stop.is_some()), (worth, worth));
            assert!(stop.is_none_or(|s| s.code == Code::Stopped && s.kept == Some(path)));
        }
    }

    #[test]
    fn windows_answers() {
        assert!(version().unwrap().0 >= 10);
        let temp = std::env::temp_dir();
        assert!(free_space(&temp).unwrap() > 0);
        assert!(free_space(&temp.join("not/there/yet")).unwrap() > 0);
        assert!(find("kernel32.dll", c"Sleep").is_some());
        assert!(find("no-such-library.dll", c"Sleep").is_none());
    }
}
