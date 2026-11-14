//! `runtests.exe`: runs test programs with their output in files, the same
//! way on the Windows host and on OpOS, so the two can be compared.
//!
//! It reads `tests.txt` from its own directory: one command line per line
//! (`program.exe arguments...`; empty lines and lines starting with `#` are
//! skipped). Each program starts in that directory through `CreateProcessW`
//! with the environment variable `OPOS_TEST=from-the-environment` added,
//! standard input from `<program>.in` if there is one, else written into a
//! pipe from `<program>.pipe` if there is one, else from `NUL`, and
//! standard output and error inherited as
//! handles to `<program>.out` and `<program>.err`. Its exit code goes to
//! `results.txt` as `<program> exit=0x...`. Every output file is flushed to
//! disk before the runner exits with 0 (1 if `tests.txt` is unreadable).

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: *const SecurityAttributes, creation: u32, flags: u32, template: usize) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn FlushFileBuffers(h: usize) -> i32;
    fn GetModuleFileNameW(module: usize, buf: *mut u16, size: u32) -> u32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    #[allow(clippy::too_many_arguments)]
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, cwd: *const u16, si: *const StartupInfo, pi: *mut ProcessInformation) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32;
    fn TerminateProcess(h: usize, code: u32) -> i32;
    fn GetLastError() -> u32;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn HeapReAlloc(heap: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8;
    fn CreatePipe(read: *mut usize, write: *mut usize, sa: *const SecurityAttributes, size: u32) -> i32;
    fn SetHandleInformation(h: usize, mask: u32, flags: u32) -> i32;
}

struct Heap;

// SAFETY: the process heap is thread-safe; blocks are 16-byte aligned,
// enough for everything allocated here.
unsafe impl core::alloc::GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap call.
        unsafe { HeapAlloc(GetProcessHeap(), 0, l.size().max(1)) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    }
    unsafe fn realloc(&self, p: *mut u8, _l: core::alloc::Layout, n: usize) -> *mut u8 {
        // SAFETY: a block from `alloc`.
        unsafe { HeapReAlloc(GetProcessHeap(), 0, p, n.max(1)) }
    }
}

#[global_allocator]
static HEAP: Heap = Heap;

/// The personality routine that the prebuilt `alloc` crate's cleanup code
/// names (it was built for unwinding). This program is built with
/// panic=abort, so nothing ever unwinds and this is never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: usize,
    inherit: i32,
}

#[repr(C)]
#[derive(Default)]
struct StartupInfo {
    cb: u32,
    reserved: usize,
    desktop: usize,
    title: usize,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    flags: u32,
    show_window: u16,
    reserved2_size: u16,
    reserved2: usize,
    std_input: usize,
    std_output: usize,
    std_error: usize,
}

#[repr(C)]
#[derive(Default)]
struct ProcessInformation {
    process: usize,
    thread: usize,
    process_id: u32,
    thread_id: u32,
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE: usize = usize::MAX;
const STARTF_USESTDHANDLES: u32 = 0x100;
const HANDLE_FLAG_INHERIT: u32 = 1;
const WAIT_TIMEOUT: u32 = 0x102;
/// How long one program may run.
const TIMEOUT_MS: u32 = 300_000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn say(s: &str) {
    let mut n = 0;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn open(path: &str, access: u32, creation: u32, inherit: bool) -> usize {
    let sa = SecurityAttributes { length: size_of::<SecurityAttributes>() as u32, descriptor: 0, inherit: i32::from(inherit) };
    let w = wide(path);
    // SAFETY: a NUL-terminated name and valid attributes.
    unsafe { CreateFileW(w.as_ptr(), access, FILE_SHARE_READ | FILE_SHARE_WRITE, &sa, creation, 0x80, 0) }
}

fn read_all(path: &str) -> Option<Vec<u8>> {
    let h = open(path, GENERIC_READ, OPEN_EXISTING, false);
    if h == INVALID_HANDLE {
        return None;
    }
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut n = 0u32;
        // SAFETY: a valid buffer.
        if unsafe { ReadFile(h, buf.as_mut_ptr(), buf.len() as u32, &mut n, 0) } == 0 || n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n as usize]);
    }
    // SAFETY: our handle.
    unsafe { CloseHandle(h) };
    Some(data)
}

/// Runs one command line; returns its line for results.txt.
fn run(dir: &str, line: &str, nul: usize) -> String {
    let exe = line.split_whitespace().next().unwrap_or("");
    let stem = exe.strip_suffix(".exe").unwrap_or(exe);
    let out = open(&format!("{dir}{stem}.out"), GENERIC_WRITE, CREATE_ALWAYS, true);
    let err = open(&format!("{dir}{stem}.err"), GENERIC_WRITE, CREATE_ALWAYS, true);
    if out == INVALID_HANDLE || err == INVALID_HANDLE {
        // SAFETY: plain call.
        return format!("{stem} cannot-create-output error={}\n", unsafe { GetLastError() });
    }
    // Standard input: `<stem>.in` as a file, or `<stem>.pipe` written into
    // a pipe once the program runs, or NUL.
    let mut input = nul;
    let mut feed: Option<(usize, Vec<u8>)> = None;
    let file_in = open(&format!("{dir}{stem}.in"), GENERIC_READ, OPEN_EXISTING, true);
    if file_in != INVALID_HANDLE {
        input = file_in;
    } else if let Some(data) = read_all(&format!("{dir}{stem}.pipe")) {
        let sa = SecurityAttributes { length: size_of::<SecurityAttributes>() as u32, descriptor: 0, inherit: 1 };
        let (mut r, mut w) = (0, 0);
        // SAFETY: valid out pointers and attributes.
        if unsafe { CreatePipe(&mut r, &mut w, &sa, 0) } == 0 {
            // SAFETY: plain call.
            return format!("{stem} cannot-create-pipe error={}\n", unsafe { GetLastError() });
        }
        // The program must not hold the write end, or it never sees the
        // end of its input.
        // SAFETY: our handle.
        unsafe { SetHandleInformation(w, HANDLE_FLAG_INHERIT, 0) };
        input = r;
        feed = Some((w, data));
    }
    let si = StartupInfo { cb: size_of::<StartupInfo>() as u32, flags: STARTF_USESTDHANDLES, std_input: input, std_output: out, std_error: err, ..Default::default() };
    let mut pi = ProcessInformation::default();
    let app = wide(&format!("{dir}{exe}"));
    let mut cmd = wide(line);
    let cwd = wide(dir);
    // SAFETY: valid strings and blocks; the handles are inheritable.
    let ok = unsafe { CreateProcessW(app.as_ptr(), cmd.as_mut_ptr(), 0, 0, 1, 0, 0, cwd.as_ptr(), &si, &mut pi) };
    if input != nul {
        // SAFETY: our handle; the program has its own copy.
        unsafe { CloseHandle(input) };
    }
    if let Some((w, data)) = feed {
        if ok != 0 {
            let mut written = 0;
            // SAFETY: our handle and buffer. A program that stops reading
            // early makes the write fail; that is its business.
            unsafe { WriteFile(w, data.as_ptr(), data.len() as u32, &mut written, 0) };
        }
        // SAFETY: our handle: the end of the program's input.
        unsafe { CloseHandle(w) };
    }
    let result = if ok == 0 {
        // SAFETY: plain call.
        format!("{stem} cannot-start error={}\n", unsafe { GetLastError() })
    } else {
        // SAFETY: the child's handles.
        unsafe {
            let timed_out = WaitForSingleObject(pi.process, TIMEOUT_MS) == WAIT_TIMEOUT;
            if timed_out {
                TerminateProcess(pi.process, 1);
                WaitForSingleObject(pi.process, TIMEOUT_MS);
            }
            let mut code = 0u32;
            GetExitCodeProcess(pi.process, &mut code);
            CloseHandle(pi.process);
            CloseHandle(pi.thread);
            if timed_out { format!("{stem} timeout\n") } else { format!("{stem} exit=0x{code:08x}\n") }
        }
    };
    // SAFETY: our handles; the child has exited.
    unsafe {
        FlushFileBuffers(out);
        FlushFileBuffers(err);
        CloseHandle(out);
        CloseHandle(err);
    }
    result
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let mut buf = [0u16; 1024];
    // SAFETY: a valid buffer.
    let n = unsafe { GetModuleFileNameW(0, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let me = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
    let dir = String::from(me.rfind('\\').map_or("", |i| &me[..=i]));
    let Some(list) = read_all(&format!("{dir}tests.txt")) else {
        say("runtests: cannot read tests.txt\n");
        // SAFETY: plain call.
        unsafe { ExitProcess(1) }
    };
    let (name, value) = (wide("OPOS_TEST"), wide("from-the-environment"));
    // SAFETY: NUL-terminated strings.
    unsafe { SetEnvironmentVariableW(name.as_ptr(), value.as_ptr()) };
    let nul = open("NUL", GENERIC_READ, OPEN_EXISTING, true);
    let mut results = String::new();
    let mut count = 0;
    for line in String::from_utf8_lossy(&list).lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let r = run(&dir, line, nul);
        say(&r);
        results.push_str(&r);
        count += 1;
    }
    let h = open(&format!("{dir}results.txt"), GENERIC_WRITE, CREATE_ALWAYS, false);
    let mut written = 0;
    // SAFETY: our handle and buffer.
    unsafe {
        WriteFile(h, results.as_ptr(), results.len() as u32, &mut written, 0);
        FlushFileBuffers(h);
        CloseHandle(h);
    }
    say(&format!("runtests: ran {count} programs\n"));
    // SAFETY: plain call.
    unsafe { ExitProcess(0) }
}
