//! Opening streams: `fopen`, `_fdopen`, `freopen`, `tmpfile` and their wide
//! and checked forms.
//!
//! Measured on Windows: `fopen_s` and `freopen_s` share a file only with
//! readers, and only if they read it themselves (`_SH_SECURE`), the others
//! with everyone. An empty name is EINVAL without the invalid-parameter
//! handler, a bad mode with it. `freopen` without a name is not supported
//! (EBADF, in msvcrt.dll EINVAL).
//!
//! msvcrt.dll's `tmpfile` makes its file in the root folder, which fails
//! for a program without administrator rights; here it is in the folder for
//! temporary files in both runtimes.

use crate::lowio::{self, SH_DENYNO, SH_SECURE};
use crate::misc::invalid;
use crate::state::{self, EBADF, EEXIST, EINVAL};
use crate::stdio::{self, File, IOCOMMIT, IOREAD, IORW, IOWRT};
use crate::text::{Text, give, required, trimmed};
use crate::{paths, sys};
use alloc::vec::Vec;
use core::ptr::null_mut;

/// The mode of new files: they may be read and written.
const PMODE: i32 = 0o600;

/// Parses an fopen mode: (_open flags, stream flags).
fn parse_mode(mode: &[u8]) -> Option<(i32, i32)> {
    let mut it = mode.iter().copied().skip_while(|&c| c == b' ');
    let (mut oflag, mut sflag) = match it.next()? {
        b'r' => (lowio::O_RDONLY, IOREAD),
        b'w' => (lowio::O_WRONLY | lowio::O_CREAT | lowio::O_TRUNC, IOWRT),
        b'a' => (lowio::O_WRONLY | lowio::O_CREAT | lowio::O_APPEND, IOWRT),
        _ => return None,
    };
    let mut commit = false;
    let (mut mode_set, mut plus) = (false, false);
    for c in it {
        match c {
            b'+' if !plus => {
                plus = true;
                oflag = (oflag & !3) | lowio::O_RDWR;
                sflag = IORW;
            }
            b'b' if !mode_set => {
                mode_set = true;
                oflag |= lowio::O_BINARY;
            }
            b't' if !mode_set => {
                mode_set = true;
                oflag |= lowio::O_TEXT;
            }
            b'c' => commit = true,
            b'n' => commit = false,
            b'S' => oflag |= lowio::O_SEQUENTIAL,
            b'R' => oflag |= lowio::O_RANDOM,
            b'T' => oflag |= lowio::O_SHORT_LIVED,
            b'D' => oflag |= lowio::O_TEMPORARY,
            b'N' => oflag |= lowio::O_NOINHERIT,
            b'x' if state::ucrt() && oflag & lowio::O_TRUNC != 0 => oflag |= lowio::O_EXCL,
            b' ' => {}
            // ",ccs=..." encodings: treated as text.
            b',' => break,
            _ => return None,
        }
    }
    Some((oflag, sflag | if commit { IOCOMMIT } else { 0 }))
}

/// A mode of the program; other characters than ASCII are in no mode.
fn mode_of(mode: &[u16]) -> Result<(i32, i32), i32> {
    let mode: Vec<u8> = trimmed(mode).iter().map(|&c| u8::try_from(c).unwrap_or(u8::MAX)).collect();
    parse_mode(&mode).ok_or_else(|| invalid(EINVAL))
}

/// Opens a file on a free, locked stream.
fn open_on(f: &mut File, name: &[u16], mode: &[u16], sharing: i32) -> Result<(), i32> {
    let (oflag, flags) = mode_of(mode)?;
    if name[0] == 0 {
        return Err(state::fail(EINVAL));
    }
    f.file = lowio::sopen(name, oflag, sharing, PMODE).map_err(state::fail)?;
    f.flag = flags;
    Ok(())
}

/// A free stream that `op` makes ready.
fn new_stream(op: impl FnOnce(&mut File) -> Result<(), i32>) -> Result<*mut File, i32> {
    let f = stdio::new_stream();
    if f.is_null() {
        return Err(state::thread().errno);
    }
    // SAFETY: our fresh stream, locked by new_stream.
    unsafe {
        let r = op(&mut *f);
        stdio::unlock(f);
        r.map(|()| f)
    }
}

/// `fopen` and its kin; errno is set if it fails.
///
/// # Safety
/// The arguments are null or strings.
unsafe fn open<C: Text>(name: *const C, mode: *const C, sharing: i32) -> Result<*mut File, i32> {
    // SAFETY: the caller's strings.
    let (name, mode) = unsafe { (required(name)?, required(mode)?) };
    new_stream(|f| open_on(f, &name, &mode, sharing))
}

/// `freopen`: closes the stream and opens the file on it.
///
/// # Safety
/// The arguments are null or strings, and null or a stream.
unsafe fn reopen<C: Text>(name: *const C, mode: *const C, f: *mut File, sharing: i32) -> Result<*mut File, i32> {
    if f.is_null() {
        return Err(invalid(EINVAL));
    }
    // SAFETY: the caller's strings and stream.
    unsafe {
        let mode = required(mode)?;
        if name.is_null() {
            return Err(state::fail(if state::ucrt() { EBADF } else { EINVAL }));
        }
        let name = C::to_wide(name);
        stdio::with(f, Err(EINVAL), |f| {
            stdio::close(f);
            open_on(f, &name, &mode, sharing)
        })?;
    }
    Ok(f)
}

/// `_fdopen`: a stream on an open descriptor.
///
/// # Safety
/// `mode` is null or a string.
pub(crate) unsafe fn attach<C: Text>(fd: i32, mode: *const C) -> *mut File {
    // SAFETY: the caller's string.
    let opened = unsafe { required(mode) }.and_then(|mode| {
        let (_, flags) = mode_of(&mode)?;
        lowio::handle(fd).map_err(invalid)?;
        new_stream(|f| {
            f.file = fd;
            f.flag = flags;
            Ok(())
        })
    });
    opened.unwrap_or(null_mut())
}

/// Stores the stream (null after an error) and returns the error.
///
/// # Safety
/// `out` is null or writable.
unsafe fn checked(out: *mut *mut File, op: impl FnOnce() -> Result<*mut File, i32>) -> i32 {
    if out.is_null() {
        return invalid(EINVAL);
    }
    let opened = op();
    // SAFETY: the caller's variable.
    unsafe { *out = opened.unwrap_or(null_mut()) };
    opened.err().unwrap_or(0)
}

/// `tmpfile`: a new file that is deleted when it is closed, or by the
/// kernel when the process ends.
fn temporary() -> Result<*mut File, i32> {
    const OFLAG: i32 = lowio::O_RDWR | lowio::O_CREAT | lowio::O_EXCL | lowio::O_BINARY | lowio::O_TEMPORARY | lowio::O_SHORT_LIVED | lowio::O_NOINHERIT;
    let folder = paths::temporary_folder();
    new_stream(|f| {
        loop {
            let name = paths::unused_name(&folder);
            match lowio::sopen(&name, OFLAG, SH_DENYNO, PMODE) {
                Ok(fd) => {
                    f.file = fd;
                    f.flag = IORW;
                    f.tmpfname = give(&sys::wide_to_ansi(trimmed(&name)), 0);
                    return Ok(());
                }
                Err(EEXIST) => {}
                Err(e) => return Err(state::fail(e)),
            }
        }
    })
}

// ------------------------------------------------------ the C functions ----

macro_rules! opens {
    ($($char:ty: $fopen:ident, $fopen_s:ident, $fsopen:ident, $fdopen:ident, $freopen:ident, $freopen_s:ident;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fopen(name: *const $char, mode: *const $char) -> *mut File {
            // SAFETY: the caller's strings.
            unsafe { open(name, mode, SH_DENYNO) }.unwrap_or(null_mut())
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fopen_s(out: *mut *mut File, name: *const $char, mode: *const $char) -> i32 {
            // SAFETY: the caller's variable and strings.
            unsafe { checked(out, || open(name, mode, SH_SECURE)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fsopen(name: *const $char, mode: *const $char, sharing: i32) -> *mut File {
            // SAFETY: the caller's strings.
            unsafe { open(name, mode, sharing) }.unwrap_or(null_mut())
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $fdopen(fd: i32, mode: *const $char) -> *mut File {
            // SAFETY: the caller's string.
            unsafe { attach(fd, mode) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $freopen(name: *const $char, mode: *const $char, f: *mut File) -> *mut File {
            // SAFETY: the caller's strings and stream.
            unsafe { reopen(name, mode, f, SH_DENYNO) }.unwrap_or(null_mut())
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $freopen_s(out: *mut *mut File, name: *const $char, mode: *const $char, f: *mut File) -> i32 {
            // SAFETY: the caller's variable, strings and stream.
            unsafe { checked(out, || reopen(name, mode, f, SH_SECURE)) }
        }
    )*};
}

opens! {
    u8: fopen, fopen_s, _fsopen, _fdopen, freopen, freopen_s;
    u16: _wfopen, _wfopen_s, _wfsopen, _wfdopen, _wfreopen, _wfreopen_s;
}

#[unsafe(no_mangle)]
pub extern "C" fn tmpfile() -> *mut File {
    temporary().unwrap_or(null_mut())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn tmpfile_s(out: *mut *mut File) -> i32 {
    // SAFETY: the caller's variable.
    unsafe { checked(out, temporary) }
}

/// `_rmtmp`: closes the streams of `tmpfile`; returns how many.
#[unsafe(no_mangle)]
pub extern "C" fn _rmtmp() -> i32 {
    let mut n = 0;
    stdio::each(|f| {
        if !f.tmpfname.is_null() {
            stdio::close(f);
            n += 1;
        }
    });
    n
}
