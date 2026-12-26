//! A thread that goes before others for the few milliseconds of a phrase. On a busy computer it
//! would otherwise lose its core while the card waits for it.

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
}
