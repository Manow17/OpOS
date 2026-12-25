//! The window manager's system calls (`opos_winabi::user`, called through
//! win32u.dll's `NtUser*` stubs): user memory in and out, and the data of
//! messages that carry pointers, which is copied when the sender and the
//! receiving window are in different processes (marshaling).

use super::{SysResult, arg, deadline};
use crate::arch::idt::InterruptFrame;
use crate::gui::atom;
use crate::gui::queue::{self, Got, Sending, Sent, SentKind};
use crate::gui::wm::{self, Lookup, WM};
use crate::mm::uaccess::{copy_from_user, copy_to_user, read, write};
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::user as abi;

fn werr(e: u32) -> NtStatus {
    abi::win32_error(e)
}

/// Largest string (units) a window-manager call takes.
const MAX_TEXT: usize = 1 << 20;
/// Largest data a message carries between processes.
const MAX_DATA: usize = 16 << 20;
/// Largest reply data.
const MAX_REPLY: usize = MAX_DATA;

pub fn service(number: u32, f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    match number {
        abi::REGISTER_CLASS => register_class(f, p),
        abi::UNREGISTER_CLASS => unregister_class(f, p),
        abi::GET_CLASS_INFO => get_class_info(f, p),
        abi::CLASS_LONG => class_long(f, p),
        abi::GET_CLASS_NAME => get_class_name(f),
        abi::CREATE_WINDOW => create_window(f, p),
        abi::DESTROY_WINDOW => destroy_window(f),
        abi::QUERY_WINDOW => query_window(f),
        abi::WINDOW_LONG => window_long(f, p),
        abi::GET_WINDOW => get_window(f),
        abi::LIST_WINDOWS => list_windows(f),
        abi::FIND_WINDOW => find_window(f, p),
        abi::WINDOW_TEXT => window_text(f),
        abi::PROP => prop(f),
        abi::SET_WINDOW_POS => set_window_pos(f),
        abi::TIMER => timer(f),
        abi::POST_MESSAGE => post_message(f),
        abi::SEND_MESSAGE => send_message(f, p),
        abi::PEEK_MESSAGE => peek_message(f),
        abi::REPLY_MESSAGE => reply_message(f),
        abi::QUEUE_INFO => queue_info(f, p),
        abi::MSG_WAIT => msg_wait(f, p),
        abi::ATOM => atom_call(f),
        abi::SET_PARENT => set_parent(f),
        abi::SURFACE_DAMAGE => surface_damage(f, p),
        abi::GET_DC_INFO => get_dc_info(f, p),
        abi::UPDATE => update(f),
        abi::ACTIVATION => activation(f, p),
        abi::INPUT => input_call(f, p),
        abi::SEND_INPUT => send_input(f),
        abi::FRAME_STATE => frame_state(f, p),
        abi::SHELL => shell(f, p),
        abi::CLIPBOARD => clipboard(f, p),
        _ => Err(INVALID_SYSTEM_SERVICE),
    }
}

// ---------------------------------------------------------- helpers ----

fn read_struct<T: Copy + Default>(addr: u64) -> Result<T, NtStatus> {
    let mut v = core::mem::MaybeUninit::<T>::uninit();
    // SAFETY: the bytes of `v`, written before they are read.
    let bytes = unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<u8>(), size_of::<T>()) };
    copy_from_user(bytes, addr)?;
    // SAFETY: the interface structures are repr(C) plain data; every byte
    // pattern is a valid value, and all of them were copied.
    Ok(unsafe { v.assume_init() })
}

fn write_struct<T: Copy>(addr: u64, v: &T) -> Result<(), NtStatus> {
    // SAFETY: as above.
    let bytes = unsafe { core::slice::from_raw_parts((v as *const T).cast::<u8>(), size_of::<T>()) };
    copy_to_user(addr, bytes)
}

/// `len` UTF-16 units at `ptr`.
fn read_units(ptr: u64, len: usize) -> Result<Vec<u16>, NtStatus> {
    if len > MAX_TEXT {
        return Err(INVALID_PARAMETER);
    }
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| NO_MEMORY)?;
    v.resize(len, 0);
    // SAFETY: u16s viewed as bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<u8>(), len * 2) };
    copy_from_user(bytes, ptr)?;
    Ok(v)
}

fn write_units(ptr: u64, units: &[u16]) -> Result<(), NtStatus> {
    // SAFETY: u16s viewed as bytes.
    let bytes = unsafe { core::slice::from_raw_parts(units.as_ptr().cast::<u8>(), units.len() * 2) };
    copy_to_user(ptr, bytes)
}

fn put(out: u64, v: u64) -> Result<(), NtStatus> {
    if out != 0 { write::<u64>(out, v) } else { Ok(()) }
}

/// A name argument: an atom (pointer below 0x10000) or a string.
enum Name {
    Atom(u16),
    Text(Vec<u16>),
}

fn read_name(ptr: u64, len: u64) -> Result<Name, NtStatus> {
    if ptr < 0x10000 {
        return Ok(Name::Atom(ptr as u16));
    }
    Ok(Name::Text(read_units(ptr, len as u32 as usize)?))
}

fn lookup<'a>(n: &'a Name, instance: u64, pid: u64) -> Lookup<'a> {
    match n {
        Name::Atom(a) => Lookup { name: None, atom: *a, instance, pid },
        Name::Text(t) => Lookup { name: Some(t), atom: 0, instance, pid },
    }
}

fn exe_base(p: &Arc<Process>) -> u64 {
    p.image.base
}

fn tid() -> u64 {
    crate::sched::current().id
}

// ---------------------------------------------------------- classes ----

fn register_class(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (info_ptr, name, len, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let mut info: abi::ClassInfo = read_struct(info_ptr)?;
    if name < 0x10000 {
        return Err(werr(wm::ERROR_INVALID_PARAMETER));
    }
    let name = read_units(name, len as u32 as usize)?;
    if info.instance == 0 && info.flags & abi::SYSTEM_CLASS == 0 {
        info.instance = exe_base(p);
    }
    let a = WM.lock().register_class(p.pid, &info, &name)?;
    put(out, u64::from(a))?;
    Ok(SUCCESS)
}

fn unregister_class(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (name, len, mut instance) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let n = read_name(name, len)?;
    if instance == 0 {
        instance = exe_base(p);
    }
    WM.lock().unregister_class(&lookup(&n, instance, p.pid))?;
    Ok(SUCCESS)
}

fn get_class_info(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (name, len, instance, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?);
    let n = read_name(name, len)?;
    let info = WM.lock().class_info(&lookup(&n, instance, p.pid))?;
    write_struct(out, &info)?;
    Ok(SUCCESS)
}

/// Splits `*_LONG` flags: (set, size, ansi).
fn long_flags(flags: u32) -> Result<(bool, u32, bool), NtStatus> {
    let size = flags & 0xFF;
    if !matches!(size, 2 | 4 | 8) {
        return Err(INVALID_PARAMETER);
    }
    Ok((flags & abi::LONG_SET != 0, size, flags & abi::LONG_ANSI != 0))
}

/// Keeps the low `size` bytes of `v`, sign-extended from 32 bits (what
/// GetWindowLong returns of a 64-bit field).
fn narrow(v: u64, size: u32) -> u64 {
    match size {
        2 => v & 0xFFFF,
        4 => v as u32 as i32 as i64 as u64,
        _ => v,
    }
}

fn class_long(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, index, value, flags, out) = (arg(f, 0)?, arg(f, 1)? as i32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let (set, size, ansi) = long_flags(flags)?;
    if index < 0 && size == 2 && index != -32 {
        return Err(werr(wm::ERROR_INVALID_INDEX));
    }
    if index < 0 && size == 4 && matches!(index, -8 | -10 | -12 | -14 | -16 | -24 | -34) {
        return Err(werr(wm::ERROR_INVALID_INDEX));
    }
    let (old, unicode) = {
        let mut m = WM.lock();
        if set && m.window(h)?.pid != p.pid {
            return Err(werr(wm::ERROR_ACCESS_DENIED));
        }
        m.class_long(h, index, value, set, size, ansi)?
    };
    if out != 0 {
        write_struct(out, &[narrow(old, if index < 0 { size } else { 8 }), u64::from(unicode)])?;
    }
    Ok(SUCCESS)
}

fn get_class_name(f: &InterruptFrame) -> SysResult {
    let (h, buf, cap, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32 as usize, arg(f, 3)?);
    let name = WM.lock().class_name(h)?.to_vec();
    let n = name.len().min(cap);
    write_units(buf, &name[..n])?;
    put(out, name.len() as u64)?;
    Ok(SUCCESS)
}

// ---------------------------------------------------------- windows ----

fn create_window(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let ptr = arg(f, 0)?;
    let mut c: abi::CreateParams = read_struct(ptr)?;
    let n = read_name(c.class, u64::from(c.class_len))?;
    let q = queue::current()?;
    let instance = if c.instance == 0 { exe_base(p) } else { c.instance };
    WM.lock().create(&mut c, &lookup(&n, instance, p.pid), &q)?;
    if let Err(e) = write_struct(ptr, &c) {
        let gone = WM.lock().free(c.hwnd as u32);
        for (q, h) in &gone {
            queue::forget_window(q, *h);
        }
        return Err(e);
    }
    Ok(SUCCESS)
}

fn write_list(buf: u64, cap: usize, list: &[u32], out: u64) -> Result<(), NtStatus> {
    let n = list.len().min(cap);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(n * 8).map_err(|_| NO_MEMORY)?;
    for &h in &list[..n] {
        bytes.extend_from_slice(&u64::from(h).to_le_bytes());
    }
    copy_to_user(buf, &bytes)?;
    put(out, list.len() as u64)
}

fn destroy_window(f: &InterruptFrame) -> SysResult {
    let (h, stage, buf, cap, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    let me = tid();
    match stage {
        abi::DESTROY_BEGIN => {
            let list = {
                let mut m = WM.lock();
                let w = m.window_mut(h)?;
                if w.tid != me {
                    return Err(werr(wm::ERROR_ACCESS_DENIED));
                }
                if w.flags & abi::DESTROYING != 0 {
                    return Ok(1);
                }
                w.flags |= abi::DESTROYING;
                let hwnd = w.hwnd;
                m.owned(hwnd, me)
            };
            write_list(buf, cap, &list, out)?;
        }
        abi::DESTROY_TREE | abi::DESTROY_TREE_POST => {
            let list = {
                let m = WM.lock();
                let w = m.window(h)?;
                if stage == abi::DESTROY_TREE { m.tree(w.hwnd) } else { m.tree_post(w.hwnd) }
            };
            write_list(buf, cap, &list, out)?;
        }
        abi::DESTROY_FREE => {
            let gone = {
                let mut m = WM.lock();
                // Only the window's own thread frees it (user32 does at the
                // end of DestroyWindow, or when creating it failed): no
                // other thread or process may take its windows away.
                let w = m.window(h)?;
                if w.tid != me {
                    return Err(werr(wm::ERROR_ACCESS_DENIED));
                }
                let hwnd = w.hwnd;
                m.free(hwnd)
            };
            for (q, x) in &gone {
                queue::forget_window(q, *x);
            }
        }
        _ => return Err(INVALID_PARAMETER),
    }
    Ok(SUCCESS)
}

fn query_window(f: &InterruptFrame) -> SysResult {
    let (h, out, len) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32 as usize);
    if len < size_of::<abi::WindowInfo>() {
        return Err(BUFFER_TOO_SMALL);
    }
    let info = {
        let m = WM.lock();
        if wm::Wm::is_root(h) {
            // The message-only windows' parent is 100 by 100 pixels, as on
            // Windows (its size shows in their WM_GETMINMAXINFO).
            let (sw, sh) = if h as u32 == wm::MESSAGE_ROOT { (100, 100) } else { wm::screen() };
            let flags = if h as u32 == wm::MESSAGE_ROOT { abi::MESSAGE_ONLY } else { 0 };
            abi::WindowInfo {
                hwnd: h as u32 as u64,
                style: 0x9600_0000, // WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN
                flags,
                window: [0, 0, sw, sh],
                client: [0, 0, sw, sh],
                ..Default::default()
            }
        } else {
            let w = m.window(h)?;
            let (wr, cr) = m.screen_rects(w);
            let origin = m.origin(w.parent);
            let msg_only = m.root(w.hwnd) != 0 && m.get(u64::from(m.root(w.hwnd))).is_some_and(|r| r.parent == wm::MESSAGE_ROOT);
            abi::WindowInfo {
                hwnd: u64::from(w.hwnd),
                wndproc: w.wndproc,
                thread: w.tid as u32,
                process: w.pid as u32,
                style: w.style,
                ex_style: w.ex_style,
                flags: w.flags | if w.unicode { abi::UNICODE } else { 0 } | if msg_only { abi::MESSAGE_ONLY } else { 0 },
                atom: u32::from(m.class(w.class).atom),
                parent: if w.parent == wm::DESKTOP { 0 } else { u64::from(w.parent) },
                owner: u64::from(w.owner),
                instance: w.instance,
                id: w.id,
                user_data: w.user_data,
                window: wr,
                client: cr,
                origin: [origin.0, origin.1],
                wnd_extra: w.extra.len() as u32,
                reserved: 0,
            }
        }
    };
    write_struct(out, &info)?;
    Ok(SUCCESS)
}

/// A dialog's procedure among its window bytes (64-bit).
const DWLP_DLGPROC: i32 = 8;

fn window_long(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, index, value, flags, out) = (arg(f, 0)?, arg(f, 1)? as i32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let (set, size, ansi) = long_flags(flags)?;
    let r = {
        let mut m = WM.lock();
        let w = m.window(h)?;
        let same = w.pid == p.pid;
        let child = w.style & (wm::WS_CHILD | wm::WS_POPUP) == wm::WS_CHILD;
        // A dialog's procedure (DWLP_DLGPROC) is neither read nor set from
        // another process (measured: 0 with ERROR_ACCESS_DENIED both ways;
        // its DWLP_USER may be).
        if index == DWLP_DLGPROC && !same && m.class(w.class).name.iter().copied().eq("#32770".encode_utf16()) {
            return Err(werr(wm::ERROR_ACCESS_DENIED));
        }
        if index == abi::INDEX_FLAGS {
            let w = m.window_mut(h)?;
            let old = w.flags;
            if set {
                w.flags = (w.flags & !abi::NEED_SIZE) | (value as u32 & abi::NEED_SIZE);
            }
            drop(m);
            if out != 0 {
                write_struct(out, &[u64::from(old), 0])?;
            }
            return Ok(SUCCESS);
        }
        // The pointer-sized fields cannot be read as 32-bit values.
        if index < 0 && (size == 2 || (size == 4 && matches!(index, wm::GWLP_WNDPROC | wm::GWLP_HINSTANCE | wm::GWLP_HWNDPARENT))) {
            return Err(werr(wm::ERROR_INVALID_INDEX));
        }
        if index >= 0 {
            let at = index as usize;
            let n = size as usize;
            if at + n > w.extra.len() {
                return Err(werr(wm::ERROR_INVALID_INDEX));
            }
            let w = m.window_mut(h)?;
            let mut old = [0u8; 8];
            old[..n].copy_from_slice(&w.extra[at..at + n]);
            if set {
                w.extra[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
            }
            (u64::from_le_bytes(old), false)
        } else {
            match index {
                wm::GWLP_WNDPROC => {
                    if set && !same {
                        return Err(werr(wm::ERROR_ACCESS_DENIED));
                    }
                    let w = m.window_mut(h)?;
                    let old = (w.wndproc, w.unicode);
                    if set {
                        w.wndproc = value;
                        w.unicode = !ansi;
                    }
                    old
                }
                wm::GWLP_HINSTANCE => {
                    let w = m.window_mut(h)?;
                    let old = w.instance;
                    if set {
                        w.instance = value;
                    }
                    (old, false)
                }
                wm::GWLP_HWNDPARENT => {
                    // GWLP_HWNDPARENT: the parent of a child, else the owner
                    // (message-only windows: their parent).
                    let old = if child {
                        u64::from(w.parent)
                    } else if w.parent != wm::DESKTOP {
                        u64::from(w.parent)
                    } else {
                        u64::from(w.owner)
                    };
                    if set && !child {
                        // The window given becomes the owner (CreateWindowEx
                        // takes its top-level window instead).
                        let owner = if value == 0 || wm::Wm::is_root(value) { 0 } else { m.window(value)?.hwnd };
                        // An owner chain that comes back to the window
                        // would be a loop: Windows refuses it (error 87).
                        let me = m.window(h)?.hwnd;
                        let mut o = owner;
                        for _ in 0..=u16::MAX {
                            if o == 0 {
                                break;
                            }
                            if o == me {
                                return Err(werr(87));
                            }
                            o = m.get(u64::from(o)).map_or(0, |x| x.owner);
                        }
                        m.window_mut(h)?.owner = owner;
                    }
                    (old, false)
                }
                wm::GWLP_MENU => {
                    // A top-level window's menu, kept where a child keeps
                    // its id (SetMenu; GetMenu reads it as GWLP_ID).
                    if child {
                        return Err(werr(1436)); // ERROR_CHILD_WINDOW_MENU
                    }
                    let w = m.window_mut(h)?;
                    let old = w.id;
                    if set {
                        w.id = value;
                    }
                    (old, false)
                }
                wm::GWLP_ID => {
                    // Only a child has an id; setting a popup's (its menu)
                    // fails with ERROR_INVALID_MENU_HANDLE.
                    if set && !child {
                        return Err(werr(1401));
                    }
                    let w = m.window_mut(h)?;
                    let old = w.id;
                    if set {
                        w.id = value;
                    }
                    (old, false)
                }
                wm::GWL_STYLE => {
                    let w = m.window_mut(h)?;
                    let old = u64::from(w.style);
                    let hwnd = w.hwnd;
                    if set {
                        let mut s = value as u32;
                        if w.parent == wm::DESKTOP || w.parent == wm::MESSAGE_ROOT {
                            s |= wm::WS_CLIPSIBLINGS;
                        }
                        w.style = s;
                        w.ex_style = wm::window_edge(s, w.ex_style);
                        if (old as u32 ^ s) & wm::WS_VISIBLE != 0 {
                            m.sync(hwnd);
                        }
                        if (old as u32 ^ s) & wm::WS_MINIMIZE != 0 {
                            m.redraw(hwnd);
                        }
                        // The frame the compositor draws follows the style.
                        crate::gui::paint::changed();
                    }
                    (old, false)
                }
                wm::GWL_EXSTYLE => {
                    let w = m.window_mut(h)?;
                    let old = u64::from(w.ex_style);
                    if set {
                        w.ex_style = wm::window_edge(w.style, value as u32);
                    }
                    (old, false)
                }
                wm::GWLP_USERDATA => {
                    let w = m.window_mut(h)?;
                    let old = w.user_data;
                    if set {
                        w.user_data = value;
                    }
                    (old, false)
                }
                _ => return Err(werr(wm::ERROR_INVALID_INDEX)),
            }
        }
    };
    let v = if index < 0 { narrow(r.0, size) } else { r.0 };
    if out != 0 {
        write_struct(out, &[v, u64::from(r.1)])?;
    }
    Ok(SUCCESS)
}

fn get_window(f: &InterruptFrame) -> SysResult {
    let (h, cmd, a, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?);
    let r = WM.lock().relation(h, cmd, a)?;
    put(out, r)?;
    Ok(SUCCESS)
}

fn list_windows(f: &InterruptFrame) -> SysResult {
    let (parent, thread, flags, buf, cap, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as u32, arg(f, 3)?, arg(f, 4)? as u32 as usize, arg(f, 5)?);
    let list = WM.lock().list(parent, thread, flags & abi::LIST_RECURSIVE != 0)?;
    write_list(buf, cap, &list, out)?;
    Ok(SUCCESS)
}

fn find_window(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (parent, after, class, class_len, title, title_len, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)? as u32, arg(f, 6)?);
    let class_name = if class == 0 { None } else { Some(read_name(class, class_len)?) };
    let title_given = title != 0 || title_len & abi::TITLE_GIVEN != 0;
    let title_text = if title != 0 { read_units(title, (title_len & !abi::TITLE_GIVEN) as usize)? } else { Vec::new() };
    let r = {
        let m = WM.lock();
        let class = class_name.as_ref().map(|n| match n {
            Name::Atom(a) => Some(*a),
            Name::Text(t) => m.user_atoms.find(t),
        });
        m.find(parent, after, class, title_given.then_some(&title_text[..]), p.pid)?
    };
    put(out, u64::from(r))?;
    Ok(SUCCESS)
}

/// NtUserFrameState(hwnd, mask, value, out old*).
fn frame_state(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, mask, value, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)? as u32, arg(f, 3)?);
    let (old, new) = {
        let mut m = WM.lock();
        let w = m.window_mut(h)?;
        if w.pid != p.pid {
            return Err(ACCESS_DENIED);
        }
        let old = w.frame;
        w.frame = (old & !mask) | (value & mask);
        (old, w.frame)
    };
    if old != new {
        crate::gui::paint::changed();
    }
    if out != 0 {
        put(out, u64::from(old))?;
    }
    Ok(SUCCESS)
}

fn window_text(f: &InterruptFrame) -> SysResult {
    let (h, op, buf, len, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?);
    if op & abi::TEXT_SET != 0 {
        let text = if buf == 0 { Vec::new() } else { read_units(buf, len)? };
        {
            let mut m = WM.lock();
            let w = m.window_mut(h)?;
            w.text = text;
            w.text_serial = w.text_serial.wrapping_add(1);
            let hwnd = w.hwnd;
            m.redraw(hwnd);
        }
        // A caption shows it.
        crate::gui::paint::changed();
        return Ok(SUCCESS);
    }
    let text = WM.lock().window(h)?.text.clone();
    let n = text.len().min(len);
    if n > 0 {
        write_units(buf, &text[..n])?;
    }
    put(out, text.len() as u64)?;
    Ok(SUCCESS)
}

fn prop(f: &InterruptFrame) -> SysResult {
    let (h, op, key, data, cap, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)? as u16, arg(f, 3)?, arg(f, 4)? as u32 as usize, arg(f, 5)?);
    match op & 0xFF {
        abi::PROP_SET => WM.lock().set_prop(h, key, data, op & abi::PROP_OWNED != 0)?,
        abi::PROP_GET => {
            let v = WM.lock().get_prop(h, key)?;
            put(out, v)?;
        }
        abi::PROP_REMOVE => {
            let v = WM.lock().remove_prop(h, key)?;
            put(out, v)?;
        }
        abi::PROP_LIST => {
            let list: Vec<(u16, u64, bool)> = WM.lock().window(h)?.props.clone();
            let n = list.len().min(cap);
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(n * 16).map_err(|_| NO_MEMORY)?;
            for &(k, d, _) in &list[..n] {
                bytes.extend_from_slice(&u64::from(k).to_le_bytes());
                bytes.extend_from_slice(&d.to_le_bytes());
            }
            copy_to_user(data, &bytes)?;
            put(out, list.len() as u64)?;
        }
        _ => return Err(INVALID_PARAMETER),
    }
    Ok(SUCCESS)
}

const SWP_NOSIZE: u32 = 1;
const SWP_NOMOVE: u32 = 2;
const SWP_NOZORDER: u32 = 4;

fn set_window_pos(f: &InterruptFrame) -> SysResult {
    let (h, wr, cr, after, flags) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as u32);
    let rect = |ptr: u64| -> Result<Option<wm::Rect>, NtStatus> { if ptr == 0 { Ok(None) } else { Ok(Some(read_struct::<[i32; 4]>(ptr)?)) } };
    let (w, c) = (rect(wr)?, rect(cr)?);
    let moved = flags & (SWP_NOSIZE | SWP_NOMOVE) != (SWP_NOSIZE | SWP_NOMOVE);
    let z = if flags & SWP_NOZORDER != 0 { None } else { Some(after) };
    let mut m = WM.lock();
    m.set_pos(h, if moved { w } else { None }, if moved { c } else { None }, z)?;
    let hwnd = m.window(h)?.hwnd;
    m.sync(hwnd);
    Ok(SUCCESS)
}

fn set_parent(f: &InterruptFrame) -> SysResult {
    let (h, parent, out) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)?);
    let old = {
        let mut m = WM.lock();
        let old = m.set_parent(h, parent)?;
        let hwnd = m.window(h)?.hwnd;
        m.sync(hwnd);
        old
    };
    put(out, u64::from(old))?;
    Ok(SUCCESS)
}

// ---------------------------------------------- surfaces and painting ----

/// NtUserSurfaceDamage(hwnd, rects*, count).
fn surface_damage(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, rects, n) = (arg(f, 0)?, arg(f, 1)?, arg(f, 2)? as usize);
    if n > abi::MAX_DAMAGE {
        return Err(INVALID_PARAMETER);
    }
    let mut v = alloc::vec![[0i32; 4]; n];
    for (i, r) in v.iter_mut().enumerate() {
        *r = read_struct(rects + 16 * i as u64)?;
    }
    crate::gui::paint::damage(h, p.pid, &v)?;
    Ok(SUCCESS)
}

/// NtUserGetDCInfo(hwnd, flags, in/out DcInfo*, rects*, capacity).
fn get_dc_info(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use opos_gdi::{Rect as R, Rgn};
    let (h, flags, out, rects, cap) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as usize);
    let mut info: abi::DcInfo = read_struct(out)?;
    let limit = if flags & abi::DCX_INTERSECTRGN != 0 {
        let n = (info.count as usize).min(cap).min(4096);
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let r: [i32; 4] = read_struct(rects + 16 * i as u64)?;
            v.push(R::new(r[0], r[1], r[2], r[3]).ordered());
        }
        Some(Rgn::from_rects(&v))
    } else {
        None
    };
    let vis = {
        let mut m = WM.lock();
        let w = m.window(h)?;
        let hwnd = w.hwnd;
        let top = m.top_of(hwnd);
        let (win, client) = m.screen_rects(m.window(u64::from(hwnd))?);
        let target = if flags & abi::DCX_WINDOW != 0 { win } else { client };
        // The top-level window's surface (made now if it is visible and
        // has none yet).
        if m.window(u64::from(top))?.surface.is_none() && m.visible(top) {
            m.sync(top);
        }
        let tw = m.window(u64::from(top))?;
        let (twin, _) = m.screen_rects(tw);
        info = abi::DcInfo { top: u64::from(top), screen_x: target[0], screen_y: target[1], org_x: target[0] - twin[0], org_y: target[1] - twin[1], count: 0, ..Default::default() };
        let mine = tw.pid == p.pid;
        match tw.surface.as_ref() {
            Some(s) if mine && s.base != 0 => {
                info.bits = s.base;
                info.width = s.width;
                info.height = s.height;
                info.stride = 4 * s.width;
            }
            _ => {}
        }
        if info.bits == 0 {
            Rgn::empty()
        } else {
            let mut v = m.visible_region(hwnd, flags);
            v.offset(-target[0], -target[1]);
            // Never outside the surface.
            v = v.clip_rect(&R::new(-info.org_x, -info.org_y, info.width - info.org_x, info.height - info.org_y));
            match &limit {
                Some(l) => Rgn::combine(&v, l, opos_gdi::region::Op::And),
                None => v,
            }
        }
    };
    info.count = vis.count() as u32;
    write_struct(out, &info)?;
    if vis.count() > cap {
        return Err(BUFFER_TOO_SMALL);
    }
    for (i, r) in vis.rects().enumerate() {
        write_struct(rects + 16 * i as u64, &[r.left, r.top, r.right, r.bottom])?;
    }
    Ok(SUCCESS)
}

/// NtUserUpdate(hwnd, op, rects*, count, flags, out UpdateInfo*).
fn update(f: &InterruptFrame) -> SysResult {
    use opos_gdi::{Rect as R, Rgn};
    let (h, op, rects, count, flags, out) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as usize, arg(f, 4)? as u32, arg(f, 5)?);
    let read_area = || -> Result<Option<Rgn>, NtStatus> {
        if rects == 0 {
            return Ok(None);
        }
        let n = count.min(4096);
        let mut v = Vec::with_capacity(n);
        for i in 0..n {
            let r: [i32; 4] = read_struct(rects + 16 * i as u64)?;
            v.push(R::new(r[0], r[1], r[2], r[3]).ordered());
        }
        Ok(Some(Rgn::from_rects(&v)))
    };
    match op {
        abi::UPD_INVALIDATE => {
            let area = read_area()?;
            let mut m = WM.lock();
            let hwnd = m.window(h)?.hwnd;
            m.invalidate(hwnd, area, flags);
        }
        abi::UPD_VALIDATE => {
            let area = read_area()?;
            let mut m = WM.lock();
            let hwnd = m.window(h)?.hwnd;
            m.validate(hwnd, area, flags);
        }
        abi::UPD_GET | abi::UPD_BEGIN | abi::UPD_TAKE_NC => {
            let (info, list) = {
                let mut m = WM.lock();
                let w = m.window(h)?;
                let hwnd = w.hwnd;
                let mut fl = w.paint;
                if !w.update.is_empty() {
                    fl |= abi::UPDATE_REGION;
                }
                let b = w.update.bounds();
                let list: Vec<R> = if op == abi::UPD_TAKE_NC { Vec::new() } else { w.update.rects().collect() };
                let info = abi::UpdateInfo { bounds: [b.left, b.top, b.right, b.bottom], count: list.len() as u32, flags: fl };
                // BEGIN takes the region: only when all of it fits.
                if op == abi::UPD_BEGIN && list.len() > count {
                    drop(m);
                    if out != 0 {
                        write_struct(out, &info)?;
                    }
                    return Err(BUFFER_TOO_SMALL);
                }
                match op {
                    abi::UPD_BEGIN => m.paint_state(hwnd, |w| {
                        w.update = Rgn::empty();
                        w.paint &= !(abi::UPDATE_ERASE | abi::UPDATE_INTERNAL | abi::UPDATE_FRAME | abi::UPDATE_WHOLE);
                    }),
                    abi::UPD_TAKE_NC => m.paint_state(hwnd, |w| w.paint &= !(abi::UPDATE_ERASE | abi::UPDATE_FRAME)),
                    _ => {}
                }
                (info, list)
            };
            if out != 0 {
                write_struct(out, &info)?;
            }
            if rects != 0 {
                for (i, r) in list.iter().take(count).enumerate() {
                    write_struct(rects + 16 * i as u64, &[r.left, r.top, r.right, r.bottom])?;
                }
            }
        }
        abi::UPD_PENDING => {
            let list: Vec<u64> = {
                let m = WM.lock();
                let w = m.window(h)?;
                m.tree(w.hwnd)
                    .into_iter()
                    .filter(|&x| m.get(u64::from(x)).is_some_and(|w| crate::gui::paint::needs_paint(w) || w.paint & (abi::UPDATE_ERASE | abi::UPDATE_FRAME) != 0))
                    .map(u64::from)
                    .collect()
            };
            for (i, x) in list.iter().take(count).enumerate() {
                write_struct(rects + 8 * i as u64, x)?;
            }
            if out != 0 {
                write_struct(out, &abi::UpdateInfo { bounds: [0; 4], count: list.len() as u32, flags: 0 })?;
            }
        }
        _ => return Err(INVALID_PARAMETER),
    }
    Ok(SUCCESS)
}

/// NtUserActivation(op, hwnd, out*).
fn activation(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (op, h, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?);
    let me = tid();
    // A program started by a console program whose Terminal is in front
    // (`notepad` typed in the Terminal) counts as started by the foreground
    // process, as conhost hands the foreground to the processes of the
    // console in front.
    let starter_console = if op == abi::ACT_SET_ACTIVE && p.parent != 0 {
        crate::proc::find(p.parent).map_or(0, |q| crate::wincon::window_of(&q))
    } else {
        0
    };
    let v: u64 = {
        let mut m = WM.lock();
        let target = if h == 0 { 0 } else { m.window(h)?.hwnd };
        let fg_before = m.foreground;
        let v = match op {
            abi::ACT_GET_ACTIVE => u64::from(m.thread_ui(me).active),
            abi::ACT_GET_FOCUS => u64::from(m.thread_ui(me).focus),
            abi::ACT_GET_FOREGROUND => u64::from(m.foreground),
            abi::ACT_FOREGROUND_THREAD => m.fg_thread,
            abi::ACT_SET_ACTIVE => {
                let old = m.thread_ui(me).active;
                m.set_thread_ui(me, |t| t.active = target);
                // The foreground follows if this thread has it, nobody
                // has, this thread got the last input, or the foreground
                // process started this one (Windows's rules for
                // SetForegroundWindow: the desktop shell opens its
                // launcher after the Win key this way, and a program
                // another starts, as the File Manager starts the Image
                // Viewer, or a console program in the Terminal starts
                // Notepad, comes to the front).
                let was = m.fg_thread;
                let fg_pid = if m.foreground == 0 { None } else { m.window(u64::from(m.foreground)).ok().map(|w| w.pid) };
                let started_by_fg = target != 0
                    && p.parent != 0
                    && (fg_pid == Some(p.parent) || (starter_console != 0 && starter_console == u64::from(m.foreground)));
                if was == me || was == 0 || (target != 0 && m.input_thread == me) || started_by_fg {
                    if was != 0 && was != me {
                        event(was, abi::EV_DEACTIVATE, 0, me);
                    }
                    m.foreground = target;
                    crate::gui::router::set_front(&mut m, if target == 0 { 0 } else { me });
                }
                crate::gui::paint::changed();
                u64::from(old)
            }
            abi::ACT_SET_FOCUS => {
                let old = m.thread_ui(me).focus;
                m.set_thread_ui(me, |t| t.focus = target);
                u64::from(old)
            }
            abi::ACT_SET_FOREGROUND => {
                let old = (u64::from(m.foreground), m.fg_thread);
                let t = if target == 0 { 0 } else { m.window(u64::from(target))?.tid };
                // The thread that had the foreground lets its active window
                // go; the one that gets it activates the window itself.
                if old.1 != 0 && old.1 != t && old.1 != me {
                    event(old.1, abi::EV_DEACTIVATE, 0, t);
                }
                m.foreground = target;
                crate::gui::router::set_front(&mut m, t);
                if t == me {
                    m.set_thread_ui(t, |u| u.active = target);
                } else if t != 0 {
                    event(t, abi::EV_ACTIVATE, target, old.1);
                }
                crate::gui::paint::changed();
                old.0
            }
            abi::ACT_TAKE_FOREGROUND => {
                let old = m.thread_ui(me).active;
                m.set_thread_ui(me, |t| t.active = target);
                let was = m.fg_thread;
                if was != 0 && was != me {
                    event(was, abi::EV_DEACTIVATE, 0, me);
                }
                m.foreground = target;
                crate::gui::router::set_front(&mut m, if target == 0 { 0 } else { me });
                crate::gui::paint::changed();
                u64::from(old)
            }
            _ => return Err(INVALID_PARAMETER),
        };
        if m.foreground != fg_before {
            let fg = m.foreground;
            m.shell_post(abi::HSHELL_WINDOWACTIVATED, fg);
        }
        v
    };
    if out != 0 {
        put(out, v)?;
    }
    Ok(SUCCESS)
}

/// A rectangle argument (0: none, as an empty one).
fn rect_arg(ptr: u64) -> Result<wm::Rect, NtStatus> {
    if ptr == 0 { Ok([0; 4]) } else { read_struct::<[i32; 4]>(ptr) }
}

/// The caret blink time (SH_CARET_BLINK), one for the desktop.
static CARET_BLINK: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(abi::DEFAULT_CARET_BLINK);

/// NtUserShell(op, hwnd, a, b, out).
fn shell(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (op, h, a, b, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let me = tid();
    // A top-level window, of the caller's process if `own`.
    let top = |m: &wm::Wm, own: bool| -> Result<u32, NtStatus> {
        let w = m.window(h)?;
        if own && w.pid != p.pid {
            return Err(ACCESS_DENIED);
        }
        if w.parent != wm::DESKTOP {
            return Err(werr(wm::ERROR_INVALID_PARAMETER));
        }
        Ok(w.hwnd)
    };
    let v: u64 = match op {
        abi::SH_SET_COMPOSE | abi::SH_SET_MIN_RECT | abi::SH_SET_PREVIEW => {
            let r = if op == abi::SH_SET_COMPOSE { [0; 4] } else { rect_arg(a)? };
            let mut m = WM.lock();
            let hwnd = top(&m, op != abi::SH_SET_MIN_RECT)?;
            let w = m.window_mut(u64::from(hwnd))?;
            let changed = match op {
                abi::SH_SET_COMPOSE => core::mem::replace(&mut w.compose, a as u32) != a as u32,
                abi::SH_SET_MIN_RECT => core::mem::replace(&mut w.min_rect, r) != r,
                _ => core::mem::replace(&mut w.preview, r) != r,
            };
            if changed {
                crate::gui::paint::changed();
            }
            0
        }
        abi::SH_GET_COMPOSE => u64::from(WM.lock().window(h)?.compose),
        abi::SH_DESKTOP => {
            let ds = abi::DS_ALL;
            match b {
                0 => u64::from(crate::gui::paint::desktop()),
                1 if a as u32 & !ds == 0 && a >> 32 == 0 => u64::from(crate::gui::paint::set_desktop(a as u32)),
                _ => return Err(INVALID_PARAMETER),
            }
        }
        abi::SH_SOUND => {
            let kind = u32::try_from(a).map_err(|_| INVALID_PARAMETER)?;
            WM.lock().shell_post(abi::HSHELL_OPOS_SOUND, kind);
            0
        }
        abi::SH_CARET_BLINK => match b {
            0 => u64::from(CARET_BLINK.load(core::sync::atomic::Ordering::Relaxed)),
            1 if a >> 32 == 0 => u64::from(CARET_BLINK.swap(a as u32, core::sync::atomic::Ordering::Relaxed)),
            _ => return Err(INVALID_PARAMETER),
        },
        abi::SH_WORK_AREA => {
            if b == 1 {
                let r = read_struct::<[i32; 4]>(a)?;
                let (sw, sh) = wm::screen();
                let c = [r[0].max(0), r[1].max(0), r[2].min(sw), r[3].min(sh)];
                WM.lock().work_area = (c[2] > c[0] && c[3] > c[1] && c != [0, 0, sw, sh]).then_some(c);
            } else {
                let r = WM.lock().work_area();
                write_struct(a, &r)?;
            }
            0
        }
        abi::SH_REGISTER_HOTKEY => {
            const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;
            const ERROR_WINDOW_OF_OTHER_THREAD: u32 = 1408;
            let (id, mods, vk) = (a as i32, (b & 0xFFFF) as u32, (b >> 16) as u8);
            let q = queue::current()?;
            let mut m = WM.lock();
            let hwnd = if h == 0 { 0 } else { m.window(h)?.hwnd };
            if hwnd != 0 && m.window(h)?.tid != me {
                return Err(werr(ERROR_WINDOW_OF_OTHER_THREAD));
            }
            if vk == 0 || m.hotkeys.iter().any(|k| k.vk == vk && k.mods & 0xF == mods & 0xF) {
                return Err(werr(ERROR_HOTKEY_ALREADY_REGISTERED));
            }
            m.hotkeys.try_reserve(1).map_err(|_| NO_MEMORY)?;
            m.hotkeys.push(wm::HotKey { hwnd, tid: me, queue: q, id, mods, vk });
            0
        }
        abi::SH_UNREGISTER_HOTKEY => {
            const ERROR_HOTKEY_NOT_REGISTERED: u32 = 1419;
            let mut m = WM.lock();
            let hwnd = if h == 0 { 0 } else { m.window(h)?.hwnd };
            // Every hot key registered with this window (or thread) and
            // id goes: registering an id again keeps the first key too,
            // as on Windows (`wndtopmost.c`). Only the thread that
            // registered a key removes it: another thread's window's are
            // ERROR_HOTKEY_NOT_REGISTERED to it (`msgwake.c`).
            let before = m.hotkeys.len();
            m.hotkeys.retain(|k| !(k.hwnd == hwnd && k.id == a as i32 && k.tid == me));
            if m.hotkeys.len() == before {
                return Err(werr(ERROR_HOTKEY_NOT_REGISTERED));
            }
            0
        }
        abi::SH_SHELL_HOOK => {
            let mut m = WM.lock();
            let w = m.window(h)?;
            if w.pid != p.pid {
                return Err(ACCESS_DENIED);
            }
            let hwnd = w.hwnd;
            if m.shell_msg == 0 {
                let name: Vec<u16> = "SHELLHOOK".encode_utf16().collect();
                m.shell_msg = m.user_atoms.add(&name)?;
            }
            m.shell_hooks.retain(|&k| k != hwnd);
            if a != 0 {
                m.shell_hooks.try_reserve(1).map_err(|_| NO_MEMORY)?;
                m.shell_hooks.push(hwnd);
            }
            u64::from(m.shell_msg)
        }
        _ => return Err(INVALID_PARAMETER),
    };
    put(out, v)?;
    Ok(SUCCESS)
}

// -------------------------------------------------------- clipboard ----

fn clipboard(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use crate::gui::clipboard::{self, MAX_ITEM};
    let (op, a, b, c, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let me = tid();
    // A window argument (0: none).
    let window = |m: &wm::Wm, h: u64| -> Result<u32, NtStatus> { if h == 0 { Ok(0) } else { Ok(m.window(h)?.hwnd) } };
    let v: u64 = match op {
        abi::CB_OPEN => {
            let mut m = WM.lock();
            let hwnd = window(&m, a)?;
            let again = m.clip.open_tid == me;
            m.clip.open(me, hwnd)?;
            if again { 2 } else { 1 }
        }
        abi::CB_CLOSE | abi::CB_DISOWN => {
            let s = {
                let mut m = WM.lock();
                if op == abi::CB_CLOSE {
                    clipboard::close(&mut m, me, b as u32)?
                } else {
                    // Only a window's own thread disowns it (as it is
                    // destroyed).
                    let w = m.window(a)?;
                    if w.tid != me {
                        return Err(ACCESS_DENIED);
                    }
                    let hwnd = w.hwnd;
                    clipboard::disown(&mut m, hwnd, b as u32)
                }
            };
            write_struct(out, &s)?;
            return Ok(SUCCESS);
        }
        abi::CB_EMPTY_BEGIN => u64::from(clipboard::owner_for_empty(&WM.lock(), me)?),
        abi::CB_EMPTY => {
            clipboard::empty(&mut WM.lock(), me)?;
            1
        }
        abi::CB_SET => {
            let s = read_struct::<abi::ClipSet>(a)?;
            let mut data = Vec::new();
            if s.kind == abi::CK_DATA {
                let len = usize::try_from(s.len).map_err(|_| INVALID_PARAMETER)?;
                if len > MAX_ITEM {
                    return Err(werr(8)); // ERROR_NOT_ENOUGH_MEMORY
                }
                data.try_reserve_exact(len).map_err(|_| NO_MEMORY)?;
                data.resize(len, 0);
                copy_from_user(&mut data, s.data)?;
            }
            WM.lock().clip.set(&s, data, p.pid)?
        }
        abi::CB_GET => {
            let item = WM.lock().clip.get(me, a as u32)?;
            write_struct(out, &item)?;
            return Ok(SUCCESS);
        }
        abi::CB_READ => {
            let d = WM.lock().clip.data(a).ok_or(werr(1168))?;
            let n = d.len().min(c as usize);
            copy_to_user(b, &d[..n])?;
            n as u64
        }
        abi::CB_RENDER => {
            let mut m = WM.lock();
            if a == 1 {
                u64::from(m.clip.begin_render(me)?)
            } else {
                m.clip.end_render(me);
                0
            }
        }
        abi::CB_ENUM => u64::from(WM.lock().clip.next(me, a as u32)?),
        abi::CB_LIST => {
            let list = WM.lock().clip.entries();
            let n = list.len().min(b as usize);
            for (i, e) in list[..n].iter().enumerate() {
                write_struct(a + (i * size_of::<abi::ClipEntry>()) as u64, e)?;
            }
            list.len() as u64
        }
        abi::CB_STATE => {
            let s = WM.lock().clip.state();
            write_struct(out, &s)?;
            return Ok(SUCCESS);
        }
        abi::CB_LISTENER => {
            let mut m = WM.lock();
            let hwnd = m.window(a)?.hwnd;
            clipboard::listener(&mut m, hwnd, b != 0)?;
            1
        }
        abi::CB_SET_VIEWER => {
            let mut m = WM.lock();
            let hwnd = window(&m, a)?;
            u64::from(clipboard::set_viewer(&mut m, hwnd))
        }
        abi::CB_CHAIN => {
            let mut m = WM.lock();
            u64::from(clipboard::chain(&mut m, a as u32, b as u32))
        }
        _ => return Err(INVALID_PARAMETER),
    };
    put(out, v)?;
    Ok(SUCCESS)
}

/// Tells thread `tid` (its queue) of an activation change.
fn event(tid: u64, kind: u32, hwnd: u32, other: u64) {
    if let Some(q) = queue::of_thread(tid) {
        queue::post_event(&q, queue::Event { kind, hwnd, other });
    }
}

// ------------------------------------------------------------ input ----

fn input_call(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use crate::gui::{cursors, router};
    use opos_winabi::rawinput as raw;
    let (op, a, b, c, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?);
    let me = tid();
    let v: u64 = match op {
        abi::IN_KEY_STATE => u64::from(queue::key_state(&queue::current()?, a as u8)),
        abi::IN_ASYNC_KEY_STATE => u64::from(WM.lock().input.async_state(a as u8)),
        abi::IN_GET_KEYBOARD => {
            let k = queue::keyboard(&queue::current()?, None);
            copy_to_user(a, &k)?;
            1
        }
        abi::IN_SET_KEYBOARD => {
            let mut k = [0u8; 256];
            copy_from_user(&mut k, a)?;
            queue::keyboard(&queue::current()?, Some(&k));
            1
        }
        abi::IN_CURSOR_POS => {
            let (x, y) = router::position();
            u64::from(x as u32) | (u64::from(y as u32) << 32)
        }
        abi::IN_SET_CURSOR_POS => {
            router::set_position(&mut WM.lock(), a as i32, b as i32);
            1
        }
        abi::IN_SET_CAPTURE => {
            let mut m = WM.lock();
            let target = if a == 0 {
                0
            } else {
                let w = m.window(a)?;
                if w.tid != me {
                    return Err(werr(wm::ERROR_ACCESS_DENIED));
                }
                w.hwnd
            };
            let old = m.thread_ui(me).capture;
            m.set_thread_ui(me, |t| t.capture = target);
            u64::from(old)
        }
        abi::IN_CAPTURE => u64::from(WM.lock().thread_ui(me).capture),
        abi::IN_SET_CURSOR => {
            queue::current()?; // (its thread's end forgets the cursor)
            let mut m = WM.lock();
            if a >= u64::from(raw::OWN_CURSOR) && m.cursors.get(a as u32).is_none() {
                return Err(werr(ERROR_INVALID_CURSOR_HANDLE));
            }
            u64::from(router::set_shape(&mut m, me, a as u32))
        }
        abi::IN_CURSOR => u64::from(router::shape_of(&WM.lock(), me)),
        abi::IN_TRACK => {
            let q = queue::current()?;
            let mut m = WM.lock();
            let w = m.window(a)?;
            if w.tid != me {
                return Err(werr(wm::ERROR_INVALID_WINDOW_HANDLE));
            }
            let h = w.hwnd;
            router::track_mouse(&mut m, &q, me, h, b as u32, c as u32);
            1
        }
        abi::IN_TRACK_QUERY => {
            let found = router::track_query(&WM.lock(), me);
            let (h, flags, ms) = found.unwrap_or((0, 0, 0));
            if a != 0 {
                write::<u32>(a, ms)?;
            }
            u64::from(h) | (u64::from(flags) << 32)
        }
        abi::IN_WINDOW_AT => {
            let m = WM.lock();
            if c == 0 {
                // `out` holds a window to pass over (0: none).
                let skip = if out != 0 { read::<u64>(out)? as u32 } else { 0 };
                m.window_at(a as i32, b as i32, (skip != 0).then_some(skip)).map_or(0, u64::from)
            } else {
                let parent = m.window(c)?.hwnd;
                let flags = if out != 0 { read::<u64>(out)? as u32 } else { 0 };
                u64::from(m.child_at(parent, a as i32, b as i32, flags))
            }
        }
        abi::IN_LAST_INPUT => u64::from(router::last_input_ms()),
        abi::IN_PASS_DOWN => {
            let q = queue::current()?;
            let Some(i) = queue::last_input(&q) else { return put(out, 0).map(|_| SUCCESS) };
            let m = WM.lock();
            let skip = m.window(a)?.hwnd;
            u64::from(router::pass_down(&m, i, skip))
        }
        raw::IN_SET_CLIP => {
            let r = if a == 0 { None } else { Some(read_struct::<wm::Rect>(a)?) };
            router::set_clip(&mut WM.lock(), r);
            1
        }
        raw::IN_GET_CLIP => {
            let (r, clipped) = router::clip(&WM.lock());
            write_struct(a, &r)?;
            u64::from(clipped)
        }
        raw::IN_SHOW_CURSOR => {
            queue::current()?;
            router::show_cursor(&mut WM.lock(), me, a as i32) as u32 as u64
        }
        raw::IN_CURSOR_INFO => router::cursor_shown(&mut WM.lock()),
        raw::IN_ADD_CURSOR => {
            let i: raw::CursorImage = read_struct(a)?;
            let size = [i.width, i.height];
            if !cursors::fits(size) {
                return Err(INVALID_PARAMETER);
            }
            let bytes = size[0] as usize * size[1] as usize * 4;
            let mut pixels = super::file::buffer(bytes)?;
            copy_from_user(&mut pixels, i.pixels)?;
            u64::from(WM.lock().cursors.add(p.pid, size, [i.hot_x, i.hot_y], pixels)?)
        }
        raw::IN_REMOVE_CURSOR => {
            if !WM.lock().cursors.remove(p.pid, a as u32) {
                return Err(werr(ERROR_INVALID_CURSOR_HANDLE));
            }
            1
        }
        raw::IN_READ_CURSOR => {
            let to: raw::CursorImage = read_struct(b)?;
            let found = WM.lock().cursors.get(a as u32);
            let i = found.ok_or(werr(ERROR_INVALID_CURSOR_HANDLE))?;
            let n = i.pixels.len() as u64 / 4;
            if c >= n {
                copy_to_user(to.pixels, &i.pixels)?;
            }
            write_struct(b, &raw::CursorImage { width: i.size[0], height: i.size[1], hot_x: i.hot[0], hot_y: i.hot[1], pixels: to.pixels })?;
            n
        }
        _ => crate::gui::rawinput::call(op, a, b)?,
    };
    put(out, v)?;
    Ok(SUCCESS)
}

// SendInput's record (INPUT on x64): type at 0, the union at 8.
const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;
const MOUSEEVENTF_MOVE: u32 = 0x1;
const MOUSEEVENTF_XDOWN: u32 = 0x80;
const MOUSEEVENTF_XUP: u32 = 0x100;
const MOUSEEVENTF_WHEEL: u32 = 0x800;
const MOUSEEVENTF_HWHEEL: u32 = 0x1000;
const MOUSEEVENTF_MOVE_NOCOALESCE: u32 = 0x2000;
const MOUSEEVENTF_VIRTUALDESK: u32 = 0x4000;
const MOUSEEVENTF_ABSOLUTE: u32 = 0x8000;
const KEYEVENTF_EXTENDEDKEY: u32 = 0x1;
const KEYEVENTF_KEYUP: u32 = 0x2;
const KEYEVENTF_UNICODE: u32 = 0x4;
const KEYEVENTF_SCANCODE: u32 = 0x8;
/// Most records one SendInput call takes.
const MAX_SEND_INPUT: usize = 4096;

/// The raw event of SendInput record `r` (None: a type it does not
/// know, which ends the call).
fn injected(r: &[u8; abi::INPUT_RECORD_SIZE]) -> Option<opos_winabi::gui::InputEvent> {
    use crate::gui::input::EMPTY;
    use opos_winabi::gui as g;
    let u32_at = |at: usize| u32::from_le_bytes(r[at..at + 4].try_into().unwrap());
    let u16_at = |at: usize| u16::from_le_bytes(r[at..at + 2].try_into().unwrap());
    let (time, device) = (crate::arch::cpu::rdtsc(), g::DEVICE_INJECTED);
    match u32_at(0) {
        INPUT_MOUSE => {
            let (dx, dy, data, flags) = (u32_at(8) as i32, u32_at(12) as i32, u32_at(16), u32_at(20));
            let mut code = 0u16;
            // MOUSEEVENTF_LEFTDOWN .. MIDDLEUP are RI_MOUSE_*'s order.
            for (bit, ri) in [(0x2, g::MOUSE_LEFT_DOWN), (0x4, g::MOUSE_LEFT_UP), (0x8, g::MOUSE_RIGHT_DOWN), (0x10, g::MOUSE_RIGHT_UP), (0x20, g::MOUSE_MIDDLE_DOWN), (0x40, g::MOUSE_MIDDLE_UP)] {
                if flags & bit != 0 {
                    code |= ri;
                }
            }
            for (x, down, up) in [(1, g::MOUSE_BUTTON_4_DOWN, g::MOUSE_BUTTON_4_UP), (2, g::MOUSE_BUTTON_5_DOWN, g::MOUSE_BUTTON_5_UP)] {
                if data & x != 0 {
                    if flags & MOUSEEVENTF_XDOWN != 0 {
                        code |= down;
                    }
                    if flags & MOUSEEVENTF_XUP != 0 {
                        code |= up;
                    }
                }
            }
            let mut ev_flags = if flags & MOUSEEVENTF_ABSOLUTE != 0 { g::MOUSE_MOVE_ABSOLUTE } else { g::MOUSE_MOVE_RELATIVE };
            if flags & MOUSEEVENTF_VIRTUALDESK != 0 {
                ev_flags |= g::MOUSE_VIRTUAL_DESKTOP;
            }
            if flags & MOUSEEVENTF_MOVE != 0 {
                ev_flags |= g::MOUSE_MOVED;
            }
            if flags & MOUSEEVENTF_MOVE_NOCOALESCE != 0 {
                ev_flags |= g::MOUSE_NOCOALESCE;
            }
            let mut wheel = 0;
            if flags & (MOUSEEVENTF_WHEEL | MOUSEEVENTF_HWHEEL) != 0 {
                code |= g::MOUSE_WHEEL;
                wheel = data as i16;
                if flags & MOUSEEVENTF_WHEEL == 0 {
                    ev_flags |= g::MOUSE_HWHEEL;
                }
            }
            Some(g::InputEvent { time, kind: g::INPUT_MOUSE, device, flags: ev_flags, code, wheel, x: dx, y: dy, extra: u32_at(32), ..EMPTY })
        }
        INPUT_KEYBOARD => {
            let (vk, scan, flags) = (u16_at(8), u16_at(10), u32_at(12));
            let mut ev_flags = 0;
            if flags & KEYEVENTF_KEYUP != 0 {
                ev_flags |= g::KEY_BREAK;
            }
            if flags & KEYEVENTF_EXTENDEDKEY != 0 || scan >> 8 == 0xE0 {
                ev_flags |= g::KEY_E0;
            }
            let (x, y) = if flags & KEYEVENTF_UNICODE != 0 {
                ev_flags |= g::KEY_UNICODE;
                (0, i32::from(scan))
            } else if flags & KEYEVENTF_SCANCODE != 0 {
                (0, 0)
            } else {
                ev_flags |= g::KEY_VK;
                (i32::from(vk as u8), 0)
            };
            // (0xE0 stays in the high half: raw input does not say E0 for it.)
            let code = match scan >> 8 {
                _ if flags & KEYEVENTF_UNICODE != 0 => 0,
                0xE0 if flags & KEYEVENTF_EXTENDEDKEY == 0 => scan,
                _ => scan & 0xFF,
            };
            Some(g::InputEvent { time, kind: g::INPUT_KEYBOARD, device, flags: ev_flags, code, x, y, extra: u32_at(24), ..EMPTY })
        }
        _ => None,
    }
}

/// NtUserSendInput(count, inputs*, record size, out count).
fn send_input(f: &InterruptFrame) -> SysResult {
    let (count, inputs, size, out) = (arg(f, 0)? as u32 as usize, arg(f, 1)?, arg(f, 2)? as u32 as usize, arg(f, 3)?);
    if size != abi::INPUT_RECORD_SIZE || count > MAX_SEND_INPUT {
        return Err(werr(wm::ERROR_INVALID_PARAMETER));
    }
    let mut list = Vec::new();
    list.try_reserve_exact(count).map_err(|_| NO_MEMORY)?;
    for i in 0..count {
        let mut r = [0u8; abi::INPUT_RECORD_SIZE];
        copy_from_user(&mut r, inputs + (i * size) as u64)?;
        match injected(&r) {
            Some(e) => list.push(e),
            None => break,
        }
    }
    crate::gui::input::push_all(&list);
    crate::gui::router::settle();
    put(out, list.len() as u64)?;
    Ok(SUCCESS)
}

// ----------------------------------------------------------- timers ----

fn timer(f: &InterruptFrame) -> SysResult {
    let (op, h, id, elapse, proc_, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?, arg(f, 3)?, arg(f, 4)?, arg(f, 5)?);
    let (q, hwnd) = if h == 0 {
        (queue::current()?, 0)
    } else {
        let m = WM.lock();
        let w = m.window(h)?;
        if w.tid != tid() {
            return Err(werr(wm::ERROR_ACCESS_DENIED));
        }
        (w.queue.clone(), w.hwnd)
    };
    let r = match op {
        abi::TIMER_SET => queue::set_timer(&q, hwnd, id, elapse as u32 as u64, proc_, false)?,
        abi::TIMER_KILL => u64::from(queue::kill_timer(&q, hwnd, id, false)),
        abi::TIMER_SET_SYSTEM => queue::set_timer(&q, hwnd, id, elapse as u32 as u64, proc_, true)?,
        abi::TIMER_KILL_SYSTEM => u64::from(queue::kill_timer(&q, hwnd, id, true)),
        _ => return Err(INVALID_PARAMETER),
    };
    put(out, r)?;
    Ok(SUCCESS)
}

// --------------------------------------------------------- messages ----

const WM_CREATE: u32 = 0x0001;
const WM_SETTEXT: u32 = 0x000C;
const WM_GETTEXT: u32 = 0x000D;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_WINDOWPOSCHANGING: u32 = 0x0046;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
const WM_COPYDATA: u32 = 0x004A;
const WM_STYLECHANGING: u32 = 0x007C;
const WM_STYLECHANGED: u32 = 0x007D;
const WM_NCCREATE: u32 = 0x0081;
const WM_NCCALCSIZE: u32 = 0x0083;
const EM_GETRECT: u32 = 0x00B2;
const EM_SETRECT: u32 = 0x00B3;
const EM_SETRECTNP: u32 = 0x00B4;
const EM_REPLACESEL: u32 = 0x00C2;
const CB_ADDSTRING: u32 = 0x0143;
const CB_GETLBTEXT: u32 = 0x0148;
const CB_INSERTSTRING: u32 = 0x014A;
const CB_FINDSTRING: u32 = 0x014C;
const CB_SELECTSTRING: u32 = 0x014D;
const CB_GETDROPPEDCONTROLRECT: u32 = 0x0152;
const CB_FINDSTRINGEXACT: u32 = 0x0158;
const LB_ADDSTRING: u32 = 0x0180;
const LB_INSERTSTRING: u32 = 0x0181;
const LB_GETTEXT: u32 = 0x0189;
const LB_SELECTSTRING: u32 = 0x018C;
const LB_FINDSTRING: u32 = 0x018F;
const LB_GETITEMRECT: u32 = 0x0198;
const LB_FINDSTRINGEXACT: u32 = 0x01A2;
const WM_SIZING: u32 = 0x0214;
const WM_MOVING: u32 = 0x0216;
const HWND_BROADCAST: u64 = 0xFFFF;

/// How the data a message's lParam points to travels to another process.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Marshal {
    None,
    /// A string (WM_SETTEXT, WM_SETTINGCHANGE: measured, copied to another
    /// process, and never posted, even with no string).
    Text,
    /// A buffer of wParam characters filled by the receiver (WM_GETTEXT).
    GetText,
    /// The string of a list's item, or, if the list keeps none (its style
    /// has one of the first bits and not the second), a number.
    Item { drawn: u32, strings: u32 },
    /// A buffer the receiver fills with an item's text, or its number, and
    /// whose size it asks its list (LB_GETTEXT, CB_GETLBTEXT).
    GetItem,
    /// COPYDATASTRUCT and the bytes it names.
    CopyData,
    /// A structure of this size, read and written back.
    Fixed(usize),
    /// WM_NCCALCSIZE: a RECT, or NCCALCSIZE_PARAMS and its WINDOWPOS.
    NcCalc,
}

fn marshal_of(msg: u32) -> Marshal {
    match msg {
        WM_SETTEXT | WM_SETTINGCHANGE => Marshal::Text,
        WM_GETTEXT => Marshal::GetText,
        WM_COPYDATA => Marshal::CopyData,
        WM_GETMINMAXINFO => Marshal::Fixed(40),
        WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED => Marshal::Fixed(40),
        WM_STYLECHANGING | WM_STYLECHANGED => Marshal::Fixed(8),
        WM_SIZING | WM_MOVING => Marshal::Fixed(16),
        WM_NCCALCSIZE => Marshal::NcCalc,
        EM_GETRECT | EM_SETRECT | EM_SETRECTNP | LB_GETITEMRECT | CB_GETDROPPEDCONTROLRECT => Marshal::Fixed(16),
        EM_REPLACESEL => Marshal::Text,
        // LBS_ and CBS_OWNERDRAWFIXED, _OWNERDRAWVARIABLE and _HASSTRINGS.
        LB_ADDSTRING | LB_INSERTSTRING | LB_SELECTSTRING | LB_FINDSTRING | LB_FINDSTRINGEXACT => Marshal::Item { drawn: 0x30, strings: 0x40 },
        CB_ADDSTRING | CB_INSERTSTRING | CB_SELECTSTRING | CB_FINDSTRING | CB_FINDSTRINGEXACT => Marshal::Item { drawn: 0x30, strings: 0x200 },
        LB_GETTEXT | CB_GETLBTEXT => Marshal::GetItem,
        _ => Marshal::None,
    }
}

/// Messages whose lParam points at data, which cannot be posted
/// (ERROR_MESSAGE_SYNC_ONLY).
fn sync_only(msg: u32) -> bool {
    marshal_of(msg) != Marshal::None || msg == WM_CREATE || msg == WM_NCCREATE
}

/// Whether message `msg` may go to another process: not WM_CREATE and
/// WM_NCCREATE, whose CREATESTRUCT (and the strings it points to) is not
/// copied, nor a WM_GETTEXT whose buffer is larger than a reply may be.
fn travels(m: Marshal, msg: u32, wp: u64, ansi: bool) -> bool {
    match m {
        Marshal::GetText => wp.checked_add(1).and_then(|n| n.checked_mul(if ansi { 1 } else { 2 })).is_some_and(|n| n <= MAX_REPLY as u64),
        _ => msg != WM_CREATE && msg != WM_NCCREATE,
    }
}

const ERROR_MESSAGE_SYNC_ONLY: u32 = 1159;
const ERROR_TIMEOUT: u32 = 1460;
const ERROR_INVALID_CURSOR_HANDLE: u32 = 1402;

/// Reads the data `lp` names in the sender's memory.
fn marshal_in(m: Marshal, wp: u64, lp: u64, ansi: bool) -> Result<Vec<u8>, NtStatus> {
    let mut v = Vec::new();
    let take = |at: u64, n: usize, v: &mut Vec<u8>| -> Result<(), NtStatus> {
        if v.len() + n > MAX_DATA {
            return Err(INVALID_PARAMETER);
        }
        let start = v.len();
        v.try_reserve(n).map_err(|_| NO_MEMORY)?;
        v.resize(start + n, 0);
        copy_from_user(&mut v[start..], at)
    };
    match m {
        Marshal::None | Marshal::GetText | Marshal::GetItem => {}
        Marshal::Text | Marshal::Item { .. } => {
            if lp != 0 {
                let cs = if ansi { 1 } else { 2 };
                let mut at = lp;
                loop {
                    let mut c = [0u8; 2];
                    copy_from_user(&mut c[..cs], at)?;
                    v.try_reserve(cs).map_err(|_| NO_MEMORY)?;
                    v.extend_from_slice(&c[..cs]);
                    at += cs as u64;
                    if c[..cs].iter().all(|&b| b == 0) {
                        break;
                    }
                    if v.len() > MAX_DATA {
                        return Err(INVALID_PARAMETER);
                    }
                }
            }
        }
        Marshal::CopyData => {
            take(lp, 24, &mut v)?;
            let cb = u32::from_le_bytes(v[8..12].try_into().unwrap()) as usize;
            let data = u64::from_le_bytes(v[16..24].try_into().unwrap());
            if cb > 0 {
                take(data, cb, &mut v)?;
            }
        }
        Marshal::Fixed(n) => take(lp, n, &mut v)?,
        Marshal::NcCalc => {
            if wp != 0 {
                take(lp, 56, &mut v)?;
                let pos = u64::from_le_bytes(v[48..56].try_into().unwrap());
                take(pos, 40, &mut v)?;
            } else {
                take(lp, 16, &mut v)?;
            }
        }
    }
    Ok(v)
}

/// Writes the receiver's answer back into the sender's memory.
fn marshal_out(m: Marshal, wp: u64, lp: u64, ansi: bool, reply: &[u8]) -> Result<(), NtStatus> {
    if reply.is_empty() || lp == 0 {
        return Ok(());
    }
    match m {
        Marshal::GetText => {
            let cs = if ansi { 1 } else { 2 };
            let n = (reply.len() / cs).min(wp as usize) * cs;
            copy_to_user(lp, &reply[..n])
        }
        Marshal::GetItem => copy_to_user(lp, reply),
        Marshal::Fixed(n) => copy_to_user(lp, &reply[..n.min(reply.len())]),
        Marshal::NcCalc => {
            if wp != 0 && reply.len() >= 96 {
                copy_to_user(lp, &reply[..48])?;
                let pos = read::<u64>(lp + 48)?;
                copy_to_user(pos, &reply[56..96])
            } else {
                copy_to_user(lp, &reply[..16.min(reply.len())])
            }
        }
        _ => Ok(()),
    }
}

/// Fills `c` with a sent message for the caller to handle (its window's
/// procedure, its data). None if the window is gone (the message was
/// answered with 0).
fn hand_over(c: &mut abi::MsgCall, me: &Arc<queue::Queue>, s: &Arc<Sent>) -> Result<bool, NtStatus> {
    let found = WM.lock().get(u64::from(s.hwnd)).map(|w| (w.wndproc, w.unicode));
    let Some((proc_, unicode)) = found else {
        let _ = queue::reply(me, 0, Vec::new(), false);
        return Ok(false);
    };
    let mut flags = if unicode { abi::UNICODE } else { 0 };
    if s.ansi {
        flags |= abi::SEND_ANSI;
    }
    c.out_len = 0;
    if let Some(d) = &s.data {
        flags |= abi::MSG_MARSHALED;
        if !d.is_empty() {
            if let Err(e) = copy_to_user(c.buffer, d) {
                let _ = queue::reply(me, 0, Vec::new(), false);
                return Err(e);
            }
        }
        c.out_len = d.len() as u64;
    }
    c.kind = abi::MSG_SENT;
    c.out_flags = flags;
    c.proc = proc_;
    c.result = 0;
    c.msg = abi::Message { hwnd: u64::from(s.hwnd), message: s.msg, time: queue::ms_now(), wparam: s.wparam, lparam: s.lparam, pt_x: 0, pt_y: 0 };
    Ok(true)
}

fn post_message(f: &InterruptFrame) -> SysResult {
    let (h, msg, wp, lp, flags) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)?, arg(f, 4)? as u32);
    if flags & abi::POST_QUIT != 0 {
        queue::post_quit(&queue::current()?, wp as i32);
        return Ok(SUCCESS);
    }
    if sync_only(msg) {
        return Err(werr(ERROR_MESSAGE_SYNC_ONLY));
    }
    if flags & abi::POST_THREAD != 0 {
        let q = queue::of_thread(h as u32 as u64).ok_or(werr(1444))?;
        queue::post(&q, 0, msg, wp, lp)?;
        return Ok(SUCCESS);
    }
    if h == 0 {
        queue::post(&queue::current()?, 0, msg, wp, lp)?;
        return Ok(SUCCESS);
    }
    if h == HWND_BROADCAST || h == u64::from(u32::MAX) {
        let targets: Vec<(Arc<queue::Queue>, u32)> = {
            let m = WM.lock();
            m.list(0, 0, false)?.into_iter().filter_map(|x| m.get(u64::from(x)).map(|w| (w.queue.clone(), w.hwnd))).collect()
        };
        for (q, x) in targets {
            let _ = queue::post(&q, x, msg, wp, lp);
        }
        return Ok(SUCCESS);
    }
    let (q, hwnd) = {
        let m = WM.lock();
        let w = m.window(h)?;
        (w.queue.clone(), w.hwnd)
    };
    queue::post(&q, hwnd, msg, wp, lp)?;
    Ok(SUCCESS)
}

fn send_message(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let ptr = arg(f, 0)?;
    let mut c: abi::MsgCall = read_struct(ptr)?;
    let me = queue::current()?;
    let ansi = c.flags & abi::SEND_ANSI != 0;
    let m = marshal_of(c.message);
    loop {
        let outcome = if c.flags & abi::SEND_CONTINUE != 0 {
            queue::send_wait(&me, c.buffer_cap as usize)?
        } else {
            c.flags |= abi::SEND_CONTINUE; // a retry goes on waiting
            let target = {
                let wmg = WM.lock();
                let w = wmg.window(c.hwnd)?;
                (w.queue.clone(), w.hwnd, w.pid, w.wndproc, w.unicode, w.style)
            };
            let (tq, hwnd, tpid, proc_, unicode, style) = target;
            if Arc::ptr_eq(&tq, &me) {
                c.kind = abi::MSG_SAME_THREAD;
                c.proc = proc_;
                c.out_flags = if unicode { abi::UNICODE } else { 0 };
                write_struct(ptr, &c)?;
                return Ok(SUCCESS);
            }
            let notify = c.flags & (abi::SEND_NOTIFY | abi::SEND_CALLBACK) != 0;
            if notify && sync_only(c.message) {
                return Err(werr(ERROR_MESSAGE_SYNC_ONLY));
            }
            // (Within a process it gives an edit control its own rectangle again.)
            let none = c.lparam == 0 && matches!(c.message, EM_SETRECT | EM_SETRECTNP);
            if tpid != p.pid && (none || !travels(m, c.message, c.wparam, ansi)) {
                // A pointer that would mean nothing in the receiver, no
                // rectangle, or a buffer larger than a message carries back:
                // the send fails (Windows: 0, the last error 0) and the receiver
                // never sees it.
                return Err(werr(0));
            }
            let number = matches!(m, Marshal::Item { drawn, strings } if style & drawn != 0 && style & strings == 0);
            let data = if tpid != p.pid && m != Marshal::None && !number { Some(marshal_in(m, c.wparam, c.lparam, ansi)?) } else { None };
            let is_hung = (c.flags & (abi::SEND_ABORT_IF_HUNG | abi::SEND_NO_TIMEOUT_IF_NOT_HUNG) != 0) && queue::hung(&tq);
            if c.flags & abi::SEND_ABORT_IF_HUNG != 0 && is_hung {
                return Err(werr(ERROR_TIMEOUT));
            }
            let timeout = c.flags & abi::SEND_TIMEOUT != 0 && !(c.flags & abi::SEND_NO_TIMEOUT_IF_NOT_HUNG != 0 && !is_hung);
            let until = timeout.then(|| deadline(-(i64::from(c.timeout) * 10_000)));
            let kind = if c.flags & abi::SEND_CALLBACK != 0 {
                SentKind::Callback { proc: c.callback, data: c.callback_data }
            } else if c.flags & abi::SEND_NOTIFY != 0 {
                SentKind::Notify
            } else {
                SentKind::Send
            };
            let s = Sent::new(hwnd, c.message, c.wparam, c.lparam, kind, ansi, data, me.clone(), tq);
            queue::send(&me, s, until, c.flags & abi::SEND_BLOCK != 0, c.buffer_cap as usize)?
        };
        match outcome {
            Sending::Done(result, reply) => {
                marshal_out(m, c.wparam, c.lparam, ansi, &reply)?;
                c.kind = abi::MSG_DONE;
                c.result = result;
                write_struct(ptr, &c)?;
                return Ok(SUCCESS);
            }
            Sending::Incoming(s) => {
                if hand_over(&mut c, &me, &s)? {
                    write_struct(ptr, &c)?;
                    return Ok(SUCCESS);
                }
            }
            Sending::TooSmall(n) => {
                c.out_len = n as u64;
                write_struct(ptr, &c)?;
                return Err(BUFFER_TOO_SMALL);
            }
            Sending::Timeout => {
                c.kind = abi::MSG_DONE;
                c.result = 0;
                write_struct(ptr, &c)?;
                return Err(werr(ERROR_TIMEOUT));
            }
        }
    }
}

fn peek_message(f: &InterruptFrame) -> SysResult {
    let ptr = arg(f, 0)?;
    let mut c: abi::MsgCall = read_struct(ptr)?;
    let me = queue::current()?;
    let hwnds = match c.hwnd {
        0 => None,
        h if h == u64::MAX || h == u64::from(u32::MAX) => Some(Vec::new()),
        h => {
            let m = WM.lock();
            let w = m.window(h)?;
            Some(m.tree(w.hwnd))
        }
    };
    let mut filter = queue::Filter { hwnds, min: c.min, max: c.max, kinds: c.flags >> abi::PEEK_QS_SHIFT, paint: true };
    let remove = c.flags & abi::PEEK_REMOVE != 0;
    let wait = c.flags & abi::PEEK_WAIT != 0;
    let wait_only = c.flags & abi::PEEK_WAIT_ONLY != 0;
    loop {
        match queue::peek(&me, &filter, remove, wait, wait_only, c.buffer_cap as usize)? {
            Got::None => {
                c.kind = abi::MSG_NONE;
                break;
            }
            Got::Posted(m) => {
                c.kind = abi::MSG_POSTED;
                c.msg = m;
                break;
            }
            Got::Callback(cb) => {
                c.kind = abi::MSG_CALLBACK;
                c.proc = cb.proc;
                c.result = cb.result;
                c.msg = abi::Message { hwnd: u64::from(cb.hwnd), message: cb.msg, time: queue::ms_now(), wparam: cb.data, lparam: 0, pt_x: 0, pt_y: 0 };
                break;
            }
            Got::Sent(s) => {
                if hand_over(&mut c, &me, &s)? {
                    break;
                }
            }
            Got::TooSmall(n) => {
                c.out_len = n as u64;
                write_struct(ptr, &c)?;
                return Err(BUFFER_TOO_SMALL);
            }
            Got::Input(m, flags) => {
                c.kind = abi::MSG_INPUT;
                c.msg = m;
                c.out_flags = flags;
                break;
            }
            Got::Event(e) => {
                c.kind = abi::MSG_EVENT;
                c.msg = abi::Message { hwnd: u64::from(e.hwnd), message: e.kind, time: queue::ms_now(), wparam: e.other, lparam: 0, pt_x: 0, pt_y: 0 };
                break;
            }
            Got::Paint => {
                let found = {
                    let m = WM.lock();
                    m.paint_window(me.tid, |h| filter.hwnds.as_ref().is_none_or(|v| v.contains(&h)))
                };
                match found {
                    Some(h) => {
                        c.kind = abi::MSG_POSTED;
                        c.msg = abi::Message { hwnd: u64::from(h), message: queue::WM_PAINT, time: queue::ms_now(), wparam: 0, lparam: 0, pt_x: 0, pt_y: 0 };
                        break;
                    }
                    None => filter.paint = false,
                }
            }
        }
    }
    write_struct(ptr, &c)?;
    Ok(SUCCESS)
}

fn reply_message(f: &InterruptFrame) -> SysResult {
    let (result, data, len, flags) = (arg(f, 0)? as i64, arg(f, 1)?, arg(f, 2)? as usize, arg(f, 3)? as u32);
    if len > MAX_REPLY {
        return Err(INVALID_PARAMETER);
    }
    let mut v = Vec::new();
    if len > 0 {
        v.try_reserve_exact(len).map_err(|_| NO_MEMORY)?;
        v.resize(len, 0);
        copy_from_user(&mut v, data)?;
    }
    let me = queue::current_if_any().ok_or(UNSUCCESSFUL)?;
    queue::reply(&me, result, v, flags & abi::REPLY_EARLY != 0)?;
    Ok(SUCCESS)
}

fn queue_info(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (op, a, out) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)?);
    let v = match op {
        abi::QUEUE_STATUS => u64::from(queue::status(&queue::current()?, a as u32 & abi::QS_VALID)),
        abi::QUEUE_IN_SEND => queue::current_if_any().map_or(0, |q| u64::from(queue::in_send(&q))),
        abi::QUEUE_MESSAGE_TIME => queue::current_if_any().map_or(0, |q| u64::from(queue::last_time(&q))),
        abi::QUEUE_MESSAGE_POS => queue::current_if_any().map_or(0, |q| {
            let (x, y) = queue::message_pos(&q);
            u64::from(x as u32) | (u64::from(y as u32) << 32)
        }),
        abi::QUEUE_CREATE => {
            queue::current()?;
            0
        }
        abi::QUEUE_THREAD_HAS_QUEUE => u64::from(queue::of_thread(a).is_some()),
        abi::QUEUE_PROCESS_IDLE => u64::from(queue::was_idle(a)),
        abi::QUEUE_OWN_THREAD => u64::from(crate::proc::thread_of(p, a).is_some()),
        _ => return Err(INVALID_PARAMETER),
    };
    put(out, v)?;
    Ok(SUCCESS)
}

fn msg_wait(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (count, handles, timeout, mask, flags) = (arg(f, 0)? as u32 as usize, arg(f, 1)?, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)? as u32);
    if count > crate::proc::dispatcher::MAX_WAIT_OBJECTS - 1 || flags & !(abi::MWMO_WAITALL | abi::MWMO_ALERTABLE | abi::MWMO_INPUTAVAILABLE) != 0 {
        return Err(INVALID_PARAMETER);
    }
    let mut objects = Vec::new();
    objects.try_reserve_exact(count).map_err(|_| NO_MEMORY)?;
    for i in 0..count {
        let h = read::<u64>(handles + 8 * i as u64)?;
        objects.push(super::sync::waitable(p, h)?);
    }
    let all = flags & abi::MWMO_WAITALL != 0;
    if all {
        for i in 1..count {
            if objects[..i].iter().any(|o| o.same(&objects[i])) {
                return Err(INVALID_PARAMETER_MIX);
            }
        }
    }
    let until = if timeout == 0 { None } else { Some(deadline(read::<i64>(timeout)?)) };
    let me = queue::current()?;
    let r = queue::msg_wait(&me, &objects, all, until, mask & abi::QS_VALID, flags);
    crate::proc::apc::deliver_if_alerted(f, r)
}

fn atom_call(f: &InterruptFrame) -> SysResult {
    let (table, op, name, len, buf, out) = (arg(f, 0)? as u32, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32 as usize, arg(f, 4)?, arg(f, 5)?);
    let text = if matches!(op, abi::ATOM_ADD | abi::ATOM_FIND) && name >= 0x10000 { Some(read_units(name, len)?) } else { None };
    if op == abi::ATOM_NAME {
        let a = name as u16;
        let mut s: Vec<u16> = Vec::new();
        if a < atom::FIRST {
            if a == 0 {
                return Err(INVALID_PARAMETER);
            }
            s.push(u16::from(b'#'));
            let digits = alloc::format!("{a}");
            s.extend(digits.bytes().map(u16::from));
        } else {
            let m = WM.lock();
            let t = if table == abi::ATOM_GLOBAL { &m.global_atoms } else { &m.user_atoms };
            s.extend_from_slice(t.name(a).ok_or(INVALID_PARAMETER)?);
        }
        let n = s.len().min(len);
        write_units(buf, &s[..n])?;
        put(out, s.len() as u64)?;
        return Ok(SUCCESS);
    }
    let v = {
        let mut m = WM.lock();
        let t = if table == abi::ATOM_GLOBAL { &mut m.global_atoms } else { &mut m.user_atoms };
        match op {
            abi::ATOM_ADD => match &text {
                Some(n) => u64::from(t.add(n)?),
                None => name & 0xFFFF,
            },
            abi::ATOM_FIND => match &text {
                Some(n) => u64::from(t.find(n).unwrap_or(0)),
                None => name & 0xFFFF,
            },
            // The user table's atoms (registered messages and clipboard
            // formats) are never deleted, as on Windows: no process takes
            // away another's.
            abi::ATOM_DELETE if table != abi::ATOM_GLOBAL => return Err(ACCESS_DENIED),
            abi::ATOM_DELETE => u64::from(t.delete(name as u16)),
            _ => return Err(INVALID_PARAMETER),
        }
    };
    put(out, v)?;
    Ok(SUCCESS)
}
