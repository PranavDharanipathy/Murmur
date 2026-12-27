//! The graphics card, through the NVIDIA driver.
//!
//! The driver (nvcuda.dll) and the kernel compiler (NVRTC) are loaded at run time and called through
//! the few functions declared here. Compiled kernels are kept in a cache file, so the compiler
//! is only needed when the kernels, the options or the driver change.
//!
//! This file is the boundary to the graphics system: no other file calls the driver. What the rest
//! of the engine uses is `Gpu` with `Buffer`, `Pinned`, `Module`, `Kernel`, `Recording` and `Arg`.
//! docs/porting.md lists what each of them promises, and what a card needs beyond that.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_uint, c_void};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::time::Instant;

#[derive(Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn fail<T>(text: impl Into<String>) -> Result<T> {
    Err(Error(text.into()))
}

#[cfg(windows)]
mod library {
    use super::*;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub const DRIVER: &str = "nvcuda.dll";
    pub const HELP: &str = "run `murmur setup`, which gets NVIDIA's compiler, or set MURMUR_NVRTC to the \
        folder with nvrtc64_*.dll (PyTorch's torch/lib has it)";

    /// Whether a file, by its name in small letters, belongs to the compiler.
    pub fn is_compiler(name: &str) -> bool {
        name.starts_with("nvrtc") && name.ends_with(".dll")
    }

    const ONLY_SYSTEM_FOLDER: u32 = 0x800;
    const ITS_OWN_FOLDER: u32 = 0x100;

    /// Looks in no other folders, such as the current one: somebody else may write there.
    /// A library that is not of the system needs its full path.
    pub fn open(name: &OsStr, system: bool) -> Option<*mut c_void> {
        let wide: Vec<u16> = name.encode_wide().chain([0]).collect();
        let flags = if system { 0 } else { ITS_OWN_FOLDER } | ONLY_SYSTEM_FOLDER;
        // SAFETY: the name ends in a zero, and the reserved argument is null.
        let library = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), flags) };
        (!library.is_null()).then_some(library)
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: the library is loaded and never unloaded.
        unsafe { GetProcAddress(library, name.as_ptr()) }
    }
}

/// Written from the manuals and NEVER RUN ON A CARD: see docs/porting.md.
#[cfg(target_os = "linux")]
mod library {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[link(name = "dl")] // since version 2.34 part of the C library, which still takes the name
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub const DRIVER: &str = "libcuda.so.1";
    pub const HELP: &str = "set MURMUR_NVRTC to the folder with libnvrtc.so.12 and \
        libnvrtc-builtins.so.12.* (NVIDIA's package nvidia-cuda-nvrtc-cu12 has them)";

    /// They end in version numbers, and may be there under several names.
    pub fn is_compiler(name: &str) -> bool {
        name.starts_with("libnvrtc") && name.contains(".so") && !name.ends_with(".part")
    }

    const ALL_NOW: c_int = 2;

    /// The system's own search finds the driver. The compiler comes with its full path; it finds
    /// its helper library because that one is loaded already.
    pub fn open(name: &OsStr, _system: bool) -> Option<*mut c_void> {
        let name = CString::new(name.as_bytes()).ok()?;
        // SAFETY: the name ends in a zero.
        let library = unsafe { dlopen(name.as_ptr(), ALL_NOW) };
        (!library.is_null()).then_some(library)
    }

    pub fn find(library: *mut c_void, name: &CStr) -> *mut c_void {
        // SAFETY: the library is loaded and never unloaded.
        unsafe { dlsym(library, name.as_ptr()) }
    }
}

/// Systems without an NVIDIA driver, so there is nothing to load.
#[cfg(not(any(windows, target_os = "linux")))]
mod library {
    use super::*;

    pub const DRIVER: &str = "there is none for this system";
    pub const HELP: &str = "there is none for this system";

    pub fn is_compiler(_: &str) -> bool {
        false
    }

    pub fn open(_: &OsStr, _: bool) -> Option<*mut c_void> {
        None
    }

    pub fn find(_: *mut c_void, _: &CStr) -> *mut c_void {
        null_mut()
    }
}

/// A struct of functions that are looked up by name in a loaded library.
macro_rules! functions {
    ($table:ident { $($field:ident = $name:literal ($($arg:ty),*);)* }) => {
        #[allow(clippy::type_complexity)]
        struct $table { $($field: unsafe extern "system" fn($($arg),*) -> c_int,)* }

        impl $table {
            fn find(library: *mut c_void) -> Result<Self> {
                Ok($table { $($field: {
                    let name = concat!($name, "\0").as_bytes();
                    let f = library::find(library, CStr::from_bytes_with_nul(name).unwrap());
                    if f.is_null() {
                        return fail(concat!("missing function ", $name));
                    }
                    // SAFETY: the signature is the one in NVIDIA's documentation.
                    unsafe { std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "system" fn($($arg),*) -> c_int,
                    >(f) }
                },)* })
            }
        }
    };
}

type Handle = *mut c_void;

functions!(Driver {
    init = "cuInit" (c_uint);
    version = "cuDriverGetVersion" (*mut c_int);
    device = "cuDeviceGet" (*mut c_int, c_int);
    name = "cuDeviceGetName" (*mut c_char, c_int, c_int);
    memory = "cuDeviceTotalMem_v2" (*mut usize, c_int);
    room = "cuMemGetInfo_v2" (*mut usize, *mut usize);
    attribute = "cuDeviceGetAttribute" (*mut c_int, c_int, c_int);
    context_flags = "cuDevicePrimaryCtxSetFlags_v2" (c_int, c_uint);
    context = "cuDevicePrimaryCtxRetain" (*mut Handle, c_int);
    release = "cuDevicePrimaryCtxRelease_v2" (c_int);
    current = "cuCtxSetCurrent" (Handle);
    stream = "cuStreamCreate" (*mut Handle, c_uint);
    end_stream = "cuStreamDestroy_v2" (Handle);
    wait = "cuStreamSynchronize" (Handle);
    event = "cuEventCreate" (*mut Handle, c_uint);
    set_event = "cuEventRecord" (Handle, Handle);
    wait_event = "cuEventSynchronize" (Handle);
    end_event = "cuEventDestroy_v2" (Handle);
    module = "cuModuleLoadData" (*mut Handle, *const c_void);
    unload = "cuModuleUnload" (Handle);
    function = "cuModuleGetFunction" (*mut Handle, Handle, *const c_char);
    alloc = "cuMemAlloc_v2" (*mut u64, usize);
    free = "cuMemFree_v2" (u64);
    alloc_host = "cuMemAllocHost_v2" (*mut *mut c_void, usize);
    free_host = "cuMemFreeHost" (*mut c_void);
    to_card = "cuMemcpyHtoDAsync_v2" (u64, *const c_void, usize, Handle);
    from_card = "cuMemcpyDtoHAsync_v2" (*mut c_void, u64, usize, Handle);
    zero = "cuMemsetD8Async" (u64, u8, usize, Handle);
    launch = "cuLaunchKernel" (Handle, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint,
        Handle, *const *const c_void, *const *const c_void);
    begin = "cuStreamBeginCapture_v2" (Handle, c_int);
    end = "cuStreamEndCapture" (Handle, *mut Handle);
    instantiate = "cuGraphInstantiateWithParams" (*mut Handle, Handle, *mut GraphParams);
    replay = "cuGraphLaunch" (Handle, Handle);
    drop_graph = "cuGraphDestroy" (Handle);
    drop_exec = "cuGraphExecDestroy" (Handle);
});

#[repr(C)]
struct GraphParams {
    flags: u64,
    upload_stream: Handle,
    failed_node: Handle,
    result: c_int,
}

functions!(Compiler {
    create = "nvrtcCreateProgram" (*mut Handle, *const c_char, *const c_char, c_int,
        *const *const c_char, *const *const c_char);
    compile = "nvrtcCompileProgram" (Handle, c_int, *const *const c_char);
    log_size = "nvrtcGetProgramLogSize" (Handle, *mut usize);
    log = "nvrtcGetProgramLog" (Handle, *mut c_char);
    size = "nvrtcGetCUBINSize" (Handle, *mut usize);
    code = "nvrtcGetCUBIN" (Handle, *mut c_char);
    destroy = "nvrtcDestroyProgram" (*mut Handle);
});

fn check(code: c_int, what: &str) -> Result<()> {
    if code == 0 { Ok(()) } else { fail(format!("{what} failed with driver error {code}")) }
}

/// The first answer of the driver, which comes even if there is no card for it.
fn started(code: c_int) -> Result<()> {
    const NO_CARD: c_int = 100;
    if code == NO_CARD {
        return fail("no NVIDIA card was found");
    }
    check(code, "starting the driver")
}

/// Everything that ends when the last user of the card is gone.
struct Session {
    d: Driver,
    device: c_int,
    context: Handle,
    stream: Handle,
    /// A place in the queue, see `Gpu::mark`.
    mark: Handle,
}

impl Session {
    /// Waits for all queued work, so that nothing still uses what is about to be freed.
    fn settle(&self) {
        // SAFETY: the queue is open. An error changes nothing: the work is over either way.
        unsafe { (self.d.wait)(self.stream) };
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: buffers, modules and recordings hold the session, so nothing uses it any more.
        unsafe {
            (self.d.current)(self.context);
            (self.d.end_event)(self.mark);
            (self.d.end_stream)(self.stream);
            (self.d.release)(self.device);
        }
    }
}

/// The card with one queue of work. It stays on the thread that made it.
#[derive(Clone)]
pub struct Gpu {
    s: Rc<Session>,
    times: Rc<RefCell<Option<Times>>>,
    pub driver: i32,
    pub sm: i32,
}

/// Memory on the card.
pub struct Buffer {
    s: Rc<Session>,
    pub at: u64,
    pub bytes: usize,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.s.settle();
        // SAFETY: the memory came from the same driver, and no work uses it any more.
        unsafe { (self.s.d.free)(self.at) };
    }
}

impl Buffer {
    /// Address of the byte at `offset`.
    pub fn plus(&self, offset: usize) -> u64 {
        assert!(offset <= self.bytes);
        self.at + offset as u64
    }
}

/// Memory of the computer that the card can reach directly.
pub struct Pinned<T: Copy> {
    s: Rc<Session>,
    at: *mut T,
    len: usize,
}

impl<T: Copy> Pinned<T> {
    /// Where kernels find it.
    pub fn address(&self) -> u64 {
        self.at as u64
    }
}

impl<T: Copy> Drop for Pinned<T> {
    fn drop(&mut self) {
        self.s.settle();
        // SAFETY: as for Buffer.
        unsafe { (self.s.d.free_host)(self.at.cast()) };
    }
}

impl<T: Copy> std::ops::Deref for Pinned<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        // SAFETY: allocated with this length and filled with zeros.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl<T: Copy> std::ops::DerefMut for Pinned<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as above, and borrowed mutably.
        unsafe { std::slice::from_raw_parts_mut(self.at, self.len) }
    }
}

pub struct Module {
    s: Rc<Session>,
    handle: Handle,
}

impl Drop for Module {
    fn drop(&mut self) {
        self.s.settle();
        // SAFETY: as for Buffer.
        unsafe { (self.s.d.unload)(self.handle) };
    }
}

#[derive(Clone, Copy)]
pub struct Kernel {
    handle: Handle,
    name: &'static str,
}

/// Milliseconds and launches of every kernel.
pub type Times = BTreeMap<&'static str, (f64, usize)>;

impl Module {
    /// The kernel `name`, which reports its times under `label`.
    pub fn kernel(&self, name: &str, label: &'static str) -> Result<Kernel> {
        let (c, mut f) = (CString::new(name).unwrap(), null_mut());
        // SAFETY: the module is loaded and the name ends in a zero.
        check(unsafe { (self.s.d.function)(&mut f, self.handle, c.as_ptr()) }, name)?;
        Ok(Kernel { handle: f, name: label })
    }
}

/// Recorded work, replayed in one go.
pub struct Recording {
    s: Rc<Session>,
    exec: Handle,
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.s.settle();
        // SAFETY: as for Buffer.
        unsafe { (self.s.d.drop_exec)(self.exec) };
    }
}

/// What a kernel takes: addresses and whole or real numbers, each in its own 8 bytes.
#[derive(Clone, Copy)]
pub struct Arg(u64);

impl From<u64> for Arg {
    fn from(x: u64) -> Self {
        Arg(x)
    }
}

impl From<&Buffer> for Arg {
    fn from(x: &Buffer) -> Self {
        Arg(x.at)
    }
}

impl From<usize> for Arg {
    fn from(x: usize) -> Self {
        Arg(u32::try_from(x).expect("a kernel argument above 32 bits") as u64)
    }
}

impl From<f32> for Arg {
    fn from(x: f32) -> Self {
        Arg(x.to_bits() as u64)
    }
}

/// What a card is, without opening it.
#[derive(Clone, Debug)]
pub struct Card {
    pub name: String,
    /// Bytes of memory.
    pub memory: usize,
    /// Its generation as NVIDIA's compiler names it: 86 for sm_86.
    pub sm: i32,
    /// The newest CUDA that the driver knows: 12040 for 12.4.
    pub driver: i32,
}

impl Card {
    /// The first card, which is the one that `Gpu::open` takes.
    pub fn look() -> Result<Card> {
        let Some(library) = library::open(OsStr::new(library::DRIVER), true) else {
            return fail(format!("no NVIDIA driver on this computer ({})", library::DRIVER));
        };
        let d = Driver::find(library)?;
        let (mut driver, mut device, mut major, mut minor, mut memory) = (0, 0, 0, 0, 0);
        let mut name = [0u8; 256];
        // SAFETY: plain driver calls with pointers to local variables and their sizes.
        unsafe {
            started((d.init)(0))?;
            check((d.version)(&mut driver), "asking the driver version")?;
            check((d.device)(&mut device, 0), "finding a card")?;
            check((d.attribute)(&mut major, 75, device), "asking the card")?;
            check((d.attribute)(&mut minor, 76, device), "asking the card")?;
            check((d.memory)(&mut memory, device), "asking the card")?;
            check((d.name)(name.as_mut_ptr().cast(), 255, device), "asking the card")?;
        }
        let name = CStr::from_bytes_until_nul(&name).map_or("".into(), CStr::to_string_lossy);
        Ok(Card { name: name.into_owned(), memory, sm: major * 10 + minor, driver })
    }
}

impl Gpu {
    /// Bytes of the card's memory that are free.
    pub fn room(&self) -> Result<usize> {
        let (mut free, mut all) = (0, 0);
        // SAFETY: a plain driver call with pointers to local variables.
        check(unsafe { (self.s.d.room)(&mut free, &mut all) }, "asking for the free memory")?;
        Ok(free)
    }

    pub fn open() -> Result<Gpu> {
        let Some(library) = library::open(OsStr::new(library::DRIVER), true) else {
            return fail(format!("no NVIDIA driver on this computer ({})", library::DRIVER));
        };
        let d = Driver::find(library)?;
        let (mut version, mut device, mut major, mut minor) = (0, 0, 0, 0);
        let (mut context, mut stream, mut mark) = (null_mut(), null_mut(), null_mut());
        const SPIN: c_uint = 1; // waiting costs a processor core, but wakes up at once
        // SAFETY: plain driver calls with pointers to local variables.
        unsafe {
            started((d.init)(0))?;
            check((d.version)(&mut version), "asking the driver version")?;
            check((d.device)(&mut device, 0), "finding a card")?;
            check((d.attribute)(&mut major, 75, device), "asking the card")?;
            check((d.attribute)(&mut minor, 76, device), "asking the card")?;
            check((d.context_flags)(device, SPIN), "setting up the card")?;
            check((d.context)(&mut context, device), "opening the card")?;
            check((d.current)(context), "opening the card")?;
            check((d.stream)(&mut stream, 0), "opening a queue")?;
            check((d.event)(&mut mark, 0), "opening a queue")?;
        }
        let s = Rc::new(Session { d, device, context, stream, mark });
        Ok(Gpu { s, times: Rc::default(), driver: version, sm: major * 10 + minor })
    }

    /// Memory on the card, filled with zeros.
    pub fn alloc(&self, bytes: usize) -> Result<Buffer> {
        let (d, mut at) = (&self.s.d, 0);
        // SAFETY: the fill stays inside the new memory.
        unsafe {
            check((d.alloc)(&mut at, bytes.max(16)), "getting memory on the card")?;
            check((d.zero)(at, 0, bytes.max(16), self.s.stream), "clearing memory")?;
        }
        Ok(Buffer { s: self.s.clone(), at, bytes: bytes.max(16) })
    }

    /// Memory of the computer that the card reaches directly, filled with zeros.
    pub fn pinned<T: Copy>(&self, len: usize) -> Result<Pinned<T>> {
        let (mut at, bytes) = (null_mut(), len.max(1) * size_of::<T>());
        // SAFETY: the driver returns page-aligned memory of this size.
        unsafe {
            check((self.s.d.alloc_host)(&mut at, bytes), "getting shared memory")?;
            at.cast::<u8>().write_bytes(0, bytes);
        }
        Ok(Pinned { s: self.s.clone(), at: at.cast(), len })
    }

    /// A copy of `data` on the card. Waits until it is there.
    pub fn upload<T: Copy>(&self, data: &[T]) -> Result<Buffer> {
        let b = self.alloc(size_of_val(data))?;
        self.write(&b, 0, data)?;
        self.wait()?;
        Ok(b)
    }

    /// Queues a copy to the card. `data` must stay unchanged until the next `wait`.
    pub(crate) fn write<T: Copy>(&self, to: &Buffer, offset: usize, data: &[T]) -> Result<()> {
        let bytes = size_of_val(data);
        assert!(offset + bytes <= to.bytes, "a copy past the end of the memory");
        let at = to.plus(offset);
        // SAFETY: both sides hold `bytes` bytes.
        let code = unsafe { (self.s.d.to_card)(at, data.as_ptr().cast(), bytes, self.s.stream) };
        check(code, "copying to the card")
    }

    /// Copies from the card, after all queued work.
    pub fn read<T: Copy>(&self, from: &Buffer, offset: usize, data: &mut [T]) -> Result<()> {
        let bytes = size_of_val(data);
        assert!(offset + bytes <= from.bytes, "a copy past the end of the memory");
        let (at, to) = (from.plus(offset), data.as_mut_ptr().cast());
        // SAFETY: both sides hold `bytes` bytes, and `data` stays borrowed until the wait is over.
        check(unsafe { (self.s.d.from_card)(to, at, bytes, self.s.stream) }, "copying back")?;
        self.wait()
    }

    pub fn wait(&self) -> Result<()> {
        // SAFETY: the queue is open.
        check(unsafe { (self.s.d.wait)(self.s.stream) }, "the work on the card")
    }

    /// Remembers this place in the queue, for `wait_for_mark`.
    pub fn mark(&self) -> Result<()> {
        // SAFETY: the queue and the event are open.
        check(unsafe { (self.s.d.set_event)(self.s.mark, self.s.stream) }, "marking the queue")
    }

    /// Waits for all work queued before the last `mark`. What was queued after it may go on.
    pub fn wait_for_mark(&self) -> Result<()> {
        // SAFETY: the event is open.
        check(unsafe { (self.s.d.wait_event)(self.s.mark) }, "the work on the card")
    }

    /// Queues a kernel with `blocks` blocks of `threads` threads.
    pub(crate) fn launch(
        &self,
        f: Kernel,
        blocks: usize,
        threads: usize,
        args: &[Arg],
    ) -> Result<()> {
        if blocks == 0 {
            return Ok(());
        }
        let slots: Vec<*const c_void> = args.iter().map(|a| (&raw const a.0).cast()).collect();
        let (blocks, threads) = (blocks as c_uint, threads as c_uint);
        // SAFETY: the driver copies the arguments before it returns; every kernel is written to
        // take exactly the arguments its caller gives.
        let run = || unsafe {
            let (stream, slots) = (self.s.stream, slots.as_ptr());
            (self.s.d.launch)(f.handle, blocks, 1, 1, threads, 1, 1, 0, stream, slots, null())
        };
        if let Some(times) = &mut *self.times.borrow_mut() {
            const TIMES: usize = 20; // one launch alone would mostly time the wait
            let many = self.record(|| (0..TIMES).try_for_each(|_| check(run(), f.name)))?;
            let mut best = f64::MAX;
            for _ in 0..10 {
                self.wait()?;
                let begin = Instant::now();
                self.replay(&many)?;
                self.wait()?;
                best = best.min(begin.elapsed().as_secs_f64() * 1e3 / TIMES as f64);
            }
            let sum = times.entry(f.name).or_default();
            sum.0 += best;
            sum.1 += 1;
            return Ok(());
        }
        check(run(), f.name)
    }

    /// Runs `work` with every kernel timed on its own. The results of the work are worthless.
    pub fn profile(&self, work: impl FnOnce() -> Result<()>) -> Result<Times> {
        *self.times.borrow_mut() = Some(Times::new());
        let done = work();
        let times = self.times.borrow_mut().take().unwrap_or_default();
        done.map(|()| times)
    }

    /// Records what `work` queues instead of running it.
    pub fn record(&self, work: impl FnOnce() -> Result<()>) -> Result<Recording> {
        let (d, stream) = (&self.s.d, self.s.stream);
        let (mut graph, mut exec) = (null_mut(), null_mut());
        // SAFETY: plain driver calls; the recording is ended even if the work fails.
        unsafe {
            check((d.begin)(stream, 0), "starting to record")?;
            let done = work();
            let ended = check((d.end)(stream, &mut graph), "ending the recording");
            let mut p = GraphParams {
                flags: 0,
                upload_stream: null_mut(),
                failed_node: null_mut(),
                result: 0,
            };
            let made = done
                .and(ended)
                .and_then(|()| check((d.instantiate)(&mut exec, graph, &mut p), "recording"));
            if !graph.is_null() {
                (d.drop_graph)(graph);
            }
            made?;
        }
        Ok(Recording { s: self.s.clone(), exec })
    }

    pub fn replay(&self, r: &Recording) -> Result<()> {
        // SAFETY: the recording and the memory it uses are still there.
        check(unsafe { (self.s.d.replay)(r.exec, self.s.stream) }, "replaying recorded work")
    }

    /// The compiled kernels, from the cache or from NVIDIA's compiler in the folder `compiler`.
    pub fn compile(&self, source: &str, cache: &Path, compiler: Option<&Path>) -> Result<Module> {
        let options = options(self.sm);
        let mut key = 0xcbf2_9ce4_8422_2325u64;
        let driver = self.driver.to_string();
        for text in [source, &options[0], &options[1], &driver] {
            for b in text.bytes().chain([0]) {
                key = (key ^ b as u64).wrapping_mul(0x100_0000_01b3);
            }
        }
        let file = cache.join(format!("kernels-{key:016x}.cubin"));
        if let Ok(code) = std::fs::read(&file)
            && let Ok(module) = self.load(&code)
        {
            return Ok(module);
        }
        let code = compile(source, &options, compiler)?;
        let module = self.load(&code)?;
        std::fs::create_dir_all(cache)?;
        keep(&file, &code)?;
        Ok(module)
    }

    fn load(&self, code: &[u8]) -> Result<Module> {
        if !code.starts_with(b"\x7fELF") {
            return fail("the compiled kernels are damaged");
        }
        let mut handle = null_mut();
        // SAFETY: the driver checks the code itself and copies it.
        let code = unsafe { (self.s.d.module)(&mut handle, code.as_ptr().cast()) };
        check(code, "loading the kernels")?;
        Ok(Module { s: self.s.clone(), handle })
    }
}

/// Writes a file aside first, so that another process never reads half of it.
pub fn keep(file: &Path, bytes: &[u8]) -> Result<()> {
    let aside = file.with_extension(format!("{}.part", std::process::id()));
    let mut new = std::fs::File::create(&aside)?;
    std::io::Write::write_all(&mut new, bytes)?;
    new.sync_all()?;
    drop(new);
    Ok(std::fs::rename(&aside, file)?)
}

/// The files of NVIDIA's compiler in a folder: the helper library first, so that it is found.
fn compiler_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            library::is_compiler(&name) && !name.contains(".alt")
        })
        .collect();
    files.sort_by_key(|p| !p.to_string_lossy().contains("builtins"));
    files
}

fn options(sm: i32) -> [String; 2] {
    [format!("--gpu-architecture=sm_{sm}"), "-std=c++17".into()]
}

/// The kernels for a generation of cards, which need not be in this computer.
pub fn compile_for(sm: i32, source: &str, compiler: &Path) -> Result<Vec<u8>> {
    compile(source, &options(sm), Some(compiler))
}

fn compile(source: &str, options: &[String], folder: Option<&Path>) -> Result<Vec<u8>> {
    let help = library::HELP;
    let Some(folder) = folder else {
        return fail(format!("the kernels must be compiled once: {help}"));
    };
    // The helper library is looked for beside the compiler only if the path is absolute
    let files = compiler_files(&std::path::absolute(folder)?);
    let mut library = None;
    for f in &files {
        library = library::open(f.as_os_str(), false);
    }
    let Some(library) = library.filter(|_| files.len() > 1) else {
        return fail(format!("no NVRTC library in {}: {help}", folder.display()));
    };
    let c = Compiler::find(library)?;
    let text = CString::new(source).map_err(|e| Error(e.to_string()))?;
    let options: Vec<CString> = options.iter().map(|o| CString::new(&**o).unwrap()).collect();
    let options: Vec<*const c_char> = options.iter().map(|o| o.as_ptr()).collect();
    let mut p = null_mut();
    // SAFETY: all strings end in a zero and outlive the calls, and the buffers have the sizes asked.
    unsafe {
        let name = c"kernels.cu".as_ptr();
        check((c.create)(&mut p, text.as_ptr(), name, 0, null(), null()), "the kernel compiler")?;
        let failed = (c.compile)(p, options.len() as c_int, options.as_ptr());
        let mut size = 0;
        if failed != 0 {
            (c.log_size)(p, &mut size);
            let mut log = vec![0u8; size.max(1)];
            (c.log)(p, log.as_mut_ptr().cast());
            (c.destroy)(&mut p);
            return fail(format!("the kernels do not compile:\n{}", String::from_utf8_lossy(&log)));
        }
        check((c.size)(p, &mut size), "the kernel compiler")?;
        let mut code = vec![0u8; size];
        let got = check((c.code)(p, code.as_mut_ptr().cast()), "the kernel compiler");
        (c.destroy)(&mut p);
        got.map(|()| code)
    }
}
