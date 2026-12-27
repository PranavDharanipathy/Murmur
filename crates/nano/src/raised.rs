//! A thread that goes before others for the few milliseconds of a phrase. On a busy computer it
//! would otherwise lose its core while the card waits for it.
//!
//! And a thread that is fast all the time: Windows runs programs without a window in front so that
//! they save power, on small cores and at a low clock, unless their threads ask for speed.

use std::cell::Cell;

/// Raised until this is dropped. Where that is not possible, nothing changes.
pub struct Raised {
    before: Option<i32>,
    /// It belongs to its thread.
    _here: std::marker::PhantomData<*const ()>,
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> *mut c_void;
        fn GetThreadPriority(thread: *mut c_void) -> i32;
        fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32;
        fn GetThreadInformation(thread: *mut c_void, kind: i32, to: *mut Saving, size: u32) -> i32;
        fn SetThreadInformation(
            thread: *mut c_void,
            kind: i32,
            to: *const Saving,
            size: u32,
        ) -> i32;
    }

    const HIGHEST: i32 = 2; // of the usual ones: no special rights, and not above the system
    const UNKNOWN: i32 = i32::MAX;

    /// The priority before, if it was lower and could be raised.
    pub fn raise() -> Option<i32> {
        // SAFETY: plain calls about the thread that makes them.
        unsafe {
            let before = GetThreadPriority(GetCurrentThread());
            let lower = before != UNKNOWN && before < HIGHEST;
            (lower && SetThreadPriority(GetCurrentThread(), HIGHEST) != 0).then_some(before)
        }
    }

    pub fn put_back(priority: i32) {
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
    }

    /// THREAD_POWER_THROTTLING_STATE: what the thread itself decides, and what of that is on.
    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub struct Saving {
        version: u32,
        decides: u32,
        on: u32,
    }

    const SAVING: i32 = 3; // ThreadPowerThrottling
    const SIZE: u32 = size_of::<Saving>() as u32;
    /// It decides about its speed, and does not save.
    pub const FAST: Saving = Saving { version: 1, decides: 1, on: 0 };
    /// Windows decides.
    pub const USUAL: Saving = Saving { version: 1, decides: 0, on: 0 };

    pub fn saving() -> Option<Saving> {
        let mut now = USUAL;
        // SAFETY: a plain call about the thread that makes it, with room for the answer.
        let known = unsafe { GetThreadInformation(GetCurrentThread(), SAVING, &mut now, SIZE) };
        (known != 0).then_some(now)
    }

    pub fn save(how: Saving) {
        // SAFETY: as above.
        unsafe { SetThreadInformation(GetCurrentThread(), SAVING, &how, SIZE) };
    }

    #[cfg(test)]
    pub fn now() -> i32 {
        // SAFETY: as above.
        unsafe { GetThreadPriority(GetCurrentThread()) }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn raise() -> Option<i32> {
        None
    }

    pub fn put_back(_: i32) {}

    #[derive(Clone, Copy)]
    pub struct Saving;
    pub const FAST: Saving = Saving;
    pub const USUAL: Saving = Saving;

    pub fn saving() -> Option<Saving> {
        None
    }

    pub fn save(_: Saving) {}
}

thread_local! {
    /// How many `Fast` the thread has, and its setting before the first one.
    static FASTS: Cell<(usize, Option<system::Saving>)> = const { Cell::new((0, None)) };
}

/// The thread saves no power until the last of these is dropped, in whatever order. Not only for a
/// phrase: moving to a fast core then sometimes takes most of a millisecond.
pub struct Fast {
    _here: std::marker::PhantomData<*const ()>,
}

impl Fast {
    pub fn new() -> Fast {
        let (count, mut before) = FASTS.get();
        if count == 0 {
            // An older Windows takes the request but does not tell how it was before
            before = Some(system::saving().unwrap_or(system::USUAL));
            system::save(system::FAST);
        }
        FASTS.set((count + 1, before));
        Fast { _here: std::marker::PhantomData }
    }
}

impl Default for Fast {
    fn default() -> Fast {
        Fast::new()
    }
}

impl Drop for Fast {
    fn drop(&mut self) {
        let (count, before) = FASTS.get();
        FASTS.set((count - 1, before));
        if let (1, Some(before)) = (count, before) {
            system::save(before);
        }
    }
}

impl Raised {
    pub fn new() -> Raised {
        Raised { before: system::raise(), _here: std::marker::PhantomData }
    }
}

impl Default for Raised {
    fn default() -> Raised {
        Raised::new()
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        if let Some(before) = self.before {
            system::put_back(before);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_as_long_as_needed() {
        let before = system::now();
        {
            let _outer = Raised::new();
            assert_eq!(system::now(), 2);
            drop(Raised::new()); // the inner one must not end the outer one
            assert_eq!(system::now(), 2);
        }
        assert_eq!(system::now(), before);
    }

    /// A new one comes before the old one goes, as when a program opens another engine.
    fn replaced(old: Fast) -> Fast {
        let new = Fast::new();
        drop(old);
        new
    }

    #[test]
    fn fast_as_long_as_the_engine_is_there() {
        let before = system::saving();
        if before.is_none() {
            return; // an older Windows, which does not tell
        }
        assert_ne!(before, Some(system::FAST));
        let mut fast = Fast::new();
        assert_eq!(system::saving(), Some(system::FAST));
        fast = replaced(fast);
        assert_eq!(system::saving(), Some(system::FAST));
        drop(fast);
        assert_eq!(system::saving(), before);
    }
}
