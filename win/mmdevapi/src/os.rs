//! What mmdevapi uses from the system: a lock and a condition, threads,
//! COM's apartments, and audioses.dll, which is loaded when the first
//! interface of a device is asked for.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::ops::{Deref, DerefMut};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_com::{CO_E_ERRORINDLL, CO_E_NOTINITIALIZED, Guid, IID_ICLASSFACTORY, S_OK};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn AcquireSRWLockExclusive(lock: *mut usize);
    fn ReleaseSRWLockExclusive(lock: *mut usize);
    fn SleepConditionVariableSRW(condition: *mut usize, lock: *mut usize, ms: u32, flags: u32) -> i32;
    fn WakeAllConditionVariable(condition: *mut usize);
    fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void, flags: u32, id: *mut u32) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn LoadLibraryW(name: *const u16) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> usize;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, how: u32) -> i32;
    fn CoUninitialize();
    fn CoGetClassObject(clsid: *const Guid, context: u32, server: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32;
}

/// A value behind a slim lock. It is not recursive: nothing of a program
/// (a callback, a release that may end an object) is called while one is
/// held.
pub struct Lock<T> {
    lock: UnsafeCell<usize>,
    value: UnsafeCell<T>,
}

// SAFETY: the value is reached only through the lock.
unsafe impl<T: Send> Send for Lock<T> {}
// SAFETY: as above.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub const fn new(value: T) -> Lock<T> {
        Lock { lock: UnsafeCell::new(0), value: UnsafeCell::new(value) }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        // SAFETY: SRWLOCK_INIT is 0, and a `Lock` in use does not move.
        unsafe { AcquireSRWLockExclusive(self.lock.get()) };
        Guard { of: self }
    }
}

/// The value while the lock is held.
pub struct Guard<'a, T> {
    of: &'a Lock<T>,
}

impl<T> Guard<'_, T> {
    /// Lets go of the lock until `condition` is woken, at most `ms`, and
    /// takes it again; false when the time was up. It may wake for nothing.
    pub fn wait(&mut self, condition: &Condition, ms: u32) -> bool {
        // SAFETY: the lock is held, and is again when this returns; the
        // exclusive borrow says that nobody has a reference to the value.
        unsafe { SleepConditionVariableSRW(condition.0.get(), self.of.lock.get(), ms, 0) != 0 }
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the lock is held.
        unsafe { &*self.of.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the lock is held.
        unsafe { &mut *self.of.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: held since `lock`.
        unsafe { ReleaseSRWLockExclusive(self.of.lock.get()) };
    }
}

/// A condition variable, for [`Guard::wait`].
pub struct Condition(UnsafeCell<usize>);

// SAFETY: only the system's calls touch the word.
unsafe impl Sync for Condition {}

impl Condition {
    pub const fn new() -> Condition {
        Condition(UnsafeCell::new(0)) // CONDITION_VARIABLE_INIT
    }

    pub fn wake_all(&self) {
        // SAFETY: a plain call on our variable.
        unsafe { WakeAllConditionVariable(self.0.get()) };
    }
}

/// Starts a thread nobody waits for; whether there is one.
pub fn spawn(run: unsafe extern "system" fn(*mut c_void) -> u32, param: *mut c_void) -> bool {
    // SAFETY: `run` is the DLL's, which stays loaded (DllCanUnloadNow says
    // so), and takes `param`.
    unsafe {
        let h = CreateThread(0, 0, run, param, 0, null_mut());
        if h != 0 {
            CloseHandle(h);
        }
        h != 0
    }
}

pub fn thread_id() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentThreadId() }
}

/// Whether this thread may use COM. Asked with a class context that names
/// no kind of server, ole32 looks for no class: it only says whether the
/// thread is in an apartment (CO_E_NOTINITIALIZED) or not.
pub fn com_initialized() -> bool {
    let mut out = null_mut();
    // SAFETY: valid pointers; without a server nothing is given back.
    unsafe { CoGetClassObject(&crate::CLSID_MM_DEVICE_ENUMERATOR, 0, null_mut(), &IID_ICLASSFACTORY, &mut out) != CO_E_NOTINITIALIZED }
}

/// Runs `f` with this (new) thread in the multithreaded apartment.
pub fn in_apartment(f: impl FnOnce()) {
    const COINIT_MULTITHREADED: u32 = 0;
    // SAFETY: plain calls, one CoUninitialize for a CoInitializeEx that
    // worked.
    unsafe {
        let entered = CoInitializeEx(null_mut(), COINIT_MULTITHREADED) >= S_OK;
        f();
        if entered {
            CoUninitialize();
        }
    }
}

/// audioses.dll's private export: makes interface `iid` of the output with
/// interface A's id `output` and the endpoint id `id` (NUL-terminated, valid
/// for the call). `params` is Activate's PROPVARIANT or null.
type AudioActivate = unsafe extern "system" fn(iid: *const Guid, output: u32, id: *const u16, params: *const c_void, out: *mut *mut c_void) -> i32;

/// The export's address, once somebody has looked it up.
static AUDIO_ACTIVATE: AtomicUsize = AtomicUsize::new(0);

/// audioses.dll's part of IMMDevice::Activate.
///
/// # Safety
/// `params` is null or a PROPVARIANT; `out` can be written and holds null.
pub unsafe fn audio_activate(iid: &Guid, output: u32, id: &[u16; 56], params: *const c_void, out: *mut *mut c_void) -> i32 {
    let mut at = AUDIO_ACTIVATE.load(Ordering::Acquire);
    if at == 0 {
        const NAME: [u16; 13] = wide(b"audioses.dll\0");
        // SAFETY: NUL-terminated names; the DLL stays loaded from here on.
        at = unsafe {
            match LoadLibraryW(NAME.as_ptr()) {
                0 => 0,
                module => GetProcAddress(module, c"OpOSAudioActivate".as_ptr().cast()),
            }
        };
        if at == 0 {
            return CO_E_ERRORINDLL;
        }
        AUDIO_ACTIVATE.store(at, Ordering::Release);
    }
    // SAFETY: the export of this name has this type; the caller's word for
    // the rest.
    unsafe {
        let activate: AudioActivate = core::mem::transmute(at);
        activate(iid, output, id.as_ptr(), params, out)
    }
}

/// ASCII as UTF-16.
pub const fn wide<const N: usize>(text: &[u8; N]) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = text[i] as u16;
        i += 1;
    }
    out
}
