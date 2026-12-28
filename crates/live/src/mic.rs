//! The microphone. It is open only while `listen` runs, and only the `dictate` mode calls that,
//! after the person pressed Enter. The sound is kept in memory until its phrase is written.

use crate::path::{BLOCK, RATE};

/// A device that fills buffers in turn. A stand-in for tests, `WaveIn` for a real one.
pub trait Device {
    /// Gives a buffer to the device to be filled.
    fn queue(&mut self, buffer: usize) -> Result<(), String>;
    /// The samples in a buffer that was filled and is not queued again.
    fn filled(&self, buffer: usize) -> Option<&[i16]>;
}

/// About a second of sound may wait while the computer is busy.
pub const BUFFERS: usize = 32;

/// Turns the device's buffers into blocks.
pub struct Take {
    next: usize,
    rest: Vec<f32>,
    /// Samples taken so far.
    pub taken: usize,
}

impl Take {
    pub fn begin(device: &mut impl Device) -> Result<Take, String> {
        (0..BUFFERS).try_for_each(|i| device.queue(i))?;
        Ok(Take { next: 0, rest: vec![], taken: 0 })
    }

    /// Takes everything that is there at the time `now`, and passes on whole blocks with the
    /// time their last sample arrived. True: all buffers were full, so sound may be missing.
    pub fn collect(
        &mut self,
        device: &mut impl Device,
        now: f64,
        mut send: impl FnMut(Vec<f32>, f64),
    ) -> Result<bool, String> {
        let mut full = 0;
        while full < BUFFERS
            && let Some(samples) = device.filled(self.next)
        {
            self.rest.extend(samples.iter().map(|&x| f32::from(x) / 32768.0));
            self.taken += samples.len();
            device.queue(self.next)?;
            self.next = (self.next + 1) % BUFFERS;
            full += 1;
        }
        let whole = self.rest.len() / BLOCK * BLOCK;
        let rest = self.rest.split_off(whole);
        let sound = std::mem::replace(&mut self.rest, rest);
        let after = self.rest.len();
        for (i, block) in sound.chunks(BLOCK).enumerate() {
            // sound that waited has arrived earlier than the newest
            let newer = whole - (i + 1) * BLOCK + after;
            send(block.to_vec(), now - newer as f64 / RATE as f64);
        }
        Ok(full == BUFFERS)
    }
}

#[cfg(windows)]
pub use windows::listen;

#[cfg(not(windows))]
pub fn listen(
    _stop: &std::sync::atomic::AtomicBool,
    _clock: crate::run::Clock,
    _started: impl FnOnce(),
    _send: impl FnMut(Vec<f32>, f64),
    _lost: impl FnMut(),
) -> Result<(), String> {
    Err("the microphone only works on Windows".into())
}

#[cfg(windows)]
mod windows {
    use super::{BLOCK, BUFFERS, Device, RATE, Take};
    use crate::run::Clock;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Handle = *mut c_void;

    #[repr(C)]
    struct Format {
        kind: u16,
        channels: u16,
        rate: u32,
        bytes_per_second: u32,
        bytes_per_sample: u16,
        bits: u16,
        more: u16,
    }

    #[repr(C)]
    struct Header {
        data: *mut i16,
        size: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut Header,
        reserved: usize,
    }

    const DONE: u32 = 1;
    const ANY_DEVICE: u32 = u32::MAX;
    const TELL_BY_EVENT: u32 = 0x0005_0000;
    const SIZE: u32 = size_of::<Header>() as u32;

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveInOpen(
            device: *mut Handle,
            which: u32,
            format: *const Format,
            event: usize,
            user: usize,
            flags: u32,
        ) -> u32;
        fn waveInPrepareHeader(device: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInUnprepareHeader(device: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInAddBuffer(device: Handle, header: *mut Header, size: u32) -> u32;
        fn waveInStart(device: Handle) -> u32;
        fn waveInReset(device: Handle) -> u32;
        fn waveInClose(device: Handle) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateEventW(security: *const c_void, manual: i32, set: i32, name: *const u16)
        -> Handle;
        fn WaitForSingleObject(object: Handle, milliseconds: u32) -> u32;
        fn CloseHandle(object: Handle) -> i32;
    }

    fn check(code: u32) -> Result<(), String> {
        match code {
            0 => Ok(()),
            2 | 6 => Err("no microphone was found".into()),
            4 => Err("the microphone is in use, or Windows does not allow it".into()),
            32 => Err("the microphone cannot record at 16 kHz".into()),
            _ => Err(format!("the microphone failed with code {code}")),
        }
    }

    struct WaveIn {
        device: Handle,
        event: Handle,
        /// Owned by Windows while queued, so both are only touched through pointers.
        headers: Vec<*mut Header>,
        sound: Vec<*mut [i16; BLOCK]>,
    }

    impl WaveIn {
        fn open() -> Result<WaveIn, String> {
            // SAFETY: an event without a name, closed in `drop`.
            let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
            if event.is_null() {
                return Err("Windows could not create an event".into());
            }
            let rate = RATE as u32;
            let format = Format {
                kind: 1,
                channels: 1,
                rate,
                bytes_per_second: 2 * rate,
                bytes_per_sample: 2,
                bits: 16,
                more: 0,
            };
            let null = std::ptr::null_mut();
            let mut mic = WaveIn { device: null, event, headers: vec![], sound: vec![] };
            let device = &raw mut mic.device;
            // SAFETY: the format and the event outlive the call; `drop` closes the device.
            check(unsafe {
                waveInOpen(device, ANY_DEVICE, &format, event as usize, 0, TELL_BY_EVENT)
            })?;
            for _ in 0..BUFFERS {
                let sound = Box::into_raw(Box::new([0i16; BLOCK]));
                let header = Box::into_raw(Box::new(Header {
                    data: sound.cast(),
                    size: 2 * BLOCK as u32,
                    recorded: 0,
                    user: 0,
                    flags: 0,
                    loops: 0,
                    next: std::ptr::null_mut(),
                    reserved: 0,
                }));
                mic.sound.push(sound);
                mic.headers.push(header);
                // SAFETY: both stay where they are until `drop`.
                check(unsafe { waveInPrepareHeader(mic.device, header, SIZE) })?;
            }
            Ok(mic)
        }

        fn wait(&self, milliseconds: u32) {
            // SAFETY: the event is open until `drop`.
            unsafe { WaitForSingleObject(self.event, milliseconds) };
        }
    }

    impl Device for WaveIn {
        fn queue(&mut self, buffer: usize) -> Result<(), String> {
            // SAFETY: a prepared header that Windows does not have at the moment.
            check(unsafe { waveInAddBuffer(self.device, self.headers[buffer], SIZE) })
        }

        fn filled(&self, buffer: usize) -> Option<&[i16]> {
            let header = self.headers[buffer];
            // SAFETY: Windows sets the flag last, and leaves a buffer alone once it is set.
            unsafe {
                if (&raw const (*header).flags).read_volatile() & DONE == 0 {
                    return None;
                }
                let count = ((*header).recorded as usize / 2).min(BLOCK);
                Some(std::slice::from_raw_parts((*header).data, count))
            }
        }
    }

    impl Drop for WaveIn {
        fn drop(&mut self) {
            // SAFETY: after the reset Windows has no buffer any more.
            unsafe {
                if !self.device.is_null() {
                    waveInReset(self.device);
                    for &header in &self.headers {
                        waveInUnprepareHeader(self.device, header, SIZE);
                    }
                    waveInClose(self.device);
                }
                self.headers.iter().for_each(|&h| drop(Box::from_raw(h)));
                self.sound.iter().for_each(|&s| drop(Box::from_raw(s)));
                CloseHandle(self.event);
            }
        }
    }

    /// Opens the microphone, calls `started`, and sends blocks until `stop`. `lost`: the computer
    /// was too busy, and a piece of sound may be missing.
    pub fn listen(
        stop: &AtomicBool,
        clock: Clock,
        started: impl FnOnce(),
        mut send: impl FnMut(Vec<f32>, f64),
        mut lost: impl FnMut(),
    ) -> Result<(), String> {
        let mut mic = WaveIn::open()?;
        let mut take = Take::begin(&mut mic)?;
        // SAFETY: the device is open and has buffers.
        check(unsafe { waveInStart(mic.device) })?;
        started();
        let mut heard = clock.now();
        while !stop.load(Ordering::Relaxed) {
            mic.wait(100);
            let (now, before) = (clock.now(), take.taken);
            if take.collect(&mut mic, now, &mut send)? {
                lost();
            }
            if take.taken > before {
                heard = now;
            } else if now - heard > 3.0 {
                return Err("the microphone stopped sending audio".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills its buffers with a sound that counts up. Buffers may come back partly filled.
    struct Fake {
        queued: Vec<bool>,
        sound: Vec<Vec<i16>>,
        next: usize,
        count: i16,
        fails: bool,
    }

    impl Fake {
        fn new() -> Fake {
            let (queued, sound) = (vec![false; BUFFERS], vec![vec![]; BUFFERS]);
            Fake { queued, sound, next: 0, count: 0, fails: false }
        }
        fn fill(&mut self, samples: usize) {
            assert!(self.queued[self.next], "no buffer to fill");
            let from = self.count;
            self.count += samples as i16;
            self.sound[self.next] = (from..self.count).collect();
            self.queued[self.next] = false;
            self.next = (self.next + 1) % BUFFERS;
        }
    }

    impl Device for Fake {
        fn queue(&mut self, buffer: usize) -> Result<(), String> {
            assert!(!self.queued[buffer], "queued twice");
            self.queued[buffer] = true;
            if self.fails { Err("unplugged".into()) } else { Ok(()) }
        }
        fn filled(&self, buffer: usize) -> Option<&[i16]> {
            (!self.queued[buffer]).then_some(&self.sound[buffer])
        }
    }

    #[test]
    fn buffers_become_blocks_in_order_with_their_times() {
        let mut mic = Fake::new();
        let mut take = Take::begin(&mut mic).unwrap();
        let mut got: Vec<(Vec<f32>, f64)> = vec![];
        let mut now = 0.0;
        // whole buffers, parts, an empty one, and several at once after a delay
        for sizes in [&[512][..], &[], &[100], &[512, 512], &[0], &[300, 512, 512, 88], &[512]] {
            sizes.iter().for_each(|&n| mic.fill(n));
            now += sizes.iter().sum::<usize>() as f64 / RATE as f64;
            assert!(!take.collect(&mut mic, now, |b, at| got.push((b, at))).unwrap());
        }
        let sound: Vec<f32> = got.iter().flat_map(|g| g.0.clone()).collect();
        assert!(got.iter().all(|g| g.0.len() == BLOCK));
        assert!(sound.iter().enumerate().all(|(i, &x)| x == i as f32 / 32768.0));
        assert_eq!(sound.len(), take.taken / BLOCK * BLOCK);
        // every block has the time its last sample arrived, not the time it was taken
        for (i, (_, at)) in got.iter().enumerate() {
            assert!((at - ((i + 1) * BLOCK) as f64 / RATE as f64).abs() < 1e-9);
        }
    }

    #[test]
    fn a_long_delay_is_noticed_and_an_unplugged_device_too() {
        let mut mic = Fake::new();
        let mut take = Take::begin(&mut mic).unwrap();
        (0..BUFFERS).for_each(|_| mic.fill(512));
        let mut blocks = 0;
        assert!(take.collect(&mut mic, 1.0, |_, _| blocks += 1).unwrap());
        assert_eq!(blocks, BUFFERS);
        assert!(mic.queued.iter().all(|&q| q));
        mic.fill(512);
        mic.fails = true;
        assert!(take.collect(&mut mic, 2.0, |_, _| {}).is_err());
    }
}
