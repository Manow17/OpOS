//! NtOpenDirectoryObject, NtQueryDirectoryObject, NtOpenSymbolicLinkObject
//! and NtQuerySymbolicLinkObject, on the directories in `proc::directory`
//! (k32objdir.c).

use super::file::read_unicode;
use super::sync::give_access;
use super::{SysResult, arg, object, object_access};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{copy_to_user, read, write};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::directory::{self, Directory, Item};
use crate::proc::handle::Object;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// DIRECTORY_QUERY and SYMBOLIC_LINK_QUERY; the other right anybody gets is
/// to go through a directory.
const QUERY: u32 = 0x1;
const TRAVERSE: u32 = 0x2;
/// What everybody may do: read, wait, and what is behind the generic rights.
const HARMLESS: u32 = QUERY | TRAVERSE | 0x0002_0000 | 0x0010_0000 | MAXIMUM_ALLOWED | GENERIC_READ | GENERIC_EXECUTE;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_EXECUTE: u32 = 0x2000_0000;

/// Opens what the attributes (argument 2) name; `wanted` makes the object of
/// it, if it is of the right kind.
fn open(f: &InterruptFrame, p: &Arc<Process>, follow: bool, wanted: impl FnOnce(Item) -> Option<Object>) -> SysResult {
    let (out, access, oa) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?);
    write::<u64>(out, 0)?;
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let (root, name, flags) = (read::<u64>(oa + 8)?, read::<u64>(oa + 16)?, read::<u32>(oa + 24)?);
    let name = if name == 0 { String::new() } else { read_unicode(name)? };
    let from = match root {
        0 => None,
        h => match object(p, h)? {
            Object::Directory(d) => Some(d),
            _ => return Err(OBJECT_TYPE_MISMATCH),
        },
    };
    let o = wanted(directory::find(from, &name, follow)?).ok_or(OBJECT_TYPE_MISMATCH)?;
    if access == 0 || access & !HARMLESS != 0 {
        return Err(ACCESS_DENIED);
    }
    let generic = if access & (MAXIMUM_ALLOWED | GENERIC_READ | GENERIC_EXECUTE) != 0 { QUERY | TRAVERSE } else { 0 };
    const OBJ_INHERIT: u32 = 0x2;
    give_access(p, out, o, flags & OBJ_INHERIT != 0, access & (HARMLESS & 0x01FF_FFFF) | generic)?;
    Ok(SUCCESS)
}

/// NtOpenDirectoryObject(out handle, access, object attributes*).
pub fn open_directory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open(f, p, true, |item| match item {
        Item::Directory(d) => Some(Object::Directory(d)),
        _ => None,
    })
}

/// NtOpenSymbolicLinkObject(out handle, access, object attributes*).
pub fn open_link(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    open(f, p, false, |item| match item {
        Item::Link(target) => Some(Object::Link(target)),
        _ => None,
    })
}

/// NtQuerySymbolicLinkObject(link, UNICODE_STRING*, out length* or 0): the
/// target; who asks for the length gets a NUL too.
pub fn query_link(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, us, out_length) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let (o, access) = object_access(p, h)?;
    let Object::Link(target) = o else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & QUERY == 0 {
        return Err(ACCESS_DENIED);
    }
    let mut text = utf16(&target);
    let length = text.len() - 2;
    if out_length != 0 {
        write::<u32>(out_length, text.len() as u32)?;
    } else {
        text.truncate(length);
    }
    if usize::from(read::<u16>(us + 2)?) < text.len() {
        return Err(BUFFER_TOO_SMALL);
    }
    copy_to_user(read::<u64>(us + 8)?, &text)?;
    write::<u16>(us, length as u16)?;
    Ok(SUCCESS)
}

/// The bytes of `s` in UTF-16 with a NUL.
fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// NtQueryDirectoryObject(directory, buffer*, length, one only, from the
/// start, position*, out length* or 0): OBJECT_DIRECTORY_INFORMATION records
/// (the UNICODE_STRINGs of a name and its kind), an empty one, and then the
/// characters they point at. One answer has at most [`MOST`] bytes; the
/// caller asks again for the rest, as it does when its buffer is full.
pub fn query_directory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    const RECORD: usize = 32;
    /// Enough for the longest name.
    const MOST: usize = 128 * 1024;
    let (h, buffer, length) = (arg(f, 0)?, arg(f, 1)?, (arg(f, 2)? as u32 as usize).min(MOST));
    let (single, restart) = (arg(f, 3)? & 0xFF != 0, arg(f, 4)? & 0xFF != 0);
    let (position, out_length) = (arg(f, 5)?, arg(f, 6)?);
    let start = read::<u32>(position)?;
    let (o, access) = object_access(p, h)?;
    let Object::Directory(d) = o else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & QUERY == 0 {
        return Err(ACCESS_DENIED);
    }
    let start = if restart { 0 } else { start as usize };
    // The names, their texts for the program and the whole answer.
    if !pmm::user_headroom((4 * MOST).div_ceil(PAGE_SIZE as usize)) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let (items, more) = Directory::list(d, start, if single { 1 } else { length.max(1) });
    if items.is_empty() {
        return Err(NO_MORE_ENTRIES);
    }
    let mut taken: Vec<[Vec<u8>; 2]> = Vec::new();
    let mut size = RECORD;
    let mut next = 0;
    for (name, item) in items.iter().take(if single { 1 } else { usize::MAX }) {
        let texts = [utf16(name), utf16(item.kind())];
        next = RECORD + texts[0].len() + texts[1].len();
        if size + next > length {
            break;
        }
        size += next;
        taken.push(texts);
    }
    if single && taken.is_empty() {
        if out_length != 0 {
            write::<u32>(out_length, (size + next) as u32)?;
        }
        return Err(BUFFER_TOO_SMALL);
    }
    if size <= length {
        let mut records = Vec::with_capacity(size);
        let mut at = buffer + (RECORD * (taken.len() + 1)) as u64;
        for text in taken.iter().flatten() {
            let bytes = text.len() as u16;
            for part in [bytes - 2, bytes, 0, 0] {
                records.extend_from_slice(&part.to_le_bytes());
            }
            records.extend_from_slice(&at.to_le_bytes());
            at += u64::from(bytes);
        }
        records.resize(RECORD * (taken.len() + 1), 0);
        records.extend(taken.iter().flatten().flatten());
        copy_to_user(buffer, &records)?;
    }
    write::<u32>(position, (start + taken.len()) as u32)?;
    if out_length != 0 {
        write::<u32>(out_length, size as u32)?;
    }
    Ok(if single || !more && taken.len() == items.len() { SUCCESS } else { MORE_ENTRIES })
}
