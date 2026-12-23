//! Child processes: `CreateProcessW`/`A`, waiting for a process or thread,
//! and the exit code.
//!
//! `CreateProcessW` finds the program (the application name, or the first
//! word of the command line, with `.exe` added if it has no extension,
//! searched in the caller's program directory, the current directory and
//! `PATH`), builds a normalized RTL_USER_PROCESS_PARAMETERS block and asks
//! the kernel for the process (`OpCreateUserProcess`). With
//! `STARTF_USESTDHANDLES` the child's standard handles are the given ones
//! (inherited when `bInheritHandles` is set, as on Windows); otherwise it
//! gets this process's standard handles (copied in by the kernel), or its
//! new console's with CREATE_NEW_CONSOLE or CREATE_NO_WINDOW (none with
//! DETACHED_PROCESS).
//!
//! A console program gets this process's console, or a console of its own
//! with CREATE_NEW_CONSOLE or CREATE_NO_WINDOW, or when this process has
//! none (the kernel makes it); for a console of its own that should be
//! seen (not CREATE_NO_WINDOW), a Terminal is started to host it
//! (`terminal.exe --console <id>`), as Windows starts its console host.
//!
//! The child gets the priority class the flags name (with several, the
//! lowest), else IDLE or BELOW_NORMAL if this process has it, else NORMAL.

use crate::error::{SetLastError, fail};
use crate::file::wide_z;
use crate::nt::{self, UnicodeString};
use crate::path;
use crate::process::StartupInfo;
use alloc::vec::Vec;
use opos_winabi::params as PP;

const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_FILENAME_EXCED_RANGE: u32 = 206;
/// Longest string (in UTF-16 units) a parameter block can hold.
const MAX_PARAM_STRING: usize = 32766;
const CREATE_SUSPENDED: u32 = 0x4;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
const STARTF_USESTDHANDLES: u32 = 0x100;
const DETACHED_PROCESS: u32 = 0x8;
const CREATE_NEW_CONSOLE: u32 = 0x10;
const CREATE_DEFAULT_ERROR_MODE: u32 = 0x0400_0000;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STD_INPUT_HANDLE: u32 = -10i32 as u32;
const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
const STD_ERROR_HANDLE: u32 = -12i32 as u32;
const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// PROCESS_INFORMATION.
#[repr(C)]
pub struct ProcessInformation {
    pub process: usize,
    pub thread: usize,
    pub process_id: u32,
    pub thread_id: u32,
}

const BS: u16 = b'\\' as u16;
const QUOTE: u16 = b'"' as u16;

fn attributes(path: &[u16]) -> u32 {
    let z: Vec<u16> = path.iter().copied().chain([0]).collect();
    crate::file::GetFileAttributesW(z.as_ptr())
}

fn is_file(path: &[u16]) -> bool {
    let a = attributes(path);
    a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_DIRECTORY == 0
}

fn is_dir(path: &[u16]) -> bool {
    let a = attributes(path);
    a != INVALID_FILE_ATTRIBUTES && a & FILE_ATTRIBUTE_DIRECTORY != 0
}

/// The program named by the first word of a command line.
fn first_word(cmd: &[u16]) -> Vec<u16> {
    if cmd.first() == Some(&QUOTE) {
        cmd[1..].iter().copied().take_while(|&c| c != QUOTE).collect()
    } else {
        cmd.iter().copied().take_while(|&c| c != b' ' as u16 && c != b'\t' as u16).collect()
    }
}

/// `name` with `.exe` added when its last component has no extension.
fn with_exe(name: &[u16]) -> Vec<u16> {
    let last = name.rsplit(|&c| c == BS || c == b'/' as u16).next().unwrap_or(&[]);
    let mut n = name.to_vec();
    if !last.contains(&(b'.' as u16)) {
        n.extend(".exe".encode_utf16());
    }
    n
}

/// The full path of the program to start, or None (ERROR_FILE_NOT_FOUND).
fn find_program(name: &[u16], search: bool) -> Option<Vec<u16>> {
    let has_dir = name.iter().any(|&c| c == BS || c == b'/' as u16 || c == b':' as u16);
    if !search || has_dir {
        let full = path::full_path(name).ok()?;
        return is_file(&full).then_some(full);
    }
    let mut dirs: Vec<Vec<u16>> = Vec::new();
    if let Some(exe) = crate::process::module_path(0) {
        if let Some(i) = exe.iter().rposition(|&c| c == BS) {
            dirs.push(exe[..=i].to_vec());
        }
    }
    dirs.push(path::current_dir());
    let path_var = crate::env::get(&"PATH".encode_utf16().collect::<Vec<_>>()).unwrap_or_default();
    for d in path_var.split(|&c| c == b';' as u16).filter(|d| !d.is_empty()) {
        let mut d = d.to_vec();
        if d.last() != Some(&BS) {
            d.push(BS);
        }
        dirs.push(d);
    }
    for mut d in dirs {
        d.extend_from_slice(name);
        if let Ok(full) = path::full_path(&d) {
            if is_file(&full) {
                return Some(full);
            }
        }
    }
    // Last, the system's own programs (the boot programs, which the
    // kernel finds by their bare name).
    Some(name.to_vec())
}

/// Whether `name` is a bare program name (a boot program's).
fn is_bare(name: &[u16]) -> bool {
    !name.iter().any(|&c| c == BS || c == b'/' as u16 || c == b':' as u16)
}

/// Builds a normalized parameter block: the fixed part, then each string
/// NUL-terminated and 8-byte aligned, all pointers absolute.
struct Block {
    bytes: Vec<u8>,
}

impl Block {
    fn new(strings: &[(usize, &[u16])], runtime: &[u8]) -> Block {
        let text: usize = strings.iter().map(|(_, s)| (s.len() * 2 + 2).next_multiple_of(8)).sum::<usize>() + runtime.len().next_multiple_of(8);
        let total = PP::SIZE + text;
        let mut b = Block { bytes: alloc::vec![0u8; total] };
        b.put32(PP::MAXIMUM_LENGTH, total as u32);
        b.put32(PP::LENGTH, total as u32);
        b.put32(PP::FLAGS, PP::FLAG_NORMALIZED);
        let base = b.bytes.as_ptr() as u64;
        let mut at = PP::SIZE;
        for &(field, s) in strings {
            if s.is_empty() {
                continue;
            }
            let n = s.len() * 2;
            b.put16(field, n as u16);
            b.put16(field + 2, (n + 2) as u16);
            b.put64(field + 8, base + at as u64);
            for (k, &c) in s.iter().enumerate() {
                b.bytes[at + 2 * k..at + 2 * k + 2].copy_from_slice(&c.to_le_bytes());
            }
            at += (n + 2).next_multiple_of(8);
        }
        if !runtime.is_empty() {
            b.put16(PP::RUNTIME_DATA, runtime.len() as u16);
            b.put16(PP::RUNTIME_DATA + 2, runtime.len() as u16);
            b.put64(PP::RUNTIME_DATA + 8, base + at as u64);
            b.bytes[at..at + runtime.len()].copy_from_slice(runtime);
        }
        b
    }

    fn put16(&mut self, at: usize, v: u16) {
        self.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn put64(&mut self, at: usize, v: u64) {
        self.bytes[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
}

/// The units of a double-NUL-terminated environment block, terminators
/// included.
///
/// # Safety
/// `env` is such a block.
unsafe fn env_units(env: *const u16) -> &'static [u16] {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while !(unsafe { env.add(n).read() } == 0 && unsafe { env.add(n + 1).read() } == 0) {
        n += 1;
    }
    unsafe { core::slice::from_raw_parts(env, n + 2) }
}

/// An ANSI environment block as UTF-16.
///
/// # Safety
/// `env` is a double-NUL-terminated ANSI block.
unsafe fn ansi_env(env: *const u8) -> Vec<u16> {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while !(unsafe { env.add(n).read() } == 0 && unsafe { env.add(n + 1).read() } == 0) {
        n += 1;
    }
    // SAFETY: n + 2 bytes; NULs convert to NULs.
    crate::nls::from_ansi(unsafe { core::slice::from_raw_parts(env, n + 2) })
}

#[allow(clippy::too_many_arguments)]
fn create(app: &[u16], cmd: &[u16], inherit: bool, flags: u32, env: Vec<u16>, cwd: Option<&[u16]>, si: &StartupInfo, desktop: &[u16], title: &[u16], pi: *mut ProcessInformation) -> i32 {
    if flags & (CREATE_NEW_CONSOLE | DETACHED_PROCESS) == CREATE_NEW_CONSOLE | DETACHED_PROCESS {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // Only no folder at all is this process's own; a blank one is refused
    // before anything else is looked at.
    if cwd.is_some_and(path::is_blank) {
        SetLastError(ERROR_INVALID_NAME);
        return 0;
    }
    // Every variable needs an '=' after its first character: Windows
    // refuses the block otherwise.
    if env.split(|&c| c == 0).take_while(|v| !v.is_empty()).any(|v| !v[1..].contains(&u16::from(b'='))) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let (program, search) = if app.is_empty() { (with_exe(&first_word(cmd)), true) } else { (app.to_vec(), false) };
    let Some(image) = find_program(&program, search) else {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    let mut command_line = cmd.to_vec();
    if command_line.is_empty() {
        command_line = if image.contains(&(b' ' as u16)) { [QUOTE].iter().chain(image.iter()).chain([QUOTE].iter()).copied().collect() } else { image.clone() };
    }
    let cwd = match cwd {
        None => path::current_dir(),
        // It must be an existing directory.
        Some(cwd) => match path::full_path(cwd) {
            Ok(mut d) if is_dir(&d) => {
                if d.last() != Some(&BS) {
                    d.push(BS);
                }
                d
            }
            _ => {
                SetLastError(267); // ERROR_DIRECTORY
                return 0;
            }
        },
    };
    let nt = if is_bare(&image) { Ok(image.clone()) } else { path::nt_path(&image) };
    let Ok(nt_image) = nt else {
        SetLastError(ERROR_FILE_NOT_FOUND);
        return 0;
    };
    let reserved2 = if si.reserved2.is_null() || si.reserved2_size == 0 {
        &[][..]
    } else {
        // SAFETY: the caller's STARTUPINFO block of that size.
        unsafe { core::slice::from_raw_parts(si.reserved2, usize::from(si.reserved2_size)) }
    };
    let title: &[u16] = if title.is_empty() { &image } else { title };
    // The block's lengths are 16-bit byte counts: like Windows, refuse a
    // string longer than 32766 characters instead of cutting it.
    if [&command_line[..], &cwd, &image, title, desktop].iter().any(|s| s.len() > MAX_PARAM_STRING) {
        SetLastError(ERROR_FILENAME_EXCED_RANGE);
        return 0;
    }
    let mut b = Block::new(
        &[(PP::CURRENT_DIRECTORY, &cwd), (PP::IMAGE_PATH_NAME, &image), (PP::COMMAND_LINE, &command_line), (PP::WINDOW_TITLE, title), (PP::DESKTOP_INFO, desktop)],
        reserved2,
    );
    b.put64(PP::ENVIRONMENT, env.as_ptr() as u64);
    b.put64(PP::ENVIRONMENT_SIZE, (env.len() * 2) as u64);
    b.put32(PP::WINDOW_FLAGS, si.flags);
    b.put32(PP::SHOW_WINDOW_FLAGS, u32::from(si.show_window));
    // Without STARTF_USESTDHANDLES a console child gets this process's
    // standard handles (the kernel copies them in), as on Windows, unless
    // it gets a console of its own.
    let own_std = si.flags & STARTF_USESTDHANDLES == 0 && flags & (CREATE_NEW_CONSOLE | DETACHED_PROCESS | CREATE_NO_WINDOW) == 0;
    // Ctrl+C ignored (SetConsoleCtrlHandler(NULL, TRUE)) is inherited.
    // SAFETY: a field of this process's parameters.
    b.put32(PP::CONSOLE_FLAGS, unsafe { (crate::nt::params().add(PP::CONSOLE_FLAGS) as *const u32).read() } & 1);
    if si.flags & STARTF_USESTDHANDLES != 0 {
        b.put64(PP::STANDARD_INPUT, si.std_input as u64);
        b.put64(PP::STANDARD_OUTPUT, si.std_output as u64);
        b.put64(PP::STANDARD_ERROR, si.std_error as u64);
    } else if own_std {
        b.put64(PP::STANDARD_INPUT, crate::file::GetStdHandle(STD_INPUT_HANDLE) as u64);
        b.put64(PP::STANDARD_OUTPUT, crate::file::GetStdHandle(STD_OUTPUT_HANDLE) as u64);
        b.put64(PP::STANDARD_ERROR, crate::file::GetStdHandle(STD_ERROR_HANDLE) as u64);
    }
    let us = UnicodeString::new(&nt_image);
    let (mut hp, mut ht) = (0usize, 0usize);
    let mut client = [0u64; 3];
    use opos_winabi::sys as S;
    let console = if flags & CREATE_NEW_CONSOLE != 0 {
        S::CREATE_NEW_CONSOLE
    } else if flags & DETACHED_PROCESS != 0 {
        S::CREATE_NO_CONSOLE
    } else if flags & CREATE_NO_WINDOW != 0 {
        S::CREATE_NEW_CONSOLE
    } else {
        0
    };
    let kflags = if inherit { S::CREATE_INHERIT_HANDLES } else { 0 }
        | if own_std { S::CREATE_COPY_STD_HANDLES } else { 0 }
        | if flags & CREATE_SUSPENDED != 0 { S::CREATE_SUSPENDED } else { 0 }
        | if flags & CREATE_NEW_PROCESS_GROUP != 0 { S::CREATE_NEW_GROUP } else { 0 }
        | if flags & CREATE_DEFAULT_ERROR_MODE != 0 { S::CREATE_DEFAULT_ERROR_MODE } else { 0 }
        | u32::from(crate::priority::class_number(flags)) << S::CREATE_CLASS_SHIFT
        | console
        | S::CREATE_CONSOLE_ID;
    // SAFETY: valid pointers for the call; the block and environment live
    // until it returns (the kernel copies them).
    let s = unsafe { nt::OpCreateUserProcess(&mut hp, &mut ht, &us, b.bytes.as_ptr(), kflags, client.as_mut_ptr()) };
    if s < 0 {
        return fail(s);
    }
    // A console of its own that is to be seen gets a Terminal.
    let hidden = flags & CREATE_NO_WINDOW != 0 && flags & (CREATE_NEW_CONSOLE | DETACHED_PROCESS) == 0;
    if client[2] != 0 && !hidden {
        start_terminal(client[2]);
    }
    // SAFETY: the caller's out block.
    unsafe {
        if pi.is_null() {
            nt::NtClose(hp);
            nt::NtClose(ht);
        } else {
            *pi = ProcessInformation { process: hp, thread: ht, process_id: client[0] as u32, thread_id: client[1] as u32 };
        }
    }
    1
}

/// Starts a Terminal to host console `id` (it opens
/// `\Device\Console\Host\<id>`); nothing if there is none to start.
pub(crate) fn start_terminal(id: u64) {
    // (No `format!`: it brings in code built to unwind.)
    let mut cmd: Vec<u16> = "terminal.exe --console ".encode_utf16().collect();
    decimal(id, &mut cmd);
    let si = StartupInfo::empty();
    let mut pi = ProcessInformation { process: 0, thread: 0, process_id: 0, thread_id: 0 };
    if create(&[], &cmd, false, DETACHED_PROCESS | crate::priority::NORMAL_PRIORITY_CLASS, current_env(), None, &si, &[], &[], &mut pi) != 0 {
        // SAFETY: the handles just made.
        unsafe {
            nt::NtClose(pi.process);
            nt::NtClose(pi.thread);
        }
    } else {
        // No Terminal (no desktop): the console works without one.
        SetLastError(0);
    }
}

/// Appends `v` in decimal.
pub(crate) fn decimal(v: u64, out: &mut Vec<u16>) {
    let mut digits = [0u16; 20];
    let (mut v, mut n) = (v, 0);
    loop {
        digits[n] = u16::from(b'0') + (v % 10) as u16;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    out.extend(digits[..n].iter().rev());
}

/// The current environment block (a copy).
fn current_env() -> Vec<u16> {
    let p = crate::env::GetEnvironmentStringsW();
    if p.is_null() {
        return alloc::vec![0, 0];
    }
    // SAFETY: a double-NUL-terminated copy, freed right after.
    let v = unsafe { env_units(p) }.to_vec();
    crate::env::FreeEnvironmentStringsW(p);
    v
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn CreateProcessW(
    app: *const u16,
    cmd: *mut u16,
    _process_attributes: usize,
    _thread_attributes: usize,
    inherit: i32,
    flags: u32,
    env: *const core::ffi::c_void,
    cwd: *const u16,
    si: *const StartupInfo,
    pi: *mut ProcessInformation,
) -> i32 {
    if si.is_null() || (app.is_null() && cmd.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let env = if env.is_null() {
        current_env()
    } else if flags & CREATE_UNICODE_ENVIRONMENT != 0 {
        // SAFETY: the caller's wide block.
        unsafe { env_units(env.cast()) }.to_vec()
    } else {
        // SAFETY: the caller's ANSI block.
        unsafe { ansi_env(env.cast()) }
    };
    // SAFETY: the caller's STARTUPINFOW.
    let s = unsafe { &*si };
    create(wide_z(app), wide_z(cmd), inherit != 0, flags, env, (!cwd.is_null()).then(|| wide_z(cwd)), s, wide_z(s.desktop), wide_z(s.title), pi)
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn CreateProcessA(
    app: *const u8,
    cmd: *mut u8,
    _process_attributes: usize,
    _thread_attributes: usize,
    inherit: i32,
    flags: u32,
    env: *const core::ffi::c_void,
    cwd: *const u8,
    si: *const StartupInfo,
    pi: *mut ProcessInformation,
) -> i32 {
    if si.is_null() || (app.is_null() && cmd.is_null()) {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let z = |v: Vec<u16>| -> Vec<u16> { v.into_iter().take_while(|&c| c != 0).collect() };
    let env = if env.is_null() {
        current_env()
    } else if flags & CREATE_UNICODE_ENVIRONMENT != 0 {
        // SAFETY: the caller's wide block.
        unsafe { env_units(env.cast()) }.to_vec()
    } else {
        // SAFETY: the caller's ANSI block.
        unsafe { ansi_env(env.cast()) }
    };
    // SAFETY: the caller's STARTUPINFOA (same layout, narrow strings).
    let s = unsafe { &*si };
    let desktop = z(crate::file::ansi_arg(s.desktop.cast()));
    let title = z(crate::file::ansi_arg(s.title.cast()));
    let cwd = (!cwd.is_null()).then(|| z(crate::file::ansi_arg(cwd)));
    create(&z(crate::file::ansi_arg(app)), &z(crate::file::ansi_arg(cmd)), inherit != 0, flags, env, cwd.as_deref(), s, &desktop, &title, pi)
}

// ----------------------------------------------------------- waiting ----

const WAIT_FAILED: u32 = u32::MAX;

#[unsafe(no_mangle)]
pub extern "system" fn WaitForSingleObjectEx(h: usize, ms: u32, alertable: i32) -> u32 {
    let t = nt::timeout_ms(ms);
    // SAFETY: the kernel checks the handle.
    let s = unsafe { nt::NtWaitForSingleObject(crate::file::std_handle(h), u8::from(alertable != 0), nt::timeout_ptr(&t)) };
    if s < 0 {
        fail(s);
        return WAIT_FAILED;
    }
    // WAIT_OBJECT_0, WAIT_ABANDONED, WAIT_IO_COMPLETION and WAIT_TIMEOUT
    // have the NTSTATUS values.
    s as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn WaitForSingleObject(h: usize, ms: u32) -> u32 {
    WaitForSingleObjectEx(h, ms, 0)
}

/// PROCESS_BASIC_INFORMATION.
#[repr(C)]
#[derive(Default)]
struct BasicInformation {
    exit_status: i32,
    peb: usize,
    affinity: usize,
    base_priority: i32,
    process_id: usize,
    parent_id: usize,
}

fn basic(h: usize) -> Option<BasicInformation> {
    let mut b = BasicInformation::default();
    // SAFETY: a buffer of the class's size.
    let s = unsafe { nt::NtQueryInformationProcess(h, 0, (&raw mut b).cast(), size_of::<BasicInformation>() as u32, core::ptr::null_mut()) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(b)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExitCodeProcess(h: usize, code: *mut u32) -> i32 {
    let Some(b) = basic(h) else { return 0 };
    if !code.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *code = b.exit_status as u32 };
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessId(h: usize) -> u32 {
    basic(h).map_or(0, |b| b.process_id as u32)
}
