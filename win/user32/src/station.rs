//! The window station and the desktop: every program runs on WinSta0's
//! Default, which has the screen and the input. There are no others, and
//! none can be made.
//!
//! Measured on Windows 11 (win/tests/c/usrstation.c), odd answers included:
//! the ANSI name's length asked for with too little room is the wide
//! name's; a thread's own desktop cannot be closed (ERROR_BUSY); a handle
//! that is none leaves the last error alone.

use crate::sys::*;

/// The handles a program has without asking, and those it opened: these and
/// a count.
const STATION: usize = 0x0F00_0000;
const DESKTOP: usize = 0x0F80_0000;

const UOI_FLAGS: i32 = 1;
const UOI_NAME: i32 = 2;
const UOI_TYPE: i32 = 3;
const UOI_USER_SID: i32 = 4;
const UOI_HEAPSIZE: i32 = 5;
const UOI_IO: i32 = 6;
const WSF_VISIBLE: u32 = 1;

const ERROR_INVALID_FUNCTION: u32 = 1;
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_BUSY: u32 = 170;

/// Opened handles, which can be closed once.
static OPENED: Lock<alloc::vec::Vec<usize>> = Lock::new(alloc::vec::Vec::new());

fn known(h: usize, base: usize) -> bool {
    h == base || h & !0x7F_FFFF == base && OPENED.with(|o| o.contains(&h))
}

fn open(base: usize) -> usize {
    OPENED.with(|o| {
        let h = (1..).map(|n| base + 4 * n).find(|h| !o.contains(h)).unwrap_or(base);
        o.push(h);
        h
    })
}

fn close(h: usize, base: usize) -> i32 {
    let gone = OPENED.with(|o| {
        let n = o.len();
        o.retain(|&k| k != h || h & !0x7F_FFFF != base);
        o.len() != n
    });
    if !gone {
        set_error(if h == base { ERROR_BUSY } else { ERROR_INVALID_HANDLE });
    }
    i32::from(gone)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessWindowStation() -> usize {
    STATION
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadDesktop(tid: u32) -> usize {
    // SAFETY: a valid out value.
    let there = tid == current_tid() || unsafe {
        let mut has = 0u64;
        NtUserQueueInfo(opos_winabi::user::QUEUE_THREAD_HAS_QUEUE as usize, tid as usize, &mut has as *mut u64 as usize) >= 0 && has != 0
    };
    if there { DESKTOP } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenInputDesktop(_flags: u32, _inherit: i32, _access: u32) -> usize {
    open(DESKTOP)
}

/// Opens the object of this name, if it is the one there is.
///
/// # Safety
/// `name` is null or a terminated string of the kind `ansi` says.
unsafe fn open_named(name: usize, ansi: bool, base: usize, only: &str) -> usize {
    // SAFETY: the caller's string.
    let name = unsafe { if ansi { to_wide(bytes_z(name as *const u8)) } else { wide_z(name as *const u16).to_vec() } };
    let same = name.len() == only.len() && name.iter().zip(only.bytes()).all(|(&a, b)| a < 128 && (a as u8).eq_ignore_ascii_case(&b));
    if !same {
        set_error(ERROR_FILE_NOT_FOUND);
        return 0;
    }
    open(base)
}

/// # Safety
/// `name` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenDesktopW(name: *const u16, _flags: u32, _inherit: i32, _access: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { open_named(name as usize, false, DESKTOP, "Default") }
}

/// # Safety
/// `name` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenDesktopA(name: *const u8, _flags: u32, _inherit: i32, _access: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { open_named(name as usize, true, DESKTOP, "Default") }
}

/// # Safety
/// `name` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWindowStationW(name: *const u16, _inherit: i32, _access: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { open_named(name as usize, false, STATION, "WinSta0") }
}

/// # Safety
/// `name` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWindowStationA(name: *const u8, _inherit: i32, _access: u32) -> usize {
    // SAFETY: forwarded.
    unsafe { open_named(name as usize, true, STATION, "WinSta0") }
}

/// There is one desktop: a program that wants its own (a sandbox) is told
/// that it may not make one.
#[unsafe(no_mangle)]
pub extern "system" fn CreateDesktopW(_name: *const u16, _device: usize, _mode: usize, _flags: u32, _access: u32, _security: usize) -> usize {
    set_error(ERROR_ACCESS_DENIED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateWindowStationW(_name: *const u16, _flags: u32, _access: u32, _security: usize) -> usize {
    set_error(ERROR_ACCESS_DENIED);
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseDesktop(h: usize) -> i32 {
    close(h, DESKTOP)
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseWindowStation(h: usize) -> i32 {
    close(h, STATION)
}

fn set(h: usize, base: usize) -> i32 {
    let ok = known(h, base);
    if !ok {
        set_error(ERROR_INVALID_HANDLE);
    }
    i32::from(ok)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDesktop(h: usize) -> i32 {
    set(h, DESKTOP)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessWindowStation(h: usize) -> i32 {
    set(h, STATION)
}

/// GetUserObjectInformation.
///
/// # Safety
/// `out` has `size` bytes, `needed` is null or valid.
unsafe fn information(h: usize, what: i32, out: *mut u8, size: u32, needed: *mut u32, ansi: bool) -> i32 {
    let desktop = known(h, DESKTOP);
    if !desktop && !known(h, STATION) {
        return 0;
    }
    let text = |s: &str| -> (alloc::vec::Vec<u8>, usize) {
        let wide = 2 * (s.len() + 1);
        let bytes = if ansi { s.bytes().chain([0]).collect() } else { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
        (bytes, wide)
    };
    let words = |w: &[u32]| (w.iter().flat_map(|w| w.to_le_bytes()).collect::<alloc::vec::Vec<u8>>(), 4 * w.len());
    let (value, said) = match what {
        UOI_FLAGS => words(&[0, 0, if desktop { 0 } else { WSF_VISIBLE }]),
        UOI_NAME => text(if desktop { "Default" } else { "WinSta0" }),
        UOI_TYPE => text(if desktop { "Desktop" } else { "WindowStation" }),
        // (Nobody but the system has the desktop.)
        UOI_USER_SID => (alloc::vec::Vec::new(), 0),
        UOI_HEAPSIZE if desktop => words(&[20480]),
        UOI_IO if desktop => words(&[1]),
        _ => {
            if !needed.is_null() {
                // SAFETY: the caller's out value.
                unsafe { needed.write_unaligned(0) };
            }
            set_error(if matches!(what, UOI_HEAPSIZE | UOI_IO) { ERROR_INVALID_FUNCTION } else { ERROR_INVALID_PARAMETER });
            return 0;
        }
    };
    let fits = value.len() <= size as usize && (!out.is_null() || value.is_empty());
    // SAFETY: the caller's room, large enough; its out value.
    unsafe {
        if !needed.is_null() {
            needed.write_unaligned(if fits { value.len() } else { said } as u32);
        }
        if fits {
            core::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len());
        } else {
            set_error(ERROR_INSUFFICIENT_BUFFER);
        }
    }
    i32::from(fits)
}

/// # Safety
/// `out` has `size` bytes, `needed` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectInformationW(h: usize, what: i32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { information(h, what, out, size, needed, false) }
}

/// # Safety
/// `out` has `size` bytes, `needed` is null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectInformationA(h: usize, what: i32, out: *mut u8, size: u32, needed: *mut u32) -> i32 {
    // SAFETY: forwarded.
    unsafe { information(h, what, out, size, needed, true) }
}
