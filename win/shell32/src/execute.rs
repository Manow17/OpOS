//! Starting programs and opening documents: ShellExecute, ShellExecuteEx,
//! FindExecutable.
//!
//! Only what is asked for is started, nothing by a guess:
//!
//! * a program (`.exe`), with its parameters, in the folder given. A name
//!   without a folder is looked for in the folder given, the current one,
//!   the `App Paths` of the registry and PATH, then among OpOS's own
//!   programs; `.exe` is added to a name without an extension;
//! * a document, with the program OpOS's File Manager opens it with
//!   (`desktop/applib`'s `assoc.rs`: Notepad or the Image Viewer).
//!
//! The rest fails with ERROR_NO_ASSOCIATION, as on a Windows without a
//! program for it: addresses (`https:`, there is no browser), folders, other
//! documents, verbs a file has not. OpOS has one user, who may do
//! everything: `runas` starts a program as `open` does.
//!
//! Measured on Windows 11 (win/tests/c/shexec.c): success has instance 42
//! and leaves the last error 0; a program or folder that is not there is
//! ERROR_FILE_NOT_FOUND whichever part is missing; for a folder to start in
//! that is not there its drive's root is taken; the command line is the
//! program's path in quotes, a space and the parameters as they are. No
//! error is shown to the user here, whatever the flags.

use crate::idlist;
use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_applib::assoc::{self, Opener};
use opos_rtl::nls;
use opos_shelltext::{from_ansi, narrow, put, put_ansi, same, to_ansi, utf16, wide, zero_ended};

const SEE_MASK_IDLIST: u32 = 0x4;
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
const SEE_MASK_DOENVSUBST: u32 = 0x200;
const SEE_MASK_NO_CONSOLE: u32 = 0x8000;

const CREATE_NEW_CONSOLE: u32 = 0x10;
const STARTF_USESHOWWINDOW: u32 = 0x1;

/// What ShellExecute returns: more than 32 is success.
const STARTED: usize = 42;
const SE_ERR_ACCESSDENIED: usize = 5;
const SE_ERR_OOM: usize = 8;
const ERROR_BAD_FORMAT: usize = 11;
const SE_ERR_SHARE: usize = 26;
const SE_ERR_NOASSOC: usize = 31;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_SHARING_VIOLATION: u32 = 32;
const ERROR_BAD_EXE_FORMAT: u32 = 193;

const HKEY_CURRENT_USER: usize = 0xFFFF_FFFF_8000_0001;
const HKEY_LOCAL_MACHINE: usize = 0xFFFF_FFFF_8000_0002;
const RRF_RT_REG_SZ: u32 = 0x2;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegGetValueW(key: usize, sub: *const u16, name: *const u16, flags: u32, kind: *mut u32, data: *mut u16, size: *mut u32) -> i32;
}

/// What to start.
struct Request {
    verb: Vec<u16>,
    file: Vec<u16>,
    parameters: Vec<u16>,
    folder: Vec<u16>,
    show: i32,
    mask: u32,
}

/// Whether `name` ends with `extension` (with its point, lower case).
fn has_extension(name: &[u16], extension: &str) -> bool {
    let e = utf16(extension);
    name.len() >= e.len() && name[name.len() - e.len()..].iter().zip(&e).all(|(&a, &b)| nls::lower(a) == b)
}

/// The number ShellExecute returns for error `e`.
fn instance(e: u32) -> usize {
    match e {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => e as usize,
        ERROR_NOT_ENOUGH_MEMORY => SE_ERR_OOM,
        ERROR_SHARING_VIOLATION => SE_ERR_SHARE,
        ERROR_NO_ASSOCIATION => SE_ERR_NOASSOC,
        ERROR_BAD_EXE_FORMAT => ERROR_BAD_FORMAT,
        _ => SE_ERR_ACCESSDENIED,
    }
}

/// `s` with its `%NAME%`s replaced.
fn expand(s: &[u16]) -> Vec<u16> {
    let z = zero_ended(s);
    // SAFETY: a NUL-terminated string, and a buffer of the size asked for.
    unsafe {
        let n = ExpandEnvironmentStringsW(z.as_ptr(), core::ptr::null_mut(), 0);
        let mut out = alloc::vec![0u16; n as usize];
        ExpandEnvironmentStringsW(z.as_ptr(), out.as_mut_ptr(), n);
        wide(zero_ended(&out).as_ptr()).to_vec()
    }
}

/// Whether `name` is an address: a scheme of two characters or more and a
/// colon (`C:` is a drive).
fn is_address(name: &[u16]) -> bool {
    let scheme = |c: &u16| u8::try_from(*c).is_ok_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c));
    name.iter().position(|&c| c == COLON).is_some_and(|i| i > 1 && name[..i].iter().all(scheme))
}

/// The program registered as `name` under `App Paths`, if any.
fn app_path(name: &[u16]) -> Option<Vec<u16>> {
    let key = zero_ended(&[&utf16(r"Software\Microsoft\Windows\CurrentVersion\App Paths\")[..], name].concat());
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| {
        let mut value = [0u16; MAX_PATH];
        let mut size = size_of_val(&value) as u32;
        // SAFETY: NUL-terminated names and a buffer of `size` bytes.
        let e = unsafe { RegGetValueW(root, key.as_ptr(), core::ptr::null(), RRF_RT_REG_SZ, core::ptr::null_mut(), value.as_mut_ptr(), &mut size) };
        let n = value.iter().position(|&c| c == 0)?;
        let path: Vec<u16> = value[..n].iter().copied().filter(|&c| c != u16::from(b'"')).collect();
        (e == 0 && is_file(&path)).then_some(path)
    })
}

/// Where the file `name` is, looked for from `folder`: with `.exe` if it is
/// not there as it stands.
fn find(name: &[u16], folder: &[u16]) -> Option<Vec<u16>> {
    let part = name.iter().rposition(|&c| c == BACKSLASH || c == SLASH).map_or(name, |i| &name[i + 1..]);
    let mut names = alloc::vec![name.to_vec()];
    if !part.contains(&DOT) {
        names.push([name, &utf16(".exe")[..]].concat());
    }
    let there = |path: &[u16]| full_path(path).filter(|p| attributes(p).is_ok());
    let whole = matches!(name, [BACKSLASH, ..] | [_, COLON, ..]);
    if !whole && !folder.is_empty() {
        if let Some(p) = names.iter().find_map(|n| there(&join(folder, n))) {
            return Some(p);
        }
    }
    if let Some(p) = names.iter().find_map(|n| there(n)) {
        return Some(p);
    }
    if part.len() != name.len() || whole {
        return None;
    }
    let path = variable("PATH").unwrap_or_default();
    let folders: Vec<&[u16]> = path.split(|&c| c == u16::from(b';')).filter(|f| !f.is_empty()).collect();
    names.iter().find_map(|n| app_path(n)).or_else(|| folders.iter().find_map(|f| names.iter().find_map(|n| there(&join(f, n)))))
}

/// The program and command line for `r`: a null program (None) is one of
/// OpOS's own, which CreateProcess knows by the line's first word.
fn command(r: &Request) -> Result<(Option<Vec<u16>>, Vec<u16>), u32> {
    let verb = |v: &str| same(&r.verb, &utf16(v));
    let opens = r.verb.is_empty() || verb("open");
    if is_address(&r.file) {
        return Err(ERROR_NO_ASSOCIATION);
    }
    let with_parameters = |program: &[u16]| {
        let mut line = [&utf16("\"")[..], program, &utf16("\"")[..]].concat();
        if !r.parameters.is_empty() {
            line.push(u16::from(b' '));
            line.extend_from_slice(&r.parameters);
        }
        line
    };
    let Some(path) = find(&r.file, &r.folder) else {
        // A bare program name may be one of the system's.
        let bare = !r.file.iter().any(|c| [BACKSLASH, SLASH, COLON].contains(c));
        let point = r.file.contains(&DOT);
        if !bare || r.file.is_empty() || point && !has_extension(&r.file, ".exe") {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        if !opens && !verb("runas") {
            return Err(ERROR_NO_ASSOCIATION);
        }
        return Ok((None, with_parameters(&r.file)));
    };
    if has_extension(&path, ".exe") && is_file(&path) {
        if !opens && !verb("runas") {
            return Err(ERROR_NO_ASSOCIATION);
        }
        let line = with_parameters(&path);
        return Ok((Some(path), line));
    }
    if is_folder(&path) || !opens {
        return Err(ERROR_NO_ASSOCIATION);
    }
    let text = String::from_utf16(&path).map_err(|_| ERROR_NO_ASSOCIATION)?;
    assoc::command(&text).map(|line| (None, utf16(&line))).ok_or(ERROR_NO_ASSOCIATION)
}

/// The folder to start in for `folder`: the drive's root if a whole path is
/// not there, None (the current one) if another name is not.
fn start_folder(folder: &[u16]) -> Option<Vec<u16>> {
    match folder {
        _ if is_folder(folder) => Some(zero_ended(folder)),
        [_, COLON, BACKSLASH, ..] => Some(zero_ended(&folder[..3])),
        _ => None,
    }
}

/// Starts what `r` asks for; the process's handle, or the error.
fn start(r: &Request) -> Result<usize, u32> {
    let (program, line) = command(r)?;
    let program = program.map(|p| zero_ended(&p));
    let mut line = zero_ended(&line);
    let folder = start_folder(&r.folder);
    let si = StartupInfo { size: size_of::<StartupInfo>() as u32, flags: STARTF_USESHOWWINDOW, show: r.show as u16, ..Default::default() };
    let mut pi = ProcessInformation::default();
    let flags = if r.mask & SEE_MASK_NO_CONSOLE != 0 { 0 } else { CREATE_NEW_CONSOLE };
    let null = core::ptr::null;
    // SAFETY: NUL-terminated strings (or null), the line writable, and the
    // two structures.
    let ok = unsafe {
        CreateProcessW(program.as_ref().map_or(null(), |p| p.as_ptr()), line.as_mut_ptr(), 0, 0, 0, flags, 0, folder.as_ref().map_or(null(), |f| f.as_ptr()), &si, &mut pi)
    };
    if ok == 0 {
        return Err(match last_error() {
            ERROR_PATH_NOT_FOUND => ERROR_FILE_NOT_FOUND,
            0 => ERROR_ACCESS_DENIED,
            e => e,
        });
    }
    // SAFETY: a handle CreateProcess gave.
    unsafe { CloseHandle(pi.thread) };
    Ok(pi.process)
}

/// `name` without the quotes around it.
fn unquoted(name: &[u16]) -> Vec<u16> {
    const QUOTE: u16 = b'"' as u16;
    match name {
        [QUOTE, inner @ .., QUOTE] => inner.to_vec(),
        _ => name.to_vec(),
    }
}

/// SHELLEXECUTEINFO, for both kinds of strings.
#[repr(C)]
pub struct ExecuteInfo<C> {
    size: u32,
    mask: u32,
    owner: usize,
    verb: *const C,
    file: *const C,
    parameters: *const C,
    folder: *const C,
    show: i32,
    instance: usize,
    list: *const c_void,
    class: *const C,
    class_key: usize,
    hot_key: u32,
    icon: usize,
    process: usize,
}
const _: () = assert!(size_of::<ExecuteInfo<u16>>() == 112);

/// ShellExecuteEx for either kind of strings.
///
/// # Safety
/// `info` is null or as ShellExecuteEx wants it; `read` reads one of its
/// strings.
unsafe fn execute<C>(info: *mut ExecuteInfo<C>, read: impl Fn(*const C) -> Vec<u16>) -> i32 {
    // SAFETY: the caller's structure, its size checked first.
    unsafe {
        if info.is_null() || (*info).size as usize != size_of::<ExecuteInfo<C>>() {
            set_error(ERROR_ACCESS_DENIED);
            if !info.is_null() {
                (*info).instance = SE_ERR_ACCESSDENIED;
            }
            return 0;
        }
        let i = &mut *info;
        let file = if i.mask & SEE_MASK_IDLIST != 0 && i.file.is_null() { idlist::path_of(i.list).unwrap_or_default() } else { unquoted(&read(i.file)) };
        let mut r = Request { verb: read(i.verb), file, parameters: read(i.parameters), folder: read(i.folder), show: i.show, mask: i.mask };
        if r.mask & SEE_MASK_DOENVSUBST != 0 {
            r.file = expand(&r.file);
            r.folder = expand(&r.folder);
        }
        i.process = 0;
        match start(&r) {
            Ok(process) => {
                if r.mask & SEE_MASK_NOCLOSEPROCESS != 0 {
                    i.process = process;
                } else {
                    CloseHandle(process);
                }
                i.instance = STARTED;
                set_error(0);
                1
            }
            Err(e) => {
                i.instance = instance(e);
                set_error(e);
                0
            }
        }
    }
}

/// ShellExecuteExW.
///
/// # Safety
/// `info` is null or a SHELLEXECUTEINFOW whose strings are null or
/// NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteExW(info: *mut ExecuteInfo<u16>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { execute(info, |p| wide(p).to_vec()) }
}

/// ShellExecuteExA.
///
/// # Safety
/// `info` is null or a SHELLEXECUTEINFOA whose strings are null or
/// NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteExA(info: *mut ExecuteInfo<u8>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { execute(info, |p| from_ansi(narrow(p))) }
}

/// ShellExecute's request, started: more than 32, or the error.
fn execute_plain(r: &Request) -> usize {
    match start(r) {
        Ok(process) => {
            // SAFETY: a handle CreateProcess gave.
            unsafe { CloseHandle(process) };
            set_error(0);
            STARTED
        }
        Err(e) => {
            set_error(e);
            instance(e)
        }
    }
}

/// ShellExecuteW.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteW(_owner: usize, verb: *const u16, file: *const u16, parameters: *const u16, folder: *const u16, show: i32) -> usize {
    // SAFETY: the caller's strings.
    let r = unsafe { Request { verb: wide(verb).to_vec(), file: unquoted(wide(file)), parameters: wide(parameters).to_vec(), folder: wide(folder).to_vec(), show, mask: 0 } };
    execute_plain(&r)
}

/// ShellExecuteA.
///
/// # Safety
/// The strings are null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteA(_owner: usize, verb: *const u8, file: *const u8, parameters: *const u8, folder: *const u8, show: i32) -> usize {
    // SAFETY: the caller's strings.
    let read = |p| from_ansi(unsafe { narrow(p) });
    execute_plain(&Request { verb: read(verb), file: unquoted(&read(file)), parameters: read(parameters), folder: read(folder), show, mask: 0 })
}

/// The program that opens `file`, or what FindExecutable returns instead.
fn executable(file: &[u16], folder: &[u16]) -> Result<Vec<u16>, usize> {
    let path = find(file, folder).ok_or(ERROR_FILE_NOT_FOUND as usize)?;
    if is_folder(&path) {
        return Err(SE_ERR_NOASSOC);
    }
    let program = match assoc::opener(&String::from_utf16_lossy(&path)) {
        Opener::Run => return Ok(path),
        Opener::Viewer => assoc::VIEWER,
        Opener::Notepad => assoc::NOTEPAD,
        Opener::Nothing => return Err(SE_ERR_NOASSOC),
    };
    Ok(utf16(program))
}

/// FindExecutableW: the program a document opens with, an empty string if
/// there is none.
///
/// # Safety
/// `file` and `folder` are null or NUL-terminated; `out` is null or takes
/// MAX_PATH units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindExecutableW(file: *const u16, folder: *const u16, out: *mut u16) -> usize {
    // SAFETY: the caller's pointers; only a path that fits is written.
    unsafe {
        let found = executable(wide(file), wide(folder));
        if !out.is_null() {
            put(out, found.as_deref().ok().filter(|p| p.len() < MAX_PATH).unwrap_or(&[]));
        }
        found.err().unwrap_or(STARTED)
    }
}

/// FindExecutableA.
///
/// # Safety
/// `file` and `folder` are null or NUL-terminated; `out` is null or takes
/// MAX_PATH bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindExecutableA(file: *const u8, folder: *const u8, out: *mut u8) -> usize {
    // SAFETY: the caller's pointers; only a path that fits is written.
    unsafe {
        let found = executable(&from_ansi(narrow(file)), &from_ansi(narrow(folder)));
        if !out.is_null() {
            put_ansi(out, &to_ansi(found.as_deref().ok().filter(|p| p.len() < MAX_PATH).unwrap_or(&[])));
        }
        found.err().unwrap_or(STARTED)
    }
}
