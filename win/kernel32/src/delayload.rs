//! DLLs that a program loads when it first calls one of their functions
//! (`/DELAYLOAD`), for programs linked to leave that to the system.
//!
//! ResolveDelayLoadedAPI and its two hooks are as Microsoft documents them;
//! that a missing function raises 0x505 was measured (k32delay.c).

use crate::error::GetLastError;
use crate::fault::RaiseException;
use crate::memory::VirtualProtect;
use crate::process::{GetProcAddress, LoadLibraryExA};
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::exception::NONCONTINUABLE;

/// What the raised exception has for a code.
const DELAY_LOAD_FAILED: u32 = 0x505;
const PAGE_READWRITE: u32 = 4;
/// Of a thunk: the rest is the function's number.
const BY_NUMBER: u64 = 1 << 63;

/// Why a program's own hook is called.
const DELAYLOAD_GPA_FAILURE: u32 = 4;

/// IMAGE_DELAYLOAD_DESCRIPTOR; the places are counted from the module's base.
#[repr(C)]
pub struct Descriptor {
    pub attributes: u32,
    pub dll_name: u32,
    pub module_handle: u32,
    pub addresses: u32,
    pub names: u32,
    pub bound_addresses: u32,
    pub unload_information: u32,
    pub time_stamp: u32,
}

/// DELAYLOAD_INFO, what a program's hook is told.
#[repr(C)]
pub struct Info {
    size: u32,
    descriptor: *const Descriptor,
    thunk: *mut u64,
    dll_name: *const u8,
    by_name: u32,
    /// The function's name, or its number.
    function: usize,
    module: usize,
    unused: usize,
    last_error: u32,
}

type FailureHook = unsafe extern "system" fn(reason: u32, info: *const Info) -> usize;
type SystemHook = unsafe extern "system" fn(dll: *const u8, function: *const u8) -> usize;

/// The function (a name or a number) of a DLL that could not be had: raises
/// an exception with both.
///
/// # Safety
/// The strings end with a NUL; `function` may be a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DelayLoadFailureHook(dll: *const u8, function: *const u8) -> usize {
    let about = [dll as usize, function as usize];
    // SAFETY: two arguments.
    unsafe { RaiseException(DELAY_LOAD_FAILED, NONCONTINUABLE, 2, about.as_ptr()) };
    0
}

/// Finds the function that `thunk` is to call, puts it there and returns it;
/// what cannot be had is left to the program's hook, and then to the
/// system's.
///
/// # Safety
/// `descriptor` and `thunk` are those of the module at `base`; the hooks are
/// null or functions of their types.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ResolveDelayLoadedAPI(base: usize, descriptor: *const Descriptor, hook: Option<FailureHook>, system: Option<SystemHook>, thunk: *mut u64, _flags: u32) -> usize {
    // SAFETY: the module's own tables, by the caller's word.
    let (dll, handle, function, by_name) = unsafe {
        let d = &*descriptor;
        let index = thunk.offset_from((base + d.addresses as usize) as *const u64);
        let entry = ((base + d.names as usize) as *const u64).offset(index).read();
        let by_name = entry & BY_NUMBER == 0;
        // A name has a hint of two bytes before it.
        let function = if by_name { base + entry as usize + 2 } else { (entry & 0xFFFF) as usize };
        ((base + d.dll_name as usize) as *const u8, AtomicUsize::from_ptr((base + d.module_handle as usize) as *mut usize), function, by_name)
    };
    let mut module = handle.load(Ordering::Acquire);
    if module == 0 {
        module = LoadLibraryExA(dll, 0, 0);
        if module != 0 {
            handle.store(module, Ordering::Release);
        }
    }
    let mut found = if module == 0 { 0 } else { GetProcAddress(module, function as *const u8) };
    if found == 0 {
        let info = Info {
            size: size_of::<Info>() as u32,
            descriptor,
            thunk,
            dll_name: dll,
            by_name: by_name.into(),
            function,
            module,
            unused: 0,
            last_error: GetLastError(),
        };
        // SAFETY: the caller's hooks.
        unsafe {
            found = hook.map_or(0, |f| f(DELAYLOAD_GPA_FAILURE, &info));
            if found == 0 {
                return system.map_or(0, |f| f(dll, function as *const u8));
            }
        }
    }
    // SAFETY: the module's thunk, which may be among data that is read only.
    unsafe { replace(thunk, found) };
    found
}

/// Writes the address of a function to a thunk.
///
/// # Safety
/// `thunk` is a thunk of a loaded module.
unsafe fn replace(thunk: *mut u64, function: usize) {
    let mut old = 0;
    // SAFETY: eight bytes of the module, given their protection back. Another
    // thread may do the same, with the same address.
    unsafe {
        if VirtualProtect(thunk as usize, 8, PAGE_READWRITE, &mut old) != 0 {
            AtomicUsize::from_ptr(thunk.cast()).store(function, Ordering::Release);
            VirtualProtect(thunk as usize, 8, old, &mut old);
        }
    }
}
