//! Subclasses: procedures that see a window's messages before its own does.
//! Each is known by its address and a number, and has a number of its own to
//! keep.
//!
//! Measured: the newest is called first, and `DefSubclassProc` calls the one
//! before it, at last the window's procedure; outside of a subclass it does
//! nothing. One that is set again keeps its place and gets the new number.
//! One that is added while a message is on its way sees the next, one that
//! is removed is not called any more. Only the window's thread may add one;
//! every thread of the process may ask and remove. After WM_NCDESTROY all
//! are gone. No call changes the last error.
//!
//! A window's subclasses are in a [`Chain`], which a property of the window
//! points to. With the first, the window's procedure becomes [`procedure`];
//! with the last, it is again what it was, but only if no one else has
//! changed it since: then [`procedure`] stays and just passes messages on.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::{c_char, c_void};
use opos_shelltext::Lock;

/// SUBCLASSPROC.
type Subclass = unsafe extern "system" fn(usize, u32, usize, isize, usize, usize) -> isize;

const GWLP_WNDPROC: i32 = -4;
const WM_NCDESTROY: u32 = 0x82;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    // The names of properties are their atoms here.
    fn SetPropW(window: usize, name: usize, data: *mut c_void) -> i32;
    fn GetPropW(window: usize, name: usize) -> *mut c_void;
    fn RemovePropW(window: usize, name: usize) -> *mut c_void;
    fn GetWindowLongPtrW(window: usize, index: i32) -> usize;
    fn SetWindowLongPtrW(window: usize, index: i32, value: usize) -> usize;
    fn CallWindowProcW(procedure: usize, window: usize, message: u32, w: usize, l: isize) -> isize;
    fn DefWindowProcW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAddAtomA(name: *const c_char) -> u16;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcessId() -> u32;
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
}

#[derive(Clone, Copy)]
struct Entry {
    call: Subclass,
    id: usize,
    data: usize,
}

impl Entry {
    fn is(&self, call: Subclass, id: usize) -> bool {
        self.call as usize == call as usize && self.id == id
    }
}

/// A subclass that is running.
struct Running {
    /// Where on the thread's stack its call is.
    at: usize,
    /// How many of the entries come after it.
    below: usize,
}

struct Chain {
    /// The window's own procedure.
    original: usize,
    /// The oldest first.
    entries: Vec<Entry>,
    /// The innermost last.
    running: Vec<Running>,
}

/// All windows' chains: the atom of the property that points to them, 0
/// before the first. Whoever has the lock on it may use every chain. Under
/// the lock only calls to user32 that send no message are made.
struct Chains(u16);

static CHAINS: Lock<Chains> = Lock::new(Chains(0));

/// Does something that leaves the last error as it was.
fn quietly<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: plain calls.
    unsafe {
        let before = GetLastError();
        let result = work();
        SetLastError(before);
        result
    }
}

/// The thread of a window of this process.
fn thread_of(window: usize) -> Option<u32> {
    let mut process = 0;
    // SAFETY: a place for the process; plain calls.
    quietly(|| unsafe {
        let thread = GetWindowThreadProcessId(window, &mut process);
        (thread != 0 && process == GetCurrentProcessId()).then_some(thread)
    })
}

fn is_ours(window: usize) -> bool {
    // SAFETY: a plain call.
    thread_of(window) == Some(unsafe { GetCurrentThreadId() })
}

impl Chains {
    /// The chain of a window of this process.
    fn of(&mut self, window: usize) -> Option<&mut Chain> {
        if self.0 == 0 {
            return None;
        }
        // SAFETY: the property points to a chain that lives as long as it is
        // there, and `self` is behind the lock.
        quietly(|| unsafe { GetPropW(window, self.0.into()).cast::<Chain>().as_mut() })
    }

    /// Gives a window a chain, still empty.
    fn start(&mut self, window: usize) -> Option<&mut Chain> {
        // SAFETY: a string with its NUL; a new chain, which is freed again
        // if it does not become the property, and then no longer used.
        quietly(|| unsafe {
            if self.0 == 0 {
                self.0 = GlobalAddAtomA(c"OpOSSubclass".as_ptr());
            }
            let chain = Box::into_raw(Box::new(Chain { original: 0, entries: Vec::new(), running: Vec::new() }));
            let kept = self.0 != 0 && SetPropW(window, self.0.into(), chain.cast()) != 0;
            if kept {
                (*chain).original = SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as usize);
                if (*chain).original != 0 {
                    return Some(&mut *chain);
                }
                RemovePropW(window, self.0.into());
            }
            drop(Box::from_raw(chain));
            None
        })
    }

    /// Takes away a chain that is no longer needed: an empty one of which
    /// nothing runs, if the window's procedure can be put back, and any if
    /// the window is `gone`.
    fn end(&mut self, window: usize, gone: bool) {
        let Some(chain) = self.of(window) else { return };
        let original = chain.original;
        if !gone && !(chain.entries.is_empty() && chain.running.is_empty()) {
            return;
        }
        // SAFETY: plain calls; the chain came from Box::into_raw, and with
        // its property nobody finds it any more.
        quietly(|| unsafe {
            let on_top = GetWindowLongPtrW(window, GWLP_WNDPROC) == procedure as *const () as usize;
            if on_top {
                SetWindowLongPtrW(window, GWLP_WNDPROC, original);
            }
            if on_top || gone {
                let chain = RemovePropW(window, self.0.into()).cast::<Chain>();
                if !chain.is_null() {
                    drop(Box::from_raw(chain));
                }
            }
        });
    }
}

/// Which procedure is next.
enum Next {
    Subclass(Entry),
    Original(usize),
}

impl Chain {
    /// What a call at `at` on the stack passes its message to: the newest
    /// subclass, or if `inner` the one after the subclass that is running,
    /// which there must be.
    fn next(&mut self, at: usize, inner: bool) -> Option<Next> {
        // The stack grows down: what was at this place or below has ended,
        // if by an exception, without a word.
        self.running.retain(|r| r.at > at);
        let count = if inner { self.running.last()?.below } else { self.entries.len() };
        let Some(below) = count.checked_sub(1) else { return Some(Next::Original(self.original)) };
        self.running.push(Running { at, below });
        Some(Next::Subclass(self.entries[below]))
    }
}

/// Passes a message on, as [`Chain::next`] says.
///
/// # Safety
/// A message of a window of this thread.
unsafe fn pass(window: usize, message: u32, w: usize, l: isize, inner: bool) -> isize {
    let mark = 0u8;
    let at = (&raw const mark).addr();
    let next = match CHAINS.lock().of(window) {
        Some(chain) => chain.next(at, inner),
        None if inner => None,
        // A program has taken the property away.
        None => Some(Next::Original(DefWindowProcW as *const () as usize)),
    };
    // SAFETY: the caller's message, to procedures that take it.
    unsafe {
        match next {
            Some(Next::Subclass(entry)) => {
                let result = (entry.call)(window, message, w, l, entry.id, entry.data);
                let mut chains = CHAINS.lock();
                if let Some(chain) = chains.of(window) {
                    chain.running.retain(|r| r.at > at);
                    chains.end(window, false);
                }
                result
            }
            Some(Next::Original(original)) => CallWindowProcW(original, window, message, w, l),
            None => 0,
        }
    }
}

/// The procedure of a window with subclasses.
unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: called by user32 with a message of this thread's.
    let result = unsafe { pass(window, message, w, l, false) };
    if message == WM_NCDESTROY {
        CHAINS.lock().end(window, true);
    }
    result
}

/// # Safety
/// A message as a subclass gets it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DefSubclassProc(window: usize, message: u32, w: usize, l: isize) -> isize {
    if !is_ours(window) {
        return 0;
    }
    // SAFETY: the caller's message, on the window's thread.
    unsafe { pass(window, message, w, l, true) }
}

/// # Safety
/// `call` is null or a SUBCLASSPROC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowSubclass(window: usize, call: Option<Subclass>, id: usize, data: usize) -> i32 {
    let Some(call) = call else { return 0 };
    if !is_ours(window) {
        return 0;
    }
    let mut chains = CHAINS.lock();
    if chains.of(window).is_none() && chains.start(window).is_none() {
        return 0;
    }
    let Some(chain) = chains.of(window) else { return 0 };
    match chain.entries.iter_mut().find(|e| e.is(call, id)) {
        Some(entry) => entry.data = data,
        None => chain.entries.push(Entry { call, id, data }),
    }
    1
}

/// # Safety
/// `call` is null or a SUBCLASSPROC, `data` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowSubclass(window: usize, call: Option<Subclass>, id: usize, data: *mut usize) -> i32 {
    let found = call.filter(|_| thread_of(window).is_some()).and_then(|call| {
        let mut chains = CHAINS.lock();
        chains.of(window)?.entries.iter().find(|e| e.is(call, id)).map(|e| e.data)
    });
    if !data.is_null() {
        // SAFETY: the caller's place.
        unsafe { data.write(found.unwrap_or(0)) };
    }
    found.is_some().into()
}

/// # Safety
/// `call` is null or a SUBCLASSPROC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemoveWindowSubclass(window: usize, call: Option<Subclass>, id: usize) -> i32 {
    let Some(call) = call.filter(|_| thread_of(window).is_some()) else { return 0 };
    let mut chains = CHAINS.lock();
    let Some(chain) = chains.of(window) else { return 0 };
    let Some(i) = chain.entries.iter().position(|e| e.is(call, id)) else { return 0 };
    chain.entries.remove(i);
    for running in chain.running.iter_mut().filter(|r| r.below > i) {
        running.below -= 1;
    }
    chains.end(window, false);
    1
}
