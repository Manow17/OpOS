//! `FormatMessageW` and `FormatMessageA`: where a message comes from, and
//! where it goes. [`crate::msgformat`] fills it in.
//!
//! Measured on Windows 11 (k32fmt.c, k32msg.c): a string goes before a
//! module and a module before the system, whose errors are the second choice
//! for a message the module's table does not have (but not for a module
//! without a table). The system's texts are English
//! ([`opos_rtl::error::text`]); kernel32 as a module has them too. A
//! message that comes out empty is ERROR_NO_WORK_DONE, one longer than
//! 32766 characters ERROR_INVALID_PARAMETER. A buffer that is too short
//! gets nothing from the A function, the start of the text from the W one.

use crate::error::{ERROR_INVALID_PARAMETER, ERROR_NOT_ENOUGH_MEMORY, GetLastError, SetLastError};
use crate::file::{ansi_arg, wide_z};
use crate::msgformat::{self, Inserts};
use crate::nls::{from_ansi, to_ansi};
use crate::out::ERROR_INSUFFICIENT_BUFFER;
use crate::resource::{FindResourceExW, LoadResource, SizeofResource};
use alloc::vec::Vec;

const ERROR_NO_WORK_DONE: u32 = 235;
const ERROR_MR_MID_NOT_FOUND: u32 = 317;
const ERROR_MUI_FILE_NOT_FOUND: u32 = 15100;
const ERROR_MUI_FILE_NOT_LOADED: u32 = 15105;

const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x100;
const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x200;
const FORMAT_MESSAGE_FROM_STRING: u32 = 0x400;
const FORMAT_MESSAGE_FROM_HMODULE: u32 = 0x800;
const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x1000;
const FORMAT_MESSAGE_ARGUMENT_ARRAY: u32 = 0x2000;

const RT_MESSAGETABLE: usize = 11;
const LANG_ENGLISH: u32 = 9;
const ENGLISH_US: u32 = 0x409;
/// The longest message, in characters.
const LONGEST: usize = 32766;

/// The system's text for `id`, with the line break its table has.
fn system_text(id: u32, language: u32) -> Result<Vec<u16>, u32> {
    // Any sublanguage of LANG_NEUTRAL is the user's.
    match language & 0x3FF {
        0 => {}
        _ if language & 0xFFFF == ENGLISH_US => {}
        LANG_ENGLISH => return Err(ERROR_MUI_FILE_NOT_LOADED),
        _ => return Err(ERROR_MUI_FILE_NOT_FOUND),
    }
    let text = opos_rtl::error::text::text(id).ok_or(ERROR_MR_MID_NOT_FOUND)?;
    Ok(text.encode_utf16().chain([u16::from(b'\r'), u16::from(b'\n')]).collect())
}

/// Entry `id` of a MESSAGE_RESOURCE_DATA: a count of blocks (first id, last
/// id, offset), each with an entry (length, flags, text) per id.
fn table_text(table: &[u8], id: u32) -> Option<Vec<u16>> {
    let word = |at: usize| Some(usize::from(u16::from_le_bytes(table.get(at..at + 2)?.try_into().ok()?)));
    let long = |at: usize| Some(u32::from_le_bytes(table.get(at..at + 4)?.try_into().ok()?));
    let block = (0..long(0)? as usize).map(|i| 4 + 12 * i).find(|&b| matches!((long(b), long(b + 4)), (Some(low), Some(high)) if (low..=high).contains(&id)) || long(b).is_none())?;
    let mut at = long(block + 8)? as usize;
    for _ in long(block)?..id {
        at += word(at)?.max(4);
    }
    let text = table.get(at + 4..at + word(at)?)?;
    Some(if word(at + 2)? & 1 != 0 {
        text.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect()
    } else {
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        from_ansi(&text[..end])
    })
}

/// The text for `id` in the message table of `module` (0: the program).
fn module_text(module: usize, id: u32, language: u32) -> Result<Vec<u16>, u32> {
    let own: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
    if module != 0 && module == crate::process::GetModuleHandleW(own.as_ptr()) {
        return system_text(id, language);
    }
    let entry = FindResourceExW(module, RT_MESSAGETABLE as *const u16, 1 as *const u16, language as u16);
    let data = if entry == 0 { 0 } else { LoadResource(module, entry) };
    if data == 0 {
        return Err(GetLastError());
    }
    // SAFETY: a resource's data stays in the module while it is loaded.
    let table = unsafe { core::slice::from_raw_parts(data as *const u8, SizeofResource(module, entry) as usize) };
    table_text(table, id).ok_or(ERROR_MR_MID_NOT_FOUND)
}

/// The finished message. `string` reads the source as a string.
fn build(flags: u32, source: usize, id: u32, language: u32, arguments: *const u64, narrow: bool, string: impl FnOnce() -> Vec<u16>) -> Result<Vec<u16>, u32> {
    let system = flags & FORMAT_MESSAGE_FROM_SYSTEM != 0;
    let text = if flags & FORMAT_MESSAGE_FROM_STRING != 0 {
        string()
    } else if flags & FORMAT_MESSAGE_FROM_HMODULE != 0 {
        match module_text(source, id, language) {
            Err(ERROR_MR_MID_NOT_FOUND) if system => system_text(id, language)?,
            text => text?,
        }
    } else if system {
        system_text(id, language)?
    } else {
        return Err(ERROR_INVALID_PARAMETER);
    };
    let inserts = (flags & FORMAT_MESSAGE_IGNORE_INSERTS == 0).then(|| {
        let array = flags & FORMAT_MESSAGE_ARGUMENT_ARRAY != 0;
        // The other form is the address of a va_list.
        // SAFETY: the caller's arguments.
        unsafe { Inserts::new(if array || arguments.is_null() { arguments } else { (arguments as *const *const u64).read_unaligned() }, array, narrow) }
    });
    let message = msgformat::message(&text, inserts, flags as u8)?;
    match message.len() {
        0 => Err(ERROR_NO_WORK_DONE),
        n if n > LONGEST => Err(ERROR_INVALID_PARAMETER),
        _ => Ok(message),
    }
}

/// Gives the message to the caller: in `buffer`, or with ALLOCATE_BUFFER in
/// memory from LocalAlloc whose address goes there (null on failure). Its
/// length, or 0 with the last error set.
///
/// # Safety
/// `buffer` has `size` units, or is the address of a pointer.
unsafe fn give<T: Copy + Default>(message: Result<Vec<T>, u32>, flags: u32, buffer: *mut T, size: u32, cut: bool) -> u32 {
    let failed = |e: u32| {
        SetLastError(e);
        0
    };
    let allocate = flags & FORMAT_MESSAGE_ALLOCATE_BUFFER != 0;
    let place = buffer as *mut *mut T;
    if allocate {
        if buffer.is_null() {
            return failed(ERROR_NOT_ENOUGH_MEMORY);
        }
        // SAFETY: the caller's pointer.
        unsafe { place.write_unaligned(core::ptr::null_mut()) };
    }
    let message = match message {
        Ok(m) => m,
        Err(e) => return failed(e),
    };
    let n = message.len();
    let (out, fits) = if allocate {
        let p = crate::global::LocalAlloc(0, (n + 1) * size_of::<T>()) as *mut T;
        if p.is_null() {
            return 0;
        }
        // SAFETY: the caller's pointer.
        unsafe { place.write_unaligned(p) };
        (p, n)
    } else if n < size as usize {
        (buffer, n)
    } else if cut && size > 0 {
        (buffer, size as usize - 1)
    } else {
        return failed(ERROR_INSUFFICIENT_BUFFER);
    };
    // SAFETY: `out` has room for `fits` units and the NUL.
    unsafe {
        core::ptr::copy_nonoverlapping(message.as_ptr(), out, fits);
        out.add(fits).write(T::default());
    }
    if fits < n { failed(ERROR_INSUFFICIENT_BUFFER) } else { n as u32 }
}

/// # Safety
/// `source` is a string or module as the flags say, `arguments` what the
/// message uses, and `buffer` has `size` units (or is the address of a
/// pointer).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatMessageW(flags: u32, source: usize, id: u32, language: u32, buffer: *mut u16, size: u32, arguments: *const u64) -> u32 {
    let message = build(flags, source, id, language, arguments, false, || wide_z(source as *const u16).to_vec());
    // SAFETY: the caller's contract.
    unsafe { give(message, flags, buffer, size, true) }
}

/// # Safety
/// As [`FormatMessageW`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatMessageA(flags: u32, source: usize, id: u32, language: u32, buffer: *mut u8, size: u32, arguments: *const u64) -> u32 {
    let string = || wide_z(ansi_arg(source as *const u8).as_ptr()).to_vec();
    let message = build(flags, source, id, language, arguments, true, string).map(|m| to_ansi(&m));
    // SAFETY: the caller's contract.
    unsafe { give(message, flags, buffer, size, false) }
}
