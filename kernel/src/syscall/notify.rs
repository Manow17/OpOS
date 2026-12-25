//! NtNotifyChangeDirectoryFile (the rules are in `fs::watch`) and
//! NtNotifyChangeKey (in `registry::notify`).

use super::file::{io_event, probe_iosb};
use super::{SysResult, arg, object};
use crate::arch::idt::InterruptFrame;
use crate::io::{Completion, Irp};
use crate::mm::uaccess::range_ok;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::registry;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;

const FILE_LIST_DIRECTORY: u32 = 0x1;
/// Every FILE_NOTIFY_CHANGE_ bit.
const FILTERS: u32 = 0xFFF;

/// NtNotifyChangeDirectoryFile(FileHandle, Event, ApcRoutine, ApcContext,
/// IoStatusBlock, Buffer, Length, CompletionFilter, WatchTree)
pub fn change_directory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let (buffer, length, filter, tree) = (arg(f, 5)?, arg(f, 6)? as u32 as usize, arg(f, 7)? as u32, arg(f, 8)? & 0xFF != 0);
    let file = match object(p, h)? {
        Object::File(file) => file,
        Object::Null(_) | Object::Pipe(_) | Object::Socket(_) | Object::Console(_) => return Err(INVALID_DEVICE_REQUEST),
        _ => return Err(OBJECT_TYPE_MISMATCH),
    };
    probe_iosb(iosb)?;
    if length != 0 && (buffer == 0 || !range_ok(buffer, length as u64)) {
        return Err(ACCESS_VIOLATION);
    }
    if filter == 0 || filter & !FILTERS != 0 || !file.dir {
        return Err(INVALID_PARAMETER);
    }
    if file.access.load(Ordering::Relaxed) & FILE_LIST_DIRECTORY == 0 {
        return Err(ACCESS_DENIED);
    }
    if file.delete_pending() {
        return Err(DELETE_PENDING);
    }
    let event = io_event(p, event)?;
    let done = Completion::start(&file.fio, event, apc, apc_context, iosb)?;
    let irp = Irp::new(p, &file.fio, done, buffer, length)?;
    if let Err(e) = file.watch(filter, tree, &irp) {
        irp.discard();
        return Err(e);
    }
    irp.cancel_if_requested();
    if !file.fio.is_synchronous() {
        return Ok(PENDING);
    }
    match irp.wait()? {
        (status, _) if status < 0 => Err(status),
        (status, _) => Ok(status),
    }
}

/// NtNotifyChangeKey(KeyHandle, Event, ApcRoutine, ApcContext,
/// IoStatusBlock, CompletionFilter, WatchTree, Buffer, BufferSize,
/// Asynchronous). Nothing is ever put into the buffer, as on Windows.
pub fn change_key(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let (filter, tree, asynchronous) = (arg(f, 5)? as u32, arg(f, 6)? & 0xFF != 0, arg(f, 9)? & 0xFF != 0);
    let Object::Key(key) = object(p, h)? else { return Err(OBJECT_TYPE_MISMATCH) };
    key.allows(registry::KEY_NOTIFY)?;
    probe_iosb(iosb)?;
    // A caller that waits is not told by its event (which must be one).
    let event = io_event(p, event)?.filter(|_| asynchronous);
    let agnostic = filter & registry::THREAD_AGNOSTIC != 0;
    let watch = key.watch(filter & !registry::THREAD_AGNOSTIC, tree)?;
    let done = Completion::start(&watch.fio, event, apc, apc_context, iosb)?;
    let irp = Irp::listed(p, &watch.fio, done, 0, 0, agnostic)?;
    match watch.wait(&irp) {
        Ok(false) => {}
        Ok(true) => return Ok(SUCCESS),
        Err(e) => {
            irp.discard();
            return Err(e);
        }
    }
    // The key may be closed while its request waits.
    drop(key);
    irp.cancel_if_requested();
    if asynchronous {
        return Ok(PENDING);
    }
    Ok(irp.wait()?.0)
}
