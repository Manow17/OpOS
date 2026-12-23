//! Buffered streams (`FILE`).
//!
//! The FILE layout is msvcrt's public `_iobuf`, because programs built
//! against msvcrt see it: `stdout` is `&__iob_func()[1]` (48-byte entries),
//! older `getc`/`putc` macros work on `_ptr` and `_cnt` directly, and
//! MinGW's runtime locks a stream outside `_iob` through the critical
//! section that follows it in memory (msvcrt's `_FILEX`). The same layout
//! serves the UCRT, where FILE is opaque.
//!
//! Buffers hold what the program reads and writes; text-mode translation
//! happens below, in [`crate::lowio`], and `ftell` accounts for it.
//!
//! `stdout` and `stderr` are unbuffered when they are a console and fully
//! buffered (4 KiB) otherwise, as in both Microsoft runtimes.

use crate::lowio;
use crate::state::{self, EBADF, EINVAL, set_errno};
use crate::sys::{self, CriticalSection, Lock};

pub const EOF: i32 = -1;
/// The runtimes' internal buffer size.
pub const BUFFER: i32 = 4096;

// _flag bits (msvcrt's values).
pub const IOREAD: i32 = 0x0001;
pub const IOWRT: i32 = 0x0002;
pub const IONBF: i32 = 0x0004;
pub const IOMYBUF: i32 = 0x0008;
pub const IOEOF: i32 = 0x0010;
pub const IOERR: i32 = 0x0020;
pub const IOSTRG: i32 = 0x0040;
pub const IORW: i32 = 0x0080;
pub const IOYOURBUF: i32 = 0x0100;
pub const IOSETVBUF: i32 = 0x0400;
pub const IOCOMMIT: i32 = 0x4000;
pub const IOLOCKED: i32 = 0x8000;

// setvbuf modes.
pub const IOFBF: i32 = 0x0000;
pub const IOLBF: i32 = 0x0040;

/// msvcrt's `_iobuf`.
#[repr(C)]
pub struct File {
    pub ptr: *mut u8,
    pub cnt: i32,
    pub base: *mut u8,
    pub flag: i32,
    pub file: i32,
    pub charbuf: i32,
    pub bufsiz: i32,
    pub tmpfname: *mut u8,
}

impl File {
    const EMPTY: File = File { ptr: core::ptr::null_mut(), cnt: 0, base: core::ptr::null_mut(), flag: 0, file: -1, charbuf: 0, bufsiz: 0, tmpfname: core::ptr::null_mut() };
}

/// A stream outside `_iob`: msvcrt's `_FILEX` (the FILE, then its lock),
/// then what OpOS keeps for it.
#[repr(C)]
struct FileX {
    file: File,
    lock: CriticalSection,
    raw_fill: i32,
}

pub const IOB_ENTRIES: usize = 20;
pub const MAX_STREAMS: usize = 512;

/// stdin, stdout, stderr and the first 17 streams `fopen` hands out.
#[unsafe(no_mangle)]
pub static mut _iob: [File; IOB_ENTRIES] = [const { File::EMPTY }; IOB_ENTRIES];
/// For each `_iob` entry: bytes the last refill took from the file.
static mut IOB_RAW: [i32; IOB_ENTRIES] = [0; IOB_ENTRIES];
/// Streams beyond `_iob`.
static mut EXTRA: [*mut FileX; MAX_STREAMS - IOB_ENTRIES] = [core::ptr::null_mut(); MAX_STREAMS - IOB_ENTRIES];

/// msvcrt's lock table (`_lock(n)`): 16 runtime locks, then one per `_iob`
/// entry.
pub const LOCK_COUNT: usize = 16 + IOB_ENTRIES;
pub static LOCKS: [Lock; LOCK_COUNT] = [const { Lock::new() }; LOCK_COUNT];
pub const IOB_SCAN_LOCK: usize = 1;
pub const ENV_LOCK: usize = 7;
pub const EXIT_LOCK: usize = 8;
const STREAM_LOCKS: usize = 16;

pub fn init() {
    // SAFETY: process attach, one thread.
    unsafe {
        let iob = &mut *core::ptr::addr_of_mut!(_iob);
        iob[0].flag = IOREAD;
        iob[0].file = 0;
        iob[1].flag = IOWRT;
        iob[1].file = 1;
        iob[2].flag = IOWRT;
        iob[2].file = 2;
    }
}

pub fn stream(i: usize) -> *mut File {
    // SAFETY: an element of the static array.
    unsafe { core::ptr::addr_of_mut!(_iob[i]) }
}

fn iob_index(f: *const File) -> Option<usize> {
    let base = stream(0) as usize;
    let a = f as usize;
    (a >= base && a < base + IOB_ENTRIES * size_of::<File>() && (a - base) % size_of::<File>() == 0).then(|| (a - base) / size_of::<File>())
}

/// # Safety
/// `f` is a stream of this runtime.
pub unsafe fn lock(f: *mut File) {
    match iob_index(f) {
        Some(i) => LOCKS[STREAM_LOCKS + i].enter(),
        // SAFETY: streams outside _iob are FileX.
        None => unsafe { sys::EnterCriticalSection(&raw mut (*(f as *mut FileX)).lock) },
    }
}

/// Locks `f` unless another thread holds it.
///
/// # Safety
/// `f` is a stream of this runtime.
unsafe fn try_lock(f: *mut File) -> bool {
    match iob_index(f) {
        Some(i) => LOCKS[STREAM_LOCKS + i].try_enter(),
        // SAFETY: streams outside _iob are FileX.
        None => unsafe { sys::TryEnterCriticalSection(&raw mut (*(f as *mut FileX)).lock) != 0 },
    }
}

/// # Safety
/// `f` is a stream of this runtime, locked by this thread.
pub unsafe fn unlock(f: *mut File) {
    match iob_index(f) {
        Some(i) => LOCKS[STREAM_LOCKS + i].leave(),
        // SAFETY: as above.
        None => unsafe { sys::LeaveCriticalSection(&raw mut (*(f as *mut FileX)).lock) },
    }
}

/// Runs `op` on the locked stream.
///
/// # Safety
/// `f` is null or a stream of this runtime.
pub unsafe fn with<R>(f: *mut File, fail: R, op: impl FnOnce(&mut File) -> R) -> R {
    if f.is_null() {
        set_errno(EINVAL);
        return fail;
    }
    // SAFETY: the caller's contract.
    unsafe {
        lock(f);
        let r = op(&mut *f);
        unlock(f);
        r
    }
}

fn raw_fill(f: &mut File) -> &mut i32 {
    match iob_index(f) {
        // SAFETY: the entry's slot; the stream is locked.
        Some(i) => unsafe { &mut (*core::ptr::addr_of_mut!(IOB_RAW))[i] },
        // SAFETY: streams outside _iob are FileX.
        None => unsafe { &mut (*(f as *mut File as *mut FileX)).raw_fill },
    }
}

fn in_use(f: &File) -> bool {
    f.flag & (IOREAD | IOWRT | IORW) != 0
}

fn has_buf(f: &File) -> bool {
    f.flag & (IOMYBUF | IONBF | IOYOURBUF) != 0
}

/// Gives `f` a buffer, except that console stdout and stderr stay
/// unbuffered for output.
fn get_buf(f: &mut File, for_write: bool) {
    let i = iob_index(f);
    // stdout gets no buffer on a terminal; stderr never gets one (both
    // runtimes write it through even into a file, so nothing of it is lost
    // if the process ends abruptly; measured).
    if for_write && ((i == Some(1) && lowio::isatty(f.file)) || i == Some(2)) {
        return;
    }
    let p = crate::heap::alloc(BUFFER as usize, false);
    if p.is_null() {
        f.base = (&raw mut f.charbuf).cast();
        f.bufsiz = 2;
        f.flag |= IONBF;
    } else {
        f.base = p;
        f.bufsiz = BUFFER;
        f.flag |= IOMYBUF;
    }
    f.ptr = f.base;
    f.cnt = 0;
    *raw_fill(f) = 0;
}

// ------------------------------------------------------------ reading ----

/// Refills the read buffer; false at the end of the data or on an error.
fn fill(f: &mut File) -> bool {
    if !in_use(f) || f.flag & IOSTRG != 0 {
        return false;
    }
    if f.flag & IOWRT != 0 {
        f.flag |= IOERR;
        return false;
    }
    f.flag |= IOREAD;
    if !has_buf(f) {
        get_buf(f, false);
    }
    let size = if f.flag & IONBF != 0 { 1 } else { f.bufsiz as usize };
    // SAFETY: the buffer has `size` bytes.
    let buf = unsafe { core::slice::from_raw_parts_mut(f.base, size) };
    let mut raw = 0;
    let n = lowio::read_counted(f.file, buf, &mut raw);
    *raw_fill(f) = raw;
    f.ptr = f.base;
    if n <= 0 {
        f.cnt = 0;
        f.flag |= if n == 0 { IOEOF } else { IOERR };
        return false;
    }
    f.cnt = n;
    true
}

/// The next byte, or EOF.
pub fn getc(f: &mut File) -> i32 {
    if f.cnt <= 0 && !fill(f) {
        return EOF;
    }
    f.cnt -= 1;
    // SAFETY: cnt counted a byte at ptr.
    unsafe {
        let c = *f.ptr;
        f.ptr = f.ptr.add(1);
        i32::from(c)
    }
}

/// Up to `out.len()` bytes; returns how many were read.
pub fn read(f: &mut File, out: &mut [u8]) -> usize {
    let mut done = 0;
    while done < out.len() {
        if f.cnt > 0 {
            let k = (f.cnt as usize).min(out.len() - done);
            // SAFETY: the buffer holds `cnt` bytes at ptr.
            unsafe {
                core::ptr::copy_nonoverlapping(f.ptr, out[done..].as_mut_ptr(), k);
                f.ptr = f.ptr.add(k);
            }
            f.cnt -= k as i32;
            done += k;
            continue;
        }
        if !fill(f) {
            break;
        }
    }
    done
}

pub fn ungetc(c: i32, f: &mut File) -> i32 {
    if c == EOF || !(f.flag & IOREAD != 0 || (f.flag & IORW != 0 && f.flag & IOWRT == 0)) {
        return EOF;
    }
    if f.base.is_null() {
        get_buf(f, false);
    }
    if f.ptr == f.base {
        if f.cnt != 0 {
            return EOF;
        }
        // SAFETY: the buffer has at least two bytes.
        f.ptr = unsafe { f.ptr.add(1) };
    }
    // SAFETY: ptr is above base.
    unsafe {
        f.ptr = f.ptr.sub(1);
        if f.flag & IOSTRG != 0 {
            if *f.ptr != c as u8 {
                f.ptr = f.ptr.add(1);
                return EOF;
            }
        } else {
            *f.ptr = c as u8;
        }
    }
    f.cnt += 1;
    f.flag &= !IOEOF;
    f.flag |= IOREAD;
    c & 0xFF
}

// ------------------------------------------------------------ writing ----

/// Makes `f` ready for output; false if it cannot be written.
fn writable(f: &mut File) -> bool {
    if !in_use(f) || f.flag & IOSTRG != 0 {
        set_errno(EBADF);
        f.flag |= IOERR;
        return false;
    }
    if f.flag & IOWRT == 0 {
        if f.flag & IORW == 0 {
            // Opened for reading only (both runtimes: EBADF).
            set_errno(EBADF);
            f.flag |= IOERR;
            return false;
        }
        if f.flag & IOREAD != 0 {
            // Read to write needs a seek in between, unless at the end.
            f.cnt = 0;
            if f.flag & IOEOF == 0 {
                f.flag |= IOERR;
                return false;
            }
            f.ptr = f.base;
            f.flag &= !IOREAD;
        }
        f.flag |= IOWRT;
        f.flag &= !IOEOF;
        f.cnt = 0;
        f.ptr = f.base;
    }
    if !has_buf(f) {
        get_buf(f, true);
    }
    true
}

/// What the UCRT's formatted output checks first: None if `f` can be
/// written, else whether it is closed (else it is opened for reading).
pub fn ucrt_cannot_write(f: &File) -> Option<bool> {
    if !in_use(f) {
        return Some(true);
    }
    (f.flag & (IOWRT | IORW) == 0).then_some(false)
}

/// Marks a stream's error (a formatted write the UCRT refuses).
pub fn set_error(f: &mut File) {
    f.flag |= IOERR;
}

/// Writes out what the buffer holds.
fn drain(f: &mut File) -> bool {
    if f.base.is_null() || f.flag & IOWRT == 0 {
        return true;
    }
    let n = (f.ptr as usize - f.base as usize) as i32;
    f.ptr = f.base;
    f.cnt = 0;
    if n > 0 {
        // SAFETY: the buffer's first n bytes.
        let data = unsafe { core::slice::from_raw_parts(f.base, n as usize) };
        if lowio::write(f.file, data) != n {
            f.flag |= IOERR;
            return false;
        }
    }
    true
}

/// Writes `data`; returns how many bytes were accepted.
pub fn write(f: &mut File, data: &[u8]) -> usize {
    if data.is_empty() || !writable(f) {
        return 0;
    }
    if !has_buf(f) || f.flag & IONBF != 0 {
        let n = lowio::write(f.file, data);
        if n < 0 {
            f.flag |= IOERR;
            return 0;
        }
        if (n as usize) < data.len() {
            f.flag |= IOERR;
        }
        return n as usize;
    }
    let mut done = 0;
    while done < data.len() {
        if f.cnt <= 0 {
            if !drain(f) {
                return done;
            }
            // Large writes skip the buffer.
            let rest = data.len() - done;
            if rest >= f.bufsiz as usize {
                let k = rest - rest % f.bufsiz as usize;
                let n = lowio::write(f.file, &data[done..done + k]);
                if n < 0 || (n as usize) < k {
                    f.flag |= IOERR;
                    return done + n.max(0) as usize;
                }
                done += k;
                continue;
            }
            f.cnt = f.bufsiz;
        }
        let k = (f.cnt as usize).min(data.len() - done);
        // SAFETY: the buffer has `cnt` free bytes at ptr.
        unsafe {
            core::ptr::copy_nonoverlapping(data[done..].as_ptr(), f.ptr, k);
            f.ptr = f.ptr.add(k);
        }
        f.cnt -= k as i32;
        done += k;
    }
    done
}

pub fn putc(c: i32, f: &mut File) -> i32 {
    if write(f, &[c as u8]) == 1 { c & 0xFF } else { EOF }
}

/// `fflush` of one stream.
pub fn flush(f: &mut File) -> i32 {
    if !in_use(f) {
        return 0;
    }
    let mut r = 0;
    if f.flag & IOWRT != 0 {
        if !drain(f) {
            r = EOF;
        } else if f.flag & IORW != 0 {
            f.flag &= !IOWRT;
        }
    } else if f.flag & IOREAD != 0 && !state::ucrt() {
        // msvcrt discards unread input.
        f.ptr = f.base;
        f.cnt = 0;
        *raw_fill(f) = 0;
    }
    if r == 0 && f.flag & IOCOMMIT != 0 {
        if let Ok(h) = lowio::handle(f.file) {
            // SAFETY: plain call.
            unsafe { sys::FlushFileBuffers(h) };
        }
    }
    r
}

// ---------------------------------------------------------- positioning ----

fn newlines(p: *const u8, n: usize) -> usize {
    if p.is_null() {
        return 0;
    }
    // SAFETY: n bytes of the stream's buffer.
    unsafe { core::slice::from_raw_parts(p, n) }.iter().filter(|&&b| b == b'\n').count()
}

/// `ftell`: the file position the program sees.
pub fn tell(f: &mut File) -> i64 {
    let pos = lowio::lseek(f.file, 0, 1);
    if pos < 0 {
        return -1;
    }
    if !has_buf(f) || f.base.is_null() {
        return pos - i64::from(f.cnt.max(0));
    }
    let text = lowio::is_text(f.file);
    let used = f.ptr as usize - f.base as usize;
    if f.flag & IOWRT != 0 {
        let pending = used + if text { newlines(f.base, used) } else { 0 };
        // In append mode the buffered bytes go to the end of the file (as
        // both Microsoft runtimes count them).
        let base = if pending > 0 && lowio::flags(f.file) & lowio::FAPPEND != 0 { lowio::lseek(f.file, 0, 2) } else { pos };
        if base < 0 {
            return -1;
        }
        if base != pos {
            lowio::lseek(f.file, pos, 0);
        }
        return base + pending as i64;
    }
    if f.flag & IOREAD == 0 || (f.cnt <= 0 && used == 0) {
        return pos;
    }
    if *raw_fill(f) == 0 {
        // Nothing in the buffer came from the file: it holds what ungetc
        // pushed back into an empty buffer, one position each.
        return pos - i64::from(f.cnt.max(0));
    }
    let consumed_raw = used + if text { newlines(f.base, used) } else { 0 };
    let unread = i64::from(*raw_fill(f)) - consumed_raw as i64;
    pos - unread.max(0)
}

/// `fseek`.
pub fn seek(f: &mut File, offset: i64, origin: i32) -> i32 {
    if !in_use(f) || !(0..=2).contains(&origin) {
        set_errno(EINVAL);
        return -1;
    }
    let (mut offset, mut origin) = (offset, origin);
    if origin == 1 {
        let here = tell(f);
        if here < 0 {
            return -1;
        }
        offset += here;
        origin = 0;
    }
    if f.flag & IOWRT != 0 {
        drain(f);
    }
    f.ptr = f.base;
    f.cnt = 0;
    *raw_fill(f) = 0;
    if f.flag & IORW != 0 {
        f.flag &= !(IOWRT | IOREAD);
    } else if f.flag & IOREAD != 0 && f.flag & IOMYBUF != 0 && f.flag & IOSETVBUF == 0 {
        // A seeking reader gets a smaller buffer, as msvcrt does.
        f.bufsiz = 512;
    }
    if lowio::lseek(f.file, offset, origin) < 0 {
        return -1;
    }
    f.flag &= !IOEOF;
    0
}

// ------------------------------------------------------- opening, closing ----

/// A free stream (locked), or null with errno set.
fn new_stream() -> *mut File {
    // msvcrt.dll looks from the first slot, so a closed stdin, stdout or
    // stderr is taken again (measured); the UCRT starts after them.
    let first = if state::ucrt() { 3 } else { 0 };
    LOCKS[IOB_SCAN_LOCK].with(|| {
        for i in first..IOB_ENTRIES {
            let f = stream(i);
            // SAFETY: an _iob entry; the scan lock guards allocation.
            if !in_use(unsafe { &*f }) {
                // SAFETY: as above.
                unsafe {
                    lock(f);
                    // Another thread may have been opening it: it is in
                    // use once that thread lets go of the lock.
                    if in_use(&*f) {
                        unlock(f);
                        continue;
                    }
                    *f = File::EMPTY;
                    IOB_RAW[i] = 0;
                }
                return f;
            }
        }
        // SAFETY: the extra slots, guarded by the scan lock.
        let extra = unsafe { &mut *core::ptr::addr_of_mut!(EXTRA) };
        for slot in extra.iter_mut() {
            if slot.is_null() {
                let p = crate::heap::alloc(size_of::<FileX>(), true) as *mut FileX;
                if p.is_null() {
                    return core::ptr::null_mut();
                }
                // SAFETY: a fresh zeroed block.
                unsafe {
                    (*p).file = File::EMPTY;
                    sys::InitializeCriticalSection(&raw mut (*p).lock);
                }
                *slot = p;
            }
            // SAFETY: a live FileX.
            let f = unsafe { &raw mut (**slot).file };
            if !in_use(unsafe { &*f }) {
                // SAFETY: as above.
                unsafe {
                    lock(f);
                    if in_use(&*f) {
                        unlock(f);
                        continue;
                    }
                    *f = File::EMPTY;
                    (**slot).raw_fill = 0;
                }
                return f;
            }
        }
        set_errno(state::EMFILE);
        core::ptr::null_mut()
    })
}

/// Parses an fopen mode: (_open flags, stream flags, commit).
fn parse_mode(mode: &[u8]) -> Option<(i32, i32, bool)> {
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
    Some((oflag, sflag, commit))
}

/// `fopen`/`_wfopen` with a UTF-16 name.
pub fn open(name: &[u16], mode: &[u8]) -> *mut File {
    let Some((oflag, sflag, commit)) = parse_mode(mode) else {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    };
    if name.first().is_none_or(|&c| c == 0) {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    let f = new_stream();
    if f.is_null() {
        return f;
    }
    let r = match lowio::open(name, oflag, 0x180) {
        Ok(fd) => {
            // SAFETY: our locked, fresh stream.
            unsafe {
                (*f).file = fd;
                (*f).flag = sflag | if commit { IOCOMMIT } else { 0 };
            }
            f
        }
        Err(e) => {
            set_errno(e);
            core::ptr::null_mut()
        }
    };
    // SAFETY: locked by new_stream.
    unsafe { unlock(f) };
    r
}

/// A stream on an open descriptor (`_fdopen`).
pub fn fdopen(fd: i32, mode: &[u8]) -> *mut File {
    let Some((_, sflag, commit)) = parse_mode(mode) else {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    };
    if lowio::handle(fd).is_err() {
        set_errno(EBADF);
        return core::ptr::null_mut();
    }
    let f = new_stream();
    if !f.is_null() {
        // SAFETY: our locked, fresh stream.
        unsafe {
            (*f).file = fd;
            (*f).flag = sflag | if commit { IOCOMMIT } else { 0 };
            unlock(f);
        }
    }
    f
}

/// `fclose` of a locked stream.
pub fn close(f: &mut File) -> i32 {
    if !in_use(f) || f.flag & IOSTRG != 0 {
        set_errno(EINVAL);
        f.flag = 0;
        return EOF;
    }
    let mut r = flush(f);
    if lowio::close(f.file) < 0 {
        r = EOF;
    }
    if f.flag & IOMYBUF != 0 {
        // SAFETY: our buffer.
        unsafe { crate::heap::free(f.base) };
    }
    if !f.tmpfname.is_null() {
        // SAFETY: a NUL-terminated name we allocated.
        unsafe {
            let w = sys::ansi_to_wide(f.tmpfname);
            sys::DeleteFileW(w.as_ptr());
            crate::heap::free(f.tmpfname);
        }
    }
    let fd = f.file;
    *f = File::EMPTY;
    let _ = fd;
    r
}

/// Calls `op` on every stream in use, each locked.
pub fn each(op: impl FnMut(&mut File)) {
    each_locked(
        |f| {
            // SAFETY: a stream of this runtime.
            unsafe { lock(f) };
            true
        },
        op,
    );
}

/// Calls `op` on every stream in use that `take` locks (it says whether it
/// did).
fn each_locked(take: impl Fn(*mut File) -> bool, mut op: impl FnMut(&mut File)) {
    for i in 0..IOB_ENTRIES {
        let f = stream(i);
        // SAFETY: _iob entries.
        unsafe {
            if in_use(&*f) && take(f) {
                op(&mut *f);
                unlock(f);
            }
        }
    }
    // SAFETY: the extra slots only ever go from null to a live FileX.
    let extra = unsafe { &*core::ptr::addr_of!(EXTRA) };
    for &x in extra.iter() {
        if x.is_null() {
            break;
        }
        // SAFETY: a live FileX.
        unsafe {
            let f = &raw mut (*x).file;
            if in_use(&*f) && take(f) {
                op(&mut *f);
                unlock(f);
            }
        }
    }
}

/// Flushes every stream that no other thread holds: for the end of the
/// process, when the other threads are gone. One that was ended while it
/// used a stream holds it for good and may have left it half changed.
pub fn flush_free() {
    each_locked(
        // SAFETY: a stream of this runtime.
        |f| unsafe { try_lock(f) },
        |f| {
            if f.flag & IOWRT != 0 {
                flush(f);
            }
        },
    );
}

/// `_flushall`: flushes every stream; returns how many are open.
pub fn flush_all() -> i32 {
    let mut n = 0;
    each(|f| {
        n += 1;
        if f.flag & IOWRT != 0 {
            flush(f);
        }
    });
    n
}

/// `setvbuf`.
pub fn setvbuf(f: &mut File, buf: *mut u8, mode: i32, size: usize) -> i32 {
    if !(mode == IOFBF || mode == IOLBF || mode == IONBF) || (mode != IONBF && !(2..=i32::MAX as usize).contains(&size)) {
        set_errno(EINVAL);
        return -1;
    }
    flush(f);
    if f.flag & IOMYBUF != 0 {
        // SAFETY: our buffer.
        unsafe { crate::heap::free(f.base) };
    }
    f.flag &= !(IOMYBUF | IOYOURBUF | IONBF | IOSETVBUF);
    f.cnt = 0;
    *raw_fill(f) = 0;
    if mode == IONBF {
        f.flag |= IONBF;
        f.base = (&raw mut f.charbuf).cast();
        f.bufsiz = 2;
    } else {
        let size = size & !1;
        let (b, own) = if buf.is_null() { (crate::heap::alloc(size, false), true) } else { (buf, false) };
        if b.is_null() {
            return -1;
        }
        f.base = b;
        f.bufsiz = size as i32;
        f.flag |= IOSETVBUF | if own { IOMYBUF } else { IOYOURBUF };
    }
    f.ptr = f.base;
    0
}

// ------------------------------------------------------ the C functions ----

use core::ffi::c_char;

/// msvcrt: the address of `_iob` (stdin, stdout and stderr are its first
/// three entries).
#[unsafe(no_mangle)]
pub extern "C" fn __iob_func() -> *mut File {
    stream(0)
}

/// UCRT: stream `i` of stdin, stdout, stderr.
#[unsafe(no_mangle)]
pub extern "C" fn __acrt_iob_func(i: u32) -> *mut File {
    stream((i as usize).min(IOB_ENTRIES - 1))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fopen(name: *const c_char, mode: *const c_char) -> *mut File {
    if name.is_null() || mode.is_null() {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's strings.
    unsafe { open(&sys::ansi_to_wide(name.cast()), sys::cstr(mode.cast())) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wfopen(name: *const u16, mode: *const u16) -> *mut File {
    if name.is_null() || mode.is_null() {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    let mut n = 0;
    // SAFETY: the caller's strings.
    while unsafe { *name.add(n) } != 0 {
        n += 1;
    }
    let mut m = alloc::vec::Vec::new();
    let mut i = 0;
    // SAFETY: as above.
    while unsafe { *mode.add(i) } != 0 {
        m.push(unsafe { *mode.add(i) } as u8);
        i += 1;
    }
    // SAFETY: as above.
    open(unsafe { core::slice::from_raw_parts(name, n + 1) }, &m)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fdopen(fd: i32, mode: *const c_char) -> *mut File {
    if mode.is_null() {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's string.
    fdopen(fd, unsafe { sys::cstr(mode.cast()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fclose(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, EOF, close) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _fcloseall() -> i32 {
    let mut n = 0;
    each(|f| {
        if iob_index(f).is_none_or(|i| i >= 3) {
            close(f);
            n += 1;
        }
    });
    n
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fflush(f: *mut File) -> i32 {
    if f.is_null() {
        let mut r = 0;
        each(|f| {
            if f.flag & IOWRT != 0 && flush(f) != 0 {
                r = EOF;
            }
        });
        return r;
    }
    // SAFETY: the caller's stream.
    unsafe { with(f, EOF, flush) }
}

#[unsafe(no_mangle)]
pub extern "C" fn _flushall() -> i32 {
    flush_all()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetc(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, EOF, getc) }
}

#[unsafe(export_name = "getc")]
pub unsafe extern "C" fn c_getc(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { fgetc(f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getchar() -> i32 {
    // SAFETY: stdin.
    unsafe { fgetc(stream(0)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fgetchar() -> i32 {
    // SAFETY: stdin.
    unsafe { fgetc(stream(0)) }
}

#[unsafe(export_name = "ungetc")]
pub unsafe extern "C" fn c_ungetc(c: i32, f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, EOF, |f| ungetc(c, f)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputc(c: i32, f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, EOF, |f| putc(c, f)) }
}

#[unsafe(export_name = "putc")]
pub unsafe extern "C" fn c_putc(c: i32, f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { fputc(c, f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn putchar(c: i32) -> i32 {
    // SAFETY: stdout.
    unsafe { fputc(c, stream(1)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fputchar(c: i32) -> i32 {
    // SAFETY: stdout.
    unsafe { fputc(c, stream(1)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fputs(s: *const c_char, f: *mut File) -> i32 {
    if s.is_null() {
        set_errno(EINVAL);
        return EOF;
    }
    // SAFETY: the caller's string and stream.
    unsafe {
        let b = sys::cstr(s.cast());
        with(f, EOF, |f| if write(f, b) == b.len() { 0 } else { EOF })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn puts(s: *const c_char) -> i32 {
    if s.is_null() {
        set_errno(EINVAL);
        return EOF;
    }
    // SAFETY: the caller's string; stdout.
    unsafe {
        let b = sys::cstr(s.cast());
        with(stream(1), EOF, |f| if write(f, b) == b.len() && write(f, b"\n") == 1 { 0 } else { EOF })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgets(s: *mut c_char, n: i32, f: *mut File) -> *mut c_char {
    if s.is_null() || n <= 0 {
        set_errno(EINVAL);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's buffer of n bytes and stream.
    unsafe {
        with(f, core::ptr::null_mut(), |f| {
            let mut i = 0usize;
            while (i as i32) < n - 1 {
                let c = getc(f);
                if c == EOF {
                    if i == 0 {
                        return core::ptr::null_mut();
                    }
                    break;
                }
                *s.add(i) = c as c_char;
                i += 1;
                if c == i32::from(b'\n') {
                    break;
                }
            }
            *s.add(i) = 0;
            s
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fread(buf: *mut core::ffi::c_void, size: usize, count: usize, f: *mut File) -> usize {
    let Some(total) = size.checked_mul(count) else {
        set_errno(EINVAL);
        return 0;
    };
    if total == 0 {
        return 0;
    }
    if buf.is_null() {
        set_errno(EINVAL);
        return 0;
    }
    // SAFETY: the caller's buffer and stream.
    unsafe { with(f, 0, |f| read(f, core::slice::from_raw_parts_mut(buf.cast(), total)) / size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fwrite(buf: *const core::ffi::c_void, size: usize, count: usize, f: *mut File) -> usize {
    let Some(total) = size.checked_mul(count) else {
        set_errno(EINVAL);
        return 0;
    };
    if total == 0 {
        return 0;
    }
    if buf.is_null() {
        set_errno(EINVAL);
        return 0;
    }
    // SAFETY: the caller's buffer and stream.
    unsafe { with(f, 0, |f| write(f, core::slice::from_raw_parts(buf.cast(), total)) / size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn feof(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    if f.is_null() { 0 } else { unsafe { (*f).flag & IOEOF } }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ferror(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    if f.is_null() { 0 } else { unsafe { (*f).flag & IOERR } }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn clearerr(f: *mut File) {
    // SAFETY: the caller's stream.
    unsafe { with(f, (), |f| f.flag &= !(IOERR | IOEOF)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fileno(f: *mut File) -> i32 {
    if f.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the caller's stream.
    unsafe { (*f).file }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fseek(f: *mut File, offset: i32, origin: i32) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, -1, |f| seek(f, i64::from(offset), origin)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _fseeki64(f: *mut File, offset: i64, origin: i32) -> i32 {
    // SAFETY: the caller's stream.
    unsafe { with(f, -1, |f| seek(f, offset, origin)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ftell(f: *mut File) -> i32 {
    // SAFETY: the caller's stream.
    let p = unsafe { with(f, -1, tell) };
    if p > i64::from(i32::MAX) {
        set_errno(EINVAL);
        return -1;
    }
    p as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _ftelli64(f: *mut File) -> i64 {
    // SAFETY: the caller's stream.
    unsafe { with(f, -1, tell) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rewind(f: *mut File) {
    // SAFETY: the caller's stream.
    unsafe {
        with(f, (), |f| {
            seek(f, 0, 0);
            f.flag &= !IOERR;
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fgetpos(f: *mut File, pos: *mut i64) -> i32 {
    if pos.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the caller's stream and out pointer.
    unsafe {
        let p = with(f, -1, tell);
        if p < 0 {
            return -1;
        }
        pos.write(p);
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn fsetpos(f: *mut File, pos: *const i64) -> i32 {
    if pos.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the caller's stream and position.
    unsafe {
        let p = pos.read();
        with(f, -1, |f| seek(f, p, 0))
    }
}

#[unsafe(export_name = "setvbuf")]
pub unsafe extern "C" fn c_setvbuf(f: *mut File, buf: *mut c_char, mode: i32, size: usize) -> i32 {
    // SAFETY: the caller's stream and buffer.
    unsafe { with(f, -1, |f| setvbuf(f, buf.cast(), mode, size)) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn setbuf(f: *mut File, buf: *mut c_char) {
    // SAFETY: as above (BUFSIZ is 512).
    unsafe {
        with(f, (), |f| {
            setvbuf(f, buf.cast(), if buf.is_null() { IONBF } else { IOFBF }, 512);
        })
    }
}

/// msvcrt's refill for the `getc` macro: refills and returns the first byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _filbuf(f: *mut File) -> i32 {
    if f.is_null() {
        return EOF;
    }
    // SAFETY: the caller's stream (the macro callers hold no lock).
    let f = unsafe { &mut *f };
    if !fill(f) {
        return EOF;
    }
    getc(f)
}

/// msvcrt's flush for the `putc` macro: writes `c` after the buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _flsbuf(c: i32, f: *mut File) -> i32 {
    if f.is_null() {
        return EOF;
    }
    // SAFETY: as above. The macro decremented cnt below zero.
    let f = unsafe { &mut *f };
    f.cnt = f.cnt.max(0);
    putc(c, f)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _lock_file(f: *mut File) {
    // SAFETY: the caller's stream.
    unsafe { lock(f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _unlock_file(f: *mut File) {
    // SAFETY: the caller's stream.
    unsafe { unlock(f) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn remove(name: *const c_char) -> i32 {
    if name.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the caller's string.
    let w = unsafe { sys::ansi_to_wide(name.cast()) };
    // SAFETY: a NUL-terminated name.
    if unsafe { sys::DeleteFileW(w.as_ptr()) } == 0 {
        state::set_last_error();
        return -1;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _unlink(name: *const c_char) -> i32 {
    // SAFETY: forwarded.
    unsafe { remove(name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn rename(from: *const c_char, to: *const c_char) -> i32 {
    if from.is_null() || to.is_null() {
        set_errno(EINVAL);
        return -1;
    }
    // SAFETY: the caller's strings.
    let (a, b) = unsafe { (sys::ansi_to_wide(from.cast()), sys::ansi_to_wide(to.cast())) };
    // MOVEFILE_COPY_ALLOWED; an existing target is an error.
    // SAFETY: NUL-terminated names.
    if unsafe { sys::MoveFileExW(a.as_ptr(), b.as_ptr(), 2) } == 0 {
        state::set_last_error();
        return -1;
    }
    0
}
