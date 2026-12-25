//! What is known of modules, and lists of them.

use crate::session::with;
use crate::sys::{self, ERROR_INVALID_PARAMETER, status};
use alloc::vec::Vec;
use opos_shelltext::{Unit, ended, fill};

/// IMAGEHLP_MODULE64 and IMAGEHLP_MODULEW64. Programs built with older
/// headers know only its beginning.
#[repr(C)]
pub struct ModuleInfo<T> {
    size_of_struct: u32,
    base: u64,
    size: u32,
    stamp: u32,
    checksum: u32,
    symbols: u32,
    kind: u32,
    name: [T; 32],
    image: [T; 256],
    loaded: [T; 256],
    /// What a PDB file would say: 0 throughout.
    pdb_name: [T; 256],
    pdb_signature: u32,
    pdb_data: [T; 780],
    pdb: [u32; 13],
    machine: u32,
    reserved: u32,
}

/// SymExport: all symbols are exports; SymNone.
const EXPORTS: u32 = 4;
const NO_SYMBOLS: u32 = 0;
const AMD64: u32 = 0x8664;

/// # Safety
/// `to` is null or as many bytes as its first field says.
unsafe fn describe<T: Unit>(process: usize, address: u64, to: *mut ModuleInfo<T>) -> i32 {
    if to.is_null() {
        return status(Err(ERROR_INVALID_PARAMETER));
    }
    // SAFETY: the caller's word.
    let size = unsafe { (&raw const (*to).size_of_struct).read() };
    let least = core::mem::offset_of!(ModuleInfo<T>, pdb_name);
    if !(least..=size_of::<ModuleInfo<T>>()).contains(&(size as usize)) {
        return status(Err(ERROR_INVALID_PARAMETER));
    }
    status(with(process, |s| {
        let module = s.module_of(address)?;
        let (stamp, checksum, symbols) =
            module.image(process).map_or((0, 0, 0), |i| (i.headers.timestamp, i.headers.checksum, i.symbols.len() as u32));
        let mut info = ModuleInfo {
            size_of_struct: size,
            base: module.base,
            size: module.size,
            stamp,
            checksum,
            symbols,
            kind: if symbols == 0 { NO_SYMBOLS } else { EXPORTS },
            name: [T::default(); 32],
            image: [T::default(); 256],
            loaded: [T::default(); 256],
            pdb_name: [T::default(); 256],
            pdb_signature: 0,
            pdb_data: [T::default(); 780],
            pdb: [0; 13],
            machine: AMD64,
            reserved: 0,
        };
        fill(&module.name, &mut info.name);
        fill(&module.path, &mut info.image);
        fill(&module.path, &mut info.loaded);
        // SAFETY: the caller's structure has `size` bytes, ours no fewer.
        unsafe { core::ptr::copy_nonoverlapping((&raw const info).cast::<u8>(), to.cast(), size as usize) };
        Ok(())
    }))
}

/// # Safety
/// `to` is null or an IMAGEHLP_MODULE64 of the size it says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetModuleInfo64(process: usize, address: u64, to: *mut ModuleInfo<u8>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { describe(process, address, to) }
}

/// # Safety
/// `to` is null or an IMAGEHLP_MODULEW64 of the size it says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetModuleInfoW64(process: usize, address: u64, to: *mut ModuleInfo<u16>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { describe(process, address, to) }
}

/// PSYM_ENUMMODULES_CALLBACK64: name, start, the caller's value; 0 ends.
type EachKnown<T> = unsafe extern "system" fn(*const T, u64, usize) -> i32;
/// PENUMLOADED_MODULES_CALLBACK64: path, start, size, the caller's value.
type EachLoaded<T> = unsafe extern "system" fn(*const T, u64, u32, usize) -> i32;

/// # Safety
/// `each` takes what it is given.
unsafe fn known<T: Unit>(process: usize, each: EachKnown<T>, value: usize) -> i32 {
    let all = with(process, |s| Ok(s.modules().iter().map(|m| (ended::<T>(&m.name), m.base)).collect::<Vec<_>>()));
    status(all.map(|all| {
        // SAFETY: the caller's function; no lock is held.
        _ = all.iter().all(|(name, base)| unsafe { each(name.as_ptr(), *base, value) } != 0);
    }))
}

/// The modules a session knows.
///
/// # Safety
/// `each` takes what it is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymEnumerateModules64(process: usize, each: EachKnown<u8>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { known(process, each, value) }
}

/// # Safety
/// `each` takes what it is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymEnumerateModulesW64(process: usize, each: EachKnown<u16>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { known(process, each, value) }
}

/// # Safety
/// `each` takes what it is given.
unsafe fn loaded<T: Unit>(process: usize, each: EachLoaded<T>, value: usize) -> i32 {
    let all = sys::modules(process);
    if all.is_empty() {
        // The last error says why.
        return 0;
    }
    for module in all {
        let path = ended::<T>(&sys::module_path(process, module.base));
        // SAFETY: the caller's function.
        if unsafe { each(path.as_ptr(), module.base as u64, module.size, value) } == 0 {
            break;
        }
    }
    1
}

/// The modules in a process, with or without a session.
///
/// # Safety
/// `each` takes what it is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModules64(process: usize, each: EachLoaded<u8>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { loaded(process, each, value) }
}

/// # Safety
/// `each` takes what it is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumerateLoadedModulesW64(process: usize, each: EachLoaded<u16>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { loaded(process, each, value) }
}
