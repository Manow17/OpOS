//! Access tokens: who a program runs as.
//!
//! OpOS has one user, an administrator, and no User Account Control: every
//! token is that user's, at high integrity. The kernel knows no tokens yet.
//! A token's handle is one of a section that holds what can change (the
//! privileges that are on, and the kind of token), so that handles can be
//! closed, duplicated and inherited like others, and all handles of a token
//! see the same. Tokens with fewer rights cannot be had: nothing would
//! enforce them, so the functions that make them fail.
//!
//! | Module | What |
//! |---|---|
//! | [`info`] | `GetTokenInformation` |
//! | [`privileges`] | privileges, their names, turning them on |
//! | [`impersonate`] | tokens of threads, copies, starting programs |
//! | [`safer`] | software restriction levels |

mod impersonate;
mod info;
mod privileges;
mod safer;

use crate::nt::{self, NtClose, NtCreateSection, NtDuplicateObject, NtMapViewOfSection, NtUnmapViewOfSection, ObjectAttributes, TlsAlloc, TlsGetValue, TlsSetValue};
use crate::system::{Luid, new_luid};
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use opos_rtl::error::from_status;
use opos_rtl::security::privilege;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOACCESS: u32 = 998;
const ERROR_NO_TOKEN: u32 = 1008;
const ERROR_BAD_IMPERSONATION_LEVEL: u32 = 1346;
const ERROR_BAD_TOKEN_TYPE: u32 = 1349;

const CURRENT_PROCESS: usize = usize::MAX;
const PAGE_READWRITE: u32 = 4;

/// The handles that need no closing: GetCurrentProcessToken(),
/// GetCurrentThreadToken(), GetCurrentThreadEffectiveToken().
const PROCESS_TOKEN: usize = -4isize as usize;
const THREAD_TOKEN: usize = -5isize as usize;
const EFFECTIVE_TOKEN: usize = -6isize as usize;

/// TOKEN_TYPE.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary = 1,
    Impersonation = 2,
}

/// SECURITY_IMPERSONATION_LEVEL: the highest, SecurityDelegation.
const HIGHEST_LEVEL: u32 = 3;
const SECURITY_IMPERSONATION: u32 = 2;

/// What the section of a token holds.
#[repr(C)]
pub struct State {
    mark: u64,
    kind: u32,
    /// The impersonation level; 0 in primary tokens.
    level: u32,
    id: Luid,
    /// The privileges it has, and which of them are on.
    held: AtomicU64,
    enabled: AtomicU64,
    /// How often it was changed.
    changes: AtomicU32,
}

/// Tells a token's section from others.
const MARK: u64 = u64::from_le_bytes(*b"OpOStokn");

impl State {
    pub fn kind(&self) -> Kind {
        if self.kind == Kind::Primary as u32 { Kind::Primary } else { Kind::Impersonation }
    }
}

/// A token's section in this process while it is looked at.
struct View(*const State);

impl View {
    /// The memory of a section; sections that are none of a token too.
    fn map(section: usize) -> Result<View, u32> {
        const VIEW_UNMAP: u32 = 2;
        let (mut base, mut size) = (0, 0);
        // SAFETY: valid pointers; the kernel checks the handle.
        let status = unsafe { NtMapViewOfSection(section, CURRENT_PROCESS, &mut base, 0, 0, core::ptr::null(), &mut size, VIEW_UNMAP, 0, PAGE_READWRITE) };
        if status < 0 { Err(ERROR_INVALID_HANDLE) } else { Ok(View(base as *const State)) }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the view was mapped by `map`.
        unsafe { NtUnmapViewOfSection(CURRENT_PROCESS, self.0 as usize) };
    }
}

/// Looks at the token of a handle.
pub fn with<R>(handle: usize, look: impl FnOnce(&State) -> R) -> Result<R, u32> {
    let handle = match handle {
        PROCESS_TOKEN => of_process()?,
        THREAD_TOKEN => of_thread().ok_or(ERROR_NO_TOKEN)?,
        EFFECTIVE_TOKEN => of_thread().map_or_else(of_process, Ok)?,
        handle => handle,
    };
    let view = View::map(handle)?;
    // SAFETY: a page at least, mapped until `view` goes.
    let state = unsafe { &*view.0 };
    if state.mark == MARK { Ok(look(state)) } else { Err(ERROR_INVALID_HANDLE) }
}

/// A handle of a new token.
fn create(kind: Kind, level: u32, held: privilege::Set, enabled: privilege::Set, inherit: bool) -> Result<usize, u32> {
    const SECTION_ALL_ACCESS: u32 = 0xF_001F;
    const SEC_COMMIT: u32 = 0x800_0000;
    const OBJ_INHERIT: u32 = 2;
    let attributes = ObjectAttributes {
        length: size_of::<ObjectAttributes>() as u32,
        root: 0,
        name: core::ptr::null(),
        attributes: if inherit { OBJ_INHERIT } else { 0 },
        security: 0,
        qos: 0,
    };
    let (mut section, size) = (0, size_of::<State>() as i64);
    // SAFETY: valid pointers.
    let status = unsafe { NtCreateSection(&mut section, SECTION_ALL_ACCESS, &attributes, &size, PAGE_READWRITE, SEC_COMMIT, 0) };
    if status < 0 {
        return Err(from_status(status));
    }
    match View::map(section) {
        Ok(view) => {
            let state = State { mark: MARK, kind: kind as u32, level, id: new_luid(), held: held.into(), enabled: enabled.into(), changes: AtomicU32::new(0) };
            // SAFETY: the new section, which nobody else knows.
            unsafe { view.0.cast_mut().write(state) };
            Ok(section)
        }
        Err(error) => {
            close(section);
            Err(error)
        }
    }
}

fn close(handle: usize) {
    // SAFETY: a handle of this module.
    unsafe { NtClose(handle) };
}

/// Another handle of the same token.
fn another(handle: usize) -> Result<usize, u32> {
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    let mut copy = 0;
    // SAFETY: valid out pointer; the kernel checks the handle.
    let status = unsafe { NtDuplicateObject(CURRENT_PROCESS, handle, CURRENT_PROCESS, &mut copy, 0, 0, DUPLICATE_SAME_ACCESS) };
    if status < 0 { Err(from_status(status)) } else { Ok(copy) }
}

/// This process's token, made when it is first asked for.
fn of_process() -> Result<usize, u32> {
    static TOKEN: AtomicUsize = AtomicUsize::new(0);
    let known = TOKEN.load(Ordering::Acquire);
    if known != 0 {
        return Ok(known);
    }
    let new = create(Kind::Primary, 0, privilege::HELD, privilege::DEFAULT, false)?;
    match TOKEN.compare_exchange(0, new, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Ok(new),
        Err(first) => {
            close(new);
            Ok(first)
        }
    }
}

// --------------------------------------------------- tokens of threads ----

/// Where a thread keeps the token it has instead of the process's.
static SLOT: AtomicU32 = AtomicU32::new(u32::MAX);

/// Called when the DLL is loaded.
pub fn start() -> bool {
    // SAFETY: plain call.
    let slot = unsafe { TlsAlloc() };
    SLOT.store(slot, Ordering::Release);
    slot != u32::MAX
}

/// Called when a thread ends.
pub fn end_thread() -> bool {
    set_of_thread(0);
    true
}

/// This thread's own token.
fn of_thread() -> Option<usize> {
    // SAFETY: a slot of this module. TlsGetValue clears the last error,
    // which is not for the program to see.
    let handle = unsafe {
        let error = nt::GetLastError();
        let handle = TlsGetValue(SLOT.load(Ordering::Acquire));
        nt::SetLastError(error);
        handle
    };
    (handle != 0).then_some(handle)
}

/// Gives this thread a token (0: that of the process) and closes the old
/// one.
fn set_of_thread(handle: usize) {
    if let Some(old) = of_thread() {
        close(old);
    }
    // SAFETY: a slot of this module.
    unsafe { TlsSetValue(SLOT.load(Ordering::Acquire), handle) };
}
