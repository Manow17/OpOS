//! NtLockFile and NtUnlockFile (the rules are in `fs::locks`).

use super::file::{io_event, io_status, probe_iosb};
use super::{SysResult, arg, object};
use crate::arch::idt::InterruptFrame;
use crate::fs::File;
use crate::io::{Completion, FileIo, Irp};
use crate::mm::uaccess::read;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;

/// FILE_READ_DATA or FILE_WRITE_DATA.
const DATA_ACCESS: u32 = 0x3;

/// What a handle that can have locks refers to.
enum Lockable {
    File(Arc<File>),
    /// The null device grants everything and keeps nothing.
    Null(Arc<FileIo>),
}

fn lockable(p: &Arc<Process>, h: u64) -> Result<Lockable, NtStatus> {
    match object(p, h)? {
        Object::File(file) => {
            if file.access.load(Ordering::Relaxed) & DATA_ACCESS == 0 {
                Err(ACCESS_DENIED)
            } else if file.dir {
                Err(INVALID_PARAMETER)
            } else {
                Ok(Lockable::File(file))
            }
        }
        Object::Null(io) => Ok(Lockable::Null(io)),
        Object::Pipe(_) | Object::Socket(_) | Object::Console(_) => Err(INVALID_DEVICE_REQUEST),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// Gives up the caller's locks if its last handle to `file` was closed while
/// it took one: nobody would do so later.
fn give_up_if_closed(p: &Process, h: u64, file: &Arc<File>) {
    let named = {
        let table = p.handles.lock();
        matches!(table.get(h), Some(Object::File(f)) if Arc::ptr_eq(&f, file)) || table.names_file(file)
    };
    if !named {
        file.drop_locks_of(p.pid);
    }
}

/// NtLockFile(FileHandle, Event, ApcRoutine, ApcContext, IoStatusBlock,
/// ByteOffset, Length, Key, FailImmediately, ExclusiveLock)
pub fn lock_file(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let (offset, length, key) = (arg(f, 5)?, arg(f, 6)?, arg(f, 7)? as u32);
    let (at_once, exclusive) = (arg(f, 8)? & 0xFF != 0, arg(f, 9)? & 0xFF != 0);
    let target = lockable(p, h)?;
    probe_iosb(iosb)?;
    let (start, length) = (read::<u64>(offset)?, read::<u64>(length)?);
    let event = io_event(p, event)?;
    let file = match target {
        Lockable::File(file) => file,
        Lockable::Null(io) => return Ok(Completion::start(&io, event, apc, apc_context, iosb)?.finish(None, SUCCESS, 0, true)),
    };
    let holder = (p.pid, key);
    let done = Completion::start(&file.fio, event, apc, apc_context, iosb)?;
    if at_once {
        return match file.lock_range(holder, start, length, exclusive, None) {
            Ok(_) => {
                give_up_if_closed(p, h, &file);
                Ok(done.finish(None, SUCCESS, 0, true))
            }
            Err(e) => {
                // As Windows does here, this is told like an I/O that ended
                // later: in the block, by the event, to the port.
                let _ = io_status(iosb, e, 0);
                let _ = done.finish(None, e, 0, false);
                Err(e)
            }
        };
    }
    let irp = Irp::new(p, &file.fio, done, 0, 0)?;
    match file.lock_range(holder, start, length, exclusive, Some(&irp)) {
        Ok(true) => {
            give_up_if_closed(p, h, &file);
            Ok(irp.complete_here(SUCCESS, 0))
        }
        Ok(false) => {
            give_up_if_closed(p, h, &file);
            irp.cancel_if_requested();
            if !file.fio.is_synchronous() {
                return Ok(PENDING);
            }
            match irp.wait()? {
                (status, _) if status < 0 => Err(status),
                (status, _) => Ok(status),
            }
        }
        Err(e) => {
            irp.discard();
            Err(e)
        }
    }
}

/// NtUnlockFile(FileHandle, IoStatusBlock, ByteOffset, Length, Key)
pub fn unlock_file(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb, offset, length, key) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as u32);
    let target = lockable(p, h)?;
    probe_iosb(iosb)?;
    let (start, length) = (read::<u64>(offset)?, read::<u64>(length)?);
    let done = match target {
        Lockable::File(file) => file.unlock_range((p.pid, key), start, length),
        Lockable::Null(_) => Ok(()),
    };
    let _ = io_status(iosb, done.err().unwrap_or(SUCCESS), 0);
    done.map(|()| SUCCESS)
}
