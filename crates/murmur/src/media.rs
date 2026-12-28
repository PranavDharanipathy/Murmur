//! Sound in any form that Windows knows (mp3, m4a, flac, aac, wma, the sound of mp4 films and
//! others), through its Media Foundation. The libraries are looked up while the program runs: some
//! editions of Windows do not have them, and Murmur must still start there.

use std::io::{Read, Seek, SeekFrom};

#[cfg(windows)]
pub use windows::Media;

/// The beginning of a file, after the names of song and singer (ID3) that may stand before it.
#[cfg_attr(not(windows), allow(dead_code))]
fn head(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let mut head = vec![];
    file.by_ref().take(2048).read_to_end(&mut head)?;
    if head.starts_with(b"ID3") && head.len() >= 10 {
        let size = head[6..10].iter().fold(0, |all, b| all << 7 | u64::from(b & 0x7f));
        let end = if head[5] & 0x10 != 0 { 10 } else { 0 };
        file.seek(SeekFrom::Start(10 + size + end))?;
        head.clear();
        file.take(2048).read_to_end(&mut head)?;
    }
    Ok(head)
}

/// Whether a file of this kind says how long it is: mp4 and its relatives, wma, flac, webm and mkv,
/// and mp3 with a table of contents. For all others Windows guesses from the first part, which can
/// be wrong ten times over.
#[cfg_attr(not(windows), allow(dead_code))]
fn states_its_length(head: &[u8]) -> bool {
    let at = |place: usize, what: &[u8]| head.get(place..).is_some_and(|h| h.starts_with(what));
    let wma = [0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11];
    let mkv = [0x1a, 0x45, 0xdf, 0xa3];
    if at(4, b"ftyp") || at(4, b"moov") || at(0, &wma) || at(0, b"fLaC") || at(0, &mkv) {
        return true;
    }
    // Layer 3 of MPEG. The table stands in the first frame, whose other parts are then empty
    let is_mp3 = head.len() > 4 && head[0] == 0xff && head[1] & 0xe6 == 0xe2;
    let places = [4 + 9, 4 + 17, 4 + 32]; // after the side information of its three sizes
    let counted = |p: &usize| {
        (at(*p, b"Xing") || at(*p, b"Info")) && head.get(p + 7).is_some_and(|flags| flags & 1 != 0)
    };
    is_mp3 && (places.iter().any(counted) || at(4 + 32, b"VBRI"))
}

#[cfg(not(windows))]
pub struct Media;

#[cfg(not(windows))]
impl Media {
    pub fn open(_: &std::path::Path) -> Result<Media, String> {
        Err("this is not an uncompressed WAV file, the only format supported here".into())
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
    use super::{head, states_its_length};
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
                "Windows cannot read this type of file, or it is not a sound file".into()
            }
            0xc00d_36b3 => "there is no sound in this file".into(),
            0xc00d_5212 | 0xc00d_36b4 => "Windows has no decoder for this kind of sound".into(),
            0x8007_0020 => "another program has the file open".into(),
            0x8007_0005 => "Windows denied access to this file".into(),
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
        /// Silence that comes before the sound in `held`. It is given out in small pieces: a few
        /// bytes of a file can ask for an hour of it.
        silence: usize,
        held: Vec<f32>,
        /// A WAV file has no gaps, but for packed ones Windows gives times that are wrong.
        no_gaps: bool,
        /// Seconds of sound that the file promises, if it does.
        promised: Option<f64>,
        ended: bool,
    }

    impl Media {
        pub fn open(path: &Path) -> Result<Media, String> {
            type Start = unsafe extern "system" fn(u32, u32) -> Code;
            type OpenFile = unsafe extern "system" fn(i32, i32, i32, *const u16, *mut Any) -> Code;
            type NewType = unsafe extern "system" fn(*mut Any) -> Code;
            type NewReader = unsafe extern "system" fn(Any, Any, *mut Any) -> Code;
            type Prepare = unsafe extern "system" fn(Any, u32) -> Code;
            const NO_MEDIA: &str = "this is not a WAV file, and this Windows cannot read other \
                formats without the Media Feature Pack (see Windows' optional features)";
            let (version, small, threads) = (0x0002_0070, 1, 0);
            let (to_read, must_exist) = (1, 0);
            // the plain form of the path: Media Foundation does not know the one with \\?\
            let path = std::path::absolute(path).map_err(|e| e.to_string())?;
            let name = wide(path.as_os_str());
            let head = head(&path).unwrap_or_default();
            let no_gaps = head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE");
            let stated = states_its_length(&head);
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
                let mut media = Media {
                    promised: length(&reader).filter(|_| stated),
                    reader,
                    rate: 0,
                    channels: 0,
                    given: 0,
                    since: 0.0,
                    silence: 0,
                    held: vec![],
                    no_gaps,
                    ended: false,
                };
                media.look()?;
                Ok(media)
            }
        }

        /// The time in the file at which the next sound begins.
        fn now(&self) -> f64 {
            self.since + self.given as f64 / f64::from(self.rate.max(1))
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
                return Err("this file has an invalid audio format".into());
            }
            if rate != self.rate {
                self.since = self.now();
                self.given = 0;
            }
            (self.rate, self.channels) = (rate, channels as usize);
            Ok(())
        }
    }

    /// How long the file is, as Windows says. It guesses if the file does not state it.
    fn length(reader: &Object) -> Option<f64> {
        /// PROPVARIANT, of which only one kind is read here: a number of 64 bits.
        #[repr(C)]
        struct Value {
            kind: u16,
            none: [u16; 3],
            number: u64,
            more: u64,
        }
        type Get = unsafe extern "system" fn(Any, u32, *const Guid, *mut Value) -> Code;
        const THE_FILE: u32 = 0xffff_ffff;
        const NUMBER: u16 = 21;
        const DURATION: Guid =
            Guid(0x6c99_0d33, 0xbb8e, 0x477a, [0x85, 0x98, 0x0d, 0x5d, 0x96, 0xfc, 0xd8, 0x8a]);
        let mut value = Value { kind: 0, none: [0; 3], number: 0, more: 0 };
        // SAFETY: as in `open`; a number needs no freeing.
        let got = unsafe { reader.function::<Get>(12)(reader.0, THE_FILE, &DURATION, &mut value) };
        (got >= 0 && value.kind == NUMBER).then_some(value.number as f64 / 1e7)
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
            if self.silence > 0 {
                let part = self.silence.min(self.rate as usize);
                self.silence -= part;
                to.resize(to.len() + part, 0.0);
                return Ok(Some(self.rate));
            }
            if !self.held.is_empty() {
                to.append(&mut self.held);
                return Ok(Some(self.rate));
            }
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
                        self.ended = true;
                        return Ok(None);
                    }
                    continue;
                };
                // A gap in the file is silence, so that all times stay right
                let gap = at as f64 / 1e7 - self.now();
                if (0.1..3600.0).contains(&gap) && !self.no_gaps {
                    self.silence = (gap * f64::from(self.rate)) as usize;
                    self.given += self.silence as u64;
                }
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
                        mix(bytes.as_chunks().0.iter().map(one), self.channels, &mut self.held);
                    }
                    whole.function::<Unlock>(4)(whole.0);
                }
                self.given += self.held.len() as u64;
                if self.silence > 0 || !self.held.is_empty() {
                    return self.next(to);
                }
            }
        }

        fn note(&self) -> Option<String> {
            let (came, promised) = (self.now(), self.promised?);
            // the sound of a film may end a little before the pictures
            let short = self.ended && promised - came > 1.0f64.max(0.02 * promised);
            short.then(|| {
                format!(
                    "only {came:.0} of {promised:.0} seconds contain sound. If there should be more, \
                     the file is cut off or damaged"
                )
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_that_state_their_length_are_trusted() {
        let mp3 = |place: usize, name: &[u8], flags: u8| {
            let mut frame = vec![0xff, 0xfb, 0x90, 0x44];
            frame.resize(place, 0);
            frame.extend(name);
            frame.extend([0, 0, 0, flags]);
            frame.resize(400, 0);
            frame
        };
        for right in [&b"\0\0\0\x20ftypisom"[..], b"fLaC\0", &[0x1a, 0x45, 0xdf, 0xa3, 1]] {
            assert!(states_its_length(right));
        }
        assert!(
            states_its_length(&mp3(36, b"Xing", 15)) && states_its_length(&mp3(21, b"Info", 1))
        );
        assert!(states_its_length(&mp3(36, b"VBRI", 0)));
        assert!(!states_its_length(&mp3(36, b"Xing", 0)) && !states_its_length(&mp3(36, b"", 0)));
        // raw AAC begins almost like mp3
        for wrong in [&[0xff, 0xf1, 0x50, 0x80, 0, 0][..], b"\x0b\x77ac3", b"RIFF1234WAVE", b""] {
            assert!(!states_its_length(wrong));
        }
        // behind a picture of the record
        let folder = crate::made::tests::folder("head");
        let size = [0, 0, 2 << 1, 0x10]; // 7 bits in each
        let all =
            [&b"ID3\x04\0\0"[..], &size, &[7; (4 << 7) + 0x10], &mp3(36, b"Xing", 1)].concat();
        std::fs::write(folder.join("a.mp3"), all).unwrap();
        assert!(states_its_length(&head(&folder.join("a.mp3")).unwrap()));
    }
}
