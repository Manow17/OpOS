//! I/O completion ports and cancelling I/O: `NtCreateIoCompletion`,
//! `NtSetIoCompletion`, `NtRemoveIoCompletion`, `NtRemoveIoCompletionEx`,
//! `NtCancelIoFile`, `NtCancelIoFileEx`, and the file information classes
//! that bind a file to a port (FileCompletionInformation) and set its
//! notification modes (FileIoCompletionNotificationInformation).

use super::file::{insert_handle_with, io_status, probe_iosb};
use super::{SysResult, arg, deadline, object};
use crate::io::{FileIo, Packet, Port, PortHandle};
use crate::mm::uaccess::{read, write};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::apc;
use crate::proc::handle::Object;
use alloc::sync::Arc;

type InterruptFrame = crate::arch::idt::InterruptFrame;

/// The port a handle refers to.
fn port(p: &Arc<Process>, h: u64) -> Result<Arc<Port>, NtStatus> {
    match object(p, h)? {
        Object::Port(ph) => Ok(ph.0.clone()),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// The I/O state of the file object a handle refers to.
pub fn file_io(o: &Object) -> Option<&FileIo> {
    match o {
        Object::File(f) => Some(&f.fio),
        Object::Pipe(e) => Some(&e.io),
        Object::Console(c) => Some(&c.io),
        Object::Null(io) => Some(io),
        Object::Socket(s) => Some(&s.io),
        _ => None,
    }
}

fn timeout(ptr: u64) -> Result<Option<u64>, NtStatus> {
    if ptr == 0 { Ok(None) } else { Ok(Some(deadline(read::<i64>(ptr)?))) }
}

/// NtCreateIoCompletion(out handle, access, object attributes or 0,
/// concurrency).
pub fn create(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, oa) = (arg(f, 0)?, arg(f, 2)?);
    write::<u64>(out, 0)?;
    let inherit = oa != 0 && read::<u32>(oa + 24)? & 2 != 0;
    let h = insert_handle_with(p, Object::Port(Arc::new(PortHandle(Port::new()))), inherit)?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(SUCCESS)
}

/// NtSetIoCompletion(port, key, context, status, information).
pub fn set(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, key, context, status, info) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as NtStatus, arg(f, 4)?);
    port(p, h)?.post(Packet { key, context, status, info })?;
    Ok(SUCCESS)
}

/// NtRemoveIoCompletion(port, out key*, out context*, out
/// IO_STATUS_BLOCK*, timeout* or 0): STATUS_SUCCESS with a packet,
/// STATUS_TIMEOUT, or STATUS_ABANDONED_WAIT_0 once the port's last handle
/// is closed.
pub fn remove(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, key_ptr, context_ptr, iosb, timeout_ptr) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let port = port(p, h)?;
    for at in [key_ptr, context_ptr] {
        let v = read::<u64>(at)?;
        write(at, v)?;
    }
    probe_iosb(iosb)?;
    let deadline = timeout(timeout_ptr)?;
    match port.remove(1, deadline, false) {
        Ok(packets) => {
            let k = packets[0];
            // The packet is taken: a status block unmapped since the probe
            // loses it, as on Windows.
            let _ = write(key_ptr, k.key);
            let _ = write(context_ptr, k.context);
            let _ = io_status(iosb, k.status, k.info);
            Ok(SUCCESS)
        }
        Err(TIMEOUT) => Ok(TIMEOUT),
        Err(ABANDONED_WAIT_0) => Ok(ABANDONED_WAIT_0),
        Err(e) => Err(e),
    }
}

/// NtRemoveIoCompletionEx(port, out FILE_IO_COMPLETION_INFORMATION[]
/// (key, context, status, information), count, out removed*, timeout* or
/// 0, alertable): takes up to `count` packets, at least one.
pub fn remove_ex(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, entries, count, removed_ptr, timeout_ptr) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32 as usize, arg(f, 3)?, arg(f, 4)?);
    let alertable = arg(f, 5)? & 0xFF != 0;
    let port = port(p, h)?;
    if count == 0 {
        return Err(INVALID_PARAMETER);
    }
    write::<u32>(removed_ptr, 0)?;
    // Each entry is 32 bytes; check the room for as many as can come back.
    let room = count.min(1024);
    for i in 0..room {
        let at = entries + 32 * i as u64;
        let v = read::<u64>(at)?;
        write(at, v)?;
        let v = read::<u64>(at + 24)?;
        write(at + 24, v)?;
    }
    let deadline = timeout(timeout_ptr)?;
    let r = match port.remove(room, deadline, alertable) {
        Ok(packets) => {
            for (i, k) in packets.iter().enumerate() {
                let at = entries + 32 * i as u64;
                let _ = write(at, k.key);
                let _ = write(at + 8, k.context);
                let _ = io_status(at + 16, k.status, k.info);
            }
            let _ = write::<u32>(removed_ptr, packets.len() as u32);
            Ok(SUCCESS)
        }
        Err(TIMEOUT) => Ok(TIMEOUT),
        Err(ABANDONED_WAIT_0) => Ok(ABANDONED_WAIT_0),
        Err(USER_APC) => Ok(USER_APC),
        Err(e) => Err(e),
    };
    apc::deliver_if_alerted(f, r)
}

/// NtCancelIoFile(file, IO_STATUS_BLOCK*): the caller's own requests on
/// the file.
pub fn cancel(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb) = (arg(f, 0)?, arg(f, 1)?);
    let o = object(p, h)?;
    let io = file_io(&o).ok_or(OBJECT_TYPE_MISMATCH)?;
    probe_iosb(iosb)?;
    crate::io::cancel_file_of_thread(p, io.id());
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}

/// NtCancelIoFileEx(file, request IO_STATUS_BLOCK* or 0 (all),
/// IO_STATUS_BLOCK*): requests of any thread of the process on the file;
/// STATUS_NOT_FOUND if there were none.
pub fn cancel_ex(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, request, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let o = object(p, h)?;
    let io = file_io(&o).ok_or(OBJECT_TYPE_MISMATCH)?;
    probe_iosb(iosb)?;
    if !crate::io::cancel_file(p, io.id(), (request != 0).then_some(request)) {
        return Err(NOT_FOUND);
    }
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}

/// NtCancelSynchronousIoFile(thread, request IO_STATUS_BLOCK* or 0 (all),
/// IO_STATUS_BLOCK*): the I/O that a thread waits for on a file opened for
/// synchronous I/O; STATUS_NOT_FOUND if there is none. (Waiting for console
/// input is no request here, so it is not found.)
pub fn cancel_synchronous(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, request, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let (o, access) = super::object_access(p, h)?;
    let Object::Thread(t) = o else { return Err(OBJECT_TYPE_MISMATCH) };
    if access & super::threadinfo::THREAD_TERMINATE == 0 {
        return Err(ACCESS_DENIED);
    }
    probe_iosb(iosb)?;
    let owner = &t.user.as_ref().ok_or(INVALID_HANDLE)?.process;
    if !crate::io::cancel_synchronous(owner, &t, (request != 0).then_some(request)) {
        return Err(NOT_FOUND);
    }
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}

/// FileCompletionInformation (30): { port handle, key }.
pub fn bind(p: &Arc<Process>, io: &FileIo, info: u64) -> Result<(), NtStatus> {
    let (h, key) = (read::<u64>(info)?, read::<u64>(info + 8)?);
    io.bind(port(p, h)?, key)
}
