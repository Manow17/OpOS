//! Error objects: what went wrong, in words. Each thread has at most one
//! waiting; who asks for it takes it away.

use crate::kind::BSTR;
use crate::sys::{self, Lock};
use crate::variant::{hold, release};
use crate::value;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use core::sync::atomic::AtomicU32;
use opos_com::{E_INVALIDARG, Face, Guid, Head, Kind, S_FALSE, S_OK, UNKNOWN, Unknown, guid};

const IID_IERRORINFO: Guid = guid("1CF2B120-547D-101B-8E65-08002B2BD119");
const IID_ICREATEERRORINFO: Guid = guid("22F03340-547D-101B-8E65-08002B2BD119");

/// The objects waiting for their threads: thread and object.
static WAITING: Lock<Vec<(u32, usize)>> = Lock::new(Vec::new());

/// What an error object says.
struct Said {
    interface: Guid,
    source: Vec<u16>,
    description: Vec<u16>,
    help_file: Vec<u16>,
    help_context: u32,
}

#[repr(C)]
struct ErrorInfo {
    head: Head,
    read: Face<ReadTable>,
    write: Face<WriteTable>,
    said: Lock<Said>,
}

/// IErrorInfo.
#[repr(C)]
struct ReadTable {
    base: Unknown,
    get_guid: unsafe extern "system" fn(*const Face<ReadTable>, *mut Guid) -> i32,
    get_source: unsafe extern "system" fn(*const Face<ReadTable>, *mut *mut u16) -> i32,
    get_description: unsafe extern "system" fn(*const Face<ReadTable>, *mut *mut u16) -> i32,
    get_help_file: unsafe extern "system" fn(*const Face<ReadTable>, *mut *mut u16) -> i32,
    get_help_context: unsafe extern "system" fn(*const Face<ReadTable>, *mut u32) -> i32,
}

/// ICreateErrorInfo.
#[repr(C)]
struct WriteTable {
    base: Unknown,
    set_guid: unsafe extern "system" fn(*const Face<WriteTable>, *const Guid) -> i32,
    set_source: unsafe extern "system" fn(*const Face<WriteTable>, *const u16) -> i32,
    set_description: unsafe extern "system" fn(*const Face<WriteTable>, *const u16) -> i32,
    set_help_file: unsafe extern "system" fn(*const Face<WriteTable>, *const u16) -> i32,
    set_help_context: unsafe extern "system" fn(*const Face<WriteTable>, u32) -> i32,
}

static READ: ReadTable = ReadTable { base: UNKNOWN, get_guid, get_source, get_description, get_help_file, get_help_context };
static WRITE: WriteTable = WriteTable { base: UNKNOWN, set_guid, set_source, set_description, set_help_file, set_help_context };

static KIND: Kind = Kind {
    faces: &[(IID_IERRORINFO, offset_of!(ErrorInfo, read)), (IID_ICREATEERRORINFO, offset_of!(ErrorInfo, write))],
    destroy,
};

/// # Safety
/// `head` is an error object's, whose last holder is gone.
unsafe fn destroy(head: *mut Head) {
    // SAFETY: the caller's word; CreateErrorInfo boxed it.
    drop(unsafe { Box::from_raw(head as *mut ErrorInfo) });
}

/// The object behind an interface.
///
/// # Safety
/// `face` belongs to a living error object.
unsafe fn said<'a, V>(face: *const Face<V>) -> &'a Lock<Said> {
    // SAFETY: the caller's word.
    unsafe { &(*((*face).object as *const ErrorInfo)).said }
}

/// Gives a text as a new BSTR, null for none.
///
/// # Safety
/// `out` is null or writable.
unsafe fn give(text: &[u16], out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let new = if text.is_empty() { Ok(0) } else { value::bits(BSTR, &value::Value::Text(text.to_vec())) };
    // SAFETY: the caller's word.
    unsafe { out.write(new.unwrap_or(0) as usize as *mut u16) };
    new.err().unwrap_or(S_OK)
}

/// # Safety
/// COM's: `this` is a living object's interface, `out` null or writable.
unsafe extern "system" fn get_guid(this: *const Face<ReadTable>, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { out.write(said(this).lock().interface) };
    S_OK
}

/// # Safety
/// As [`get_guid`].
unsafe extern "system" fn get_source(this: *const Face<ReadTable>, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(&said(this).lock().source, out) }
}

/// # Safety
/// As [`get_guid`].
unsafe extern "system" fn get_description(this: *const Face<ReadTable>, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(&said(this).lock().description, out) }
}

/// # Safety
/// As [`get_guid`].
unsafe extern "system" fn get_help_file(this: *const Face<ReadTable>, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { give(&said(this).lock().help_file, out) }
}

/// # Safety
/// As [`get_guid`].
unsafe extern "system" fn get_help_context(this: *const Face<ReadTable>, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { out.write(said(this).lock().help_context) };
    S_OK
}

/// # Safety
/// COM's: `this` is a living object's interface, `iid` null or a GUID.
unsafe extern "system" fn set_guid(this: *const Face<WriteTable>, iid: *const Guid) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let Some(&iid) = iid.as_ref() else { return E_INVALIDARG };
        said(this).lock().interface = iid;
    }
    S_OK
}

/// # Safety
/// COM's: `this` is a living object's interface, `text` null or
/// NUL-terminated.
unsafe extern "system" fn set_source(this: *const Face<WriteTable>, text: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { said(this).lock().source = opos_shelltext::wide(text).to_vec() };
    S_OK
}

/// # Safety
/// As [`set_source`].
unsafe extern "system" fn set_description(this: *const Face<WriteTable>, text: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { said(this).lock().description = opos_shelltext::wide(text).to_vec() };
    S_OK
}

/// # Safety
/// As [`set_source`].
unsafe extern "system" fn set_help_file(this: *const Face<WriteTable>, text: *const u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { said(this).lock().help_file = opos_shelltext::wide(text).to_vec() };
    S_OK
}

/// # Safety
/// COM's: `this` is a living object's interface.
unsafe extern "system" fn set_help_context(this: *const Face<WriteTable>, context: u32) -> i32 {
    // SAFETY: the caller's word.
    unsafe { said(this).lock().help_context = context };
    S_OK
}

/// An error object that says nothing yet, as its ICreateErrorInfo.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateErrorInfo(out: *mut *const c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let nothing = Said { interface: Guid { a: 0, b: 0, c: 0, d: [0; 8] }, source: Vec::new(), description: Vec::new(), help_file: Vec::new(), help_context: 0 };
    let object = Box::into_raw(Box::new(ErrorInfo {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        read: Face { table: &READ, object: core::ptr::null() },
        write: Face { table: &WRITE, object: core::ptr::null() },
        said: Lock::new(nothing),
    }));
    // SAFETY: the new object; the caller's word.
    unsafe {
        (*object).read.object = object as *const Head;
        (*object).write.object = object as *const Head;
        out.write((&raw const (*object).write).cast());
    }
    S_OK
}

/// Takes the calling thread's object out of the list.
fn take() -> Option<*mut c_void> {
    // SAFETY: a plain call.
    let thread = unsafe { sys::GetCurrentThreadId() };
    let mut waiting = WAITING.lock();
    let at = waiting.iter().position(|w| w.0 == thread)?;
    Some(waiting.swap_remove(at).1 as *mut c_void)
}

/// Lets go of what a thread that ends left behind.
pub fn forget_thread() {
    // SAFETY: SetErrorInfo held the object.
    unsafe { release(take().unwrap_or(core::ptr::null_mut())) };
}

/// The thread's error object, null for none, in place of the one before.
///
/// # Safety
/// `info` is null or a living IErrorInfo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetErrorInfo(reserved: u32, info: *mut c_void) -> i32 {
    if reserved != 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word. The objects' own code runs outside the lock.
    unsafe {
        hold(info);
        forget_thread();
        if !info.is_null() {
            let thread = sys::GetCurrentThreadId();
            WAITING.lock().push((thread, info as usize));
        }
    }
    S_OK
}

/// Hands the thread's error object over; S_FALSE and null without one.
///
/// # Safety
/// `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetErrorInfo(reserved: u32, out: *mut *mut c_void) -> i32 {
    if reserved != 0 || out.is_null() {
        return E_INVALIDARG;
    }
    let info = take();
    // SAFETY: the caller's word.
    unsafe { out.write(info.unwrap_or(core::ptr::null_mut())) };
    if info.is_some() { S_OK } else { S_FALSE }
}
