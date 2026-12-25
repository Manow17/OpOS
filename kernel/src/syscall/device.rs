//! Device requests and volume information on handles:
//! `NtDeviceIoControlFile` (the console's, the audio devices', the
//! controllers' and the GPU's requests; sockets have their own) and
//! `NtQueryVolumeInformationFile`.

use super::file::{io_status, probe_iosb};
use super::{SysResult, arg, object};
use crate::mm::uaccess;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

/// Largest request or reply buffer a device request may use (a
/// console's screen buffer requests move up to 256 Ki cells).
const MAX_IO: usize = 1024 * 1024;

pub fn device_io_control(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, event, apc, iosb, code) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 4)?, arg(f, 5)? as u32);
    let (inp, in_len, out, out_len) = (arg(f, 6)?, arg(f, 7)? as u32 as usize, arg(f, 8)?, arg(f, 9)? as u32 as usize);
    if let Object::Socket(s) = object(p, h)? {
        return super::socket::control(p, &s, event, apc, arg(f, 3)?, iosb, code, inp, in_len, out, out_len);
    }
    // A socket's code on anything else (ws2_32's calls on a handle that is
    // not a socket: WSAENOTSOCK).
    if code >> 16 == opos_winabi::afd::DEVICE_TYPE {
        return Err(INVALID_DEVICE_REQUEST);
    }
    probe_iosb(iosb)?;
    if apc != 0 || event != 0 {
        return Err(NOT_SUPPORTED);
    }
    let o = object(p, h)?;
    // A file is no device: NTFS calls the code a wrong parameter.
    if let Object::File(file) = &o {
        let (read, write) = (code >> 14 & 1, code >> 15 & 1);
        let access = file.access.load(core::sync::atomic::Ordering::Relaxed);
        return Err(if (read | write << 1) & !access != 0 { ACCESS_DENIED } else { INVALID_PARAMETER });
    }
    if !matches!(o, Object::Console(_) | Object::Audio(_) | Object::Pads(_) | Object::Gpu(_)) {
        return Err(INVALID_DEVICE_REQUEST);
    }
    if in_len > MAX_IO || out_len > MAX_IO {
        return Err(INVALID_PARAMETER);
    }
    let mut data = Vec::new();
    data.try_reserve_exact(in_len).map_err(|_| INSUFFICIENT_RESOURCES)?;
    data.resize(in_len, 0);
    if in_len > 0 {
        uaccess::copy_from_user(&mut data, inp)?;
    }
    let mut reply = Vec::new();
    reply.try_reserve_exact(out_len).map_err(|_| INSUFFICIENT_RESOURCES)?;
    reply.resize(out_len, 0);
    let n = match &o {
        Object::Console(c) => crate::wincon::ioctl(c, p, code, &data, &mut reply)?,
        Object::Audio(a) => crate::audio::ioctl(a, p, code, &data, &mut reply)?,
        Object::Pads(d) => crate::pads::ioctl(d, code, &data, &mut reply)?,
        Object::Gpu(g) => crate::gpu::ioctl(g, p, code, &data, &mut reply)?,
        _ => return Err(INVALID_DEVICE_REQUEST),
    };
    if n > 0 {
        uaccess::copy_to_user(out, &reply[..n])?;
    }
    let _ = io_status(iosb, SUCCESS, n as u64);
    Ok(SUCCESS)
}

const FILE_DEVICE_DISK: u32 = 0x07;
const FILE_DEVICE_NULL: u32 = 0x15;
const FILE_DEVICE_NAMED_PIPE: u32 = 0x11;
const FILE_DEVICE_CONSOLE: u32 = 0x50;
const FILE_REMOVABLE_MEDIA: u32 = 0x1;

fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

pub fn query_volume_information(f: &crate::arch::idt::InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, iosb, out, len, class) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)? as u32);
    probe_iosb(iosb)?;
    let o = object(p, h)?;
    let reply: Vec<u8> = match (&o, class) {
        // FileFsDeviceInformation { DeviceType, Characteristics }.
        (_, 4) => {
            let device = match &o {
                Object::File(_) => FILE_DEVICE_DISK,
                Object::Console(_) => FILE_DEVICE_CONSOLE,
                Object::Null(_) => FILE_DEVICE_NULL,
                // Sockets are on a named-pipe-like device for GetFileType
                // (measured: FILE_TYPE_PIPE).
                Object::Pipe(_) | Object::PipeRoot | Object::Socket(_) => FILE_DEVICE_NAMED_PIPE,
                _ => return Err(OBJECT_TYPE_MISMATCH),
            };
            let mut b = vec![0u8; 8];
            put_u32(&mut b, 0, device);
            put_u32(&mut b, 4, if matches!(o, Object::File(_)) { 0 } else { FILE_REMOVABLE_MEDIA & 0 });
            b
        }
        (Object::File(file), 1 | 3 | 5 | 7 | 8) => {
            let v = &file.volume;
            let (total, free) = v.space();
            let unit: u64 = 4096;
            let sector = u64::from(v.sector_size.max(512));
            match class {
                // FileFsVolumeInformation.
                1 => {
                    let label = utf16(&v.label);
                    let mut b = vec![0u8; 18 + label.len()];
                    let guid = v.partition.0;
                    put_u32(&mut b, 8, u32::from_le_bytes([guid[0], guid[1], guid[2], guid[3]]));
                    put_u32(&mut b, 12, label.len() as u32);
                    b[18..].copy_from_slice(&label);
                    b
                }
                // FileFsSizeInformation.
                3 => {
                    let mut b = vec![0u8; 24];
                    put_u64(&mut b, 0, total / unit);
                    put_u64(&mut b, 8, free / unit);
                    put_u32(&mut b, 16, (unit / sector) as u32);
                    put_u32(&mut b, 20, sector as u32);
                    b
                }
                // FileFsAttributeInformation: case-preserving Unicode names.
                5 => {
                    let name = utf16(v.kind_name());
                    let mut b = vec![0u8; 12 + name.len()];
                    put_u32(&mut b, 0, 0x2 | 0x4);
                    put_u32(&mut b, 4, 255);
                    put_u32(&mut b, 8, name.len() as u32);
                    b[12..].copy_from_slice(&name);
                    b
                }
                // FileFsObjectIdInformation: the id, for which OpOS has the
                // partition's GUID, and 48 bytes that only NTFS uses.
                8 => {
                    let mut b = vec![0u8; 64];
                    b[..16].copy_from_slice(&v.partition.0);
                    b
                }
                // FileFsFullSizeInformation.
                _ => {
                    let mut b = vec![0u8; 32];
                    put_u64(&mut b, 0, total / unit);
                    put_u64(&mut b, 8, free / unit);
                    put_u64(&mut b, 16, free / unit);
                    put_u32(&mut b, 24, (unit / sector) as u32);
                    put_u32(&mut b, 28, sector as u32);
                    b
                }
            }
        }
        (Object::File(_), _) => return Err(INVALID_INFO_CLASS),
        (Object::Console(_) | Object::Null(_) | Object::Pipe(_) | Object::PipeRoot | Object::Socket(_), _) => return Err(INVALID_DEVICE_REQUEST),
        _ => return Err(OBJECT_TYPE_MISMATCH),
    };
    // A fixed part that does not fit is an error; a name that does not fit
    // is cut, with STATUS_BUFFER_OVERFLOW (as NT does).
    let fixed = match class {
        1 => 18,
        5 => 12,
        _ => reply.len(),
    };
    if len < fixed {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let n = reply.len().min(len);
    uaccess::copy_to_user(out, &reply[..n])?;
    let status = if n < reply.len() { BUFFER_OVERFLOW } else { SUCCESS };
    let _ = io_status(iosb, status, n as u64);
    Ok(status)
}
