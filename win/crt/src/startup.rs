//! What a program's start-up code asks the runtime for: `argv`, the
//! environment arrays, the command line, and running initialiser tables.
//!
//! msvcrt programs call `__getmainargs`/`__wgetmainargs`; UCRT programs
//! call `_configure_narrow_argv` and read `__p___argc()`/`__p___argv()`.
//! The splitting rules differ between the two (see
//! [`opos_rtl::cmdline`]). An empty command line gives the program's path
//! as `argv[0]`. Both environment arrays leave out the `=C:=C:\dir` style
//! entries, as the Microsoft runtimes do.

use crate::state;
use crate::stdio::{ENV_LOCK, LOCKS};
use crate::sys;
use alloc::vec::Vec;
use core::ptr::null_mut;

#[unsafe(no_mangle)]
pub static mut __argc: i32 = 0;
#[unsafe(no_mangle)]
pub static mut __argv: *mut *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut __wargv: *mut *mut u16 = null_mut();
#[unsafe(no_mangle)]
pub static mut _environ: *mut *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut _wenviron: *mut *mut u16 = null_mut();
/// The environment as it was at start-up (passed to `main`'s third
/// parameter).
#[unsafe(no_mangle)]
pub static mut __initenv: *mut *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut __winitenv: *mut *mut u16 = null_mut();
#[unsafe(no_mangle)]
pub static mut _acmdln: *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut _wcmdln: *mut u16 = null_mut();
#[unsafe(no_mangle)]
pub static mut _pgmptr: *mut u8 = null_mut();
#[unsafe(no_mangle)]
pub static mut _wpgmptr: *mut u16 = null_mut();

/// Process attach: the command lines, the program name and the
/// environment.
pub fn init() {
    // SAFETY: process attach, one thread.
    unsafe {
        _acmdln = sys::GetCommandLineA() as *mut u8;
        _wcmdln = sys::GetCommandLineW() as *mut u16;
        let mut path = [0u16; 520];
        let n = sys::GetModuleFileNameW(0, path.as_mut_ptr(), path.len() as u32) as usize;
        let wide: Vec<u16> = path[..n.min(path.len())].iter().copied().chain([0]).collect();
        _wpgmptr = leak_one(&wide);
        _pgmptr = leak_one(&sys::wide_to_ansi(&wide[..wide.len() - 1]));
        build_environment();
        __initenv = _environ;
        __winitenv = _wenviron;
    }
}

/// A never-freed copy of a string (given with its terminator).
fn leak_one<C: Copy>(s: &[C]) -> *mut C {
    let p = crate::heap::alloc(s.len() * size_of::<C>(), false) as *mut C;
    if !p.is_null() {
        // SAFETY: a fresh block of the right size.
        unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len()) };
    }
    p
}

/// Copies NUL-terminated strings into one never-freed block: a
/// null-terminated array of pointers followed by the strings. Each slice
/// must end with its terminator.
fn leak<C: Copy>(strings: &[&[C]]) -> *mut *mut C {
    let ptrs = (strings.len() + 1) * size_of::<usize>();
    let chars: usize = strings.iter().map(|s| s.len()).sum();
    let block = crate::heap::alloc(ptrs + chars * size_of::<C>(), false);
    if block.is_null() {
        return null_mut();
    }
    let table = block as *mut *mut C;
    // SAFETY: the block holds the table and the strings.
    unsafe {
        let mut at = block.add(ptrs) as *mut C;
        for (i, s) in strings.iter().enumerate() {
            core::ptr::copy_nonoverlapping(s.as_ptr(), at, s.len());
            *table.add(i) = at;
            at = at.add(s.len());
        }
        *table.add(strings.len()) = null_mut();
    }
    table
}

/// The units of a NUL-terminated string, terminator included.
///
/// # Safety
/// `s` is a NUL-terminated string.
unsafe fn with_nul<'a, C: Copy + Default + PartialEq>(s: *const C) -> &'a [C] {
    let mut n = 0;
    // SAFETY: the caller's contract.
    while unsafe { *s.add(n) } != C::default() {
        n += 1;
    }
    unsafe { core::slice::from_raw_parts(s, n + 1) }
}

fn split<C: Copy + Default + PartialEq + Into<u32> + From<u8>>(line: *const C, program: *const C) -> *mut *mut C {
    // SAFETY: the saved command line and program name are NUL-terminated.
    let line = unsafe { with_nul(line) };
    let line = &line[..line.len() - 1];
    let mut args: Vec<Vec<C>> = if line.is_empty() {
        // SAFETY: as above.
        alloc::vec![unsafe { with_nul(program) }.to_vec()]
    } else {
        let mut v = opos_rtl::cmdline::split(line, state::ucrt());
        for a in &mut v {
            a.push(C::default());
        }
        v
    };
    if args.is_empty() {
        args.push(alloc::vec![C::default()]);
    }
    let refs: Vec<&[C]> = args.iter().map(|a| &a[..]).collect();
    leak(&refs)
}

fn count<T>(table: *mut *mut T) -> i32 {
    let mut n = 0;
    // SAFETY: a null-terminated table from `leak`.
    while !table.is_null() && unsafe { !(*table.add(n)).is_null() } {
        n += 1;
    }
    n as i32
}

/// Builds `__argv` (once).
pub fn narrow_argv() {
    // SAFETY: start-up runs on one thread; the strings were saved at attach.
    unsafe {
        if __argv.is_null() {
            __argv = split(_acmdln, _pgmptr);
            __argc = count(__argv);
        }
    }
}

/// Builds `__wargv` (once).
pub fn wide_argv() {
    // SAFETY: as above.
    unsafe {
        if __wargv.is_null() {
            __wargv = split(_wcmdln, _wpgmptr);
            __argc = count(__wargv);
        }
    }
}

// ------------------------------------------------------------ environment ----

/// Fills `_environ` and `_wenviron` from the process environment.
fn build_environment() {
    let mut wide: Vec<Vec<u16>> = Vec::new();
    // SAFETY: the environment block is double-NUL terminated.
    unsafe {
        let block = sys::GetEnvironmentStringsW();
        if !block.is_null() {
            let mut p = block as *const u16;
            while *p != 0 {
                let s = with_nul(p);
                if s[0] != u16::from(b'=') {
                    wide.push(s.to_vec());
                }
                p = p.add(s.len());
            }
            sys::FreeEnvironmentStringsW(block);
        }
    }
    let narrow: Vec<Vec<u8>> = wide.iter().map(|w| sys::wide_to_ansi(&w[..w.len() - 1])).collect();
    // SAFETY: start-up, or under the environment lock.
    unsafe {
        _wenviron = leak(&wide.iter().map(|s| &s[..]).collect::<Vec<_>>());
        _environ = leak(&narrow.iter().map(|s| &s[..]).collect::<Vec<_>>());
    }
}

/// The value of `name` in a narrow or wide environment table.
///
/// # Safety
/// `table` is null or a null-terminated table of NUL-terminated strings.
unsafe fn lookup<C: Copy + Into<u32>>(table: *mut *mut C, name: &[C]) -> *mut C {
    if table.is_null() || name.is_empty() {
        return null_mut();
    }
    let fold = |c: C| -> u32 {
        let c: u32 = c.into();
        if (0x61..=0x7A).contains(&c) { c - 0x20 } else { c }
    };
    let mut i = 0;
    // SAFETY: the caller's contract.
    unsafe {
        while !(*table.add(i)).is_null() {
            let e = *table.add(i);
            let mut k = 0;
            while k < name.len() && fold(*e.add(k)) == fold(name[k]) {
                k += 1;
            }
            if k == name.len() && (*e.add(k)).into() == u32::from(b'=') {
                return e.add(k + 1);
            }
            i += 1;
        }
    }
    null_mut()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn getenv(name: *const u8) -> *mut u8 {
    if name.is_null() {
        state::set_errno(state::EINVAL);
        return null_mut();
    }
    // SAFETY: the caller's string; the table under its lock.
    LOCKS[ENV_LOCK].with(|| unsafe { lookup(_environ, sys::cstr(name)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wgetenv(name: *const u16) -> *mut u16 {
    if name.is_null() {
        state::set_errno(state::EINVAL);
        return null_mut();
    }
    // SAFETY: as above.
    LOCKS[ENV_LOCK].with(|| unsafe {
        let s = with_nul(name);
        lookup(_wenviron, &s[..s.len() - 1])
    })
}

/// `_putenv("NAME=value")` (an empty value removes the variable): changes
/// the process environment and rebuilds both tables.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _putenv(s: *const u8) -> i32 {
    if s.is_null() {
        state::set_errno(state::EINVAL);
        return -1;
    }
    // SAFETY: the caller's string.
    let w = unsafe { sys::ansi_to_wide(s) };
    // SAFETY: a NUL-terminated wide string.
    unsafe { _wputenv(w.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _wputenv(s: *const u16) -> i32 {
    if s.is_null() {
        state::set_errno(state::EINVAL);
        return -1;
    }
    // SAFETY: the caller's string.
    let all = unsafe { with_nul(s) };
    let Some(eq) = all.iter().position(|&c| c == u16::from(b'=')).filter(|&i| i > 0) else {
        state::set_errno(state::EINVAL);
        return -1;
    };
    let name: Vec<u16> = all[..eq].iter().copied().chain([0]).collect();
    let value = &all[eq + 1..];
    let ok = LOCKS[ENV_LOCK].with(|| {
        // An empty value removes the variable.
        let v = if value.len() <= 1 { core::ptr::null() } else { value.as_ptr() };
        // SAFETY: NUL-terminated strings.
        let ok = unsafe { sys::SetEnvironmentVariableW(name.as_ptr(), v) } != 0 || v.is_null();
        if ok {
            build_environment();
        }
        ok
    });
    if ok {
        0
    } else {
        state::set_errno(state::ENOMEM);
        -1
    }
}

// ------------------------------------------------------- msvcrt start-up ----

/// msvcrt's `_startupinfo`.
#[repr(C)]
pub struct StartupInfo {
    pub new_mode: i32,
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __getmainargs(argc: *mut i32, argv: *mut *mut *mut u8, env: *mut *mut *mut u8, _wildcard: i32, info: *const StartupInfo) -> i32 {
    narrow_argv();
    // SAFETY: the caller's out pointers.
    unsafe {
        if !info.is_null() {
            crate::heap::_set_new_mode((*info).new_mode);
        }
        *argc = __argc;
        *argv = __argv;
        *env = _environ;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wgetmainargs(argc: *mut i32, argv: *mut *mut *mut u16, env: *mut *mut *mut u16, _wildcard: i32, info: *const StartupInfo) -> i32 {
    wide_argv();
    // SAFETY: as above.
    unsafe {
        if !info.is_null() {
            crate::heap::_set_new_mode((*info).new_mode);
        }
        *argc = __argc;
        *argv = __wargv;
        *env = _wenviron;
    }
    0
}

// --------------------------------------------------------- UCRT start-up ----

#[unsafe(no_mangle)]
pub extern "C" fn _configure_narrow_argv(_mode: i32) -> i32 {
    narrow_argv();
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _configure_wide_argv(_mode: i32) -> i32 {
    wide_argv();
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _initialize_narrow_environment() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _initialize_wide_environment() -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_initial_narrow_environment() -> *mut *mut u8 {
    // SAFETY: set at attach.
    unsafe { __initenv }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_initial_wide_environment() -> *mut *mut u16 {
    // SAFETY: set at attach.
    unsafe { __winitenv }
}

macro_rules! accessor {
    ($($name:ident -> $t:ty = $var:ident;)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> *mut $t {
            &raw mut $var
        }
    )*};
}

accessor! {
    __p___argc -> i32 = __argc;
    __p___argv -> *mut *mut u8 = __argv;
    __p___wargv -> *mut *mut u16 = __wargv;
    __p__environ -> *mut *mut u8 = _environ;
    __p__wenviron -> *mut *mut u16 = _wenviron;
    __p___initenv -> *mut *mut u8 = __initenv;
    __p___winitenv -> *mut *mut u16 = __winitenv;
    __p__acmdln -> *mut u8 = _acmdln;
    __p__wcmdln -> *mut u16 = _wcmdln;
    __p__pgmptr -> *mut u8 = _pgmptr;
    __p__wpgmptr -> *mut u16 = _wpgmptr;
}

/// What follows the program's name in `line`: the name ends at the first
/// character up to a space outside quotes (a quote toggles, anywhere in
/// the name), and all such characters after it are skipped (measured on
/// Windows: `"a.exe"x y` gives `y`, a leading space an empty name, a
/// control character counts as a space; trailing spaces stay).
///
/// # Safety
/// `line` is NUL-terminated.
unsafe fn after_program<C: Copy + Into<u32>>(line: *const C) -> *const C {
    let at = |i: usize| -> u32 {
        // SAFETY: up to the terminating NUL.
        unsafe { (*line.add(i)).into() }
    };
    let mut i = 0;
    let mut quoted = false;
    loop {
        match at(i) {
            0 => break,
            0x22 => quoted = !quoted,
            c if !quoted && c <= 0x20 => break,
            _ => {}
        }
        i += 1;
    }
    while at(i) != 0 && at(i) <= 0x20 {
        i += 1;
    }
    // SAFETY: within the string.
    unsafe { line.add(i) }
}

/// `_get_narrow_winmain_command_line`: the command line a `WinMain`
/// gets, the program's name taken off (the start-up code of MSVC's `/MD`
/// GUI programs asks for it).
#[unsafe(no_mangle)]
pub extern "C" fn _get_narrow_winmain_command_line() -> *mut u8 {
    // SAFETY: the process's command line, set at attach.
    unsafe { if _acmdln.is_null() { null_mut() } else { after_program(_acmdln) as *mut u8 } }
}

#[unsafe(no_mangle)]
pub extern "C" fn _get_wide_winmain_command_line() -> *mut u16 {
    // SAFETY: as above.
    unsafe { if _wcmdln.is_null() { null_mut() } else { after_program(_wcmdln) as *mut u16 } }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_pgmptr(out: *mut *mut u8) -> i32 {
    if out.is_null() {
        return state::EINVAL;
    }
    // SAFETY: the caller's out pointer.
    unsafe { *out = _pgmptr };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn _get_wpgmptr(out: *mut *mut u16) -> i32 {
    if out.is_null() {
        return state::EINVAL;
    }
    // SAFETY: as above.
    unsafe { *out = _wpgmptr };
    0
}

// ------------------------------------------------------ initialiser tables ----

type Pvfv = Option<unsafe extern "C" fn()>;
type Pifv = Option<unsafe extern "C" fn() -> i32>;

/// Calls every non-null function in [begin, end).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initterm(begin: *const Pvfv, end: *const Pvfv) {
    let mut p = begin;
    while p < end {
        // SAFETY: the caller's table of function pointers.
        unsafe {
            if let Some(f) = *p {
                f();
            }
            p = p.add(1);
        }
    }
}

/// Like `_initterm`; stops at the first function that returns non-zero and
/// returns that value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _initterm_e(begin: *const Pifv, end: *const Pifv) -> i32 {
    let mut p = begin;
    while p < end {
        // SAFETY: as above.
        unsafe {
            if let Some(f) = *p {
                let r = f();
                if r != 0 {
                    return r;
                }
            }
            p = p.add(1);
        }
    }
    0
}

// --------------------------------------------------------- program kind ----

static mut APP_TYPE: i32 = 0;

/// `_set_app_type` (UCRT) and `__set_app_type` (msvcrt): 1 console, 2 GUI.
#[unsafe(no_mangle)]
pub extern "C" fn _set_app_type(t: i32) {
    // SAFETY: a plain store at start-up.
    unsafe { APP_TYPE = t };
}

#[unsafe(no_mangle)]
pub extern "C" fn __set_app_type(t: i32) {
    _set_app_type(t);
}

#[unsafe(no_mangle)]
pub extern "C" fn _query_app_type() -> i32 {
    // SAFETY: a plain load.
    unsafe { APP_TYPE }
}
