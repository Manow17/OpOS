//! Registry system calls: NtCreateKey, NtOpenKey, NtDeleteKey,
//! NtSetValueKey, NtQueryValueKey, NtDeleteValueKey, NtEnumerateKey,
//! NtEnumerateValueKey, NtQueryKey and NtFlushKey, on the configuration
//! manager in `crate::registry`.
//!
//! Names come in UNICODE_STRINGs and stay UTF-16. Query results follow NT:
//! the needed size always goes to the result length; a buffer smaller than
//! the fixed part of the structure gives STATUS_BUFFER_TOO_SMALL and
//! nothing else, and one that holds the fixed part but not all of it gets
//! as much as fits and STATUS_BUFFER_OVERFLOW.

use super::file::insert_handle_with;
use super::{SysResult, arg, object};
use crate::mm::uaccess::{self, read, write};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::registry::{self, Create, KeyInfo, KeyObject, Opened, Pick};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_hive::Value;

type Frame = crate::arch::idt::InterruptFrame;

const REG_OPTION_VOLATILE: u32 = 0x1;
const REG_OPTION_CREATE_LINK: u32 = 0x2;
const REG_OPTION_BACKUP_RESTORE: u32 = 0x4;
const REG_OPTION_OPEN_LINK: u32 = 0x8;

/// Kernel memory for a request, allocated fallibly and never from the
/// kernel's reserve.
fn buffer(len: usize) -> Result<Vec<u8>, NtStatus> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| INSUFFICIENT_RESOURCES)?;
    if !pmm::user_headroom(len.div_ceil(PAGE_SIZE as usize) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    Ok(v)
}

/// A name from a UNICODE_STRING (none: the empty name).
fn read_name(us: u64) -> Result<Vec<u16>, NtStatus> {
    if us == 0 {
        return Ok(Vec::new());
    }
    let len = usize::from(read::<u16>(us)?);
    let ptr = read::<u64>(us + 8)?;
    if len % 2 != 0 {
        return Err(INVALID_PARAMETER);
    }
    let mut raw = buffer(len)?;
    raw.resize(len, 0);
    uaccess::copy_from_user(&mut raw, ptr)?;
    let mut out = Vec::new();
    out.try_reserve_exact(len / 2).map_err(|_| INSUFFICIENT_RESOURCES)?;
    out.extend(raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
    Ok(out)
}

struct Attributes {
    root: Option<Arc<KeyObject>>,
    name: Vec<u16>,
    inherit: bool,
}

fn key_object(p: &Arc<Process>, h: u64) -> Result<Arc<KeyObject>, NtStatus> {
    match object(p, h)? {
        Object::Key(k) => Ok(k),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// OBJECT_ATTRIBUTES: the root key handle (or none), the name, OBJ_INHERIT.
fn read_attributes(p: &Arc<Process>, oa: u64) -> Result<Attributes, NtStatus> {
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let root = read::<u64>(oa + 8)?;
    let name = read_name(read::<u64>(oa + 16)?)?;
    let inherit = read::<u32>(oa + 24)? & 2 != 0;
    let root = if root == 0 { None } else { Some(key_object(p, root)?) };
    Ok(Attributes { root, name, inherit })
}

/// Gives the caller a handle to `k` at `out`.
fn give_handle(p: &Arc<Process>, out: u64, k: KeyObject, inherit: bool) -> Result<(), NtStatus> {
    if !pmm::user_headroom(1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let h = insert_handle_with(p, Object::Key(Arc::new(k)), inherit)?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(())
}

/// NtCreateKey(out handle, access, object attributes, title index, class*,
/// options, out disposition* or 0).
pub fn create_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa, class_ptr, options, disp) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 4)?, arg(f, 5)? as u32, arg(f, 6)?);
    write::<u64>(out, 0)?;
    if disp != 0 {
        write::<u32>(disp, 0)?;
    }
    if options & !(REG_OPTION_VOLATILE | REG_OPTION_CREATE_LINK | REG_OPTION_BACKUP_RESTORE | REG_OPTION_OPEN_LINK) != 0 {
        return Err(INVALID_PARAMETER);
    }
    if options & REG_OPTION_CREATE_LINK != 0 {
        return Err(NOT_SUPPORTED);
    }
    let a = read_attributes(p, oa)?;
    let class = read_name(class_ptr)?;
    let create = Create { class: &class, volatile: options & REG_OPTION_VOLATILE != 0 };
    let (k, opened) = registry::open(a.root.as_deref(), &a.name, Some(create), access)?;
    give_handle(p, out, k, a.inherit)?;
    if disp != 0 {
        // REG_CREATED_NEW_KEY 1, REG_OPENED_EXISTING_KEY 2.
        let _ = write::<u32>(disp, if opened == Opened::Created { 1 } else { 2 });
    }
    Ok(SUCCESS)
}

/// NtOpenKey(out handle, access, object attributes).
pub fn open_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?);
    write::<u64>(out, 0)?;
    let a = read_attributes(p, oa)?;
    let (k, _) = registry::open(a.root.as_deref(), &a.name, None, access)?;
    give_handle(p, out, k, a.inherit)?;
    Ok(SUCCESS)
}

/// NtDeleteKey(key).
pub fn delete_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let k = key_object(p, arg(f, 0)?)?;
    registry::delete(&k)?;
    Ok(SUCCESS)
}

/// NtFlushKey(key).
pub fn flush_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let k = key_object(p, arg(f, 0)?)?;
    registry::flush(&k)?;
    Ok(SUCCESS)
}

/// NtSetValueKey(key, name*, title index, type, data, size).
pub fn set_value_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (h, name_ptr, kind, data, size) = (arg(f, 0)?, arg(f, 1)?, arg(f, 3)? as u32, arg(f, 4)?, arg(f, 5)? as u32 as usize);
    let k = key_object(p, h)?;
    k.allows(registry::KEY_SET_VALUE)?;
    let name = read_name(name_ptr)?;
    if size > registry::HIVE_BUDGET {
        return Err(INSUFFICIENT_RESOURCES);
    }
    if !uaccess::range_ok(data, size as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let mut buf = buffer(size)?;
    buf.resize(size, 0);
    uaccess::copy_from_user(&mut buf, data)?;
    registry::set_value(&k, &name, kind, &buf)?;
    Ok(SUCCESS)
}

/// NtDeleteValueKey(key, name*).
pub fn delete_value_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let k = key_object(p, arg(f, 0)?)?;
    let name = read_name(arg(f, 1)?)?;
    registry::delete_value(&k, &name)?;
    Ok(SUCCESS)
}

fn push_u32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_le_bytes());
}

fn push_name(b: &mut Vec<u8>, n: &[u16]) {
    for &c in n {
        b.extend_from_slice(&c.to_le_bytes());
    }
}

fn pad_to(b: &mut Vec<u8>, align: usize) {
    b.resize(b.len().next_multiple_of(align), 0);
}

/// A KEY_VALUE_*_INFORMATION structure and the size of its fixed part.
fn value_info(class: u32, v: &Value) -> Result<(Vec<u8>, usize), NtStatus> {
    let name_len = 2 * v.name.len() as u32;
    let data_len = v.data.len() as u32;
    let mut b = buffer(32 + 2 * v.name.len() + v.data.len())?;
    let fixed = match class {
        // KeyValueBasicInformation { TitleIndex, Type, NameLength, Name }
        0 => {
            for x in [0, v.kind, name_len] {
                push_u32(&mut b, x);
            }
            push_name(&mut b, &v.name);
            12
        }
        // KeyValueFullInformation(Align64) { TitleIndex, Type, DataOffset,
        // DataLength, NameLength, Name, then the data aligned }
        1 | 3 => {
            let align = if class == 1 { 4 } else { 8 };
            let offset = (20 + name_len).next_multiple_of(align);
            for x in [0, v.kind, offset, data_len, name_len] {
                push_u32(&mut b, x);
            }
            push_name(&mut b, &v.name);
            pad_to(&mut b, align as usize);
            b.extend_from_slice(&v.data);
            20
        }
        // KeyValuePartialInformation { TitleIndex, Type, DataLength, Data }
        2 => {
            for x in [0, v.kind, data_len] {
                push_u32(&mut b, x);
            }
            b.extend_from_slice(&v.data);
            12
        }
        // KeyValuePartialInformationAlign64 { Type, DataLength, Data }
        4 => {
            for x in [v.kind, data_len] {
                push_u32(&mut b, x);
            }
            b.extend_from_slice(&v.data);
            8
        }
        _ => return Err(INVALID_PARAMETER),
    };
    Ok((b, fixed))
}

/// A KEY_*_INFORMATION structure and the size of its fixed part. `path`
/// is the full name, for KeyNameInformation.
fn key_info(class: u32, i: &KeyInfo, path: &[u16]) -> Result<(Vec<u8>, usize), NtStatus> {
    let name_len = 2 * i.name.len() as u32;
    let class_len = 2 * i.class.len() as u32;
    let mut b = buffer(64 + 2 * (i.name.len() + i.class.len() + path.len()))?;
    let time = |b: &mut Vec<u8>| b.extend_from_slice(&i.last_write.to_le_bytes());
    let fixed = match class {
        // KeyBasicInformation { LastWriteTime, TitleIndex, NameLength, Name }
        0 => {
            time(&mut b);
            push_u32(&mut b, 0);
            push_u32(&mut b, name_len);
            push_name(&mut b, &i.name);
            16
        }
        // KeyNodeInformation { LastWriteTime, TitleIndex, ClassOffset,
        // ClassLength, NameLength, Name, then the class aligned }
        1 => {
            let offset = if class_len == 0 { u32::MAX } else { (24 + name_len).next_multiple_of(4) };
            time(&mut b);
            for x in [0, offset, class_len, name_len] {
                push_u32(&mut b, x);
            }
            push_name(&mut b, &i.name);
            if class_len != 0 {
                pad_to(&mut b, 4);
                push_name(&mut b, &i.class);
            }
            24
        }
        // KeyFullInformation { LastWriteTime, TitleIndex, ClassOffset,
        // ClassLength, SubKeys, MaxNameLen, MaxClassLen, Values,
        // MaxValueNameLen, MaxValueDataLen, Class }
        2 => {
            let m = i.maxima;
            time(&mut b);
            let offset = if class_len == 0 { u32::MAX } else { 44 };
            for x in [0, offset, class_len, i.subkeys, m.name, m.class, i.values, m.value_name, m.value_data] {
                push_u32(&mut b, x);
            }
            push_name(&mut b, &i.class);
            44
        }
        // KeyNameInformation { NameLength, Name }
        3 => {
            push_u32(&mut b, 2 * path.len() as u32);
            push_name(&mut b, path);
            4
        }
        _ => return Err(INVALID_PARAMETER),
    };
    Ok((b, fixed))
}

/// Copies a query result out as NT does (see the module comment).
fn copy_out(out: u64, len: usize, info: &[u8], fixed: usize, result_len: u64) -> SysResult {
    write::<u32>(result_len, info.len() as u32)?;
    if len < fixed {
        return Err(BUFFER_TOO_SMALL);
    }
    let n = info.len().min(len);
    if !uaccess::range_ok(out, n as u64) {
        return Err(ACCESS_VIOLATION);
    }
    uaccess::copy_to_user(out, &info[..n])?;
    Ok(if n < info.len() { BUFFER_OVERFLOW } else { SUCCESS })
}

/// NtQueryValueKey(key, name*, class, out, length, out length*).
pub fn query_value_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (h, name_ptr, class, out, len, rl) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 3)?, arg(f, 4)? as u32 as usize, arg(f, 5)?);
    let k = key_object(p, h)?;
    write::<u32>(rl, 0)?;
    let name = read_name(name_ptr)?;
    let (info, fixed) = registry::with_value(&k, Pick::Name(&name), |v| value_info(class, v))??;
    copy_out(out, len, &info, fixed, rl)
}

/// NtEnumerateValueKey(key, index, class, out, length, out length*).
pub fn enumerate_value_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (h, index, class, out, len, rl) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)? as u32, arg(f, 3)?, arg(f, 4)? as u32 as usize, arg(f, 5)?);
    let k = key_object(p, h)?;
    write::<u32>(rl, 0)?;
    let (info, fixed) = registry::with_value(&k, Pick::Index(index as usize), |v| value_info(class, v))??;
    copy_out(out, len, &info, fixed, rl)
}

/// NtEnumerateKey(key, index, class, out, length, out length*).
pub fn enumerate_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (h, index, class, out, len, rl) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)? as u32, arg(f, 3)?, arg(f, 4)? as u32 as usize, arg(f, 5)?);
    let k = key_object(p, h)?;
    write::<u32>(rl, 0)?;
    if class > 2 {
        return Err(INVALID_PARAMETER);
    }
    let i = registry::enumerate_key(&k, index as usize)?;
    let (info, fixed) = key_info(class, &i, &[])?;
    copy_out(out, len, &info, fixed, rl)
}

/// NtQueryKey(key, class, out, length, out length*). The key's name
/// (class 3) needs no rights; everything else needs KEY_QUERY_VALUE.
pub fn query_key(f: &Frame, p: &Arc<Process>) -> SysResult {
    let (h, class, out, len, rl) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    let k = key_object(p, h)?;
    write::<u32>(rl, 0)?;
    if class > 3 {
        return Err(INVALID_PARAMETER);
    }
    if class != 3 {
        k.allows(registry::KEY_QUERY_VALUE)?;
    }
    let i = registry::query_key(&k)?;
    let path = if class == 3 { registry::path(&k)? } else { Vec::new() };
    let (info, fixed) = key_info(class, &i, &path)?;
    copy_out(out, len, &info, fixed, rl)
}
