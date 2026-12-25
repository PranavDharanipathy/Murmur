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

    pub fn prepare_console() -> bool {
        let mut mode = 0;
        // SAFETY: a wrong handle only makes these fail.
        unsafe {
            let out = GetStdHandle(OUTPUT);
            SetConsoleOutputCP(65001);
            GetConsoleMode(out, &mut mode) != 0 && SetConsoleMode(out, mode | 4) != 0
        }
    }

    pub fn console_width() -> usize {
        let mut info = Console::default();
        // SAFETY: the struct is as Windows describes it.
        let known = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(OUTPUT), &mut info) != 0 };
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
