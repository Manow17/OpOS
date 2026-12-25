//! More on file descriptors: opening with sharing modes (`_sopen_s`),
//! copies (`_dup`, `_dup2`), pipes, sizes, locks and `_umask`.

use crate::lowio::{self, FNOINHERIT, FPIPE, FTEXT, O_BINARY, O_CREAT, O_NOINHERIT, O_RDWR, O_TEXT, O_TRUNC, SH_DENYNO};
use crate::misc::{self, invalid};
use crate::state::{self, EBADF, EDEADLOCK, EINVAL};
use crate::sys;
use crate::text::{Text, required};
use core::sync::atomic::{AtomicI32, Ordering};

/// `_S_IREAD | _S_IWRITE`: all there is to a file's mode.
const S_IALL: i32 = 0o600;

/// The value, or -1 (errno is set).
fn or_failed(r: Result<i32, i32>) -> i32 {
    r.unwrap_or(-1)
}

/// The handle of a descriptor; a bad one is an invalid parameter.
fn handle(fd: i32) -> Result<usize, i32> {
    lowio::handle(fd).map_err(invalid)
}

/// The errno of the last Win32 error, which is set.
fn last_error() -> i32 {
    state::set_last_error();
    state::thread().errno
}

// ------------------------------------------------------------- _umask ----

static UMASK: AtomicI32 = AtomicI32::new(0);

/// The mode bits a new file does not get.
pub fn umask() -> i32 {
    UMASK.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "C" fn _umask(mode: i32) -> i32 {
    UMASK.swap(mode & S_IALL, Ordering::Relaxed)
}

/// `_umask_s`: a mode with other bits is an error, and gives the mask as
/// it stays.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _umask_s(mode: i32, old: *mut i32) -> i32 {
    if old.is_null() {
        return invalid(EINVAL);
    }
    let valid = mode & !S_IALL == 0;
    // SAFETY: the caller's variable.
    unsafe { *old = if valid { _umask(mode) } else { umask() } };
    if valid { 0 } else { invalid(EINVAL) }
}

// ------------------------------------------------------------ opening ----

/// Opens a file; errno is set if that fails.
fn sopen(name: &[u16], oflag: i32, sharing: i32, pmode: i32) -> Result<i32, i32> {
    lowio::sopen(name, oflag, sharing, pmode).map_err(state::fail)
}

/// `_sopen`.
///
/// # Safety
/// `name` is null or a string.
unsafe fn open_shared<C: Text>(name: *const C, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    // SAFETY: the caller's string.
    or_failed(unsafe { required(name) }.and_then(|n| sopen(&n, oflag, sharing, pmode)))
}

/// `_sopen_s`: the error; the descriptor is -1 then. A new file's mode may
/// have the read and write bits only.
///
/// # Safety
/// `fd` is null or writable, `name` null or a string.
unsafe fn open_checked<C: Text>(fd: *mut i32, name: *const C, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    if fd.is_null() {
        return invalid(EINVAL);
    }
    // SAFETY: the caller's string.
    let opened = unsafe { required(name) }.and_then(|n| {
        if oflag & O_CREAT != 0 && pmode & !S_IALL != 0 {
            return Err(invalid(EINVAL));
        }
        sopen(&n, oflag, sharing, pmode)
    });
    // SAFETY: the caller's variable.
    unsafe { *fd = opened.unwrap_or(-1) };
    opened.err().unwrap_or(0)
}

// The mode of `_sopen` is an optional argument: on x64 it arrives in its
// register whether given or not.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _sopen(name: *const u8, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { open_shared(name, oflag, sharing, pmode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsopen(name: *const u16, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { open_shared(name, oflag, sharing, pmode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _sopen_s(fd: *mut i32, name: *const u8, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    // SAFETY: the caller's variable and string.
    unsafe { open_checked(fd, name, oflag, sharing, pmode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsopen_s(fd: *mut i32, name: *const u16, oflag: i32, sharing: i32, pmode: i32) -> i32 {
    // SAFETY: the caller's variable and string.
    unsafe { open_checked(fd, name, oflag, sharing, pmode) }
}

/// What the UCRT's headers make of `_open` and `_sopen` (`secure` 0) and of
/// `_sopen_s` in C++.
///
/// # Safety
/// `fd` is null or writable, `name` null or a string.
unsafe fn dispatch<C: Text>(name: *const C, oflag: i32, sharing: i32, pmode: i32, fd: *mut i32, secure: i32) -> i32 {
    // Without `_sopen_s`'s rule the other bits do not matter.
    let pmode = if secure == 0 { pmode & S_IALL } else { pmode };
    // SAFETY: the caller's contract.
    unsafe { open_checked(fd, name, oflag, sharing, pmode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _sopen_dispatch(name: *const u8, oflag: i32, sharing: i32, pmode: i32, fd: *mut i32, secure: i32) -> i32 {
    // SAFETY: the caller's variable and string.
    unsafe { dispatch(name, oflag, sharing, pmode, fd, secure) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wsopen_dispatch(name: *const u16, oflag: i32, sharing: i32, pmode: i32, fd: *mut i32, secure: i32) -> i32 {
    // SAFETY: the caller's variable and string.
    unsafe { dispatch(name, oflag, sharing, pmode, fd, secure) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _creat(name: *const u8, pmode: i32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { open_shared(name, O_CREAT | O_TRUNC | O_RDWR, SH_DENYNO, pmode) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wcreat(name: *const u16, pmode: i32) -> i32 {
    // SAFETY: the caller's string.
    unsafe { open_shared(name, O_CREAT | O_TRUNC | O_RDWR, SH_DENYNO, pmode) }
}

// ----------------------------------------------------- copies and pipes ----

/// A second handle to the same file, which child processes inherit, and
/// the descriptor's flags for it.
pub(crate) fn copy_of(fd: i32) -> Result<(usize, u8), i32> {
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    let from = handle(fd)?;
    let mut copy = 0;
    // SAFETY: our variable.
    let ok = unsafe {
        let process = sys::GetCurrentProcess();
        sys::DuplicateHandle(process, from, process, &mut copy, 0, 1, DUPLICATE_SAME_ACCESS)
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok((copy, lowio::flags(fd) & !FNOINHERIT))
}

#[unsafe(no_mangle)]
pub extern "C" fn _dup(fd: i32) -> i32 {
    or_failed(copy_of(fd).and_then(|(copy, flags)| {
        lowio::insert(copy, flags).map_err(|e| {
            // SAFETY: our handle.
            unsafe { sys::CloseHandle(copy) };
            state::fail(e)
        })
    }))
}

/// `_dup2`: 0; what `target` was before is closed.
#[unsafe(no_mangle)]
pub extern "C" fn _dup2(fd: i32, target: i32) -> i32 {
    if !(0..lowio::MAX_FDS as i32).contains(&target) {
        return or_failed(Err(invalid(EBADF)));
    }
    if fd == target {
        return or_failed(handle(fd).map(|_| 0));
    }
    or_failed(copy_of(fd).map(|(copy, flags)| {
        if lowio::handle(target).is_ok() {
            lowio::close(target);
        }
        lowio::place(target, copy, flags);
        0
    }))
}

/// `_pipe`: the descriptors to read from and to write to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _pipe(fds: *mut [i32; 2], size: u32, mode: i32) -> i32 {
    if fds.is_null() {
        invalid(EINVAL);
        return -1;
    }
    // SAFETY: the caller's array.
    let fds = unsafe { &mut *fds };
    *fds = [-1; 2];
    if mode & !(O_TEXT | O_BINARY | O_NOINHERIT) != 0 || mode & (O_TEXT | O_BINARY) == O_TEXT | O_BINARY {
        invalid(EINVAL);
        return -1;
    }
    let private = mode & O_NOINHERIT != 0;
    let mut ends = [0usize; 2];
    let [read, write] = &mut ends;
    // SAFETY: our variables.
    if unsafe { sys::CreatePipe(read, write, &sys::SecurityAttributes::new(!private), size) } == 0 {
        last_error();
        return -1;
    }
    let text = mode & O_TEXT != 0 || (mode & O_BINARY == 0 && misc::fmode() & O_BINARY == 0);
    let flags = FPIPE | if text { FTEXT } else { 0 } | if private { FNOINHERIT } else { 0 };
    let opened = lowio::insert(ends[0], flags).and_then(|r| Ok([r, lowio::insert(ends[1], flags).inspect_err(|_| {
            lowio::close(r);
        })?]));
    match opened {
        Ok(both) => {
            *fds = both;
            0
        }
        Err(e) => {
            state::set_errno(e);
            -1
        }
    }
}

// --------------------------------------------------------------- sizes ----

/// Cuts a file or makes it longer (with zeros); the position stays.
fn resize(fd: i32, size: i64) -> Result<(), i32> {
    let h = handle(fd)?;
    if size < 0 {
        return Err(invalid(EINVAL));
    }
    let mut here = 0;
    // SAFETY: our variable; the descriptor's handle.
    let ok = unsafe {
        sys::SetFilePointerEx(h, 0, &mut here, 1) != 0 && sys::SetFilePointerEx(h, size, core::ptr::null_mut(), 0) != 0 && {
            let ok = sys::SetEndOfFile(h) != 0;
            let e = sys::GetLastError();
            sys::SetFilePointerEx(h, here, core::ptr::null_mut(), 0);
            sys::SetLastError(e);
            ok
        }
    };
    if ok { Ok(()) } else { Err(last_error()) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _chsize_s(fd: i32, size: i64) -> i32 {
    resize(fd, size).err().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn _chsize(fd: i32, size: i32) -> i32 {
    or_failed(resize(fd, size.into()).map(|()| 0))
}

fn length(fd: i32) -> Result<i64, i32> {
    let mut size = 0;
    // SAFETY: our variable.
    if unsafe { sys::GetFileSizeEx(handle(fd)?, &mut size) } == 0 {
        return Err(last_error());
    }
    Ok(size)
}

#[unsafe(no_mangle)]
pub extern "C" fn _filelengthi64(fd: i32) -> i64 {
    length(fd).unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _filelength(fd: i32) -> i32 {
    or_failed(length(fd).and_then(|n| match i32::try_from(n) {
        Err(_) if state::ucrt() => Err(state::fail(EINVAL)),
        // msvcrt.dll gives the lower half.
        _ => Ok(n as i32),
    }))
}

// --------------------------------------------------------------- locks ----

/// `_locking`: locks `n` bytes from the position on, or lets them go
/// (`_LK_UNLCK`). `_LK_LOCK` and `_LK_RLCK` try ten times, a second apart,
/// and fail with EDEADLOCK. As measured, a number below 0 is an invalid
/// parameter in the UCRT, and a very large one in msvcrt.dll.
#[unsafe(no_mangle)]
pub extern "C" fn _locking(fd: i32, mode: i32, n: i32) -> i32 {
    const LK_UNLCK: i32 = 0;
    const LK_LOCK: i32 = 1;
    const LK_RLCK: i32 = 3;
    const TRIES: u32 = 10;
    let Ok(h) = handle(fd) else { return -1 };
    if n < 0 && state::ucrt() {
        invalid(EINVAL);
        return -1;
    }
    let mut here = 0i64;
    // SAFETY: the descriptor's handle and our variable.
    unsafe {
        if sys::SetFilePointerEx(h, 0, &mut here, 1) == 0 {
            last_error();
            return -1;
        }
        let (low, high) = (here as u32, (here >> 32) as u32);
        if mode == LK_UNLCK {
            if sys::UnlockFile(h, low, high, n as u32, 0) != 0 {
                return 0;
            }
        } else {
            let waits = mode == LK_LOCK || mode == LK_RLCK;
            for attempt in 1.. {
                if sys::LockFile(h, low, high, n as u32, 0) != 0 {
                    return 0;
                }
                if !waits {
                    break;
                }
                if attempt == TRIES {
                    state::set_errno(EDEADLOCK);
                    return -1;
                }
                sys::Sleep(1000);
            }
        }
    }
    last_error();
    -1
}
