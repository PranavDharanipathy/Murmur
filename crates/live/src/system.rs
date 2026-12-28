//! What the program asks of Windows, other than sound. On other systems nothing of it is there.

/// How the graphics card is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Card {
    /// 0 is the fastest state, 8 and more is asleep.
    pub state: u32,
    pub mhz: u32,
    pub watts: f64,
}

#[cfg(windows)]
mod windows {
    use super::Card;
    use std::ffi::{CStr, c_void};
    use std::fs::File;
    use std::io::Write;
    use std::mem::ManuallyDrop;
    use std::os::windows::io::{FromRawHandle, IntoRawHandle};
    use std::sync::OnceLock;

    type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Throttling {
        version: u32,
        which: u32,
        on: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Power {
        plugged_in: u8,
        battery: u8,
        percent: u8,
        saver: u8,
        left: u32,
        full: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Console {
        size: [i16; 2],
        cursor: [i16; 2],
        colours: u16,
        /// Left, top, right, bottom.
        window: [i16; 4],
        most: [i16; 2],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> Handle;
        fn SetPriorityClass(process: Handle, class: u32) -> i32;
        fn SetProcessInformation(process: Handle, kind: i32, data: *const c_void, size: u32)
        -> i32;
        fn GetSystemPowerStatus(status: *mut Power) -> i32;
        fn GetStdHandle(which: u32) -> Handle;
        fn GetConsoleMode(console: Handle, mode: *mut u32) -> i32;
        fn SetConsoleMode(console: Handle, mode: u32) -> i32;
        fn SetConsoleOutputCP(page: u32) -> i32;
        fn GetConsoleScreenBufferInfo(console: Handle, info: *mut Console) -> i32;
        fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
        fn GetProcAddress(library: Handle, name: *const i8) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetStdHandle(which: u32, handle: Handle) -> i32;
        fn WriteConsoleW(
            console: Handle,
            text: *const u16,
            count: u32,
            written: *mut u32,
            none: *mut c_void,
        ) -> i32;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(milliseconds: u32) -> u32;
        fn timeEndPeriod(milliseconds: u32) -> u32;
    }

    pub fn above_normal() -> bool {
        const ABOVE_NORMAL: u32 = 0x8000;
        const POWER_THROTTLING: i32 = 4;
        // slower cores to save power, and coarser timers
        let never = Throttling { version: 1, which: 1 | 4, on: 0 };
        let size = size_of::<Throttling>() as u32;
        // SAFETY: the handle always stands for this process, and `never` outlives the call.
        unsafe {
            let me = GetCurrentProcess();
            SetProcessInformation(me, POWER_THROTTLING, (&raw const never).cast(), size);
            SetPriorityClass(me, ABOVE_NORMAL) != 0
        }
    }

    pub fn on_battery() -> bool {
        let mut power = Power::default();
        // SAFETY: the struct is as Windows describes it.
        unsafe { GetSystemPowerStatus(&mut power) != 0 && power.plugged_in == 0 }
    }

    pub struct FineTimers(());

    impl FineTimers {
        pub fn begin() -> FineTimers {
            // SAFETY: only asks for something, and `drop` takes it back.
            unsafe { timeBeginPeriod(1) };
            FineTimers(())
        }
    }

    impl Drop for FineTimers {
        fn drop(&mut self) {
            // SAFETY: as often as `begin`.
            unsafe { timeEndPeriod(1) };
        }
    }

    const OUTPUT: u32 = -11i32 as u32;

    /// The program's real standard output, once `keep_output` was called.
    static KEPT: OnceLock<usize> = OnceLock::new();

    fn output() -> Handle {
        // SAFETY: only asks.
        KEPT.get().map_or_else(|| unsafe { GetStdHandle(OUTPUT) }, |&h| h as Handle)
    }

    /// Keeps the standard output for `Output` alone. Some libraries of Windows print there too, such
    /// as its decoder for Dolby sound; from here on that goes nowhere. Call this before all else.
    pub fn keep_output() {
        KEPT.get_or_init(|| {
            let real = output();
            let nowhere = std::fs::OpenOptions::new().write(true).open("NUL");
            let nowhere = nowhere.map_or(std::ptr::null_mut(), IntoRawHandle::into_raw_handle);
            // SAFETY: the handle stays open as long as the program runs.
            unsafe { SetStdHandle(OUTPUT, nowhere.cast()) };
            real as usize
        });
    }

    /// Writes to the real standard output. Like std's own, but it does not follow `SetStdHandle`.
    pub struct Output;

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let (to, mut mode) = (output(), 0);
            // SAFETY: a wrong handle only makes this fail.
            if unsafe { GetConsoleMode(to, &mut mode) } == 0 {
                const NO_OUTPUT: i32 = 6;
                if to.is_null() {
                    return Ok(bytes.len());
                }
                // SAFETY: the handle is not closed here, as it is not ours.
                let mut file = ManuallyDrop::new(unsafe { File::from_raw_handle(to.cast()) });
                // a program that was started without any output works all the same
                return match file.write(bytes) {
                    Err(e) if e.raw_os_error() == Some(NO_OUTPUT) => Ok(bytes.len()),
                    done => done,
                };
            }
            // a console takes letters of 16 bits, whatever alphabet it is set to
            const MOST: usize = 4096;
            let text: Vec<u16> = String::from_utf8_lossy(bytes).encode_utf16().collect();
            let mut rest = &text[..];
            while !rest.is_empty() {
                let mut count = rest.len().min(MOST);
                if count < rest.len() && (0xd800..0xdc00).contains(&rest[count - 1]) {
                    count -= 1; // keeps both halves of a letter together
                }
                let mut written = 0;
                // SAFETY: there are `count` letters.
                let done = unsafe {
                    let none = std::ptr::null_mut();
                    WriteConsoleW(to, rest.as_ptr(), count as u32, &mut written, none)
                };
                if done == 0 || written == 0 {
                    return Err(std::io::Error::last_os_error());
                }
                rest = &rest[(written as usize).min(rest.len())..];
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub fn prepare_console() -> bool {
        let mut mode = 0;
        // SAFETY: a wrong handle only makes these fail.
        unsafe {
            let out = output();
            SetConsoleOutputCP(65001);
            GetConsoleMode(out, &mut mode) != 0 && SetConsoleMode(out, mode | 4) != 0
        }
    }

    pub fn console_width() -> usize {
        let mut info = Console::default();
        // SAFETY: the struct is as Windows describes it.
        let known = unsafe { GetConsoleScreenBufferInfo(output(), &mut info) != 0 };
        if known { (info.size[0] as usize).max(20) } else { 80 }
    }

    type OfCard = unsafe extern "C" fn(Handle, *mut u32) -> i32;

    /// NVIDIA's monitoring library, which only reads.
    pub struct Monitor {
        card: Handle,
        state: OfCard,
        clock: unsafe extern "C" fn(Handle, u32, *mut u32) -> i32,
        power: OfCard,
    }

    // SAFETY: the library may be called from any thread.
    unsafe impl Send for Monitor {}

    impl Monitor {
        pub fn open() -> Option<Monitor> {
            const SYSTEM_FOLDER: u32 = 0x800;
            let name: Vec<u16> = "nvml.dll\0".encode_utf16().collect();
            // SAFETY: the name ends with 0, and the library comes from the system folder.
            let library =
                unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), SYSTEM_FOLDER) };
            if library.is_null() {
                return None;
            }
            let find = |name: &CStr| {
                // SAFETY: the library stays loaded until the program ends.
                let f = unsafe { GetProcAddress(library, name.as_ptr().cast()) };
                (!f.is_null()).then_some(f)
            };
            let mut card = std::ptr::null_mut();
            // SAFETY: the types are those of the library's documentation.
            unsafe {
                let init: unsafe extern "C" fn() -> i32 =
                    std::mem::transmute(find(c"nvmlInit_v2")?);
                let first: unsafe extern "C" fn(u32, *mut Handle) -> i32 =
                    std::mem::transmute(find(c"nvmlDeviceGetHandleByIndex_v2")?);
                if init() != 0 || first(0, &mut card) != 0 {
                    return None;
                }
                Some(Monitor {
                    card,
                    state: std::mem::transmute::<Handle, OfCard>(find(
                        c"nvmlDeviceGetPerformanceState",
                    )?),
                    clock: std::mem::transmute::<
                        Handle,
                        unsafe extern "C" fn(Handle, u32, *mut u32) -> i32,
                    >(find(c"nvmlDeviceGetClockInfo")?),
                    power: std::mem::transmute::<Handle, OfCard>(find(c"nvmlDeviceGetPowerUsage")?),
                })
            }
        }

        pub fn read(&self) -> Option<Card> {
            const SHADERS: u32 = 1;
            let (mut state, mut mhz, mut milliwatts) = (0, 0, 0);
            // SAFETY: the card's handle is valid as long as the library is loaded.
            unsafe {
                let known = (self.state)(self.card, &mut state) == 0
                    && (self.clock)(self.card, SHADERS, &mut mhz) == 0;
                // some cards do not tell their power
                (self.power)(self.card, &mut milliwatts);
                known.then_some(Card { state, mhz, watts: f64::from(milliwatts) / 1e3 })
            }
        }
    }
}

#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other {
    use super::Card;

    pub fn above_normal() -> bool {
        false
    }
    pub fn on_battery() -> bool {
        false
    }
    pub struct FineTimers;
    impl FineTimers {
        pub fn begin() -> FineTimers {
            FineTimers
        }
    }
    pub fn keep_output() {}
    pub struct Output;
    impl std::io::Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            std::io::stdout().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            std::io::stdout().flush()
        }
    }
    pub fn prepare_console() -> bool {
        true
    }
    pub fn console_width() -> usize {
        80
    }
    pub struct Monitor;
    impl Monitor {
        pub fn open() -> Option<Monitor> {
            None
        }
        pub fn read(&self) -> Option<Card> {
            None
        }
    }
}

#[cfg(not(windows))]
pub use other::*;
