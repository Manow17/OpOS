//! What a program wants in the report of its crash, and how it wants to be
//! started again after one. OpOS sends no reports and starts nothing again:
//! what is registered is kept, so that taking it back is answered as on
//! Windows 11 (k32pack.c), and used by nobody.

use crate::child::basic;
use crate::locked::Locked;
use alloc::vec::Vec;

const S_OK: u32 = 0;
/// HRESULT_FROM_WIN32 of ERROR_NOT_FOUND, ERROR_FILE_NOT_FOUND,
/// ERROR_INVALID_HANDLE.
const NOT_FOUND: u32 = 0x8007_0490;
const FILE_NOT_FOUND: u32 = 0x8007_0002;
const INVALID_HANDLE: u32 = 0x8007_0006;
const E_INVALIDARG: u32 = 0x8007_0057;

#[derive(PartialEq)]
enum Entry {
    /// Memory to have in the report.
    Block(usize),
    /// Memory to leave out.
    Excluded(usize),
    File(Vec<u16>),
    /// A DLL that handles crashes, and its context.
    Handler(Vec<u16>, usize),
}

struct Wishes {
    entries: Vec<Entry>,
    flags: u32,
}

static WISHES: Locked<Wishes> = Locked::new(Wishes { entries: Vec::new(), flags: 0 });

fn keep(entry: Entry) -> u32 {
    WISHES.with(|w| {
        if !w.entries.contains(&entry) {
            w.entries.push(entry);
        }
    });
    S_OK
}

fn take_back(entry: Entry, missing: u32) -> u32 {
    WISHES.with(|w| match w.entries.iter().position(|e| *e == entry) {
        Some(at) => {
            w.entries.swap_remove(at);
            S_OK
        }
        None => missing,
    })
}

/// A path as an entry's key.
fn path(name: *const u16) -> Option<Vec<u16>> {
    (!name.is_null()).then(|| crate::file::wide_z(name).to_vec())
}

#[unsafe(no_mangle)]
pub extern "system" fn WerRegisterMemoryBlock(address: usize, size: u32) -> u32 {
    if address == 0 || size == 0 { E_INVALIDARG } else { keep(Entry::Block(address)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WerUnregisterMemoryBlock(address: usize) -> u32 {
    take_back(Entry::Block(address), NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WerRegisterExcludedMemoryBlock(address: usize, size: u32) -> u32 {
    if address == 0 || size == 0 { E_INVALIDARG } else { keep(Entry::Excluded(address)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn WerUnregisterExcludedMemoryBlock(address: usize) -> u32 {
    take_back(Entry::Excluded(address), NOT_FOUND)
}

#[unsafe(no_mangle)]
pub extern "system" fn WerRegisterFile(name: *const u16, _kind: u32, _flags: u32) -> u32 {
    path(name).map_or(E_INVALIDARG, |p| keep(Entry::File(p)))
}

#[unsafe(no_mangle)]
pub extern "system" fn WerUnregisterFile(name: *const u16) -> u32 {
    path(name).map_or(E_INVALIDARG, |p| take_back(Entry::File(p), NOT_FOUND))
}

#[unsafe(no_mangle)]
pub extern "system" fn WerRegisterRuntimeExceptionModule(dll: *const u16, context: usize) -> u32 {
    path(dll).map_or(E_INVALIDARG, |p| keep(Entry::Handler(p, context)))
}

#[unsafe(no_mangle)]
pub extern "system" fn WerUnregisterRuntimeExceptionModule(dll: *const u16, context: usize) -> u32 {
    path(dll).map_or(E_INVALIDARG, |p| take_back(Entry::Handler(p, context), FILE_NOT_FOUND))
}

#[unsafe(no_mangle)]
pub extern "system" fn WerSetFlags(flags: u32) -> u32 {
    WISHES.with(|w| w.flags = flags);
    S_OK
}

/// The flags of this process; those of another are not told to anybody.
///
/// # Safety
/// `flags` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WerGetFlags(process: usize, flags: *mut u32) -> u32 {
    if flags.is_null() {
        return E_INVALIDARG;
    }
    let own = crate::process::GetCurrentProcess();
    if process != own && basic(process).is_none() {
        return INVALID_HANDLE;
    }
    let mine = process == own;
    // SAFETY: the caller's contract.
    unsafe { flags.write_unaligned(if mine { WISHES.with(|w| w.flags) } else { 0 }) };
    S_OK
}

/// The program is not started again: only a crash's report would say so.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterApplicationRestart(_arguments: *const u16, _flags: u32) -> u32 {
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterApplicationRestart() -> u32 {
    S_OK
}

/// The callback is never called: OpOS ends a program that crashes at once.
#[unsafe(no_mangle)]
pub extern "system" fn RegisterApplicationRecoveryCallback(callback: usize, _parameter: usize, _ping: u32, _flags: u32) -> u32 {
    if callback == 0 { E_INVALIDARG } else { S_OK }
}

#[unsafe(no_mangle)]
pub extern "system" fn UnregisterApplicationRecoveryCallback() -> u32 {
    S_OK
}
