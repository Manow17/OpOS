//! A process's memory: reserving, freeing, protecting and asking about it,
//! and reading and writing that of another process.
//!
//! Measured on Windows 11 (k32vm.c): reading needs PROCESS_VM_READ, writing
//! PROCESS_VM_WRITE, changing PROCESS_VM_OPERATION, asking either query right.
//! What cannot be read is not copied at all (STATUS_PARTIAL_COPY, 0 bytes);
//! what cannot be written stops the copy there.

use super::filepath::{native_path, reply_string};
use super::process::reachable;
use super::{PROCESS_QUERY_ANY, SysResult, arg, process_with};
use crate::arch::idt::InterruptFrame;
use crate::mm::aspace::{Kind, MEM_RESERVE, prot};
use crate::mm::uaccess::{self, read, write};
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::sys::{MEM_STACK, MEMORY_FILE_PATH};

const PROCESS_VM_OPERATION: u32 = 0x8;
const PROCESS_VM_READ: u32 = 0x10;
const PROCESS_VM_WRITE: u32 = 0x20;

/// A reservation that is a stack.
const STACK: u32 = MEM_RESERVE | MEM_STACK;

/// Bytes copied from one process to another at a time.
const CHUNK: u64 = 64 << 10;

/// The process whose memory the caller changes: not one that has ended.
fn owner(p: &Arc<Process>, h: u64) -> Result<Arc<Process>, NtStatus> {
    let q = reachable(p, h, PROCESS_VM_OPERATION)?;
    if !Arc::ptr_eq(&q, p) && q.is_terminating() {
        return Err(PROCESS_IS_TERMINATING);
    }
    Ok(q)
}

pub fn allocate(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = owner(p, arg(f, 0)?)?;
    let (base_ptr, zero_bits, size_ptr) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let (alloc_type, protect) = (arg(f, 4)? as u32, arg(f, 5)? as u32);
    if zero_bits > 53 {
        return Err(INVALID_PARAMETER);
    }
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    let (alloc_type, kind) = match alloc_type {
        STACK if protect == prot::READWRITE => (MEM_RESERVE, Kind::Stack),
        other => (other, Kind::Private),
    };
    let (b, s) = q.aspace.allocate(base, size, alloc_type, protect, kind)?;
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    Ok(SUCCESS)
}

pub fn free(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = owner(p, arg(f, 0)?)?;
    let (base_ptr, size_ptr, free_type) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32);
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    let (b, s) = q.aspace.free(base, size, free_type)?;
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    Ok(SUCCESS)
}

/// NtLockVirtualMemory(process, base*, size*, kind). Kind 1 is the working
/// set; 2, all of memory, needs a privilege no program has.
pub fn lock(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (q, base_ptr, size_ptr) = lockable(f, p)?;
    let (base, size, before) = q.aspace.lock_pages(read(base_ptr)?, read(size_ptr)?)?;
    write(base_ptr, base)?;
    write(size_ptr, size)?;
    Ok(if before { WAS_LOCKED } else { SUCCESS })
}

/// NtUnlockVirtualMemory(process, base*, size*, kind).
pub fn unlock(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (q, base_ptr, size_ptr) = lockable(f, p)?;
    let (base, size) = q.aspace.unlock_pages(read(base_ptr)?, read(size_ptr)?)?;
    write(base_ptr, base)?;
    write(size_ptr, size)?;
    Ok(SUCCESS)
}

/// The arguments the two share: the process, base* and size*.
fn lockable(f: &InterruptFrame, p: &Arc<Process>) -> Result<(Arc<Process>, u64, u64), NtStatus> {
    match arg(f, 3)? as u32 {
        1 => Ok((owner(p, arg(f, 0)?)?, arg(f, 1)?, arg(f, 2)?)),
        2 | 3 => Err(PRIVILEGE_NOT_HELD),
        _ => Err(INVALID_PARAMETER),
    }
}

/// NtProtectVirtualMemory(process, base*, size*, protection, out old). For
/// memory that is free or not committed the old protection is given as
/// PAGE_NOACCESS, as on Windows.
pub fn protect(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = owner(p, arg(f, 0)?)?;
    let (base_ptr, size_ptr, new, old_ptr) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let base = read::<u64>(base_ptr)?;
    let size = read::<u64>(size_ptr)?;
    read::<u32>(old_ptr)?; // must be valid before we change anything
    let (b, s, old) = match q.aspace.protect(base, size, new) {
        Ok(done) => done,
        Err(e) => {
            if matches!(e, CONFLICTING_ADDRESSES | NOT_COMMITTED) {
                write(old_ptr, prot::NOACCESS)?;
            }
            return Err(e);
        }
    };
    write(base_ptr, b)?;
    write(size_ptr, s)?;
    write(old_ptr, old)?;
    Ok(SUCCESS)
}

/// NtQueryVirtualMemory(process, base, class, out, length, out length):
/// classes 0 (MemoryBasicInformation) and 4
/// (MemoryWorkingSetExInformation).
pub fn query(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = process_with(p, arg(f, 0)?, PROCESS_QUERY_ANY)?;
    let (base, class, out, len, out_len) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?);
    match class {
        0 => {}
        4 => return working_set(&q, out, len, out_len),
        MEMORY_FILE_PATH => return file_path(&q, base, out, len, out_len),
        _ => return Err(INVALID_INFO_CLASS),
    }
    if len < 48 {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let r = q.aspace.query(base).ok_or(INVALID_PARAMETER)?;
    let mut b = [0u8; 48];
    b[0..8].copy_from_slice(&r.base.to_le_bytes());
    b[8..16].copy_from_slice(&r.allocation_base.to_le_bytes());
    b[16..20].copy_from_slice(&r.allocation_protect.to_le_bytes());
    b[24..32].copy_from_slice(&r.size.to_le_bytes());
    b[32..36].copy_from_slice(&r.state.to_le_bytes());
    b[36..40].copy_from_slice(&r.protect.to_le_bytes());
    b[40..44].copy_from_slice(&r.kind.to_le_bytes());
    uaccess::copy_to_user(out, &b)?;
    if out_len != 0 {
        write::<u64>(out_len, 48)?;
    }
    Ok(SUCCESS)
}

/// The path of the file that the image or the view at `address` is from:
/// STATUS_INVALID_ADDRESS where there is neither, STATUS_FILE_INVALID for a
/// view of memory.
fn file_path(q: &Process, address: u64, out: u64, len: u64, out_len: u64) -> SysResult {
    let path = match q.aspace.mapping_at(address).ok_or(INVALID_ADDRESS)? {
        Kind::Image(image) => image.path(),
        Kind::View(view) => view.section.path().ok_or(FILE_INVALID)?,
        Kind::Private | Kind::Stack => return Err(INVALID_ADDRESS),
    };
    reply_string(out, len.min(u64::from(u32::MAX)) as u32, out_len, &native_path(&path))
}

/// Fills in the attributes of each address in a list of
/// PSAPI_WORKING_SET_EX_INFORMATION.
fn working_set(q: &Process, list: u64, len: u64, out_len: u64) -> SysResult {
    const ENTRY: u64 = 16;
    if len < ENTRY {
        return Err(INFO_LENGTH_MISMATCH);
    }
    for i in 0..len / ENTRY {
        if i % 4096 == 0 && crate::proc::current_killed() {
            return Err(PROCESS_IS_TERMINATING);
        }
        let entry = list.checked_add(i * ENTRY).ok_or(ACCESS_VIOLATION)?;
        let address = read::<u64>(entry)?;
        write(entry + 8, q.aspace.residence(address))?;
    }
    if out_len != 0 {
        write(out_len, len / ENTRY * ENTRY)?;
    }
    Ok(SUCCESS)
}

/// Arguments of NtReadVirtualMemory and NtWriteVirtualMemory: the other
/// process's address, the caller's, the size, and where to say how many bytes
/// were copied (0: nowhere). Both ranges must be user addresses.
fn copy_arguments(f: &InterruptFrame) -> Result<(u64, u64, u64, u64), NtStatus> {
    let (theirs, ours, size, copied) = (arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    if !uaccess::range_ok(theirs, size) || !uaccess::range_ok(ours, size) {
        return Err(ACCESS_VIOLATION);
    }
    if copied != 0 {
        write::<u64>(copied, 0)?;
    }
    Ok((theirs, ours, size, copied))
}

/// Copies `size` bytes in chunks: `step(offset, chunk)` copies one and returns
/// how many bytes of it got there, and whether that was all. A thread that is
/// to end does not finish the copy.
fn copy(size: u64, copied: u64, mut step: impl FnMut(u64, &mut [u8]) -> (u64, bool)) -> SysResult {
    let room = size.min(CHUNK) as usize;
    let mut chunk = Vec::new();
    if !crate::mm::pmm::user_headroom(room.div_ceil(crate::mm::PAGE_SIZE as usize) + 1) {
        return Err(NO_MEMORY);
    }
    chunk.try_reserve_exact(room).map_err(|_| NO_MEMORY)?;
    chunk.resize(room, 0);
    let mut done = 0;
    let mut whole = true;
    while whole && done < size && !crate::proc::current_killed() {
        let n = (size - done).min(CHUNK) as usize;
        let (got, all) = step(done, &mut chunk[..n]);
        done += got;
        whole = all;
    }
    if copied != 0 {
        write::<u64>(copied, done)?;
    }
    Ok(if done == size { SUCCESS } else { PARTIAL_COPY })
}

/// NtReadVirtualMemory(process, base, buffer, size, out copied* or 0).
pub fn read_virtual_memory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = reachable(p, arg(f, 0)?, PROCESS_VM_READ)?;
    let (theirs, ours, size, copied) = copy_arguments(f)?;
    copy(size, copied, |at, chunk| {
        let n = chunk.len() as u64;
        if q.is_terminating() || q.aspace.read_bytes(theirs + at, chunk).is_err() || uaccess::copy_to_user(ours + at, chunk).is_err() {
            return (0, false);
        }
        (n, true)
    })
}

/// NtWriteVirtualMemory(process, base, buffer, size, out copied* or 0).
pub fn write_virtual_memory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let q = reachable(p, arg(f, 0)?, PROCESS_VM_WRITE)?;
    let (theirs, ours, size, copied) = copy_arguments(f)?;
    copy(size, copied, |at, chunk| {
        if q.is_terminating() || uaccess::copy_from_user(chunk, ours + at).is_err() {
            return (0, false);
        }
        let got = q.aspace.write_open_bytes(theirs + at, chunk);
        (got, got == chunk.len() as u64)
    })
}
