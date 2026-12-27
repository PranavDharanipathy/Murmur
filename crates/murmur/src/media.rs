//! Sound in any form that Windows knows (mp3, m4a, flac, aac, wma, the sound of mp4 films and
//! others), through its Media Foundation. The libraries are looked up while the program runs: some
//! editions of Windows do not have them, and Murmur must still start there.

#[cfg(windows)]
pub use windows::Media;

#[cfg(not(windows))]
pub struct Media;

#[cfg(not(windows))]
impl Media {
    pub fn open(_: &std::path::Path) -> Result<Media, String> {
        Err("this is no WAV file with plain sound, the only kind that is read here".into())
    }
}

#[cfg(not(windows))]
impl crate::sound::Source for Media {
    fn next(&mut self, _: &mut Vec<f32>) -> Result<Option<u32>, String> {
        Ok(None)
    }
}

#[cfg(windows)]
mod windows {
    use crate::sound::{Source, mix};
    use crate::system::{find, wide};
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::null_mut;

    type Any = *mut c_void;
    type Code = i32;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq)]
    struct Guid(u32, u16, u16, [u8; 8]);

    const TAIL: [u8; 8] = [0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];
    const AUDIO: Guid = Guid(0x7364_7561, 0, 0x10, TAIL);
    const REAL32: Guid = Guid(3, 0, 0x10, TAIL);
    const MAJOR: Guid =
        Guid(0x48eb_a18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
    const SUBTYPE: Guid =
        Guid(0xf7e3_4c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
    const CHANNELS: Guid =
        Guid(0x37e4_8bf5, 0x645e, 0x4c5b, [0x89, 0xde, 0xad, 0xa9, 0xe2, 0x9b, 0x69, 0x6a]);
    const RATE: Guid =
        Guid(0x5fae_eae7, 0x0290, 0x4c31, [0x9e, 0x8a, 0xc5, 0x34, 0xf6, 0x8d, 0x9d, 0xba]);

    const ALL_STREAMS: u32 = 0xffff_fffe;
    const FIRST_SOUND: u32 = 0xffff_fffd;

    /// An object of Windows. Its functions are found by their place in its table, as mfidl.h,
    /// mfobjects.h and mfreadwrite.h list them.
    struct Object(Any);

    impl Object {
        /// SAFETY: `F` must be the type of the function at this place.
        unsafe fn function<F: Copy>(&self, place: usize) -> F {
            const { assert!(size_of::<F>() == size_of::<Any>()) };
            // SAFETY: an object begins with the address of its table.
            unsafe { *(*self.0.cast::<*const Any>()).add(place).cast::<F>() }
        }
    }

    impl Drop for Object {
        fn drop(&mut self) {
            // SAFETY: every object has `Release` in the third place, and this one is ours.
            unsafe { self.function::<unsafe extern "system" fn(Any) -> u32>(2)(self.0) };
        }
    }

    fn check(code: Code) -> Result<(), String> {
        if code >= 0 {
            return Ok(());
        }
        Err(match code as u32 {
            0xc00d_36c4 | 0xc00d_36bb | 0xc00d_36e5 => {
                "Windows does not know this kind of file, or it is no sound".into()
            }
            0xc00d_36b3 => "there is no sound in this file".into(),
            0xc00d_5212 | 0xc00d_36b4 => "Windows has no decoder for this kind of sound".into(),
            0x8007_0020 => "another program has the file open".into(),
            0x8007_0005 => "Windows does not allow to read this file".into(),
            code => format!("Windows cannot read this file (error {code:08x})"),
        })
    }

    /// Asks for an object: `f` puts it where it is told.
    fn object(f: impl FnOnce(*mut Any) -> Code) -> Result<Object, String> {
        let mut made = null_mut();
        check(f(&mut made))?;
        if made.is_null() { Err("Windows cannot read this file".into()) } else { Ok(Object(made)) }
    }

    pub struct Media {
        reader: Object,
        rate: u32,
        channels: usize,
        /// Moments given so far at this rate, and the time in seconds when that began.
        given: u64,
        since: f64,
    }

    impl Media {
        pub fn open(path: &Path) -> Result<Media, String> {
            type Start = unsafe extern "system" fn(u32, u32) -> Code;
            type OpenFile = unsafe extern "system" fn(i32, i32, i32, *const u16, *mut Any) -> Code;
            type NewType = unsafe extern "system" fn(*mut Any) -> Code;
            type NewReader = unsafe extern "system" fn(Any, Any, *mut Any) -> Code;
            type Prepare = unsafe extern "system" fn(Any, u32) -> Code;
            const NO_MEDIA: &str = "this is no WAV file, and this Windows has no Media Foundation \
                to read others (the Media Feature Pack in Windows' optional features)";
            let (version, small, threads) = (0x0002_0070, 1, 0);
            let (to_read, must_exist) = (1, 0);
            // the plain form of the path: Media Foundation does not know the one with \\?\
            let path = std::path::absolute(path).map_err(|e| e.to_string())?;
            let name = wide(path.as_os_str());
            // SAFETY: the types are those of Windows' documentation; the name ends with 0; all objects
            // are used on this thread only, and `Object` gives each back once.
            unsafe {
                let need = |library, name| find(library, name).ok_or(NO_MEDIA);
                let prepare: Prepare = std::mem::transmute(need("ole32.dll", c"CoInitializeEx")?);
                let start: Start = std::mem::transmute(need("mfplat.dll", c"MFStartup")?);
                let file: OpenFile = std::mem::transmute(need("mfplat.dll", c"MFCreateFile")?);
                let new: NewType = std::mem::transmute(need("mfplat.dll", c"MFCreateMediaType")?);
                let reader: NewReader = std::mem::transmute(need(
                    "mfreadwrite.dll",
                    c"MFCreateSourceReaderFromByteStream",
                )?);
                prepare(null_mut(), threads);
                check(start(version, small))?;
                let stream = object(|to| file(to_read, must_exist, 0, name.as_ptr(), to))?;
                let reader = object(|to| reader(stream.0, null_mut(), to))?;
                type Select = unsafe extern "system" fn(Any, u32, i32) -> Code;
                reader.function::<Select>(4)(reader.0, ALL_STREAMS, 0);
                check(reader.function::<Select>(4)(reader.0, FIRST_SOUND, 1))?;
                let wanted = object(|to| new(to))?;
                type SetGuid = unsafe extern "system" fn(Any, *const Guid, *const Guid) -> Code;
                check(wanted.function::<SetGuid>(24)(wanted.0, &MAJOR, &AUDIO))?;
                check(wanted.function::<SetGuid>(24)(wanted.0, &SUBTYPE, &REAL32))?;
                type SetType = unsafe extern "system" fn(Any, u32, *mut u32, Any) -> Code;
                let set = reader.function::<SetType>(7);
                check(set(reader.0, FIRST_SOUND, null_mut(), wanted.0))?;
                let mut media = Media { reader, rate: 0, channels: 0, given: 0, since: 0.0 };
                media.look()?;
                Ok(media)
            }
        }

        /// Reads the rate and the channels, which may change in the middle of a file.
        fn look(&mut self) -> Result<(), String> {
            type GetType = unsafe extern "system" fn(Any, u32, *mut Any) -> Code;
            type GetNumber = unsafe extern "system" fn(Any, *const Guid, *mut u32) -> Code;
            let (mut rate, mut channels) = (0, 0);
            // SAFETY: as in `open`.
            unsafe {
                let get = self.reader.function::<GetType>(6);
                let now = object(|to| get(self.reader.0, FIRST_SOUND, to))?;
                let number = now.function::<GetNumber>(7);
                check(number(now.0, &RATE, &mut rate))?;
                check(number(now.0, &CHANNELS, &mut channels))?;
            }
            if !(1000..=768_000).contains(&rate) || channels == 0 {
                return Err("this sound has a form that cannot be".into());
            }
            if rate != self.rate {
                self.since += self.given as f64 / f64::from(self.rate.max(1));
                self.given = 0;
            }
            (self.rate, self.channels) = (rate, channels as usize);
            Ok(())
        }
    }

    impl Source for Media {
        fn next(&mut self, to: &mut Vec<f32>) -> Result<Option<u32>, String> {
            type Read = unsafe extern "system" fn(
                Any,
                u32,
                u32,
                *mut u32,
                *mut u32,
                *mut i64,
                *mut Any,
            ) -> Code;
            type Whole = unsafe extern "system" fn(Any, *mut Any) -> Code;
            type Lock = unsafe extern "system" fn(Any, *mut *const u8, *mut u32, *mut u32) -> Code;
            type Unlock = unsafe extern "system" fn(Any) -> Code;
            const FAILED: u32 = 1;
            const ENDED: u32 = 2;
            const CHANGED: u32 = 0x20;
            loop {
                let (mut flags, mut at, mut sample) = (0, 0i64, null_mut());
                // SAFETY: as in `open`; the numbers outlive the call.
                let read = unsafe {
                    let f = self.reader.function::<Read>(9);
                    f(self.reader.0, FIRST_SOUND, 0, null_mut(), &mut flags, &mut at, &mut sample)
                };
                let sample = (!sample.is_null()).then(|| Object(sample));
                check(read)?;
                if flags & FAILED != 0 {
                    return Err("the sound is damaged".into());
                }
                if flags & CHANGED != 0 {
                    self.look()?;
                }
                let Some(sample) = sample else {
                    if flags & ENDED != 0 {
                        return Ok(None);
                    }
                    continue;
                };
                // A gap in the file is silence, so that all times stay right
                let now = self.since + self.given as f64 / f64::from(self.rate);
                let gap = at as f64 / 1e7 - now;
                if (0.1..3600.0).contains(&gap) {
                    let silence = (gap * f64::from(self.rate)) as usize;
                    to.resize(to.len() + silence, 0.0);
                    self.given += silence as u64;
                }
                let before = to.len();
                // SAFETY: as in `open`. The bytes are there until `Unlock`; they are read as single
                // numbers, wherever they lie.
                unsafe {
                    let whole = object(|to| sample.function::<Whole>(41)(sample.0, to))?;
                    let (mut bytes, mut size) = (std::ptr::null(), 0);
                    let lock = whole.function::<Lock>(3);
                    check(lock(whole.0, &mut bytes, null_mut(), &mut size))?;
                    if !bytes.is_null() {
                        let bytes = std::slice::from_raw_parts(bytes, size as usize);
                        let one = |b: &[u8; 4]| f32::from_le_bytes(*b);
                        mix(bytes.as_chunks().0.iter().map(one), self.channels, to);
                    }
                    whole.function::<Unlock>(4)(whole.0);
                }
                self.given += (to.len() - before) as u64;
                if !to.is_empty() {
                    return Ok(Some(self.rate));
                }
            }
        }
    }
}
