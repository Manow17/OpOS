//! Pipes: `OpCreatePipe` (anonymous pipes), `NtCreateNamedPipeFile`,
//! clients opening `\??\pipe\name`, reads and writes on pipe ends, and
//! `NtFsControlFile` with the named-pipe control codes (peek, listen,
//! disconnect, wait, transceive). The pipes themselves are in
//! [`crate::npfs`].

use super::file::{insert_handle_with, io_event, io_status, probe_iosb, probe_write, read_unicode};
use super::{SysResult, arg, object};
use crate::io::{Completion, Irp};
use crate::mm::uaccess::{self, read, write};
use crate::npfs::{self, End, Outcome};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::sys::FSCTL_PIPE_PROCESSES;

type InterruptFrame = crate::arch::idt::InterruptFrame;

const OBJ_INHERIT: u64 = 2;
const FSCTL_PIPE_DISCONNECT: u32 = 0x0011_0004;
const FSCTL_PIPE_LISTEN: u32 = 0x0011_0008;
const FSCTL_PIPE_PEEK: u32 = 0x0011_400C;
const FSCTL_PIPE_TRANSCEIVE: u32 = 0x0011_C017;
const FSCTL_PIPE_WAIT: u32 = 0x0011_0018;
const FSCTL_IS_VOLUME_MOUNTED: u32 = 0x0009_0028;
const FSCTL_GET_COMPRESSION: u32 = 0x0009_003C;
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
const FILE_READ_DATA: u32 = 0x1;
const FILE_WRITE_DATA: u32 = 0x2;
/// Rights a pipe end opened for reading or writing gets.
const READ_RIGHTS: u32 = 0x0012_0089;
const WRITE_RIGHTS: u32 = 0x0012_0116;
/// FILE_SYNCHRONOUS_IO_ALERT | FILE_SYNCHRONOUS_IO_NONALERT.
const SYNCHRONOUS: u32 = 0x30;
/// Most bytes one write or transaction may hand a pipe at once.
const MAX_WRITE: usize = 64 << 20;

/// Puts `o` in the table and writes the handle to `out`.
fn give(p: &Arc<Process>, out: u64, o: Object, inherit: bool) -> Result<u64, NtStatus> {
    let h = insert_handle_with(p, o, inherit)?;
    if let Err(e) = write(out, h) {
        let o = p.handles.lock().remove(h);
        drop(o);
        return Err(e);
    }
    Ok(h)
}

/// OpCreatePipe(out read handle, out write handle, buffer size (0 =
/// default), attributes (OBJ_INHERIT applies to both handles)).
pub fn create_pipe(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (rp, wp, size, attrs) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 3)?);
    write::<u64>(rp, 0)?;
    write::<u64>(wp, 0)?;
    let inherit = attrs & OBJ_INHERIT != 0;
    let (r, w) = npfs::create_anonymous(size as usize, READ_RIGHTS, WRITE_RIGHTS);
    let hr = give(p, rp, Object::Pipe(r), inherit)?;
    if let Err(e) = give(p, wp, Object::Pipe(w), inherit) {
        let o = p.handles.lock().remove(hr);
        drop(o);
        let _ = write::<u64>(rp, 0);
        return Err(e);
    }
    Ok(SUCCESS)
}

/// NtCreateNamedPipeFile(out handle, access, object attributes,
/// IO_STATUS_BLOCK*, share, disposition, create options, pipe type, read
/// mode, completion mode, maximum instances, inbound quota, outbound
/// quota, default timeout*): a new instance of `\??\pipe\name`. The status
/// block's information is FILE_CREATED for a new pipe, FILE_OPENED for
/// another instance of an existing one.
pub fn create_named_pipe(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, access, oa, iosb, share) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as u32);
    let (disposition, options, kind, read_mode, completion) = (arg(f, 5)? as u32, arg(f, 6)? as u32, arg(f, 7)? as u32, arg(f, 8)? as u32, arg(f, 9)? as u32);
    let (max_instances, inbound, outbound, timeout_ptr) = (arg(f, 10)? as u32, arg(f, 11)? as u32, arg(f, 12)? as u32, arg(f, 13)?);
    write::<u64>(out, 0)?;
    probe_iosb(iosb)?;
    if read::<u32>(oa)? < 48 {
        return Err(INVALID_PARAMETER);
    }
    let inherit = read::<u32>(oa + 24)? & 2 != 0;
    let name_ptr = read::<u64>(oa + 16)?;
    if name_ptr == 0 {
        return Err(OBJECT_NAME_INVALID);
    }
    let name = read_unicode(name_ptr)?;
    let pipe = npfs::pipe_name(&name).ok_or(INVALID_PARAMETER)?;
    if pipe.is_empty() || kind > 1 || read_mode > 1 || completion > 1 || (kind == 0 && read_mode == 1) {
        return Err(INVALID_PARAMETER);
    }
    // FILE_CREATE or FILE_OPEN_IF: FILE_CREATE is FILE_FLAG_FIRST_PIPE_INSTANCE.
    let first_only = match disposition {
        2 => true,
        3 => false,
        _ => return Err(INVALID_PARAMETER),
    };
    let _ = share;
    // GENERIC_READ / FILE_READ_DATA and GENERIC_WRITE / FILE_WRITE_DATA
    // give the direction.
    let reads = access & (0x8000_0000 | FILE_READ_DATA) != 0;
    let writes = access & (0x4000_0000 | FILE_WRITE_DATA) != 0;
    let config = match (reads, writes) {
        (true, true) => npfs::DUPLEX,
        (true, false) => npfs::INBOUND,
        (false, true) => npfs::OUTBOUND,
        (false, false) => return Err(INVALID_PARAMETER),
    };
    let rights = (if reads { READ_RIGHTS } else { 0 }) | (if writes { WRITE_RIGHTS } else { 0 });
    let timeout = if timeout_ptr == 0 { -500_000 } else { read::<i64>(timeout_ptr)? };
    let (end, existed) = npfs::create_server(
        pipe,
        rights,
        options & SYNCHRONOUS != 0,
        kind == 1,
        read_mode == 1,
        completion == 1,
        config,
        max_instances,
        [inbound as usize, outbound as usize],
        timeout,
        first_only,
    )?;
    give(p, out, Object::Pipe(end), inherit)?;
    let _ = io_status(iosb, SUCCESS, if existed { 1 } else { 2 });
    Ok(SUCCESS)
}

/// NtCreateFile on `\??\pipe\name`: a client end of `name`, or the root of
/// the pipe file system (for FSCTL_PIPE_WAIT) when the name is empty.
pub fn open(name: &str, access: u32, options: u32) -> Result<Object, NtStatus> {
    if name.is_empty() {
        return Ok(Object::PipeRoot);
    }
    let reads = access & (0x8000_0000 | 0x1000_0000 | 0x0200_0000 | FILE_READ_DATA) != 0;
    let writes = access & (0x4000_0000 | 0x1000_0000 | 0x0200_0000 | FILE_WRITE_DATA | 0x4) != 0;
    let rights = (if reads { READ_RIGHTS } else { 0 }) | (if writes { WRITE_RIGHTS } else { 0 });
    let end = npfs::open_client(name, rights, options & SYNCHRONOUS != 0)?;
    Ok(Object::Pipe(end))
}

/// The status a call returns for a request that ended with `status`.
fn result(status: NtStatus) -> SysResult {
    if status < 0 { Err(status) } else { Ok(status) }
}

/// Ends a pipe call whose request `irp` came to `outcome`: data a read got
/// at once goes into the caller's buffer and the request completes; a
/// pending request is waited for on a synchronous handle.
fn finish(end: &End, irp: &Arc<Irp>, outcome: Result<Outcome, NtStatus>) -> SysResult {
    match outcome {
        Err(e) => {
            irp.discard();
            Err(e)
        }
        Ok(Outcome::Read(status, data)) => {
            if !data.is_empty() {
                if let Err(e) = uaccess::copy_to_user(irp.buffer, &data) {
                    irp.discard();
                    return Err(e);
                }
            }
            result(irp.complete_here(status, data.len() as u64))
        }
        Ok(Outcome::Wrote(status, n)) => result(irp.complete_here(status, n as u64)),
        // Failed after the request was taken: reported like a completion
        // that came later.
        Ok(Outcome::Failed(status)) => {
            irp.complete(status, &[], 0);
            if end.io.is_synchronous() { result(status) } else { Ok(PENDING) }
        }
        Ok(Outcome::Pending) => {
            // CancelIoEx may have come before the request was queued.
            irp.cancel_if_requested();
            if end.io.is_synchronous() {
                let (status, _) = irp.wait()?;
                result(status)
            } else {
                Ok(PENDING)
            }
        }
    }
}

/// Starts a request on `end`.
fn request(p: &Arc<Process>, end: &End, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> Result<Arc<Irp>, NtStatus> {
    let event = io_event(p, event)?;
    let c = Completion::start(&end.io, event, apc, apc_context, iosb)?;
    Irp::new(p, &end.io, c, buf, len)
}

/// NtReadFile on a pipe end.
#[allow(clippy::too_many_arguments)]
pub fn read_pipe(p: &Arc<Process>, end: &Arc<End>, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    if end.access & FILE_READ_DATA == 0 {
        return Err(ACCESS_DENIED);
    }
    probe_iosb(iosb)?;
    // The buffer must take the data before any is taken out of the pipe.
    probe_write(buf, len)?;
    let irp = request(p, end, event, apc, apc_context, iosb, buf, len)?;
    finish(end, &irp, end.read(&irp))
}

/// Copies `len` bytes of the caller's at `buf` (a write's data).
fn user_bytes(buf: u64, len: usize) -> Result<Vec<u8>, NtStatus> {
    if len > MAX_WRITE {
        return Err(INSUFFICIENT_RESOURCES);
    }
    if !uaccess::range_ok(buf, len as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let mut data = Vec::new();
    if data.try_reserve_exact(len).is_err() || !crate::mm::pmm::user_headroom(len.div_ceil(4096) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    data.resize(len, 0);
    uaccess::copy_from_user(&mut data, buf)?;
    Ok(data)
}

/// NtWriteFile on a pipe end.
#[allow(clippy::too_many_arguments)]
pub fn write_pipe(p: &Arc<Process>, end: &Arc<End>, event: u64, apc: u64, apc_context: u64, iosb: u64, buf: u64, len: usize) -> SysResult {
    if end.access & FILE_WRITE_DATA == 0 {
        return Err(ACCESS_DENIED);
    }
    probe_iosb(iosb)?;
    let data = user_bytes(buf, len)?;
    let irp = request(p, end, event, apc, apc_context, iosb, buf, len)?;
    finish(end, &irp, end.write(&irp, data))
}

/// NtFsControlFile(handle, event, APC routine, APC context,
/// IO_STATUS_BLOCK*, code, in, in length, out, out length): the named-pipe
/// control codes on pipe ends (FSCTL_PIPE_WAIT on the pipe file system's
/// root), and a few on files.
pub fn fs_control(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, apc_context, iosb, code) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)? as u32);
    let (inp, in_len, out, out_len) = (arg(f, 6)?, arg(f, 7)? as u32 as usize, arg(f, 8)?, arg(f, 9)? as u32 as usize);
    let end = match object(p, h)? {
        Object::Pipe(end) => end,
        Object::PipeRoot if code == FSCTL_PIPE_WAIT => {
            probe_iosb(iosb)?;
            return wait_pipe(inp, in_len, iosb);
        }
        // The access a control code asks for (bits 14-15: read, write) is
        // checked before the file system sees the request, as on Windows.
        Object::File(file) => {
            let access = file.access.load(core::sync::atomic::Ordering::Relaxed);
            let (read, write) = ((code >> 14) & 1 != 0, (code >> 14) & 2 != 0);
            if (read && access & FILE_READ_DATA == 0) || (write && access & FILE_WRITE_DATA == 0) {
                return Err(ACCESS_DENIED);
            }
            // No links, no compression; an open file's volume is mounted.
            let reply: &[u8] = match code {
                FSCTL_IS_VOLUME_MOUNTED => &[],
                FSCTL_GET_COMPRESSION => &[0; 2],
                FSCTL_GET_REPARSE_POINT => return Err(NOT_A_REPARSE_POINT),
                _ => return Err(INVALID_DEVICE_REQUEST),
            };
            if out_len < reply.len() {
                return Err(BUFFER_TOO_SMALL);
            }
            probe_iosb(iosb)?;
            let event = io_event(p, event)?;
            let done = Completion::start(&file.fio, event, apc, apc_context, iosb)?;
            uaccess::copy_to_user(out, reply)?;
            return Ok(done.finish(None, SUCCESS, reply.len() as u64, true));
        }
        _ => return Err(INVALID_DEVICE_REQUEST),
    };
    probe_iosb(iosb)?;
    match code {
        FSCTL_PIPE_PEEK => peek(p, &end, event, iosb, out, out_len),
        FSCTL_PIPE_LISTEN => {
            let irp = request(p, &end, event, apc, apc_context, iosb, 0, 0)?;
            finish(&end, &irp, end.listen(&irp))
        }
        FSCTL_PIPE_DISCONNECT => {
            let irp = request(p, &end, event, apc, apc_context, iosb, 0, 0)?;
            finish(&end, &irp, end.disconnect().map(|_| Outcome::Wrote(SUCCESS, 0)))
        }
        FSCTL_PIPE_TRANSCEIVE => {
            if end.access & (FILE_READ_DATA | FILE_WRITE_DATA) != FILE_READ_DATA | FILE_WRITE_DATA {
                return Err(ACCESS_DENIED);
            }
            let data = user_bytes(inp, in_len)?;
            probe_write(out, out_len)?;
            let irp = request(p, &end, event, apc, apc_context, iosb, out, out_len)?;
            finish(&end, &irp, end.transceive(&irp, data))
        }
        FSCTL_PIPE_PROCESSES => {
            if out_len < 16 {
                return Err(BUFFER_TOO_SMALL);
            }
            let (client, server) = end.processes();
            write::<u64>(out, client)?;
            write::<u64>(out + 8, server)?;
            Ok(SUCCESS)
        }
        FSCTL_PIPE_WAIT => Err(INVALID_PARAMETER),
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

/// FSCTL_PIPE_PEEK: FILE_PIPE_PEEK_BUFFER (state, bytes available,
/// messages, message length, then the data).
fn peek(p: &Arc<Process>, end: &Arc<End>, event: u64, iosb: u64, out: u64, out_len: usize) -> SysResult {
    if end.access & FILE_READ_DATA == 0 {
        return Err(ACCESS_DENIED);
    }
    const HEADER: usize = 16;
    if out_len < HEADER {
        return Err(BUFFER_TOO_SMALL);
    }
    let (state, available, messages, length, data) = end.peek(out_len - HEADER)?;
    let mut b = Vec::new();
    b.try_reserve_exact(HEADER + data.len()).map_err(|_| INSUFFICIENT_RESOURCES)?;
    b.extend_from_slice(&(state as u32).to_le_bytes());
    b.extend_from_slice(&(available as u32).to_le_bytes());
    b.extend_from_slice(&(messages as u32).to_le_bytes());
    b.extend_from_slice(&(length as u32).to_le_bytes());
    b.extend_from_slice(&data);
    uaccess::copy_to_user(out, &b)?;
    let whole = if end.instance.message_type { length } else { available };
    let status = if data.len() < whole { BUFFER_OVERFLOW } else { SUCCESS };
    let event = io_event(p, event)?;
    let c = Completion::start(&end.io, event, 0, 0, iosb)?;
    result(c.finish(None, status, b.len() as u64, true))
}

/// FSCTL_PIPE_WAIT: FILE_PIPE_WAIT_FOR_BUFFER (timeout, name length,
/// timeout given, name).
fn wait_pipe(inp: u64, in_len: usize, iosb: u64) -> SysResult {
    if in_len < 14 {
        return Err(INVALID_PARAMETER);
    }
    let (timeout, name_len, given) = (read::<i64>(inp)?, read::<u32>(inp + 8)? as usize, read::<u8>(inp + 12)? != 0);
    if name_len % 2 != 0 || 14 + name_len > in_len || name_len > 512 {
        return Err(INVALID_PARAMETER);
    }
    let mut raw = alloc::vec![0u8; name_len];
    uaccess::copy_from_user(&mut raw, inp + 14)?;
    let name: alloc::string::String =
        char::decode_utf16(raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]]))).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)).collect();
    npfs::wait_listening(&name, given.then_some(timeout))?;
    let _ = io_status(iosb, SUCCESS, 0);
    Ok(SUCCESS)
}

/// FilePipeInformation (23): read mode, completion mode.
pub fn pipe_information(end: &End) -> [u8; 8] {
    let mut b = [0u8; 8];
    b[..4].copy_from_slice(&u32::from(end.read_message.load(core::sync::atomic::Ordering::Relaxed)).to_le_bytes());
    b[4..].copy_from_slice(&u32::from(end.nonblocking.load(core::sync::atomic::Ordering::Relaxed)).to_le_bytes());
    b
}

/// FilePipeLocalInformation (24).
pub fn pipe_local_information(end: &End) -> [u8; 40] {
    let inst = &end.instance;
    let (config, max, current) = match &inst.pipe {
        Some(pipe) => (pipe.config, pipe.max_instances, pipe.current_instances()),
        // An anonymous pipe: one instance, data from client to server.
        None => (npfs::INBOUND, 1, 1),
    };
    let (inbound, outbound) = inst.quota();
    let (readable, room) = inst.quotas_for(end.server);
    let fields = [
        u32::from(inst.message_type),
        config,
        max,
        current,
        inbound as u32,
        readable as u32,
        outbound as u32,
        room as u32,
        end.state() as u32,
        u32::from(end.server),
    ];
    let mut b = [0u8; 40];
    for (i, v) in fields.iter().enumerate() {
        b[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    b
}

/// Sets FilePipeInformation: message read mode (only on a message pipe),
/// non-blocking completion mode.
pub fn set_pipe_information(end: &End, read_message: u32, nonblocking: u32) -> Result<(), NtStatus> {
    if read_message > 1 || nonblocking > 1 || (read_message == 1 && !end.instance.message_type) {
        return Err(INVALID_PARAMETER);
    }
    end.read_message.store(read_message == 1, core::sync::atomic::Ordering::Relaxed);
    end.nonblocking.store(nonblocking == 1, core::sync::atomic::Ordering::Relaxed);
    Ok(())
}
