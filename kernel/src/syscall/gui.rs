//! The desktop's system calls (numbers from `opos_winabi::gui::BASE`,
//! called through win32u.dll): the display device for now.

use super::sync::give;
use super::{SysResult, arg, object};
use crate::arch::idt::InterruptFrame;
use crate::gui::display::{self, DisplayHandle};
use crate::mm::uaccess::{self, write};
use crate::ntstatus::*;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use alloc::sync::Arc;
use opos_winabi::gui as abi;

/// STATUS_NO_SUCH_DEVICE.
const NO_SUCH_DEVICE: NtStatus = 0xC000_000Eu32 as NtStatus;

pub fn service(number: u32, f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    match number {
        abi::OP_OPEN_DISPLAY => open_display(f, p),
        abi::OP_QUERY_DISPLAY => query_display(f, p),
        abi::OP_WAIT_FOR_FRAME => wait_for_frame(f, p),
        abi::OP_PRESENT_DISPLAY => present_display(f, p),
        _ => Err(INVALID_SYSTEM_SERVICE),
    }
}

fn bytes_of<T: Copy>(v: &T) -> &[u8] {
    // SAFETY: the interface structures are repr(C) with no padding.
    unsafe { core::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) }
}

fn handle(p: &Arc<Process>, h: u64) -> Result<Arc<DisplayHandle>, NtStatus> {
    match object(p, h)? {
        Object::Display(d) => Ok(d),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

/// OpOpenDisplay(out handle*, flags, out info* or 0, info length).
fn open_display(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (out, flags, info, info_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize);
    if flags & !abi::ACQUIRE != 0 {
        return Err(INVALID_PARAMETER);
    }
    if info != 0 && info_len < size_of::<abi::DisplayInfo>() {
        return Err(BUFFER_TOO_SMALL);
    }
    write::<u64>(out, 0)?;
    let device = display::get().ok_or(NO_SUCH_DEVICE)?;
    let h = if flags & abi::ACQUIRE != 0 { device.acquire()? } else { device.open() };
    let owner = h.owner;
    give(p, out, Object::Display(Arc::new(h)), false)?;
    if info != 0 {
        uaccess::copy_to_user(info, bytes_of(&device.info(owner)))?;
    }
    Ok(SUCCESS)
}

/// OpQueryDisplay(handle, class, out, length, out length* or 0).
fn query_display(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, out, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    let d = handle(p, h)?;
    let (info, stats);
    let data: &[u8] = match class {
        abi::INFO => {
            info = d.device.info(d.owner);
            bytes_of(&info)
        }
        abi::STATS => {
            stats = d.device.stats();
            bytes_of(&stats)
        }
        _ => return Err(INVALID_INFO_CLASS),
    };
    if out_len != 0 {
        write::<u32>(out_len, data.len() as u32)?;
    }
    if len < data.len() {
        return Err(BUFFER_TOO_SMALL);
    }
    uaccess::copy_to_user(out, data)?;
    Ok(SUCCESS)
}

/// OpWaitForFrame(handle, after, out FrameInfo*, timeout* or 0).
fn wait_for_frame(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, after, out, timeout) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let d = handle(p, h)?;
    if !uaccess::range_ok(out, size_of::<abi::FrameInfo>() as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let deadline = if timeout != 0 { Some(super::deadline_of(uaccess::read::<i64>(timeout)?)) } else { None };
    match d.device.wait_frame(after, deadline, proc::current_killed) {
        Some(info) => {
            uaccess::copy_to_user(out, bytes_of(&info))?;
            Ok(SUCCESS)
        }
        None => Ok(TIMEOUT),
    }
}

/// OpPresentDisplay(handle, source, pitch, rects*, count, frame).
fn present_display(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, src, pitch, rects, count, frame) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as usize, arg(f, 5)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    if count > abi::MAX_PRESENT_RECTS {
        return Err(INVALID_PARAMETER);
    }
    let mut raw = [0u8; 16 * abi::MAX_PRESENT_RECTS];
    uaccess::copy_from_user(&mut raw[..16 * count], rects)?;
    let mut list = [[0i32; 4]; abi::MAX_PRESENT_RECTS];
    for (i, r) in list.iter_mut().enumerate().take(count) {
        for (k, v) in r.iter_mut().enumerate() {
            let at = 16 * i + 4 * k;
            *v = i32::from_le_bytes(raw[at..at + 4].try_into().unwrap());
        }
    }
    d.device.present_user(src, pitch, &list[..count], frame)?;
    Ok(SUCCESS)
}
