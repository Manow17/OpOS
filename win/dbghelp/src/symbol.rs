//! Symbols: which export an address is in or behind, and where a name is.
//!
//! Measured on Windows for modules without a PDB: an export reaches as far
//! as the next one begins, whatever really lies between; its flags are
//! SYMFLAG_EXPORT, its tag SymTagPublicSymbol.

use crate::image::Image;
use crate::session::{ANY_CASE, Module, UNDECORATE, options, with};
use crate::sys::{ERROR_INVALID_ADDRESS, ERROR_INVALID_PARAMETER, ERROR_MOD_NOT_FOUND, status};
use crate::text::{Unit, ended, fill, fits};
use crate::undecorate;
use alloc::vec::Vec;
use opos_shelltext::from_ansi;

/// SYMBOL_INFO and SYMBOL_INFOW, whose name goes on behind it.
#[repr(C)]
pub struct SymbolInfo<T> {
    size_of_struct: u32,
    type_index: u32,
    reserved: [u64; 2],
    index: u32,
    size: u32,
    module: u64,
    flags: u32,
    value: u64,
    address: u64,
    register: u32,
    scope: u32,
    tag: u32,
    name_len: u32,
    name_room: u32,
    name: [T; 1],
}

/// IMAGEHLP_SYMBOL64.
#[repr(C)]
pub struct OldSymbol {
    size_of_struct: u32,
    address: u64,
    size: u32,
    flags: u32,
    name_room: u32,
    name: [u8; 1],
}

const EXPORT: u32 = 0x200;
const PUBLIC_SYMBOL: u32 = 10;

/// A symbol for the caller, copied out of the lists.
struct Found {
    module: u64,
    address: u64,
    size: u32,
    index: u32,
    name: Vec<u16>,
}

/// Symbol `i` of a module.
fn found(base: u64, image: &Image, i: usize) -> Found {
    let symbol = &image.symbols[i];
    let next = image.symbols[i..].iter().find(|s| s.rva > symbol.rva).map_or(symbol.rva, |s| s.rva);
    let plain = if options() & UNDECORATE != 0 { undecorate::name(&symbol.name) } else { None };
    Found {
        module: base,
        address: base + u64::from(symbol.rva),
        size: next - symbol.rva,
        index: i as u32 + 1,
        name: from_ansi(plain.as_deref().unwrap_or(&symbol.name)),
    }
}

/// The last symbol at or in front of an address.
fn by_address(process: usize, address: u64) -> Result<Found, u32> {
    with(process, |s| {
        let module = s.module_of(address)?;
        let (base, rva) = (module.base, (address - module.base) as u32);
        let image = module.image(process).ok_or(ERROR_INVALID_ADDRESS)?;
        let behind = image.symbols.partition_point(|s| s.rva <= rva);
        // The first of those that begin there.
        let last = image.symbols[..behind].last().ok_or(ERROR_INVALID_ADDRESS)?.rva;
        Ok(found(base, image, image.symbols.partition_point(|s| s.rva < last)))
    })
}

/// A name's module, if it has one (`module!name`), and the rest.
fn parts(name: &[u16]) -> (Option<&[u16]>, &[u16]) {
    match name.iter().position(|&c| c == u16::from(b'!')) {
        Some(i) => (Some(&name[..i]), &name[i + 1..]),
        None => (None, name),
    }
}

/// The symbols of a module whose names fit a pattern.
fn matching(module: &mut Module, process: usize, pattern: &[u16]) -> Vec<Found> {
    let (base, exact) = (module.base, options() & ANY_CASE == 0);
    let Some(image) = module.image(process) else { return Vec::new() };
    let all = (0..image.symbols.len()).map(|i| found(base, image, i));
    all.filter(|f| pattern.is_empty() || fits(&f.name, pattern, exact)).collect()
}

/// The first symbol of exactly this name.
fn by_name(process: usize, name: &[u16]) -> Result<Found, u32> {
    let (module, name) = parts(name);
    with(process, |s| {
        let mut modules = s.modules().iter_mut().filter(|m| module.is_none_or(|name| fits(&m.name, name, false)));
        let wanted = |f: &Found| f.name.len() == name.len();
        modules.find_map(|m| matching(m, process, name).into_iter().find(wanted)).ok_or(ERROR_MOD_NOT_FOUND)
    })
}

/// Writes a symbol where the caller wants it; a name that is too long is
/// cut, and `name_len` says how long the whole is.
///
/// # Safety
/// `to` is null or a SYMBOL_INFO with room for `name_room` units.
unsafe fn give<T: Unit>(symbol: &Found, to: *mut SymbolInfo<T>) -> Result<(), u32> {
    // SAFETY: the caller's word.
    unsafe {
        if to.is_null() || (*to).size_of_struct as usize != size_of::<SymbolInfo<T>>() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let room = (*to).name_room;
        let name = (&raw mut (*to).name).cast::<T>();
        (&raw mut (*to).type_index).write(0);
        (&raw mut (*to).index).write(symbol.index);
        (&raw mut (*to).size).write(symbol.size);
        (&raw mut (*to).module).write(symbol.module);
        (&raw mut (*to).flags).write(EXPORT);
        (&raw mut (*to).value).write(0);
        (&raw mut (*to).address).write(symbol.address);
        (&raw mut (*to).register).write(0);
        (&raw mut (*to).scope).write(0);
        (&raw mut (*to).tag).write(PUBLIC_SYMBOL);
        (&raw mut (*to).name_len).write(T::of(&symbol.name).len() as u32);
        if room > 0 {
            fill(&symbol.name, core::slice::from_raw_parts_mut(name, room as usize));
        }
    }
    Ok(())
}

/// # Safety
/// `beyond` is null or writable; `to` as [`give`] wants it.
unsafe fn from_address<T: Unit>(process: usize, address: u64, beyond: *mut u64, to: *mut SymbolInfo<T>) -> i32 {
    status(by_address(process, address).and_then(|symbol| {
        // SAFETY: the caller's word.
        unsafe {
            give(&symbol, to)?;
            if !beyond.is_null() {
                beyond.write(address - symbol.address);
            }
        }
        Ok(())
    }))
}

/// The symbol an address belongs to, and how far behind its start it is.
///
/// # Safety
/// `beyond` is null or writable; `to` is a SYMBOL_INFO with the room it says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromAddr(process: usize, address: u64, beyond: *mut u64, to: *mut SymbolInfo<u8>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { from_address(process, address, beyond, to) }
}

/// # Safety
/// As [`SymFromAddr`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromAddrW(process: usize, address: u64, beyond: *mut u64, to: *mut SymbolInfo<u16>) -> i32 {
    // SAFETY: the caller's word.
    unsafe { from_address(process, address, beyond, to) }
}

/// # Safety
/// `name` is null or NUL-terminated; `to` as [`SymFromAddr`] wants it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromName(process: usize, name: *const u8, to: *mut SymbolInfo<u8>) -> i32 {
    // SAFETY: the caller's word.
    status(by_name(process, &unsafe { Unit::read(name) }).and_then(|symbol| unsafe { give(&symbol, to) }))
}

/// # Safety
/// As [`SymFromName`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymFromNameW(process: usize, name: *const u16, to: *mut SymbolInfo<u16>) -> i32 {
    // SAFETY: the caller's word.
    status(by_name(process, &unsafe { Unit::read(name) }).and_then(|symbol| unsafe { give(&symbol, to) }))
}

/// Gives a symbol as an IMAGEHLP_SYMBOL64.
///
/// # Safety
/// `to` is null or one with the room it says.
unsafe fn give_old(symbol: &Found, to: *mut OldSymbol) -> Result<(), u32> {
    // SAFETY: the caller's word.
    unsafe {
        if to.is_null() || (*to).size_of_struct as usize != size_of::<OldSymbol>() {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let (room, name) = ((*to).name_room, (&raw mut (*to).name).cast::<u8>());
        (&raw mut (*to).address).write(symbol.address);
        (&raw mut (*to).size).write(symbol.size);
        (&raw mut (*to).flags).write(EXPORT);
        if room > 0 {
            fill(&symbol.name, core::slice::from_raw_parts_mut(name, room as usize));
        }
    }
    Ok(())
}

/// # Safety
/// `beyond` is null or writable; `to` is an IMAGEHLP_SYMBOL64 with the room
/// it says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetSymFromAddr64(process: usize, address: u64, beyond: *mut u64, to: *mut OldSymbol) -> i32 {
    status(by_address(process, address).and_then(|symbol| {
        // SAFETY: the caller's word.
        unsafe {
            give_old(&symbol, to)?;
            if !beyond.is_null() {
                beyond.write(address - symbol.address);
            }
        }
        Ok(())
    }))
}

/// # Safety
/// `name` is null or NUL-terminated; `to` as [`SymGetSymFromAddr64`] wants
/// it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymGetSymFromName64(process: usize, name: *const u8, to: *mut OldSymbol) -> i32 {
    // SAFETY: the caller's word.
    status(by_name(process, &unsafe { Unit::read(name) }).and_then(|symbol| unsafe { give_old(&symbol, to) }))
}

/// PSYM_ENUMERATESYMBOLS_CALLBACK: 0 ends the list.
type Each<T> = unsafe extern "system" fn(*const SymbolInfo<T>, u32, usize) -> i32;

/// Calls back for each symbol that fits the pattern, in the module at `base`
/// or, for `module!name`, in all modules whose names fit.
///
/// # Safety
/// `pattern` is null or NUL-terminated; `each` takes what it is given.
unsafe fn enumerate<T: Unit>(process: usize, base: u64, pattern: *const T, each: Each<T>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    let pattern = unsafe { T::read(pattern) };
    let (module, name) = parts(&pattern);
    let all = with(process, |s| {
        if base != 0 {
            return Ok(matching(s.module_of(base)?, process, name));
        }
        let wanted = module.ok_or(ERROR_INVALID_PARAMETER)?;
        let modules = s.modules().iter_mut().filter(|m| fits(&m.name, wanted, false));
        Ok(modules.flat_map(|m| matching(m, process, name)).collect())
    });
    status(all.map(|all| {
        for symbol in all {
            let units = ended::<T>(&symbol.name).len();
            let bytes = size_of::<SymbolInfo<T>>() + units * size_of::<T>();
            // Words, so that the structure is aligned.
            let mut memory = alloc::vec![0_u64; bytes.div_ceil(size_of::<u64>())];
            let info = memory.as_mut_ptr() as *mut SymbolInfo<T>;
            // SAFETY: the memory holds the structure and the name; the
            // caller's function. No lock is held.
            let more = unsafe {
                (*info).size_of_struct = size_of::<SymbolInfo<T>>() as u32;
                (*info).name_room = units as u32;
                give(&symbol, info).is_ok() && each(info, symbol.size, value) != 0
            };
            if !more {
                break;
            }
        }
    }))
}

/// # Safety
/// `pattern` is null or NUL-terminated; `each` takes what it is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymEnumSymbols(process: usize, base: u64, pattern: *const u8, each: Each<u8>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { enumerate(process, base, pattern, each, value) }
}

/// # Safety
/// As [`SymEnumSymbols`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SymEnumSymbolsW(process: usize, base: u64, pattern: *const u16, each: Each<u16>, value: usize) -> i32 {
    // SAFETY: the caller's word.
    unsafe { enumerate(process, base, pattern, each, value) }
}
