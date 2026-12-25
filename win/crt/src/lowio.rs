//! File descriptors (`_open`, `_read`, `_write`, ...): small integers for
//! Win32 handles, with a text mode that turns "\r\n" into "\n" on input and
//! "\n" into "\r\n" on output.

use crate::misc::invalid;
use crate::state::{self, EBADF, EINVAL, EMFILE, set_errno};
use crate::sys::{self, Lock};

pub const MAX_FDS: usize = 2048;

// Per-descriptor flags (the Microsoft runtimes' values).
pub const FOPEN: u8 = 0x01;
pub const FEOFLAG: u8 = 0x02;
pub const FCRLF: u8 = 0x04;
pub const FPIPE: u8 = 0x08;
pub const FNOINHERIT: u8 = 0x10;
pub const FAPPEND: u8 = 0x20;
pub const FDEV: u8 = 0x40;
pub const FTEXT: u8 = 0x80;

// _open flags.
pub const O_RDONLY: i32 = 0x0000;
pub const O_WRONLY: i32 = 0x0001;
pub const O_RDWR: i32 = 0x0002;
pub const O_APPEND: i32 = 0x0008;
pub const O_RANDOM: i32 = 0x0010;
pub const O_SEQUENTIAL: i32 = 0x0020;
pub const O_TEMPORARY: i32 = 0x0040;
pub const O_NOINHERIT: i32 = 0x0080;
pub const O_CREAT: i32 = 0x0100;
pub const O_TRUNC: i32 = 0x0200;
pub const O_EXCL: i32 = 0x0400;
pub const O_SHORT_LIVED: i32 = 0x1000;
pub const O_TEXT: i32 = 0x4000;
pub const O_BINARY: i32 = 0x8000;

// _sopen sharing.
pub const SH_DENYRW: i32 = 0x10;
pub const SH_DENYWR: i32 = 0x20;
pub const SH_DENYRD: i32 = 0x30;
pub const SH_DENYNO: i32 = 0x40;
/// `_SH_SECURE`: others may read what is only read here.
pub const SH_SECURE: i32 = 0x80;

pub const S_IWRITE: i32 = 0x0080;

#[derive(Clone, Copy)]
struct Fd {
    handle: usize,
    flags: u8,
    /// A byte read ahead after a CR from a pipe or device, which cannot
    /// seek back (the runtimes' `_pipech`): the next read starts with it.
    ahead: Option<u8>,
}

struct Table(core::cell::UnsafeCell<[Fd; MAX_FDS]>);
// SAFETY: guarded by LOCK.
unsafe impl Sync for Table {}

static TABLE: Table = Table(core::cell::UnsafeCell::new([Fd { handle: 0, flags: 0, ahead: None }; MAX_FDS]));
static LOCK: Lock = Lock::new();

fn with<R>(f: impl FnOnce(&mut [Fd; MAX_FDS]) -> R) -> R {
    // SAFETY: serialised by LOCK.
    LOCK.with(|| f(unsafe { &mut *TABLE.0.get() }))
}

fn kind_flags(h: usize) -> u8 {
    // SAFETY: plain call.
    match unsafe { sys::GetFileType(h) } {
        sys::FILE_TYPE_CHAR => FDEV,
        sys::FILE_TYPE_PIPE => FPIPE,
        _ => 0,
    }
}

/// Descriptors 0-2 from the standard handles.
pub fn init() {
    with(|t| {
        for (fd, which) in [sys::STD_INPUT_HANDLE, sys::STD_OUTPUT_HANDLE, sys::STD_ERROR_HANDLE].into_iter().enumerate() {
            // SAFETY: plain call.
            let h = unsafe { sys::GetStdHandle(which) };
            // A missing standard handle still occupies its descriptor.
            let valid = h != 0 && h != sys::INVALID_HANDLE_VALUE;
            t[fd] = Fd { handle: if valid { h } else { usize::MAX - 1 }, flags: FOPEN | FTEXT | if valid { kind_flags(h) } else { FDEV }, ahead: None };
        }
    });
}

fn get(fd: i32) -> Option<Fd> {
    let i = usize::try_from(fd).ok().filter(|&i| i < MAX_FDS)?;
    with(|t| Some(t[i]).filter(|f| f.flags & FOPEN != 0))
}

/// The handle of an open descriptor (EBADF otherwise).
pub fn handle(fd: i32) -> Result<usize, i32> {
    get(fd).map(|f| f.handle).ok_or(EBADF)
}

pub fn flags(fd: i32) -> u8 {
    get(fd).map_or(0, |f| f.flags)
}

pub fn is_text(fd: i32) -> bool {
    flags(fd) & FTEXT != 0
}

fn update(fd: i32, f: impl FnOnce(&mut Fd)) {
    if let Ok(i) = usize::try_from(fd) {
        if i < MAX_FDS {
            with(|t| f(&mut t[i]));
        }
    }
}

/// A new descriptor for `handle`: the first free one.
pub fn insert(handle: usize, flags: u8) -> Result<i32, i32> {
    let fd = with(|t| -> Result<i32, i32> {
        let i = t.iter().position(|f| f.flags & FOPEN == 0).ok_or(EMFILE)?;
        t[i].flags = FOPEN;
        Ok(i as i32)
    })?;
    place(fd, handle, flags);
    Ok(fd)
}

/// Puts a handle into descriptor `fd`. The standard descriptors of a
/// console program are its standard handles too, so that the programs it
/// starts write where `freopen` or `_dup2` sent the output (measured: in
/// msvcrt.dll of every program).
pub fn place(fd: i32, handle: usize, flags: u8) {
    update(fd, |f| *f = Fd { handle, flags: flags | FOPEN, ahead: None });
    announce(fd, handle);
}

fn announce(fd: i32, handle: usize) {
    /// `_crt_console_app`
    const CONSOLE: i32 = 1;
    let which = match fd {
        0 => sys::STD_INPUT_HANDLE,
        1 => sys::STD_OUTPUT_HANDLE,
        2 => sys::STD_ERROR_HANDLE,
        _ => return,
    };
    if !state::ucrt() || crate::startup::_query_app_type() == CONSOLE {
        // SAFETY: plain call.
        unsafe { sys::SetStdHandle(which, handle) };
    }
}

/// A bad descriptor or argument is an invalid parameter.
fn fail(e: i32) -> i32 {
    invalid(e);
    -1
}

/// `_open` with a UTF-16 name.
pub fn open(name: &[u16], oflag: i32, pmode: i32) -> Result<i32, i32> {
    sopen(name, oflag, SH_DENYNO, pmode)
}

/// `_sopen` with a UTF-16 name.
pub fn sopen(name: &[u16], oflag: i32, sharing: i32, pmode: i32) -> Result<i32, i32> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const DELETE: u32 = 0x0001_0000;
    let mut access = match oflag & 3 {
        O_RDONLY => GENERIC_READ,
        O_WRONLY => GENERIC_WRITE,
        O_RDWR => GENERIC_READ | GENERIC_WRITE,
        _ => return Err(invalid(EINVAL)),
    };
    // FILE_SHARE_READ, FILE_SHARE_WRITE
    let mut share = match sharing {
        SH_DENYRW => 0,
        SH_DENYWR => 1,
        SH_DENYRD => 2,
        SH_DENYNO => 3,
        SH_SECURE => u32::from(access == GENERIC_READ),
        _ => return Err(invalid(EINVAL)),
    };
    let disposition = match oflag & (O_CREAT | O_EXCL | O_TRUNC) {
        0 | O_EXCL => 3,                         // OPEN_EXISTING
        O_CREAT => 4,                            // OPEN_ALWAYS
        x if x == O_CREAT | O_EXCL || x == O_CREAT | O_EXCL | O_TRUNC => 1, // CREATE_NEW
        x if x == O_CREAT | O_TRUNC => 2,       // CREATE_ALWAYS
        x if x == O_TRUNC || x == O_TRUNC | O_EXCL => 5, // TRUNCATE_EXISTING
        _ => return Err(invalid(EINVAL)),
    };
    let pmode = pmode & !crate::fdops::umask();
    let mut attributes = if oflag & O_CREAT != 0 && pmode & S_IWRITE == 0 { 0x1 } else { 0x80 };
    if oflag & O_TEMPORARY != 0 {
        attributes |= 0x0400_0000; // FILE_FLAG_DELETE_ON_CLOSE
        access |= DELETE;
        share |= 4; // FILE_SHARE_DELETE
    }
    if oflag & O_SHORT_LIVED != 0 {
        attributes |= 0x100; // FILE_ATTRIBUTE_TEMPORARY
    }
    if oflag & O_RANDOM != 0 {
        attributes |= 0x1000_0000;
    } else if oflag & O_SEQUENTIAL != 0 {
        attributes |= 0x0800_0000;
    }
    let mut z = name.to_vec();
    if z.last() != Some(&0) {
        z.push(0);
    }
    let sa = sys::SecurityAttributes::new(oflag & O_NOINHERIT == 0);
    // SAFETY: a NUL-terminated name and our structure.
    let h = unsafe { sys::CreateFileW(z.as_ptr(), access, share, &sa, disposition, attributes, 0) };
    if h == sys::INVALID_HANDLE_VALUE {
        state::set_last_error();
        return Err(state::thread().errno);
    }
    let mut flags = kind_flags(h);
    if oflag & O_APPEND != 0 {
        flags |= FAPPEND;
    }
    if oflag & O_NOINHERIT != 0 {
        flags |= FNOINHERIT;
    }
    let text = oflag & O_BINARY == 0 && (oflag & O_TEXT != 0 || crate::misc::fmode() & O_BINARY == 0);
    if text {
        flags |= FTEXT;
        if oflag & 3 == O_RDWR && flags & (FDEV | FPIPE) == 0 {
            strip_ctrl_z(h);
        }
    }
    insert(h, flags).inspect_err(|_| {
        // SAFETY: our handle.
        unsafe { sys::CloseHandle(h) };
    })
}

/// A disk file opened for reading and writing in text mode loses a final
/// Ctrl+Z (so that what is appended is not hidden behind it), as both
/// Microsoft runtimes do when they open it. The position ends at the start.
/// An empty file leaves EINVAL in errno, as there is no last byte to go to.
fn strip_ctrl_z(h: usize) {
    let mut last = 0i64;
    // SAFETY: plain calls on our own handle and buffers.
    unsafe {
        if sys::SetFilePointerEx(h, -1, &mut last, 2) != 0 {
            let (mut c, mut got) = (0u8, 0u32);
            if sys::ReadFile(h, &mut c, 1, &mut got, 0) != 0 && got == 1 && c == 0x1A {
                sys::SetFilePointerEx(h, last, core::ptr::null_mut(), 0);
                sys::SetEndOfFile(h);
            }
        } else {
            state::set_last_error();
        }
        sys::SetFilePointerEx(h, 0, core::ptr::null_mut(), 0);
    }
}

pub fn close(fd: i32) -> i32 {
    let Some(f) = get(fd) else { return fail(EBADF) };
    update(fd, |e| e.flags = 0);
    announce(fd, 0);
    // SAFETY: the descriptor's handle.
    if f.handle < usize::MAX - 1 && unsafe { sys::CloseHandle(f.handle) } == 0 {
        state::set_last_error();
        return -1;
    }
    0
}

/// Raw bytes: no translation. Returns the count, 0 at the end, or -1.
pub fn read_raw(fd: i32, buf: &mut [u8]) -> i32 {
    let Some(f) = get(fd) else { return fail(EBADF) };
    if buf.is_empty() || f.flags & FEOFLAG != 0 {
        return 0;
    }
    // The byte read ahead comes first; the rest is read as usual (and may
    // wait for data), as the Microsoft runtimes do.
    let mut have = 0usize;
    if let Some(b) = f.ahead {
        buf[0] = b;
        have = 1;
        update(fd, |e| e.ahead = None);
        if buf.len() == 1 {
            return 1;
        }
    }
    let mut got = 0u32;
    let n = (buf.len() - have).min(i32::MAX as usize - 1) as u32;
    // SAFETY: a valid buffer.
    if unsafe { sys::ReadFile(f.handle, buf[have..].as_mut_ptr(), n, &mut got, 0) } == 0 {
        // SAFETY: plain call.
        let e = unsafe { sys::GetLastError() };
        // A closed pipe is the end of the data.
        if e == 109 {
            return have as i32;
        }
        access_error(e);
        return -1;
    }
    (have + got as usize) as i32
}

/// errno for a failed ReadFile/WriteFile: ERROR_ACCESS_DENIED (the wrong
/// direction for the descriptor) is EBADF in both runtimes, not EACCES.
fn access_error(e: u32) {
    state::set_win32_error(e);
    if e == 5 {
        set_errno(EBADF);
    }
}

/// Raw bytes out, all of them unless an error stops it. Returns the count
/// written, or -1 if nothing could be.
pub fn write_raw(fd: i32, data: &[u8]) -> i32 {
    let Some(f) = get(fd) else { return fail(EBADF) };
    if f.flags & FAPPEND != 0 {
        // SAFETY: plain call.
        unsafe { sys::SetFilePointerEx(f.handle, 0, core::ptr::null_mut(), 2) };
    }
    let mut done = 0usize;
    while done < data.len() {
        let n = (data.len() - done).min(1 << 30) as u32;
        let mut wrote = 0u32;
        // SAFETY: a valid buffer.
        if unsafe { sys::WriteFile(f.handle, data[done..].as_ptr(), n, &mut wrote, 0) } == 0 {
            if done == 0 {
                // SAFETY: plain call.
                access_error(unsafe { sys::GetLastError() });
                return -1;
            }
            break;
        }
        if wrote == 0 {
            break;
        }
        done += wrote as usize;
    }
    if done == 0 && !data.is_empty() {
        // Nothing written without an error: the disk is full.
        set_errno(state::ENOSPC);
        state::thread().doserrno = 0;
        return -1;
    }
    done as i32
}

/// `_read`: in text mode "\r\n" becomes "\n" and Ctrl+Z ends a file.
pub fn read(fd: i32, buf: &mut [u8]) -> i32 {
    let mut raw = 0;
    read_counted(fd, buf, &mut raw)
}

/// [`read`], also giving how many bytes were taken from the file (more
/// than returned when "\r\n" pairs were joined).
pub fn read_counted(fd: i32, buf: &mut [u8], raw: &mut i32) -> i32 {
    *raw = 0;
    let fl = flags(fd);
    if fl & FOPEN == 0 {
        return fail(EBADF);
    }
    let n = read_raw(fd, buf);
    *raw = n.max(0);
    if n <= 0 || fl & FTEXT == 0 {
        return n;
    }
    let len = n as usize;
    let (mut i, mut o) = (0, 0);
    while i < len {
        let c = buf[i];
        if c == 0x1A && fl & FDEV == 0 {
            // Ctrl+Z: the rest is not data. Leave the file there.
            let back = (len - i) as i64;
            let _ = lseek(fd, -back, 1);
            *raw -= back as i32;
            update(fd, |e| e.flags |= FEOFLAG);
            break;
        }
        if c == b'\r' {
            if i + 1 < len {
                if buf[i + 1] == b'\n' {
                    i += 1;
                    buf[o] = b'\n';
                } else {
                    buf[o] = b'\r';
                }
            } else {
                // A '\r' at the end: look at the next byte.
                let mut peek = [0u8; 1];
                if read_raw(fd, &mut peek) == 1 {
                    if peek[0] == b'\n' {
                        buf[o] = b'\n';
                        *raw += 1;
                    } else {
                        buf[o] = b'\r';
                        if fl & (FDEV | FPIPE) == 0 {
                            let _ = lseek(fd, -1, 1);
                        } else {
                            // No seeking back: keep the byte for the next read.
                            update(fd, |e| e.ahead = Some(peek[0]));
                        }
                    }
                } else {
                    buf[o] = b'\r';
                }
            }
        } else {
            buf[o] = c;
        }
        i += 1;
        o += 1;
    }
    o as i32
}

/// `_write`: in text mode each "\n" goes out as "\r\n". Returns the number
/// of the caller's bytes written.
pub fn write(fd: i32, data: &[u8]) -> i32 {
    let fl = flags(fd);
    if fl & FOPEN == 0 {
        return fail(EBADF);
    }
    if fl & FTEXT == 0 {
        return write_raw(fd, data);
    }
    let mut out = [0u8; 1024];
    let (mut used, mut o) = (0usize, 0usize);
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\n' {
            out[o] = b'\r';
            o += 1;
        }
        out[o] = data[i];
        o += 1;
        i += 1;
        if o >= out.len() - 1 || i == data.len() {
            let w = write_raw(fd, &out[..o]);
            if w < 0 {
                return if used == 0 { -1 } else { used as i32 };
            }
            if (w as usize) < o {
                // Partial write: count the caller's bytes that made it.
                let mut k = 0;
                let mut src = used;
                while k < w as usize {
                    k += if data[src] == b'\n' { 2 } else { 1 };
                    src += 1;
                }
                return src as i32;
            }
            used = i;
            o = 0;
        }
    }
    used as i32
}

/// `_lseeki64`.
pub fn lseek(fd: i32, offset: i64, origin: i32) -> i64 {
    let Some(f) = get(fd) else { return fail(EBADF).into() };
    if !(0..=2).contains(&origin) {
        set_errno(EINVAL);
        return -1;
    }
    let mut pos = 0i64;
    // SAFETY: plain call.
    if unsafe { sys::SetFilePointerEx(f.handle, offset, &mut pos, origin as u32) } == 0 {
        state::set_last_error();
        return -1;
    }
    update(fd, |e| e.flags &= !FEOFLAG);
    pos
}

/// `_setmode`: returns the previous mode.
pub fn setmode(fd: i32, mode: i32) -> i32 {
    let Some(f) = get(fd) else { return fail(EBADF) };
    let old = if f.flags & FTEXT != 0 { O_TEXT } else { O_BINARY };
    match mode {
        O_TEXT => update(fd, |e| e.flags |= FTEXT),
        O_BINARY => update(fd, |e| e.flags &= !FTEXT),
        // The UCRT's Unicode modes (_O_WTEXT, _O_U16TEXT, _O_U8TEXT) are
        // treated as text.
        0x10000 | 0x20000 | 0x40000 => update(fd, |e| e.flags |= FTEXT),
        _ => return fail(EINVAL),
    }
    old
}

pub fn isatty(fd: i32) -> bool {
    flags(fd) & FDEV != 0
}

// ------------------------------------------------------ the C functions ----

/// The descriptor, or -1 with errno `e`.
fn result(r: Result<i32, i32>) -> i32 {
    r.unwrap_or_else(|e| {
        set_errno(e);
        -1
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _open(name: *const u8, oflag: i32, pmode: i32) -> i32 {
    if name.is_null() {
        return fail(EINVAL);
    }
    // SAFETY: the caller's string. (The mode is the optional third argument;
    // on x64 it arrives in a register whether given or not.)
    result(open(&unsafe { sys::ansi_to_wide(name) }, oflag, pmode))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wopen(name: *const u16, oflag: i32, pmode: i32) -> i32 {
    if name.is_null() {
        return fail(EINVAL);
    }
    let mut n = 0;
    // SAFETY: the caller's string.
    while unsafe { *name.add(n) } != 0 {
        n += 1;
    }
    // SAFETY: as above, with its terminator.
    result(open(unsafe { core::slice::from_raw_parts(name, n + 1) }, oflag, pmode))
}

#[unsafe(no_mangle)]
pub extern "C" fn _close(fd: i32) -> i32 {
    close(fd)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _read(fd: i32, buf: *mut u8, n: u32) -> i32 {
    // More than i32::MAX could not be told from an error.
    if (buf.is_null() && n != 0) || n > i32::MAX as u32 {
        return fail(EINVAL);
    }
    // SAFETY: the caller's buffer of n bytes.
    read(fd, unsafe { core::slice::from_raw_parts_mut(buf, n as usize) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _write(fd: i32, buf: *const u8, n: u32) -> i32 {
    if buf.is_null() && n != 0 {
        return fail(EINVAL);
    }
    // SAFETY: the caller's buffer of n bytes.
    write(fd, unsafe { core::slice::from_raw_parts(buf, n as usize) })
}

#[unsafe(no_mangle)]
pub extern "C" fn _lseek(fd: i32, offset: i32, origin: i32) -> i32 {
    let here = if state::ucrt() { lseek(fd, 0, 1) } else { 0 };
    if here < 0 {
        return -1;
    }
    let p = lseek(fd, i64::from(offset), origin);
    if p > i64::from(i32::MAX) && state::ucrt() {
        // The UCRT goes back; msvcrt.dll gives the lower half.
        lseek(fd, here, 0);
        set_errno(EINVAL);
        return -1;
    }
    p as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn _lseeki64(fd: i32, offset: i64, origin: i32) -> i64 {
    lseek(fd, offset, origin)
}

#[unsafe(no_mangle)]
pub extern "C" fn _tell(fd: i32) -> i32 {
    _lseek(fd, 0, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _telli64(fd: i32) -> i64 {
    lseek(fd, 0, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn _isatty(fd: i32) -> i32 {
    if handle(fd).is_err() {
        invalid(EBADF);
    }
    (flags(fd) & FDEV).into()
}

#[unsafe(no_mangle)]
pub extern "C" fn _setmode(fd: i32, mode: i32) -> i32 {
    setmode(fd, mode)
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_osfhandle(fd: i32) -> isize {
    match handle(fd) {
        Ok(h) => h as isize,
        Err(e) => fail(e) as isize,
    }
}

/// A descriptor for an existing handle; `flags` may hold _O_APPEND,
/// _O_RDONLY, _O_TEXT and _O_NOINHERIT.
#[unsafe(no_mangle)]
pub extern "C" fn _open_osfhandle(h: isize, flags: i32) -> i32 {
    let mut f = kind_flags(h as usize);
    if flags & O_APPEND != 0 {
        f |= FAPPEND;
    }
    if flags & O_TEXT != 0 {
        f |= FTEXT;
    }
    if flags & O_NOINHERIT != 0 {
        f |= FNOINHERIT;
    }
    result(insert(h as usize, f))
}

#[unsafe(no_mangle)]
pub extern "C" fn _commit(fd: i32) -> i32 {
    match handle(fd) {
        // SAFETY: plain call.
        Ok(h) if unsafe { sys::FlushFileBuffers(h) } != 0 => 0,
        Ok(_) => {
            state::set_last_error();
            -1
        }
        Err(e) => fail(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _eof(fd: i32) -> i32 {
    let here = lseek(fd, 0, 1);
    if here < 0 {
        return -1;
    }
    let end = lseek(fd, 0, 2);
    lseek(fd, here, 0);
    i32::from(here == end)
}
