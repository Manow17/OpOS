//! Anonymous pipes: `OpCreatePipe`, reads and writes on pipe handles, and
//! `NtFsControlFile(FSCTL_PIPE_PEEK)` for PeekNamedPipe.

use super::file::{insert_handle_with, io_event, io_status, probe_iosb, signal};
use super::{SysResult, arg, object};
use crate::mm::uaccess::{self, write};
use crate::ntstatus::*;
use crate::pipe::End;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use alloc::sync::Arc;
use alloc::vec::Vec;

type InterruptFrame = crate::arch::idt::InterruptFrame;

const OBJ_INHERIT: u64 = 2;
const FSCTL_PIPE_PEEK: u32 = 0x0011_400C;
const FILE_READ_DATA: u32 = 0x1;
const FILE_WRITE_DATA: u32 = 0x2;
const FILE_PIPE_CONNECTED_STATE: u32 = 3;
const FILE_PIPE_CLOSING_STATE: u32 = 4;
/// Bytes a write copies from user memory at a time.
const CHUNK: usize = 64 * 1024;

/// OpCreatePipe(out read handle, out write handle, buffer size (0 =
/// default), attributes (OBJ_INHERIT applies to both handles)).
pub fn create_pipe(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (rp, wp, size, attrs) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 3)?);
    write::<u64>(rp, 0)?;
    write::<u64>(wp, 0)?;
    let inherit = attrs & OBJ_INHERIT != 0;
    let (r, w) = crate::pipe::create(size as usize)?;
    let hr = insert_handle_with(p, Object::Pipe(r), inherit)?;
    let undo = |handles: &[u64]| {
        for &h in handles {
            let o = p.handles.lock().remove(h);
            drop(o);
        }
    };
    let hw = match insert_handle_with(p, Object::Pipe(w), inherit) {
        Ok(h) => h,
        Err(e) => {
            undo(&[hr]);
            return Err(e);
        }
    };
    if let Err(e) = write(rp, hr).and_then(|_| write(wp, hw)) {
        undo(&[hr, hw]);
        return Err(e);
    }
    Ok(SUCCESS)
}

/// NtReadFile on a pipe end.
pub fn pipe_read(p: &Arc<Process>, end: &End, event: u64, apc: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    probe_iosb(iosb)?;
    if apc != 0 {
        return Err(NOT_SUPPORTED);
    }
    let event = io_event(p, event)?;
    if end.write {
        return Err(ACCESS_DENIED);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    // The bytes leave the pipe only once they are in the caller's buffer.
    match end.pipe.read_into(len, proc::current_killed, |data| uaccess::copy_to_user(buf, data)) {
        Ok(n) => {
            let _ = io_status(iosb, SUCCESS, n as u64);
            signal(&event);
            Ok(SUCCESS)
        }
        Err(PIPE_BROKEN) => {
            let _ = io_status(iosb, PIPE_BROKEN, 0);
            signal(&event);
            Err(PIPE_BROKEN)
        }
        Err(e) => Err(e),
    }
}

/// NtWriteFile on a pipe end: returns once every byte is in the pipe.
pub fn pipe_write(p: &Arc<Process>, end: &End, event: u64, apc: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    probe_iosb(iosb)?;
    if apc != 0 {
        return Err(NOT_SUPPORTED);
    }
    let event = io_event(p, event)?;
    if !end.write {
        return Err(ACCESS_DENIED);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let mut chunk = Vec::new();
    chunk.try_reserve_exact(len.min(CHUNK)).map_err(|_| INSUFFICIENT_RESOURCES)?;
    let mut done = 0;
    while done < len {
        let n = (len - done).min(CHUNK);
        chunk.resize(n, 0);
        uaccess::copy_from_user(&mut chunk, buf + done as u64)?;
        if let Err((e, wrote)) = end.pipe.write(&chunk, proc::current_killed) {
            let _ = io_status(iosb, e, (done + wrote) as u64);
            return Err(e);
        }
        done += n;
    }
    let _ = io_status(iosb, SUCCESS, len as u64);
    signal(&event);
    Ok(SUCCESS)
}

/// NtFsControlFile(handle, event, APC routine, APC context,
/// IO_STATUS_BLOCK*, code, in, in length, out, out length):
/// FSCTL_PIPE_PEEK on a pipe's read end only.
pub fn fs_control(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb, code, out, out_len) = (arg(f, 0)?, arg(f, 4)?, arg(f, 5)? as u32, arg(f, 8)?, arg(f, 9)? as u32 as usize);
    probe_iosb(iosb)?;
    let end = match object(p, h)? {
        Object::Pipe(end) => end,
        // The access a control code asks for (bits 14-15: read, write) is
        // checked before the file system sees the request, as on Windows.
        Object::File(file) => {
            let access = file.access.load(core::sync::atomic::Ordering::Relaxed);
            let (read, write) = ((code >> 14) & 1 != 0, (code >> 14) & 2 != 0);
            let denied = (read && access & FILE_READ_DATA == 0) || (write && access & FILE_WRITE_DATA == 0);
            return Err(if denied { ACCESS_DENIED } else { INVALID_DEVICE_REQUEST });
        }
        _ => return Err(INVALID_DEVICE_REQUEST),
    };
    if code != FSCTL_PIPE_PEEK {
        return Err(INVALID_DEVICE_REQUEST);
    }
    if end.write {
        return Err(ACCESS_DENIED);
    }
    // FILE_PIPE_PEEK_BUFFER: state, bytes available, messages, message
    // length, then the data.
    const HEADER: usize = 16;
    if out_len < HEADER {
        return Err(BUFFER_TOO_SMALL);
    }
    let (available, data, write_open) = end.pipe.peek(out_len - HEADER)?;
    if available == 0 && !write_open {
        return Err(PIPE_BROKEN);
    }
    let mut b = Vec::new();
    b.try_reserve_exact(HEADER + data.len()).map_err(|_| INSUFFICIENT_RESOURCES)?;
    let state = if write_open { FILE_PIPE_CONNECTED_STATE } else { FILE_PIPE_CLOSING_STATE };
    b.extend_from_slice(&state.to_le_bytes());
    b.extend_from_slice(&(available as u32).to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&data);
    uaccess::copy_to_user(out, &b)?;
    let status = if data.len() < available { BUFFER_OVERFLOW } else { SUCCESS };
    let _ = io_status(iosb, status, b.len() as u64);
    Ok(status)
}
