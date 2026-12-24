//! The desktop's system calls (numbers from `opos_winabi::gui::BASE`,
//! called through win32u.dll): the display device and the cursor here, the
//! window manager's in [`super::user`].

use super::sync::give;
use super::{SysResult, arg, object};
use crate::arch::idt::InterruptFrame;
use crate::gui::display::{self, CURSOR_SIZE, DisplayHandle, Image, Present};
use crate::mm::uaccess::{self, write};
use crate::ntstatus::*;
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use alloc::sync::Arc;
use opos_winabi::gui as abi;

#[inline(never)]
pub fn service(number: u32, f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let r = call(number, f, p);
    // Window surfaces that went under the window manager's lock (only
    // these calls free or replace surfaces; a thread's windows going
    // empties the list too). Here, not after every system call: the
    // check alone added 25-30 ns to a round trip under TCG.
    crate::gui::paint::unmap_retired();
    r
}

fn call(number: u32, f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    match number {
        abi::OP_OPEN_DISPLAY => open_display(f, p),
        abi::OP_QUERY_DISPLAY => query_display(f, p),
        abi::OP_WAIT_FOR_FRAME => wait_for_frame(f, p),
        abi::OP_PRESENT_DISPLAY => present_display(f, p),
        abi::OP_READ_CURSOR => read_cursor(f, p),
        abi::OP_READ_SCENE => read_scene(f, p),
        abi::OP_MAP_SURFACE => map_surface(f, p),
        abi::OP_WAIT_DESKTOP => wait_desktop(f, p),
        abi::OP_SET_CURSOR_PLANE => set_cursor_plane(f, p),
        abi::OP_PRESENT_MEMORY => present_memory(f, p),
        abi::OP_LIST_MODES => crate::gui::resize::list_modes(f, p),
        abi::OP_SET_MODE => crate::gui::resize::set_mode(f, p),
        n if n >= opos_winabi::user::REGISTER_CLASS => super::user::service(n, f, p),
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
    let data = h.info();
    give(p, out, Object::Display(Arc::new(h)), false)?;
    if info != 0 {
        uaccess::copy_to_user(info, bytes_of(&data))?;
    }
    Ok(SUCCESS)
}

/// OpQueryDisplay(handle, class, out, length, out length* or 0).
fn query_display(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, out, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    let d = handle(p, h)?;
    let (info, stats, plane);
    let data: &[u8] = match class {
        abi::INFO => {
            info = d.info();
            bytes_of(&info)
        }
        abi::STATS => {
            stats = d.device.stats();
            bytes_of(&stats)
        }
        abi::PLANE => {
            plane = d.device.plane_info();
            bytes_of(&plane)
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
    d.device.present_user(src, pitch, d.known(), &list[..count], frame)?;
    Ok(SUCCESS)
}

/// (Numbers only.)
impl uaccess::Pod for abi::PresentMemory {}

/// OpPresentMemory(handle, PresentMemory*).
fn present_memory(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, at) = (arg(f, 0)?, arg(f, 1)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    let (present, ready) = Present::asked(p, &uaccess::read::<abi::PresentMemory>(at)?, d.known())?;
    d.device.present_memory(present, ready, proc::current_killed)?;
    Ok(SUCCESS)
}

/// OpSetCursorPlane(handle, image* or 0, width, height, hot x, hot y).
fn set_cursor_plane(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, image, w, hgt, hx, hy) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 3)? as u32, arg(f, 4)? as u32, arg(f, 5)? as u32);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    if image == 0 {
        d.device.set_cursor_plane(None)?;
        return Ok(SUCCESS);
    }
    if w == 0 || hgt == 0 || w > CURSOR_SIZE || hgt > CURSOR_SIZE {
        return Err(INVALID_PARAMETER);
    }
    let mut raw = alloc::vec![0u8; (4 * w * hgt) as usize];
    uaccess::copy_from_user(&mut raw, image)?;
    let pixels: alloc::vec::Vec<u32> = raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    d.device.set_cursor_plane(Some(Image { pixels: &pixels, size: (w, hgt), hot: [hx, hy] }))?;
    Ok(SUCCESS)
}

/// OpReadCursor(handle, after, out CursorInfo*, timeout* or 0).
fn read_cursor(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use crate::gui::router;
    let (h, after, out, timeout) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    if !uaccess::range_ok(out, size_of::<abi::CursorInfo>() as u64) {
        return Err(ACCESS_VIOLATION);
    }
    let deadline = if timeout != 0 { Some(super::deadline_of(uaccess::read::<i64>(timeout)?)) } else { None };
    let moved = router::wait_cursor(after, deadline, proc::current_killed);
    if proc::current_killed() {
        return Err(THREAD_IS_TERMINATING);
    }
    uaccess::copy_to_user(out, bytes_of(&router::cursor()))?;
    Ok(if moved { SUCCESS } else { TIMEOUT })
}

/// OpWaitDesktop(handle, cursor serial, scene serial, timeout* or 0).
fn wait_desktop(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, cursor, scene, timeout) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    let deadline = if timeout != 0 { Some(super::deadline_of(uaccess::read::<i64>(timeout)?)) } else { None };
    let came = crate::gui::paint::wait_desktop(cursor, scene, deadline);
    if proc::current_killed() {
        return Err(THREAD_IS_TERMINATING);
    }
    Ok(if came { SUCCESS } else { TIMEOUT })
}

/// OpReadScene(handle, after, out header*, out entries*, capacity, timeout*).
fn read_scene(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use crate::gui::paint;
    let (h, after, out, entries, cap, timeout) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as usize, arg(f, 5)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    let deadline = if timeout != 0 { Some(super::deadline_of(uaccess::read::<i64>(timeout)?)) } else { None };
    let came = paint::wait_scene(after, deadline);
    if proc::current_killed() {
        return Err(THREAD_IS_TERMINATING);
    }
    let serial = paint::serial();
    // Too many windows for the buffer: the count, and the damage left for
    // the next call.
    let scene = crate::gui::wm::WM.lock().scene(cap);
    let list = match scene {
        Ok(list) => list,
        Err(n) => {
            uaccess::copy_to_user(out, bytes_of(&abi::SceneHeader { serial, count: n as u32, desktop: paint::desktop() }))?;
            return Err(BUFFER_TOO_SMALL);
        }
    };
    let header = abi::SceneHeader { serial, count: list.len() as u32, desktop: paint::desktop() };
    uaccess::copy_to_user(out, bytes_of(&header))?;
    for (i, e) in list.iter().enumerate() {
        uaccess::copy_to_user(entries + (i * size_of::<abi::SceneWindow>()) as u64, bytes_of(e))?;
    }
    Ok(if came { SUCCESS } else { TIMEOUT })
}

/// OpMapSurface(handle, hwnd, out SceneSurface*).
fn map_surface(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use crate::mm::aspace::prot;
    use crate::mm::section::View;
    let (h, hwnd, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let d = handle(p, h)?;
    if !d.owner {
        return Err(ACCESS_DENIED);
    }
    let (section, info) = {
        let m = crate::gui::wm::WM.lock();
        let w = m.window(hwnd)?;
        let s = w.surface.as_ref().ok_or(INVALID_PARAMETER)?;
        (s.section.clone(), abi::SceneSurface { base: 0, width: s.width, height: s.height, stride: 4 * s.width, generation: s.generation })
    };
    let pages = section.size.div_ceil(crate::mm::PAGE_SIZE);
    let base = p.aspace.map_view(Arc::new(View { section, first: 0, prot: prot::READONLY }), None, pages)?;
    let r = abi::SceneSurface { base, ..info };
    if let Err(e) = uaccess::copy_to_user(out, bytes_of(&r)) {
        drop(p.aspace.unmap_view(base));
        return Err(e);
    }
    Ok(SUCCESS)
}
