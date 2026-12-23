//! What the objects need of the system: a lock, an event, a thread, time.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, Ordering};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn InitializeCriticalSection(section: *mut [usize; 5]);
    fn EnterCriticalSection(section: *mut [usize; 5]);
    fn LeaveCriticalSection(section: *mut [usize; 5]);
    fn DeleteCriticalSection(section: *mut [usize; 5]);
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn SetEvent(event: usize) -> i32;
    fn CreateThread(security: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, argument: usize, flags: u32, id: *mut u32) -> usize;
    fn SetThreadPriority(thread: usize, priority: i32) -> i32;
    fn GetCurrentThread() -> usize;
    fn GetCurrentThreadId() -> u32;
    fn WaitForSingleObject(object: usize, ms: u32) -> u32;
    fn CloseHandle(object: usize) -> i32;
    fn QueryPerformanceCounter(out: *mut i64) -> i32;
    fn QueryPerformanceFrequency(out: *mut i64) -> i32;
    fn LoadLibraryA(name: *const u8) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
}

/// A lock that knows who holds it.
pub struct Lock {
    section: UnsafeCell<[usize; 5]>,
    owner: AtomicU32,
}

// SAFETY: a critical section is made for several threads.
unsafe impl Sync for Lock {}

impl Lock {
    /// An unusable lock: `init` it where it will stay.
    pub const fn new() -> Lock {
        Lock { section: UnsafeCell::new([0; 5]), owner: AtomicU32::new(0) }
    }
    pub fn init(&self) {
        // SAFETY: 40 bytes, the size of a CRITICAL_SECTION, that do not move.
        unsafe { InitializeCriticalSection(self.section.get()) };
    }
    pub fn enter(&self) {
        // SAFETY: initialised by `init`.
        unsafe { EnterCriticalSection(self.section.get()) };
        self.owner.store(thread_id(), Ordering::Relaxed);
    }
    pub fn leave(&self) {
        self.owner.store(0, Ordering::Relaxed);
        // SAFETY: this thread entered.
        unsafe { LeaveCriticalSection(self.section.get()) };
    }
    /// Whether the calling thread holds it.
    pub fn mine(&self) -> bool {
        self.owner.load(Ordering::Relaxed) == thread_id()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: initialised, and nobody uses it any more.
        unsafe { DeleteCriticalSection(self.section.get()) };
    }
}

pub fn thread_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentThreadId() }
}

/// An auto-reset event.
pub struct Event(pub usize);

impl Event {
    pub fn new() -> Option<Event> {
        // SAFETY: a plain call.
        let handle = unsafe { CreateEventW(0, 0, 0, 0) };
        (handle != 0).then_some(Event(handle))
    }
    pub fn set(&self) {
        // SAFETY: our event.
        unsafe { SetEvent(self.0) };
    }
    /// Waits until it is set, at most `ms`.
    pub fn wait(&self, ms: u32) {
        // SAFETY: our event.
        unsafe { WaitForSingleObject(self.0, ms) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our event.
        unsafe { CloseHandle(self.0) };
    }
}

/// A thread that is waited for when dropped.
pub struct Thread(usize);

impl Thread {
    pub fn start(start: unsafe extern "system" fn(usize) -> u32, argument: usize) -> Option<Thread> {
        let mut id = 0;
        // SAFETY: `argument` is what `start` expects (the caller's part).
        let handle = unsafe { CreateThread(0, 0, start, argument, 0, &mut id) };
        (handle != 0).then_some(Thread(handle))
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: our thread's handle.
        unsafe {
            WaitForSingleObject(self.0, u32::MAX);
            CloseHandle(self.0);
        }
    }
}

/// Lets the calling thread run like Windows's mixing thread: through avrt
/// when it is there, else at the highest ordinary priority.
pub fn raise_priority() {
    const TIME_CRITICAL: i32 = 15;
    // SAFETY: the function has this signature; the DLL stays loaded for the
    // process's life.
    unsafe {
        let module = LoadLibraryA(c"avrt.dll".as_ptr().cast());
        let set = if module == 0 { 0 } else { GetProcAddress(module, c"AvSetMmThreadCharacteristicsW".as_ptr().cast()) };
        let mut index = 0u32;
        let raised = set != 0 && {
            let set: unsafe extern "system" fn(*const u16, *mut u32) -> usize = core::mem::transmute(set);
            let task = "Pro Audio\0".encode_utf16().collect::<alloc::vec::Vec<u16>>();
            set(task.as_ptr(), &mut index) != 0
        };
        if !raised {
            SetThreadPriority(GetCurrentThread(), TIME_CRITICAL);
        }
    }
}

/// Now, in counts of `frequency` a second.
pub fn now() -> u64 {
    let mut t = 0;
    // SAFETY: a plain call.
    unsafe { QueryPerformanceCounter(&mut t) };
    t as u64
}

pub fn frequency() -> u64 {
    let mut f = 0;
    // SAFETY: a plain call.
    unsafe { QueryPerformanceFrequency(&mut f) };
    f.max(1) as u64
}
