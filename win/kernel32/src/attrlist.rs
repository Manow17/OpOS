//! Attribute lists: what a program wants of a new process beyond its
//! STARTUPINFO (STARTUPINFOEX, EXTENDED_STARTUPINFO_PRESENT).
//!
//! OpOS keeps three attributes: the handles to inherit, another parent, and
//! the jobs to join. A list with any other (a mitigation policy, an
//! affinity, a pseudo console) cannot be made: UpdateProcThreadAttribute
//! says ERROR_NOT_SUPPORTED, as Windows does for those it does not know.
//!
//! Measured on Windows: a list takes 24 bytes and 24 more for each
//! attribute; a wrong size gives ERROR_BAD_LENGTH, one too many
//! ERROR_GEN_FAILURE, one twice ERROR_OBJECT_NAME_EXISTS.

use crate::error::{ERROR_INVALID_PARAMETER, refuse};

const ERROR_BAD_LENGTH: u32 = 24;
const ERROR_GEN_FAILURE: u32 = 31;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_OBJECT_NAME_EXISTS: u32 = 698;

/// Most attributes a list can be made for (as many as Windows knows would
/// do; it refuses a thousand).
const MAX_ATTRIBUTES: u32 = 64;

/// PROC_THREAD_ATTRIBUTE_*.
const PARENT_PROCESS: usize = 0x2_0000;
const HANDLE_LIST: usize = 0x2_0002;
const JOB_LIST: usize = 0x2_000D;

#[repr(C)]
struct Entry {
    attribute: usize,
    size: usize,
    /// The caller's value, which it keeps until the process is made.
    value: *const usize,
}

/// What a PROC_THREAD_ATTRIBUTE_LIST starts with; the entries follow.
#[repr(C)]
pub struct AttributeList {
    capacity: u32,
    used: u32,
    _reserved: [usize; 2],
}

impl AttributeList {
    /// The entries.
    ///
    /// # Safety
    /// `list` was initialised and has not changed since but by these
    /// functions.
    unsafe fn entries<'a>(list: *const AttributeList) -> &'a [Entry] {
        // SAFETY: the caller's contract; `used` entries follow the header.
        unsafe { core::slice::from_raw_parts(list.add(1).cast(), (*list).used as usize) }
    }
}

/// What the kernel reads with sys::CREATE_FAMILY.
#[repr(C)]
#[derive(Default)]
pub struct Family {
    pub parent: usize,
    pub handles: usize,
    pub handle_count: usize,
    pub jobs: usize,
    pub job_count: usize,
}

impl Family {
    /// What `list` asks for.
    ///
    /// # Safety
    /// As for [`AttributeList::entries`], and the values are still there.
    pub unsafe fn of(list: *const AttributeList) -> Family {
        let mut family = Family::default();
        // SAFETY: the caller's contract.
        for e in unsafe { AttributeList::entries(list) } {
            let count = e.size / size_of::<usize>();
            match e.attribute {
                // SAFETY: one handle, as checked when it was put in.
                PARENT_PROCESS => family.parent = unsafe { e.value.read() },
                HANDLE_LIST => (family.handles, family.handle_count) = (e.value as usize, count),
                _ => (family.jobs, family.job_count) = (e.value as usize, count),
            }
        }
        family
    }
}

/// Whether the list has attributes, of which none is for a thread.
///
/// # Safety
/// `list` is 0 or as for [`AttributeList::entries`].
pub unsafe fn is_empty(list: *const AttributeList) -> bool {
    // SAFETY: the caller's contract.
    list.is_null() || unsafe { AttributeList::entries(list) }.is_empty()
}

/// Makes `list` one of `count` attributes; `size` says what it has and gets
/// what is needed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeProcThreadAttributeList(list: *mut AttributeList, count: u32, flags: u32, size: *mut usize) -> i32 {
    if flags != 0 || count > MAX_ATTRIBUTES {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    let needed = size_of::<AttributeList>() + count as usize * size_of::<Entry>();
    // SAFETY: the caller's in and out size.
    let room = unsafe { size.replace(needed) };
    if list.is_null() || room < needed {
        return refuse(ERROR_INSUFFICIENT_BUFFER);
    }
    // SAFETY: the caller's buffer of `room` bytes.
    unsafe { list.write(AttributeList { capacity: count, used: 0, _reserved: [0; 2] }) };
    1
}

/// Puts an attribute into the list, which keeps the address of its value.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateProcThreadAttribute(list: *mut AttributeList, flags: u32, attribute: usize, value: *const usize, size: usize, previous: usize, return_size: usize) -> i32 {
    if flags != 0 || previous != 0 || return_size != 0 {
        return refuse(ERROR_INVALID_PARAMETER);
    }
    // SAFETY: the caller's list, made by InitializeProcThreadAttributeList.
    let (used, full) = unsafe { ((*list).used, (*list).used == (*list).capacity) };
    if full {
        return refuse(ERROR_GEN_FAILURE);
    }
    let handle = size_of::<usize>();
    let fits = match attribute {
        PARENT_PROCESS => size == handle,
        HANDLE_LIST | JOB_LIST => size != 0 && size % handle == 0,
        _ => return refuse(ERROR_NOT_SUPPORTED),
    };
    if !fits {
        return refuse(ERROR_BAD_LENGTH);
    }
    // SAFETY: as above.
    if unsafe { AttributeList::entries(list) }.iter().any(|e| e.attribute == attribute) {
        return refuse(ERROR_OBJECT_NAME_EXISTS);
    }
    // SAFETY: the list has room for another entry.
    unsafe {
        list.add(1).cast::<Entry>().add(used as usize).write(Entry { attribute, size, value });
        (*list).used = used + 1;
    }
    1
}

/// Nothing to give back: the list is the caller's memory alone.
#[unsafe(no_mangle)]
pub extern "system" fn DeleteProcThreadAttributeList(_list: *mut AttributeList) {}
