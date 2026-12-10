//! What opsh needs from kernel32, and small wrappers around it: wide
//! strings, writing text to a console or a file, files and directories,
//! starting programs.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryInformationProcess(process: usize, class: u32, buf: *mut u8, len: u32, out: *mut u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn GetStdHandle(which: u32) -> usize;
    fn GetConsoleMode(h: usize, mode: *mut u32) -> i32;
    fn ReadConsoleW(h: usize, buf: *mut u16, n: u32, read: *mut u32, control: usize) -> i32;
    fn WriteConsoleW(h: usize, buf: *const u16, n: u32, written: *mut u32, reserved: usize) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, n: u32, read: *mut u32, ov: usize) -> i32;
    fn WriteFile(h: usize, buf: *const u8, n: u32, written: *mut u32, ov: usize) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *const SecurityAttributes, disp: u32, flags: u32, template: usize) -> usize;
    fn SetFilePointerEx(h: usize, distance: i64, new: *mut i64, method: u32) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn GetLastError() -> u32;
    fn SetLastError(e: u32);
    fn CreatePipe(read: *mut usize, write: *mut usize, sa: *const SecurityAttributes, size: u32) -> i32;
    fn SetHandleInformation(h: usize, mask: u32, flags: u32) -> i32;
    fn DuplicateHandle(sp: usize, h: usize, tp: usize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    fn GetCurrentProcess() -> usize;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32;
    fn GetCurrentDirectoryW(n: u32, buf: *mut u16) -> u32;
    fn SetCurrentDirectoryW(path: *const u16) -> i32;
    fn GetFullPathNameW(name: *const u16, n: u32, buf: *mut u16, part: usize) -> u32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn FindFirstFileW(pattern: *const u16, data: *mut u8) -> usize;
    fn FindNextFileW(h: usize, data: *mut u8) -> i32;
    fn FindClose(h: usize) -> i32;
    fn DeleteFileW(name: *const u16) -> i32;
    fn CreateDirectoryW(name: *const u16, sa: usize) -> i32;
    fn RemoveDirectoryW(name: *const u16) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, n: u32) -> u32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn GetEnvironmentStringsW() -> *mut u16;
    fn FreeEnvironmentStringsW(p: *mut u16) -> i32;
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn SetConsoleCtrlHandler(routine: usize, add: i32) -> i32;
    fn GetConsoleScreenBufferInfo(h: usize, info: *mut [u16; 11]) -> i32;
    fn FillConsoleOutputCharacterW(h: usize, ch: u16, n: u32, at: u32, written: *mut u32) -> i32;
    fn FillConsoleOutputAttribute(h: usize, attr: u16, n: u32, at: u32, written: *mut u32) -> i32;
    fn SetConsoleCursorPosition(h: usize, at: u32) -> i32;
    fn SetConsoleWindowInfo(h: usize, absolute: i32, r: *const [i16; 4]) -> i32;
}

/// Allocations come from the process heap.
struct ProcessHeap;

// SAFETY: HeapAlloc returns blocks aligned to 16 bytes, more than opsh
// asks for.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { HeapAlloc(GetProcessHeap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: usize,
    inherit: i32,
}

pub const STD_INPUT: u32 = -10i32 as u32;
pub const STD_OUTPUT: u32 = -11i32 as u32;
pub const STD_ERROR: u32 = -12i32 as u32;
const INVALID_HANDLE: usize = usize::MAX;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ_WRITE: u32 = 3;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const FILE_END: u32 = 2;
const HANDLE_FLAG_INHERIT: u32 = 1;
const DUPLICATE_SAME_ACCESS: u32 = 2;
const STARTF_USESTDHANDLES: u32 = 0x100;
const INFINITE: u32 = u32::MAX;
pub const ATTR_DIRECTORY: u32 = 0x10;
const INVALID_ATTRIBUTES: u32 = u32::MAX;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;

/// `s` as a terminated UTF-16 string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

/// The command line after the program's name.
pub fn arguments() -> String {
    // SAFETY: kernel32 keeps the command line for the process's lifetime.
    let line = unsafe {
        let p = GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    };
    let line = line.trim_start();
    let rest = if let Some(q) = line.strip_prefix('"') {
        q.split_once('"').map_or("", |x| x.1)
    } else {
        line.split_once([' ', '\t']).map_or("", |x| x.1)
    };
    String::from(rest.trim_start())
}

pub fn std_handle(which: u32) -> usize {
    // SAFETY: a plain call.
    unsafe { GetStdHandle(which) }
}

pub fn is_console(h: usize) -> bool {
    let mut m = 0;
    // SAFETY: an out pointer.
    unsafe { GetConsoleMode(h, &mut m) != 0 }
}

pub fn close(h: usize) {
    if h != 0 && h != INVALID_HANDLE {
        // SAFETY: a handle of ours.
        unsafe { CloseHandle(h) };
    }
}

/// Where text goes: a console (UTF-16) or a file or pipe (UTF-8).
#[derive(Clone, Copy)]
pub struct Out {
    pub h: usize,
    console: bool,
}

impl Out {
    pub fn new(h: usize) -> Out {
        Out { h, console: is_console(h) }
    }

    pub fn write(&self, s: &str) -> bool {
        if self.console {
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut n = 0;
            // SAFETY: a valid buffer.
            w.is_empty() || unsafe { WriteConsoleW(self.h, w.as_ptr(), w.len() as u32, &mut n, 0) != 0 }
        } else {
            self.write_bytes(s.as_bytes())
        }
    }

    pub fn write_bytes(&self, b: &[u8]) -> bool {
        let mut done = 0;
        while done < b.len() {
            let mut n = 0u32;
            let chunk = (b.len() - done).min(1 << 20) as u32;
            // SAFETY: a valid buffer.
            if unsafe { WriteFile(self.h, b[done..].as_ptr(), chunk, &mut n, 0) } == 0 || n == 0 {
                return false;
            }
            done += n as usize;
        }
        true
    }

    /// Bytes from a file: to a console as text (UTF-8), elsewhere as
    /// they are.
    pub fn write_file_bytes(&self, b: &[u8]) -> bool {
        if self.console { self.write(&String::from_utf8_lossy(b)) } else { self.write_bytes(b) }
    }

    pub fn is_console(&self) -> bool {
        self.console
    }
}

/// Reads a line from a console (with its line editing and echo).
pub fn read_console_line(h: usize) -> Option<String> {
    let mut buf = vec![0u16; 8192];
    let mut n = 0u32;
    // SAFETY: a valid buffer.
    if unsafe { ReadConsoleW(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) } == 0 {
        return None;
    }
    if n == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buf[..n as usize]))
}

/// Reads what a file or pipe has (0 bytes at its end).
pub fn read(h: usize, buf: &mut [u8]) -> Option<usize> {
    let mut n = 0u32;
    // SAFETY: a valid buffer.
    if unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) } == 0 {
        return None;
    }
    Some(n as usize)
}

fn sa(inherit: bool) -> SecurityAttributes {
    SecurityAttributes { length: size_of::<SecurityAttributes>() as u32, descriptor: 0, inherit: i32::from(inherit) }
}

fn handle_or_error(h: usize) -> Result<usize, u32> {
    if h == INVALID_HANDLE || h == 0 { Err(last_error()) } else { Ok(h) }
}

pub fn open_read(path: &str) -> Result<usize, u32> {
    let n = wide(path);
    let a = sa(false);
    // SAFETY: a terminated name.
    handle_or_error(unsafe { CreateFileW(n.as_ptr(), GENERIC_READ, FILE_SHARE_READ_WRITE, &a, OPEN_EXISTING, 0, 0) })
}

/// Opens `path` for writing: emptied, or (`append`) at its end.
pub fn open_write(path: &str, append: bool) -> Result<usize, u32> {
    let n = wide(path);
    let a = sa(false);
    let disp = if append { OPEN_ALWAYS } else { CREATE_ALWAYS };
    // SAFETY: a terminated name.
    let h = handle_or_error(unsafe { CreateFileW(n.as_ptr(), GENERIC_WRITE, FILE_SHARE_READ_WRITE, &a, disp, 0, 0) })?;
    if append {
        // SAFETY: our handle.
        unsafe { SetFilePointerEx(h, 0, core::ptr::null_mut(), FILE_END) };
    }
    Ok(h)
}

/// A pipe: (read end, write end), neither inheritable.
pub fn pipe() -> Option<(usize, usize)> {
    let (mut r, mut w) = (0, 0);
    let a = sa(false);
    // SAFETY: out pointers.
    (unsafe { CreatePipe(&mut r, &mut w, &a, 0) } != 0).then_some((r, w))
}

/// An inheritable copy of `h`.
pub fn inheritable(h: usize) -> usize {
    let mut d = 0;
    // SAFETY: our process's handles.
    let ok = unsafe { DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &mut d, 0, 1, DUPLICATE_SAME_ACCESS) };
    if ok == 0 {
        // Not a handle that can be copied (or none): give it as it is.
        // SAFETY: a plain call.
        unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
        return h;
    }
    d
}

/// Starts `command` with standard handles `std` (None: this process's).
/// Returns the process handle, or the error.
pub fn start(command: &str, std: Option<[usize; 3]>) -> Result<usize, u32> {
    let mut cmd = wide(command);
    let mut si = [0u8; 104]; // STARTUPINFOW
    si[0] = 104;
    let mut copies = [0usize; 3];
    if let Some(std) = std {
        si[60..64].copy_from_slice(&STARTF_USESTDHANDLES.to_le_bytes());
        for (i, &h) in std.iter().enumerate() {
            copies[i] = inheritable(h);
            si[80 + 8 * i..88 + 8 * i].copy_from_slice(&copies[i].to_le_bytes());
        }
    }
    let mut pi = [0usize; 3];
    // SAFETY: a writable command line, a STARTUPINFOW, room for the
    // PROCESS_INFORMATION.
    let ok = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(), 0, 0, i32::from(std.is_some()), 0, 0, core::ptr::null(), si.as_mut_ptr(), pi.as_mut_ptr()) };
    let err = last_error();
    if let Some(std) = std {
        for (i, &h) in std.iter().enumerate() {
            if copies[i] != h {
                close(copies[i]);
            } else {
                // SAFETY: a plain call.
                unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) };
            }
        }
    }
    if ok == 0 {
        return Err(err);
    }
    close(pi[1]);
    Ok(pi[0])
}

/// Whether `process` runs a Windows GUI program: its image's subsystem
/// (NtQueryInformationProcess's ProcessImageInformation, which also
/// knows the boot programs, which are not files).
pub fn is_gui(process: usize) -> bool {
    const PROCESS_IMAGE_INFORMATION: u32 = 37;
    const IMAGE_SUBSYSTEM_WINDOWS_GUI: u64 = 2;
    // SECTION_IMAGE_INFORMATION: 0x40 bytes, the subsystem at 0x20.
    let mut info = [0u64; 8];
    // SAFETY: an 8-aligned buffer of the length given.
    let s = unsafe { NtQueryInformationProcess(process, PROCESS_IMAGE_INFORMATION, info.as_mut_ptr().cast(), 0x40, core::ptr::null_mut()) };
    s >= 0 && info[4] & 0xFFFF_FFFF == IMAGE_SUBSYSTEM_WINDOWS_GUI
}

/// Waits for a process to end; its exit code.
pub fn wait(process: usize) -> u32 {
    let mut code = 0;
    // SAFETY: our process handle.
    unsafe {
        WaitForSingleObject(process, INFINITE);
        GetExitCodeProcess(process, &mut code);
    }
    close(process);
    code
}

pub fn current_dir() -> String {
    let mut buf = vec![0u16; 1024];
    // SAFETY: a valid buffer.
    let n = unsafe { GetCurrentDirectoryW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    String::from_utf16_lossy(&buf[..n.min(buf.len())])
}

pub fn set_current_dir(path: &str) -> Result<(), u32> {
    let n = wide(path);
    // SAFETY: a terminated name.
    if unsafe { SetCurrentDirectoryW(n.as_ptr()) } != 0 { Ok(()) } else { Err(last_error()) }
}

pub fn full_path(path: &str) -> String {
    let n = wide(path);
    let mut buf = vec![0u16; 1024];
    // SAFETY: valid buffers.
    let k = unsafe { GetFullPathNameW(n.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), 0) } as usize;
    if k == 0 || k >= buf.len() { String::from(path) } else { String::from_utf16_lossy(&buf[..k]) }
}

/// A path's attributes (None if it does not exist).
pub fn attributes(path: &str) -> Option<u32> {
    let n = wide(path);
    // SAFETY: a terminated name.
    let a = unsafe { GetFileAttributesW(n.as_ptr()) };
    (a != INVALID_ATTRIBUTES).then_some(a)
}

pub fn is_dir(path: &str) -> bool {
    attributes(path).is_some_and(|a| a & ATTR_DIRECTORY != 0)
}

/// A directory entry.
pub struct Entry {
    pub name: String,
    pub attributes: u32,
    pub size: u64,
}

/// The entries `pattern` matches (`.` and `..` left out); Err with the
/// error if there are none.
pub fn find(pattern: &str) -> Result<Vec<Entry>, u32> {
    let n = wide(pattern);
    let mut data = [0u8; 592]; // WIN32_FIND_DATAW
    // SAFETY: a terminated pattern and a WIN32_FIND_DATAW.
    let h = unsafe { FindFirstFileW(n.as_ptr(), data.as_mut_ptr()) };
    if h == INVALID_HANDLE {
        return Err(last_error());
    }
    let mut out = Vec::new();
    loop {
        let u32_at = |o: usize| u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
        let name: Vec<u16> = data[44..564].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        let name = String::from_utf16_lossy(&name);
        if name != "." && name != ".." {
            out.push(Entry { name, attributes: u32_at(0), size: u64::from(u32_at(28)) << 32 | u64::from(u32_at(32)) });
        }
        // SAFETY: our find handle and a WIN32_FIND_DATAW.
        if unsafe { FindNextFileW(h, data.as_mut_ptr()) } == 0 {
            break;
        }
    }
    // SAFETY: our find handle.
    unsafe { FindClose(h) };
    Ok(out)
}

pub fn delete_file(path: &str) -> Result<(), u32> {
    let n = wide(path);
    // SAFETY: a terminated name.
    if unsafe { DeleteFileW(n.as_ptr()) } != 0 { Ok(()) } else { Err(last_error()) }
}

pub fn create_dir(path: &str) -> Result<(), u32> {
    let n = wide(path);
    // SAFETY: a terminated name.
    if unsafe { CreateDirectoryW(n.as_ptr(), 0) } != 0 { Ok(()) } else { Err(last_error()) }
}

pub fn remove_dir(path: &str) -> Result<(), u32> {
    let n = wide(path);
    // SAFETY: a terminated name.
    if unsafe { RemoveDirectoryW(n.as_ptr()) } != 0 { Ok(()) } else { Err(last_error()) }
}

pub fn get_env(name: &str) -> Option<String> {
    let n = wide(name);
    let mut buf = vec![0u16; 1024];
    loop {
        // SAFETY: a terminated name and a buffer.
        let k = unsafe {
            SetLastError(0);
            GetEnvironmentVariableW(n.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
        } as usize;
        if k == 0 {
            return (last_error() == 0).then(String::new);
        }
        if k < buf.len() {
            return Some(String::from_utf16_lossy(&buf[..k]));
        }
        buf = vec![0u16; k + 1];
    }
}

/// Sets (or with None, removes) an environment variable.
pub fn set_env(name: &str, value: Option<&str>) -> bool {
    let n = wide(name);
    let v = value.map(wide);
    // SAFETY: terminated strings.
    unsafe { SetEnvironmentVariableW(n.as_ptr(), v.as_ref().map_or(core::ptr::null(), |v| v.as_ptr())) != 0 }
}

/// Every `NAME=value` of the environment, in its order.
pub fn environment() -> Vec<String> {
    let mut out = Vec::new();
    // SAFETY: the block GetEnvironmentStringsW gives: strings, then an
    // empty one.
    unsafe {
        let p = GetEnvironmentStringsW();
        if p.is_null() {
            return out;
        }
        let mut i = 0;
        loop {
            let mut n = 0;
            while *p.add(i + n) != 0 {
                n += 1;
            }
            if n == 0 {
                break;
            }
            out.push(String::from_utf16_lossy(core::slice::from_raw_parts(p.add(i), n)));
            i += n + 1;
        }
        FreeEnvironmentStringsW(p);
    }
    out
}

pub fn set_title(title: &str) {
    let t = wide(title);
    // SAFETY: a terminated title.
    unsafe { SetConsoleTitleW(t.as_ptr()) };
}

unsafe extern "system" fn on_ctrl(_event: u32) -> i32 {
    // Ctrl+C and Ctrl+Break end the program running, not the shell.
    1
}

/// opsh survives Ctrl+C and Ctrl+Break (what it runs gets them too).
pub fn keep_on_ctrl_c() {
    // SAFETY: a handler routine.
    unsafe { SetConsoleCtrlHandler(on_ctrl as *const () as usize, 1) };
}

/// Clears console output `h` (the whole buffer, to its attribute) and
/// puts the cursor and the window at the top.
pub fn clear(h: usize) -> bool {
    let mut info = [0u16; 11];
    // SAFETY: a CONSOLE_SCREEN_BUFFER_INFO.
    if unsafe { GetConsoleScreenBufferInfo(h, &mut info) } == 0 {
        return false;
    }
    let (w, ht, attr) = (u32::from(info[0]), u32::from(info[1]), info[4]);
    let (width, height) = (info[7] as i16 - info[5] as i16, info[8] as i16 - info[6] as i16);
    let mut n = 0;
    // SAFETY: plain calls on our console.
    unsafe {
        FillConsoleOutputCharacterW(h, u16::from(b' '), w * ht, 0, &mut n);
        FillConsoleOutputAttribute(h, attr, w * ht, 0, &mut n);
        SetConsoleWindowInfo(h, 1, &[0, 0, width, height]);
        SetConsoleCursorPosition(h, 0);
    }
    true
}
