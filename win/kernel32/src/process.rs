//! The process: command line, modules, exit.

use crate::error::{SetLastError, fail};
use crate::nt::{self, AnsiString, UnicodeString, params};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicPtr, Ordering};
use opos_winabi::params as PP;

/// The ANSI command line, made once at start-up (GetCommandLineA returns
/// the same pointer every time, as on Windows).
static COMMAND_LINE_A: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());

pub fn init() {
    let w = command_line_w();
    // SAFETY: the parameter block's command line.
    let units = unsafe { w.units() };
    // The ANSI code page, unit by unit, as Windows does
    // (RtlUnicodeStringToAnsiString: a surrogate pair gives two '?').
    let mut a = crate::nls::to_ansi(units);
    a.push(0);
    let p = a.leak().as_mut_ptr();
    COMMAND_LINE_A.store(p, Ordering::Release);
}

fn command_line_w() -> UnicodeString {
    // SAFETY: a field of the process parameters.
    unsafe { (params().add(PP::COMMAND_LINE) as *const UnicodeString).read() }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineW() -> *const u16 {
    command_line_w().buffer
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineA() -> *const u8 {
    COMMAND_LINE_A.load(Ordering::Acquire)
}

#[unsafe(no_mangle)]
pub extern "system" fn ExitProcess(code: u32) -> ! {
    // SAFETY: the other threads end, the DLLs are told, the process ends.
    unsafe { nt::RtlExitUserProcess(code) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcess() -> usize {
    usize::MAX
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThread() -> usize {
    usize::MAX - 1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessId() -> u32 {
    // SAFETY: a TEB field.
    unsafe { (nt::teb().add(opos_winabi::teb::CLIENT_ID_PROCESS) as *const usize).read() as u32 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentThreadId() -> u32 {
    // SAFETY: a TEB field.
    unsafe { (nt::teb().add(opos_winabi::teb::CLIENT_ID_THREAD) as *const usize).read() as u32 }
}

/// OpenProcess for the calling process only (a new handle to it, whatever
/// access is asked for: it has all). Other processes cannot be opened:
/// ERROR_INVALID_PARAMETER, as for an id no process has.
#[unsafe(no_mangle)]
pub extern "system" fn OpenProcess(_access: u32, inherit: i32, id: u32) -> usize {
    if id != GetCurrentProcessId() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut h = 0usize;
    let me = GetCurrentProcess();
    // SAFETY: a valid out pointer; the pseudo handle stands for this process.
    let ok = unsafe { crate::thread::DuplicateHandle(me, me, me, &mut h, 0, inherit, 2) };
    if ok == 0 { 0 } else { h }
}

fn wide_z(p: *const u16) -> &'static [u16] {
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { p.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` units.
    unsafe { core::slice::from_raw_parts(p, n) }
}

fn ansi_to_wide(p: *const u8) -> Vec<u16> {
    let mut v = Vec::new();
    let mut i = 0;
    loop {
        // SAFETY: the caller's NUL-terminated string.
        let b = unsafe { p.add(i).read() };
        if b == 0 {
            break;
        }
        v.push(u16::from(b));
        i += 1;
    }
    v
}

#[unsafe(no_mangle)]
pub extern "system" fn GetModuleHandleW(name: *const u16) -> usize {
    if name.is_null() {
        // SAFETY: a PEB field.
        return unsafe { (nt::peb().add(opos_winabi::peb::IMAGE_BASE_ADDRESS) as *const usize).read() };
    }
    let n = wide_z(name);
    let us = UnicodeString::new(n);
    let mut h = 0usize;
    // SAFETY: valid pointers.
    let s = unsafe { nt::LdrGetDllHandle(core::ptr::null(), core::ptr::null(), &us, &mut h) };
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn GetModuleHandleA(name: *const u8) -> usize {
    if name.is_null() {
        return GetModuleHandleW(core::ptr::null());
    }
    let mut w = ansi_to_wide(name);
    w.push(0);
    GetModuleHandleW(w.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadLibraryW(name: *const u16) -> usize {
    LoadLibraryExW(name, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadLibraryA(name: *const u8) -> usize {
    LoadLibraryExA(name, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadLibraryExA(name: *const u8, file: usize, flags: u32) -> usize {
    if name.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut w = ansi_to_wide(name);
    w.push(0);
    LoadLibraryExW(w.as_ptr(), file, flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize {
    use crate::dllpath as D;
    if name.is_null() || file != 0 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let n = wide_z(name);
    // As on Windows: unknown flags, the altered search path with a search
    // flag, and the DLL's own directory without a full path are refused.
    let search = flags & 0xFF00;
    if flags & !D::VALID_FLAGS != 0 || (flags & D::LOAD_WITH_ALTERED_SEARCH_PATH != 0 && search != 0) || (flags & 0x100 != 0 && !D::is_absolute(n)) {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let path = D::search_path(n, flags);
    if flags & D::DATA_FLAGS != 0 {
        return D::load_data_file(n, flags, path.as_deref());
    }
    let us = UnicodeString::new(n);
    let mut h = 0usize;
    // IMAGE_FILE_EXECUTABLE_IMAGE: DONT_RESOLVE_DLL_REFERENCES.
    let characteristics: u32 = if flags & D::DONT_RESOLVE_DLL_REFERENCES != 0 { 2 } else { 0 };
    // SAFETY: valid pointers.
    let s = unsafe { nt::LdrLoadDll(path.as_ref().map_or(core::ptr::null(), |p| p.as_ptr()), &characteristics, &us, &mut h) };
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeLibrary(module: usize) -> i32 {
    if crate::dllpath::free_data_file(module) {
        return 1;
    }
    // SAFETY: plain loader call.
    let s = unsafe { nt::LdrUnloadDll(module) };
    if s < 0 { fail(s) } else { 1 }
}

/// FreeLibrary, then ExitThread: for a thread that runs code of the DLL it
/// frees.
#[unsafe(no_mangle)]
pub extern "system" fn FreeLibraryAndExitThread(module: usize, code: u32) -> ! {
    FreeLibrary(module);
    crate::thread::ExitThread(code)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcAddress(module: usize, name: *const u8) -> usize {
    let mut addr = 0usize;
    let module = if module == 0 { GetModuleHandleW(core::ptr::null()) } else { module };
    // A "name" below 64 Ki is an ordinal.
    let s = if (name as usize) >> 16 == 0 {
        // SAFETY: valid pointers.
        unsafe { nt::LdrGetProcedureAddress(module, core::ptr::null(), name as usize as u32, &mut addr) }
    } else {
        let mut len = 0;
        // SAFETY: the caller's NUL-terminated name.
        while unsafe { name.add(len).read() } != 0 {
            len += 1;
        }
        let a = AnsiString { length: len as u16, maximum: len as u16, buffer: name };
        // SAFETY: valid pointers.
        unsafe { nt::LdrGetProcedureAddress(module, &a, 0, &mut addr) }
    };
    if s < 0 {
        fail(s);
        return 0;
    }
    addr
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateProcess(process: usize, code: u32) -> i32 {
    // SAFETY: the kernel checks the handle.
    let s = unsafe { nt::NtTerminateProcess(process, code as i32) };
    if s < 0 { fail(s) } else { 1 }
}

/// STARTUPINFOW (104 bytes; STARTUPINFOA has the same layout).
#[repr(C)]
pub struct StartupInfo {
    cb: u32,
    reserved: usize,
    pub desktop: *const u16,
    pub title: *const u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    pub flags: u32,
    pub show_window: u16,
    pub reserved2_size: u16,
    pub reserved2: *const u8,
    pub std_input: usize,
    pub std_output: usize,
    pub std_error: usize,
}

impl StartupInfo {
    /// One with nothing set.
    pub fn empty() -> Self {
        // SAFETY: integers and pointers, all valid as zero.
        let mut si: Self = unsafe { core::mem::zeroed() };
        si.cb = size_of::<Self>() as u32;
        si
    }
}

const STARTF_USESTDHANDLES: u32 = 0x100;

fn param<T: Copy>(off: usize) -> T {
    // SAFETY: a field of the process parameters.
    unsafe { (params().add(off) as *const T).read_unaligned() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoW(si: *mut StartupInfo) {
    let flags: u32 = param(PP::WINDOW_FLAGS);
    let runtime: UnicodeString = param(PP::RUNTIME_DATA);
    let desktop: UnicodeString = param(PP::DESKTOP_INFO);
    let title: UnicodeString = param(PP::WINDOW_TITLE);
    let std = flags & STARTF_USESTDHANDLES != 0;
    // SAFETY: the caller's STARTUPINFOW.
    unsafe {
        si.write(StartupInfo {
            cb: size_of::<StartupInfo>() as u32,
            reserved: 0,
            desktop: desktop.buffer,
            title: title.buffer,
            x: param(PP::STARTING_X),
            y: param(PP::STARTING_Y),
            x_size: param(PP::COUNT_X),
            y_size: param(PP::COUNT_Y),
            x_count_chars: param(PP::COUNT_CHARS_X),
            y_count_chars: param(PP::COUNT_CHARS_Y),
            fill_attribute: param(PP::FILL_ATTRIBUTE),
            flags,
            show_window: param::<u32>(PP::SHOW_WINDOW_FLAGS) as u16,
            reserved2_size: runtime.length,
            reserved2: runtime.buffer as *const u8,
            std_input: if std { param(PP::STANDARD_INPUT) } else { usize::MAX },
            std_output: if std { param(PP::STANDARD_OUTPUT) } else { usize::MAX },
            std_error: if std { param(PP::STANDARD_ERROR) } else { usize::MAX },
        });
    }
}

/// GetStartupInfoA: the same with ANSI strings (made once, then kept).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoA(si: *mut StartupInfo) {
    static DESKTOP: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());
    static TITLE: AtomicPtr<u8> = AtomicPtr::new(core::ptr::null_mut());
    let ansi = |w: *const u16, cache: &AtomicPtr<u8>| -> *const u16 {
        if w.is_null() {
            return core::ptr::null();
        }
        let p = cache.load(Ordering::Acquire);
        if !p.is_null() {
            return p as *const u16;
        }
        let mut a = crate::nls::to_ansi(wide_z(w));
        a.push(0);
        let p = a.leak().as_mut_ptr();
        cache.store(p, Ordering::Release);
        p as *const u16
    };
    // SAFETY: forwarded, then the string fields replaced.
    unsafe {
        GetStartupInfoW(si);
        (*si).desktop = ansi((*si).desktop, &DESKTOP);
        (*si).title = ansi((*si).title, &TITLE);
    }
}

/// Walks the loader's module list (PEB_LDR_DATA.InLoadOrderModuleList) for
/// the module at `base`; returns the address of its LDR_DATA_TABLE_ENTRY.
fn ldr_entry(base: usize) -> Option<usize> {
    // SAFETY: the loader's lists, laid out as on Windows.
    unsafe {
        let ldr = (nt::peb().add(opos_winabi::peb::LDR) as *const usize).read();
        if ldr == 0 {
            return None;
        }
        let head = ldr + 0x10;
        let mut e = (head as *const usize).read();
        while e != head {
            if ((e + 0x30) as *const usize).read() == base {
                return Some(e);
            }
            e = (e as *const usize).read();
        }
    }
    None
}

/// The full path of a module (0 = the program).
pub fn module_path(module: usize) -> Option<&'static [u16]> {
    let base = if module == 0 { GetModuleHandleW(core::ptr::null()) } else { module };
    let e = ldr_entry(base)?;
    // SAFETY: FullDllName of a live module.
    let us = unsafe { ((e + 0x48) as *const UnicodeString).read() };
    // SAFETY: the loader keeps the name for the module's lifetime.
    Some(unsafe { core::slice::from_raw_parts(us.buffer, usize::from(us.length / 2)) })
}

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleFileNameW(module: usize, buf: *mut u16, size: u32) -> u32 {
    let Some(path) = module_path(module) else {
        SetLastError(crate::error::ERROR_MOD_NOT_FOUND);
        return 0;
    };
    if size == 0 {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let n = path.len().min(size as usize - 1);
    // SAFETY: the caller's buffer of `size` units.
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), buf, n);
        buf.add(n).write(0);
    }
    if n < path.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return size;
    }
    SetLastError(0);
    n as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleFileNameA(module: usize, buf: *mut u8, size: u32) -> u32 {
    let Some(path) = module_path(module) else {
        SetLastError(crate::error::ERROR_MOD_NOT_FOUND);
        return 0;
    };
    if size == 0 {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let a = crate::nls::to_ansi(path);
    let n = a.len().min(size as usize - 1);
    // SAFETY: the caller's buffer of `size` bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(a.as_ptr(), buf, n);
        buf.add(n).write(0);
    }
    if n < a.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return size;
    }
    SetLastError(0);
    n as u32
}

const GET_MODULE_HANDLE_EX_FLAG_PIN: u32 = 1;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 2;
const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 4;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleExW(flags: u32, name: *const u16, module: *mut usize) -> i32 {
    if module.is_null() || flags & !7 != 0 || flags & 3 == 3 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's out pointer.
    unsafe { module.write(0) };
    let base = if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 {
        let mut entry = 0usize;
        // SAFETY: valid out pointer.
        if unsafe { nt::LdrFindEntryForAddress(name as usize, &mut entry) } < 0 {
            SetLastError(crate::error::ERROR_MOD_NOT_FOUND);
            return 0;
        }
        // SAFETY: DllBase of the entry.
        unsafe { ((entry + 0x30) as *const usize).read() }
    } else if name.is_null() {
        GetModuleHandleW(core::ptr::null())
    } else {
        let us = UnicodeString::new(wide_z(name));
        let mut h = 0usize;
        // The reference is added below, according to the flags
        // (LDR_GET_DLL_HANDLE_EX_UNCHANGED_REFCOUNT = 1 here).
        // SAFETY: valid pointers.
        let s = unsafe { nt::LdrGetDllHandleEx(1, core::ptr::null(), core::ptr::null(), &us, &mut h) };
        if s < 0 {
            return fail(s);
        }
        h
    };
    if flags & GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT == 0 {
        // SAFETY: a loaded module.
        unsafe { nt::LdrAddRefDll(flags & GET_MODULE_HANDLE_EX_FLAG_PIN, base) };
    }
    // SAFETY: the caller's out pointer.
    unsafe { module.write(base) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetModuleHandleExA(flags: u32, name: *const u8, module: *mut usize) -> i32 {
    if flags & GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS != 0 || name.is_null() {
        // SAFETY: forwarded (an address is not a string).
        return unsafe { GetModuleHandleExW(flags, name as *const u16, module) };
    }
    let mut w = ansi_to_wide(name);
    w.push(0);
    // SAFETY: forwarded.
    unsafe { GetModuleHandleExW(flags, w.as_ptr(), module) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DisableThreadLibraryCalls(module: usize) -> i32 {
    // SAFETY: plain loader call.
    let s = unsafe { nt::LdrDisableThreadCalloutsForDll(module) };
    if s < 0 { fail(s) } else { 1 }
}
