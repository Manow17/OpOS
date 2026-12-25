//! A thread's name, its stack's limits, and the hints about how it runs.
//!
//! Measured on Windows 11 (k32thr.c): the description functions return an
//! HRESULT made of the NTSTATUS (success is 0x10000000) and leave the last
//! error alone; a thread without a name has an empty one.

use crate::affinity::{query, set};
use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::nt::{self, UnicodeString, teb};
use crate::thread::basic;
use alloc::vec::Vec;
use opos_winabi::teb as T;

const THREAD_PAGE_PRIORITY: u32 = 24;
const THREAD_NAME: u32 = 38;

const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_NAME_TOO_LONG: i32 = 0xC000_0106u32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;

const ERROR_BAD_LENGTH: u32 = 24;

const PAGE: usize = 4096;

// ------------------------------------------------------------- names ----

/// HRESULT_FROM_NT.
fn hresult(status: i32) -> i32 {
    status | 0x1000_0000
}

/// The longest name a UNICODE_STRING holds with a NUL.
const MAX_NAME: usize = 0x7FFE;

/// # Safety
/// `name` is null or ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadDescription(thread: usize, name: *const u16) -> i32 {
    let name = crate::file::wide_z(name);
    if name.len() > MAX_NAME {
        return hresult(STATUS_NAME_TOO_LONG);
    }
    let mut text = UnicodeString::new(name);
    // SAFETY: a UNICODE_STRING, which the kernel only reads.
    hresult(unsafe { nt::NtSetInformationThread(thread, THREAD_NAME, (&raw mut text).cast(), size_of::<UnicodeString>() as u32) })
}

/// Gives a copy of the name, which the caller frees with LocalFree.
///
/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadDescription(thread: usize, out: *mut *mut u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { out.write(core::ptr::null_mut()) };
    let name = match description(thread) {
        Ok(name) => name,
        Err(s) => return hresult(s),
    };
    let copy: *mut u16 = crate::global::LocalAlloc(0, size_of_val(&name[..])).cast();
    if copy.is_null() {
        return hresult(STATUS_NO_MEMORY);
    }
    // SAFETY: a new block of that size; the caller's contract.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), copy, name.len());
        out.write(copy);
    }
    hresult(0)
}

/// The thread's name with a NUL.
fn description(thread: usize) -> Result<Vec<u16>, i32> {
    const HEAD: usize = size_of::<UnicodeString>();
    let mut need = HEAD as u32;
    loop {
        // Aligned for the UNICODE_STRING that the answer starts with.
        let mut b = alloc::vec![0u64; (need as usize).div_ceil(8)];
        let size = (b.len() * 8) as u32;
        // SAFETY: a buffer of `size` bytes.
        let s = unsafe { nt::NtQueryInformationThread(thread, THREAD_NAME, b.as_mut_ptr().cast(), size, &mut need) };
        if s == STATUS_BUFFER_TOO_SMALL && need > size {
            continue; // it has a longer name by now
        }
        if s < 0 {
            return Err(s);
        }
        // SAFETY: the UNICODE_STRING and, after it, its text.
        let text = unsafe {
            let units = usize::from((*b.as_ptr().cast::<UnicodeString>()).length) / 2;
            core::slice::from_raw_parts(b.as_ptr().cast::<u8>().add(HEAD).cast::<u16>(), units)
        };
        return Ok(text.iter().copied().chain([0]).collect());
    }
}

// ------------------------------------------------------------- stack ----

fn stack_field(offset: usize) -> usize {
    // SAFETY: a TEB field.
    unsafe { (teb().add(offset) as *const usize).read() }
}

/// The whole of the stack, what is not committed yet too.
///
/// # Safety
/// `low` and `high` are writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentThreadStackLimits(low: *mut usize, high: *mut usize) {
    // SAFETY: the caller's contract.
    unsafe {
        low.write(stack_field(T::DEALLOCATION_STACK));
        high.write(stack_field(T::STACK_BASE));
    }
}

/// Keeps `*size` bytes, in whole pages, of the stack for the handler of its
/// overflow, and gives back what was kept before. 0 only asks, and no less is
/// kept than before. OpOS only notes the size: no handler runs when a stack
/// runs over, whatever is kept, as the process ends then.
///
/// # Safety
/// `size` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadStackGuarantee(size: *mut u32) -> i32 {
    // SAFETY: a TEB field.
    let kept = unsafe { teb().add(T::GUARANTEED_STACK_BYTES) } as *mut u32;
    // SAFETY: the caller's contract, and as above.
    unsafe {
        let (asked, old) = (size.read() as usize, kept.read());
        let pages = asked.next_multiple_of(PAGE);
        if pages + 2 * PAGE > stack_field(T::STACK_BASE) - stack_field(T::DEALLOCATION_STACK) {
            SetLastError(ERROR_INVALID_PARAMETER);
            return 0;
        }
        kept.write(old.max(pages as u32));
        size.write(old);
    }
    1
}

// ------------------------------------------------------------- hints ----

/// THREAD_INFORMATION_CLASS.
const MEMORY_PRIORITY: u32 = 0;
const DYNAMIC_CODE_POLICY: u32 = 2;
const POWER_THROTTLING: u32 = 3;

/// Whether `value` is a POWER_THROTTLING_STATE of version 1 that asks for no
/// more than `known` flags; or the error.
///
/// # Safety
/// `value` has `size` bytes.
pub(crate) unsafe fn check_throttling(value: *const u32, size: u32, known: u32, wrong_size: u32) -> Result<(), u32> {
    if size != 12 {
        return Err(wrong_size);
    }
    // SAFETY: the caller's contract: Version, ControlMask, StateMask.
    let [version, control, state] = unsafe { value.cast::<[u32; 3]>().read_unaligned() };
    if version != 1 || control & !known != 0 || state & !control != 0 { Err(ERROR_INVALID_PARAMETER) } else { Ok(()) }
}

/// Hints only: the memory priority is kept, power throttling is checked and
/// has no effect (OpOS does not throttle), and no dynamic code is forbidden to
/// begin with. ThreadAbsoluteCpuPriority is not for programs.
///
/// # Safety
/// `value` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadInformation(thread: usize, class: u32, value: *const u32, size: u32) -> i32 {
    if basic(thread).is_none() {
        return 0;
    }
    let checked = match (class, size) {
        // SAFETY: the caller's contract.
        (MEMORY_PRIORITY, 4) => return set(thread, THREAD_PAGE_PRIORITY, unsafe { value.read_unaligned() }),
        (MEMORY_PRIORITY, _) => Err(ERROR_BAD_LENGTH),
        (DYNAMIC_CODE_POLICY, 4) => Ok(()),
        // SAFETY: the caller's contract.
        (POWER_THROTTLING, _) => unsafe { check_throttling(value, size, 1, ERROR_INVALID_PARAMETER) },
        _ => Err(ERROR_INVALID_PARAMETER),
    };
    match checked {
        Ok(()) => 1,
        Err(e) => {
            SetLastError(e);
            0
        }
    }
}

/// Only the memory priority can be asked for.
///
/// # Safety
/// `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadInformation(thread: usize, class: u32, out: *mut u32, size: u32) -> i32 {
    if class != MEMORY_PRIORITY {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if size != 4 {
        SetLastError(ERROR_BAD_LENGTH);
        return 0;
    }
    let Some(v) = query::<u32>(thread, THREAD_PAGE_PRIORITY) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { out.write_unaligned(v) };
    1
}
