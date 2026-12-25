//! Input contexts (HIMC) and which window has which.
//!
//! Measured on Windows 11 with a layout that has no input method
//! (win/tests/c/immctx.c): each thread has a context of its own that all its
//! windows start with and that cannot be destroyed; a program can make more
//! and give a window one of them, or none. A window whose context is
//! destroyed has its thread's again. Only a window's own thread gives it a
//! context, and only one of its own. Windows of other processes have none.
//!
//! A window's context is a property of the window, so it goes with it.

use crate::state::State;
use crate::sys::*;
use alloc::vec::Vec;

const IACE_CHILDREN: u32 = 0x1;
const IACE_DEFAULT: u32 = 0x10;
const IACE_IGNORENOCONTEXT: u32 = 0x20;

/// The window property's value for "no context". No context has this number.
const NONE: usize = 1;
/// The first context's number, and the step to the next.
const FIRST: usize = 0x1_0001;
const STEP: usize = 2;

struct Context {
    id: usize,
    /// The thread it belongs to.
    thread: u32,
    /// Whether it is that thread's own.
    own: bool,
    state: State,
}

struct Contexts {
    last: usize,
    all: Vec<Context>,
}

static CONTEXTS: Lock<Contexts> = Lock::new(Contexts { last: FIRST - STEP, all: Vec::new() });

impl Contexts {
    fn make(&mut self, thread: u32, own: bool) -> usize {
        self.last += STEP;
        self.all.push(Context { id: self.last, thread, own, state: State::new() });
        self.last
    }

    /// The thread's own context, made when it is first asked for.
    fn own(&mut self, thread: u32) -> usize {
        match self.all.iter().find(|c| c.own && c.thread == thread) {
            Some(c) => c.id,
            None => self.make(thread, true),
        }
    }
}

fn this_thread() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentThreadId() }
}

/// Drops the contexts of the thread that ends.
pub fn forget_thread() {
    let thread = this_thread();
    CONTEXTS.lock().all.retain(|c| c.thread != thread);
}

/// Reads a context's state. None for no context, with
/// ERROR_INVALID_HANDLE if it is not null.
pub fn read<T>(context: usize, f: impl FnOnce(&State) -> T) -> Option<T> {
    let found = CONTEXTS.lock().all.iter().find(|c| c.id == context).map(|c| f(&c.state));
    if found.is_none() && context != 0 {
        fail(ERROR_INVALID_HANDLE);
    }
    found
}

/// Changes the state of a context of this thread's. None for another one,
/// with ERROR_INVALID_HANDLE if there is no such context.
pub fn write<T>(context: usize, f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let thread = this_thread();
    let mut contexts = CONTEXTS.lock();
    let Some(found) = contexts.all.iter_mut().find(|c| c.id == context) else {
        fail(ERROR_INVALID_HANDLE);
        return None;
    };
    (found.thread == thread).then(|| f(&mut found.state))
}

/// The property's name.
fn property() -> *const u16 {
    static NAME: [u16; 14] = {
        let (text, mut name) = (b"input context", [0; 14]);
        let mut i = 0;
        while i < text.len() {
            name[i] = text[i] as u16;
            i += 1;
        }
        name
    };
    NAME.as_ptr()
}

/// The thread of a window of this process; None for others (with the last
/// error, if it is no window at all).
fn thread_of(window: usize) -> Option<u32> {
    let mut process = 0;
    // SAFETY: plain calls and a pointer to a local.
    unsafe {
        let thread = if window == 0 { 0 } else { GetWindowThreadProcessId(window, &mut process) };
        (thread != 0 && process == GetCurrentProcessId()).then_some(thread)
    }
}

/// The context of a window of `thread`'s; 0 if it has none.
fn context_of(window: usize, thread: u32) -> usize {
    // SAFETY: a NUL-terminated name.
    let set = unsafe { GetPropW(window, property()) };
    let mut contexts = CONTEXTS.lock();
    match set {
        NONE => 0,
        id if contexts.all.iter().any(|c| c.id == id) => id,
        _ => contexts.own(thread),
    }
}

/// Gives a window a context, none for 0.
fn set_context(window: usize, context: usize) {
    // SAFETY: a NUL-terminated name.
    unsafe { SetPropW(window, property(), if context == 0 { NONE } else { context }) };
}

/// Whether a window of this thread's may get `context`; the last error says
/// why not.
fn may_have(context: usize) -> bool {
    let owner = CONTEXTS.lock().all.iter().find(|c| c.id == context).map(|c| c.thread);
    if owner.is_none() && context != 0 {
        fail(ERROR_INVALID_HANDLE);
    }
    context == 0 || owner == Some(this_thread())
}

/// Whether a window is this thread's; the last error says why not.
fn is_mine(window: usize) -> bool {
    match thread_of(window) {
        Some(thread) if thread == this_thread() => true,
        Some(_) => fail(ERROR_ACCESS_DENIED) != 0,
        None => false,
    }
}

/// ImmGetContext: the window's context, null if it has none.
#[unsafe(no_mangle)]
pub extern "system" fn ImmGetContext(window: usize) -> usize {
    thread_of(window).map_or(0, |thread| context_of(window, thread))
}

/// ImmReleaseContext: contexts are not counted, so there is nothing to do.
#[unsafe(no_mangle)]
pub extern "system" fn ImmReleaseContext(_window: usize, _context: usize) -> i32 {
    1
}

/// ImmCreateContext.
#[unsafe(no_mangle)]
pub extern "system" fn ImmCreateContext() -> usize {
    CONTEXTS.lock().make(this_thread(), false)
}

/// ImmDestroyContext: a thread's own context stays.
#[unsafe(no_mangle)]
pub extern "system" fn ImmDestroyContext(context: usize) -> i32 {
    let thread = this_thread();
    let mut contexts = CONTEXTS.lock();
    let Some(at) = contexts.all.iter().position(|c| c.id == context) else {
        return fail(ERROR_INVALID_HANDLE);
    };
    let may = contexts.all[at].thread == thread && !contexts.all[at].own;
    if may {
        contexts.all.remove(at);
    }
    may.into()
}

/// ImmAssociateContext: the window's context until now.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContext(window: usize, context: usize) -> usize {
    if !is_mine(window) || !may_have(context) {
        return 0;
    }
    let old = context_of(window, this_thread());
    set_context(window, context);
    old
}

/// What ImmAssociateContextEx does to each window below the given one.
unsafe extern "system" fn associate_child(window: usize, context: isize) -> i32 {
    if thread_of(window) == Some(this_thread()) {
        set_context(window, context as usize);
    }
    1
}

/// ImmAssociateContextEx: with IACE_DEFAULT, the thread's own context.
#[unsafe(no_mangle)]
pub extern "system" fn ImmAssociateContextEx(window: usize, context: usize, flags: u32) -> i32 {
    if !is_mine(window) || flags & IACE_DEFAULT == 0 && !may_have(context) {
        return 0;
    }
    if flags & IACE_DEFAULT != 0 {
        // SAFETY: a NUL-terminated name.
        unsafe { RemovePropW(window, property()) };
        return 1;
    }
    if flags & IACE_IGNORENOCONTEXT == 0 || context_of(window, this_thread()) != 0 {
        set_context(window, context);
    }
    if flags & IACE_CHILDREN != 0 {
        // SAFETY: the callback takes a window and the number.
        unsafe { EnumChildWindows(window, associate_child, context as isize) };
    }
    1
}

/// ImmEnumInputContext: calls `each` for the thread's contexts (0: the
/// caller's) until it says 0; its last answer.
///
/// # Safety
/// `each` is an IMCENUMPROC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImmEnumInputContext(thread: u32, each: unsafe extern "system" fn(usize, isize) -> i32, data: isize) -> i32 {
    let thread = if thread == 0 { this_thread() } else { thread };
    let ids: Vec<usize> = CONTEXTS.lock().all.iter().filter(|c| c.thread == thread).map(|c| c.id).collect();
    let mut answer = 0;
    for id in ids {
        // SAFETY: the caller's function.
        answer = unsafe { each(id, data) };
        if answer == 0 {
            break;
        }
    }
    answer
}
