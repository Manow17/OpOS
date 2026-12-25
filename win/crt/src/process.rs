//! `<process.h>`: starting programs with `_spawn*`, `_exec*` and `system`,
//! and waiting for them.
//!
//! Measured on Windows: the arguments become the command line as they are,
//! with a blank between them and no quotes added. A name without an
//! extension is tried with .com, .exe, .bat and .cmd. A list of variables
//! gets the drives' current folders (`=C:`) in front and `SystemRoot`
//! behind it unless it is there. `_exec*` ends this process with 0 once the
//! program runs. (The UCRT of Windows crashes when a list is given and this
//! process has no `=C:` variable; here that works.)
//!
//! `system` and `_popen` run the shell that `COMSPEC` names, or else
//! cmd.exe, or else OpOS's own, opsh.exe. So there always is one, and
//! `system(NULL)` says so, where Windows looks only for `COMSPEC`'s file.

use crate::exit::_exit;
use crate::inherit;
use crate::misc::invalid;
use crate::state::{self, EACCES, ECHILD, EINVAL, ENOENT};
use crate::string::len;
use crate::sys::{self, INVALID_FILE_ATTRIBUTES, StartupInfo};
use crate::text::{Text, filled, trimmed};
use alloc::vec::Vec;

// The ways to start a program (`_P_WAIT` ...).
const P_WAIT: i32 = 0;
const P_OVERLAY: i32 = 2;
const P_DETACH: i32 = 4;

/// What a name without an extension gets, in this order.
const EXTENSIONS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];
/// The shells after the one `COMSPEC` names.
const SHELLS: [&str; 2] = ["cmd.exe", "opsh.exe"];

const BLANK: u16 = b' ' as u16;
const QUOTE: u16 = b'"' as u16;

/// The identifier of this process.
#[unsafe(no_mangle)]
pub extern "C" fn _getpid() -> i32 {
    // SAFETY: plain call.
    unsafe { sys::GetCurrentProcessId() as i32 }
}

// ------------------------------------------------------------ starting ----

/// Starts a program: `image`, or without one what the command line names.
/// Returns the process's handle, or errno, which is set.
pub(crate) fn create(image: Option<&[u16]>, line: &[u16], environment: Option<&[u16]>, detached: bool, si: &StartupInfo) -> Result<usize, i32> {
    const DETACHED_PROCESS: u32 = 0x8;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
    let z = |s: &[u16]| s.iter().copied().chain([0]).collect::<Vec<u16>>();
    let (image, mut line) = (image.map(z), z(line));
    let flags = CREATE_UNICODE_ENVIRONMENT | if detached { DETACHED_PROCESS } else { 0 };
    let mut pi = sys::ProcessInformation::default();
    // SAFETY: NUL-terminated strings, a double-NUL-terminated block and our
    // structures.
    let ok = unsafe {
        sys::CreateProcessW(
            image.as_ref().map_or(core::ptr::null(), |s| s.as_ptr()),
            line.as_mut_ptr(),
            0,
            0,
            1,
            flags,
            environment.map_or(core::ptr::null(), <[u16]>::as_ptr),
            core::ptr::null(),
            si,
            &mut pi,
        )
    };
    if ok == 0 {
        state::set_last_error();
        return Err(state::thread().errno);
    }
    // SAFETY: our handle.
    unsafe { sys::CloseHandle(pi.thread) };
    Ok(pi.process)
}

/// What `_spawn*` was asked to start.
struct Program {
    arguments: Vec<Vec<u16>>,
    environment: Option<Vec<u16>>,
    detached: bool,
}

impl Program {
    /// Starts `image`, or without one the program `line` names, with this
    /// program's descriptors.
    fn create(&self, image: Option<&[u16]>, line: &[u16]) -> Result<usize, i32> {
        let descriptors = inherit::block(self.detached);
        let mut si = StartupInfo::new();
        si.reserved2_size = descriptors.len() as u16;
        si.reserved2 = descriptors.as_ptr();
        create(image, line, self.environment.as_deref(), self.detached, &si)
    }

    /// Starts the file `name`, or `name` with one of the extensions.
    fn start(&self, name: &[u16]) -> Result<usize, i32> {
        let line = self.arguments.join(&BLANK);
        if name[file_part(name)..].contains(&u16::from(b'.')) {
            return self.create(Some(name), &line);
        }
        let files = EXTENSIONS.iter().map(|e| name.iter().copied().chain(e.encode_utf16()).collect::<Vec<u16>>());
        for file in files {
            if exists(&file) {
                return self.create(Some(&file), &line);
            }
        }
        Err(state::fail(ENOENT))
    }

    /// Starts `name` from the current folder or one of `PATH`, or else a
    /// program of the system itself, which is in no folder.
    fn search(&self, name: &[u16]) -> Result<usize, i32> {
        let here = self.start(name);
        if here != Err(ENOENT) || file_part(name) != 0 {
            return here;
        }
        let path = variable("PATH").unwrap_or_default();
        for folder in path.split(|&c| c == u16::from(b';')) {
            let mut file: Vec<u16> = folder.iter().copied().filter(|&c| c != QUOTE).collect();
            if file.is_empty() {
                continue;
            }
            if file_part(&file) != file.len() {
                file.push(u16::from(b'\\'));
            }
            file.extend_from_slice(name);
            let started = self.start(&file);
            if started != Err(ENOENT) {
                return started;
            }
        }
        let mut words = self.arguments.clone();
        words[0] = quoted(name);
        self.create(None, &words.join(&BLANK))
    }
}

/// Where the file name of a path starts.
fn file_part(path: &[u16]) -> usize {
    path.iter().rposition(|&c| [b'\\', b'/', b':'].map(u16::from).contains(&c)).map_or(0, |i| i + 1)
}

fn exists(file: &[u16]) -> bool {
    let file: Vec<u16> = file.iter().copied().chain([0]).collect();
    // SAFETY: a NUL-terminated name.
    unsafe { sys::GetFileAttributesW(file.as_ptr()) != INVALID_FILE_ATTRIBUTES }
}

/// A word of a command line, in quotes if it has blanks.
fn quoted(word: &[u16]) -> Vec<u16> {
    if word.contains(&BLANK) { [&[QUOTE][..], word, &[QUOTE]].concat() } else { word.to_vec() }
}

/// The value of an environment variable that is there and not empty.
fn variable(name: &str) -> Option<Vec<u16>> {
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a NUL-terminated name and a buffer of n units.
    filled(|n, buf| unsafe { sys::GetEnvironmentVariableW(name.as_ptr(), buf, n) })
}

/// The strings of a table that ends with a null pointer.
///
/// # Safety
/// `table` is such a table of NUL-terminated strings.
unsafe fn strings<C: Text>(table: *const *const C) -> Vec<Vec<u16>> {
    // SAFETY: the caller's table.
    (0..).map(|i| unsafe { *table.add(i) }).take_while(|s| !s.is_null()).map(|s| trimmed(&unsafe { C::to_wide(s) }).to_vec()).collect()
}

/// The environment block of a list of variables.
fn environment(variables: &[Vec<u16>]) -> Vec<u16> {
    let mut block = Vec::new();
    let mut add = |variable: &[u16]| {
        block.extend_from_slice(variable);
        block.push(0);
    };
    // SAFETY: the process's block: strings up to an empty one.
    unsafe {
        let own = sys::GetEnvironmentStringsW();
        let mut p = own.cast_const();
        while !p.is_null() && *p != 0 {
            let variable = core::slice::from_raw_parts(p, len(p));
            if variable[0] == u16::from(b'=') {
                add(variable);
            }
            p = p.add(variable.len() + 1);
        }
        if !own.is_null() {
            sys::FreeEnvironmentStringsW(own);
        }
    }
    variables.iter().filter(|v| !v.is_empty()).for_each(|v| add(v));
    const ROOT: &str = "SystemRoot=";
    let is_root = |v: &Vec<u16>| v.len() >= ROOT.len() && v.iter().zip(ROOT.bytes()).all(|(&c, r)| u8::try_from(c).is_ok_and(|c| c.eq_ignore_ascii_case(&r)));
    if !variables.iter().any(is_root) {
        if let Some(value) = variable("SystemRoot") {
            add(&ROOT.encode_utf16().chain(value).collect::<Vec<u16>>());
        }
    }
    block.extend([0, 0]);
    block
}

/// Waits for a program to end and closes its handle: the exit code, or
/// errno, which is set.
pub(crate) fn wait(process: usize) -> Result<i32, i32> {
    const INFINITE: u32 = u32::MAX;
    const ERROR_INVALID_HANDLE: u32 = 6;
    let mut code = 0u32;
    // SAFETY: plain calls and our variable.
    unsafe {
        if sys::WaitForSingleObject(process, INFINITE) == 0 && sys::GetExitCodeProcess(process, &mut code) != 0 {
            sys::CloseHandle(process);
            return Ok(code as i32);
        }
        if sys::GetLastError() == ERROR_INVALID_HANDLE {
            return Err(state::fail(ECHILD));
        }
    }
    state::set_last_error();
    Err(state::thread().errno)
}

/// `_spawn*`: the exit code, the process's handle or 0, as `mode` asks;
/// -1 after an error.
///
/// # Safety
/// `name` is null or a string, `arguments` and `variables` null or tables of
/// strings that end with a null pointer.
unsafe fn spawn<C: Text>(mode: i32, name: *const C, arguments: *const *const C, variables: *const *const C, search: bool) -> isize {
    // SAFETY: the caller's strings and tables.
    let (name, program) = unsafe {
        let empty = |s: *const C| s.is_null() || len(s) == 0;
        if empty(name) || arguments.is_null() || empty(*arguments) || !(P_WAIT..=P_DETACH).contains(&mode) {
            invalid(EINVAL);
            return -1;
        }
        let environment = (!variables.is_null()).then(|| environment(&strings(variables)));
        (C::to_wide(name), Program { arguments: strings(arguments), environment, detached: mode == P_DETACH })
    };
    let name = trimmed(&name);
    let Ok(process) = (if search { program.search(name) } else { program.start(name) }) else { return -1 };
    match mode {
        P_WAIT => wait(process).map_or(-1, |code| code as isize),
        P_OVERLAY => _exit(0),
        P_DETACH => {
            // SAFETY: our handle.
            unsafe { sys::CloseHandle(process) };
            0
        }
        _ => process as isize,
    }
}

/// `_cwait`: waits for a program that `_spawn*` started and stores its exit
/// code (-1 after an error).
///
/// # Safety
/// `status` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _cwait(status: *mut i32, process: isize, _action: i32) -> isize {
    // -1 and -2 are this process and thread themselves; msvcrt.dll leaves
    // the status alone then.
    let own = matches!(process, -2 | -1);
    let ended = if own { Err(state::fail(ECHILD)) } else { wait(process as usize) };
    if !status.is_null() && (state::ucrt() || !own) {
        // SAFETY: the caller's variable.
        unsafe { *status = ended.unwrap_or(-1) };
    }
    if ended.is_ok() { process } else { -1 }
}

// ----------------------------------------------------------- the shell ----

/// Starts a shell that runs `command`: `start` gets its command line.
pub(crate) fn start_shell(command: &[u16], mut start: impl FnMut(&[u16]) -> Result<usize, i32>) -> Result<usize, i32> {
    let shells = variable("COMSPEC").into_iter().chain(SHELLS.iter().map(|s| s.encode_utf16().collect()));
    let mut started = Err(ENOENT);
    for shell in shells {
        let line: Vec<u16> = quoted(&shell).into_iter().chain(" /c ".encode_utf16()).chain(command.iter().copied()).collect();
        started = start(&line);
        if !matches!(started, Err(ENOENT | EACCES)) {
            break;
        }
    }
    started
}

/// `system`: the shell's exit code, or -1 if none runs. Not 0 without a
/// command: there is a shell.
///
/// # Safety
/// `command` is null or a string.
unsafe fn run<C: Text>(command: *const C) -> i32 {
    if command.is_null() {
        return 1;
    }
    // SAFETY: the caller's string.
    let command = unsafe { C::to_wide(command) };
    let errno = state::thread().errno;
    let shell = Program { arguments: Vec::new(), environment: None, detached: false };
    match start_shell(trimmed(&command), |line| shell.create(None, line)) {
        Ok(process) => {
            // Nothing is wrong if only the first shell was not there.
            state::set_errno(errno);
            wait(process).unwrap_or(-1)
        }
        Err(_) => -1,
    }
}

// ----------------------------------------------------- the C functions ----

macro_rules! programs {
    (@e $char:ty: $($spawn:ident, $exec:ident, $search:literal;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spawn(mode: i32, name: *const $char, arguments: *const *const $char, variables: *const *const $char) -> isize {
            // SAFETY: the caller's string and tables.
            unsafe { spawn(mode, name, arguments, variables, $search) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $exec(name: *const $char, arguments: *const *const $char, variables: *const *const $char) -> isize {
            // SAFETY: as above.
            unsafe { spawn(P_OVERLAY, name, arguments, variables, $search) }
        }
    )*};
    (@ $char:ty: $($spawn:ident, $exec:ident, $search:literal;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $spawn(mode: i32, name: *const $char, arguments: *const *const $char) -> isize {
            // SAFETY: the caller's string and table.
            unsafe { spawn(mode, name, arguments, core::ptr::null(), $search) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $exec(name: *const $char, arguments: *const *const $char) -> isize {
            // SAFETY: as above.
            unsafe { spawn(P_OVERLAY, name, arguments, core::ptr::null(), $search) }
        }
    )*};
    ($($char:ty: $system:ident, $spawnv:ident, $spawnve:ident, $spawnvp:ident, $spawnvpe:ident, $execv:ident, $execve:ident, $execvp:ident, $execvpe:ident;)*) => {$(
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $system(command: *const $char) -> i32 {
            // SAFETY: the caller's string.
            unsafe { run(command) }
        }

        programs! { @ $char: $spawnv, $execv, false; $spawnvp, $execvp, true; }
        programs! { @e $char: $spawnve, $execve, false; $spawnvpe, $execvpe, true; }
    )*};
}

programs! {
    u8: system, _spawnv, _spawnve, _spawnvp, _spawnvpe, _execv, _execve, _execvp, _execvpe;
    u16: _wsystem, _wspawnv, _wspawnve, _wspawnvp, _wspawnvpe, _wexecv, _wexecve, _wexecvp, _wexecvpe;
}
