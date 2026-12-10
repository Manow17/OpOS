//! Accelerator tables: LoadAccelerators (RT_ACCELERATOR resources),
//! CreateAcceleratorTable, CopyAcceleratorTable, DestroyAcceleratorTable
//! and TranslateAccelerator.
//!
//! A table is a list of ACCEL entries (flags, key, command) kept in a
//! per-process table like menus. TranslateAccelerator matches a key-down
//! (FVIRTKEY entries, the shift, control and alt keys as the entry says)
//! or a character (the others) and sends the command to the window as
//! WM_COMMAND (HIWORD 1), or WM_SYSCOMMAND when the window's system menu
//! has it; when the window's menu bar has the command, WM_INITMENU and
//! WM_INITMENUPOPUP come first, as if the menu were opened, and a
//! disabled item sends nothing. What was measured on Windows 11 is
//! win/tests/c/accel.c.

use crate::sys::*;
use alloc::vec::Vec;

const FVIRTKEY: u8 = 0x01;
const FSHIFT: u8 = 0x04;
const FCONTROL: u8 = 0x08;
const FALT: u8 = 0x10;

const WM_KEYDOWN: u32 = 0x0100;
const WM_CHAR: u32 = 0x0102;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSCHAR: u32 = 0x0106;
const WM_COMMAND: u32 = 0x0111;
const WM_SYSCOMMAND: u32 = 0x0112;
const WM_INITMENU: u32 = 0x0116;
const WM_INITMENUPOPUP: u32 = 0x0117;

const ERROR_INVALID_ACCEL_HANDLE: u32 = 1403;

/// ACCEL.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Accel {
    pub virt: u8,
    pub key: u16,
    pub cmd: u16,
}

const BASE: usize = 0x0200_0000;

struct Slot {
    era: u8,
    table: Option<Vec<Accel>>,
    /// Loaded from the resource at this address: loading it again (by any
    /// spelling of its name) gives the same table.
    from: Option<usize>,
}

static TABLES: Lock<Vec<Slot>> = Lock::new(Vec::new());

fn index(v: &[Slot], h: usize) -> Option<usize> {
    if h & 0xFF00_0000 != BASE {
        return None;
    }
    let i = (h & 0xFFFF).checked_sub(1)?;
    let s = v.get(i)?;
    (s.era == ((h >> 16) & 0xFF) as u8 && s.table.is_some()).then_some(i)
}

fn alloc(t: Vec<Accel>, from: Option<usize>) -> usize {
    TABLES.with(|v| {
        let i = match v.iter().position(|s| s.table.is_none()) {
            Some(i) => i,
            None => {
                if v.len() >= 0xFFFE {
                    return 0;
                }
                v.push(Slot { era: 0, table: None, from: None });
                v.len() - 1
            }
        };
        let s = &mut v[i];
        s.era = s.era.wrapping_add(1);
        s.table = Some(t);
        s.from = from;
        BASE | (usize::from(s.era) << 16) | (i + 1)
    })
}

fn entries(h: usize) -> Option<Vec<Accel>> {
    TABLES.with(|v| index(v, h).and_then(|i| v[i].table.clone()))
}

/// The ANSI form of an entry's key: a character entry's key is a
/// character of the code page in the A functions.
fn key_from_ansi(a: Accel) -> Accel {
    if a.virt & FVIRTKEY != 0 {
        return a;
    }
    let w = to_wide(&[a.key as u8]);
    Accel { key: w.first().copied().unwrap_or(a.key), ..a }
}

fn key_to_ansi(a: Accel) -> Accel {
    if a.virt & FVIRTKEY != 0 {
        return a;
    }
    let b = to_ansi(&[a.key]);
    Accel { key: u16::from(b.first().copied().unwrap_or(b'?')), ..a }
}

fn load(instance: usize, name: usize, ansi: bool) -> usize {
    let module = if instance == 0 { crate::menu::resource_module(0) } else { instance };
    let Some(b) = crate::menu::resource(module, 9, name, ansi) else { return 0 };
    let key = b.as_ptr() as usize;
    if let Some(h) = TABLES.with(|v| v.iter().position(|s| s.table.is_some() && s.from == Some(key)).map(|i| BASE | (usize::from(v[i].era) << 16) | (i + 1))) {
        return h;
    }
    let mut t = Vec::new();
    for e in b.chunks_exact(8) {
        let flags = u16::from_le_bytes([e[0], e[1]]);
        let key = u16::from_le_bytes([e[2], e[3]]);
        let cmd = u16::from_le_bytes([e[4], e[5]]);
        t.push(Accel { virt: (flags & 0x7F) as u8, key, cmd });
        if flags & 0x80 != 0 {
            break;
        }
    }
    alloc(t, Some(key))
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadAcceleratorsW(instance: usize, name: *const u16) -> usize {
    load(instance, name as usize, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadAcceleratorsA(instance: usize, name: *const u8) -> usize {
    load(instance, name as usize, true)
}

unsafe fn create(p: *const Accel, n: i32, ansi: bool) -> usize {
    if p.is_null() || n <= 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let mut t = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        // SAFETY: the caller's `n` entries.
        let a = unsafe { p.add(i).read_unaligned() };
        // Only the defined flags are kept (0xFF reads back as 0x7F).
        let a = Accel { virt: a.virt & 0x7F, ..a };
        t.push(if ansi { key_from_ansi(a) } else { a });
    }
    alloc(t, None)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAcceleratorTableW(p: *const Accel, n: i32) -> usize {
    // SAFETY: the caller's entries.
    unsafe { create(p, n, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAcceleratorTableA(p: *const Accel, n: i32) -> usize {
    // SAFETY: the caller's entries.
    unsafe { create(p, n, true) }
}

unsafe fn copy(h: usize, out: *mut Accel, n: i32, ansi: bool) -> i32 {
    let Some(t) = entries(h) else {
        set_error(ERROR_INVALID_ACCEL_HANDLE);
        return 0;
    };
    if out.is_null() {
        return t.len() as i32;
    }
    let k = t.len().min(n.max(0) as usize);
    for (i, a) in t.iter().take(k).enumerate() {
        // SAFETY: the caller's room for `n` entries.
        unsafe { out.add(i).write_unaligned(if ansi { key_to_ansi(*a) } else { *a }) };
    }
    k as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyAcceleratorTableW(h: usize, out: *mut Accel, n: i32) -> i32 {
    // SAFETY: the caller's room.
    unsafe { copy(h, out, n, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyAcceleratorTableA(h: usize, out: *mut Accel, n: i32) -> i32 {
    // SAFETY: the caller's room.
    unsafe { copy(h, out, n, true) }
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyAcceleratorTable(h: usize) -> i32 {
    let ok = TABLES.with(|v| match index(v, h) {
        Some(i) => {
            v[i].table = None;
            v[i].from = None;
            true
        }
        None => false,
    });
    if !ok {
        set_error(ERROR_INVALID_ACCEL_HANDLE);
    }
    i32::from(ok)
}

fn down(vk: i32) -> bool {
    crate::keyboard::GetKeyState(vk) < 0
}

/// Whether entry `a` is the key or character of message `msg`. The alt
/// key is the key state's (not lParam's context bit); control and shift
/// matter to key entries only, and all three must be as the entry says.
fn matches(a: &Accel, msg: u32, wp: usize) -> bool {
    let alt = down(0x12) == (a.virt & FALT != 0);
    if usize::from(a.key) != wp & 0xFFFF || !alt {
        return false;
    }
    if a.virt & FVIRTKEY != 0 {
        (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && down(0x10) == (a.virt & FSHIFT != 0) && down(0x11) == (a.virt & FCONTROL != 0)
    } else {
        msg == WM_CHAR || msg == WM_SYSCHAR
    }
}

const WM_UNINITMENUPOPUP: u32 = 0x0125;

/// Sends what choosing command `cmd` from the keyboard sends. When a menu
/// of the window has it, WM_INITMENU comes first, and WM_INITMENUPOPUP
/// for the bar's popup holding it (only that one, at its position) with
/// WM_UNINITMENUPOPUP after; the command itself is left out when the item
/// is grayed or disabled, the window is disabled or the mouse is
/// captured (TranslateAccelerator still says it translated the key). The
/// system menu's commands go as WM_SYSCOMMAND with lParam 0x10000.
fn fire(hwnd: usize, cmd: u16) {
    use crate::menu::{bar, with};
    let send = |m: u32, wp: usize, lp: isize| crate::window::send(hwnd, m, wp, lp, false);
    let id = u32::from(cmd);
    let blocked = crate::window::IsWindowEnabled(hwnd) == 0 || crate::input::capture() != 0;
    let usable = |menu: usize| {
        with(|t| t.find(menu, id, 0).and_then(|at| t.item(at).map(|i| i.state & (crate::menu::MF_GRAYED | crate::menu::MF_DISABLED) == 0)))
            .unwrap_or(false)
    };
    if let Some(sys) = bar::system_menu(hwnd, true) {
        if with(|t| t.find(sys, id, 0)).is_some() {
            bar::system_states(hwnd, sys);
            send(WM_INITMENU, sys, 0);
            send(WM_INITMENUPOPUP, sys, 0);
            if !blocked && usable(sys) {
                send(WM_SYSCOMMAND, usize::from(cmd), 0x10000);
            }
            send(WM_UNINITMENUPOPUP, sys, 0);
            return;
        }
    }
    if let Some(menu) = bar::bar_of(hwnd) {
        if with(|t| t.find(menu, id, 0)).is_some() {
            send(WM_INITMENU, menu, 0);
            // The bar's item holding the command: its popup, or itself.
            let top = with(|t| {
                let m = t.get(menu)?;
                for (p, it) in m.items.iter().enumerate() {
                    if it.sub != 0 && t.find(it.sub, id, 1).is_some() {
                        return Some(Some((p, it.sub)));
                    }
                    if it.id == id {
                        return Some(None);
                    }
                }
                None
            })
            .flatten();
            if let Some((p, sub)) = top {
                send(WM_INITMENUPOPUP, sub, p as isize);
            }
            // Asked now: the handlers may have changed the item.
            if !blocked && usable(menu) {
                send(WM_COMMAND, (id | (1 << 16)) as usize, 0);
            }
            if let Some((_, sub)) = top {
                send(WM_UNINITMENUPOPUP, sub, 0);
            }
            return;
        }
    }
    send(WM_COMMAND, (id | (1 << 16)) as usize, 0);
}

unsafe fn translate(hwnd: usize, h: usize, msg: *const crate::message::Msg) -> i32 {
    if msg.is_null() {
        return 0;
    }
    // SAFETY: the caller's MSG.
    let m = unsafe { msg.read() };
    if !matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_CHAR | WM_SYSCHAR) {
        return 0;
    }
    let Some(t) = entries(h) else {
        set_error(ERROR_INVALID_ACCEL_HANDLE);
        return 0;
    };
    if hwnd == 0 || query(hwnd).is_none() {
        return 0;
    }
    match t.iter().find(|a| matches(a, m.message, m.wparam)) {
        Some(a) => {
            fire(hwnd, a.cmd);
            1
        }
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateAcceleratorW(hwnd: usize, h: usize, msg: *const crate::message::Msg) -> i32 {
    // SAFETY: the caller's MSG.
    unsafe { translate(hwnd, h, msg) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateAcceleratorA(hwnd: usize, h: usize, msg: *const crate::message::Msg) -> i32 {
    // SAFETY: the caller's MSG.
    unsafe { translate(hwnd, h, msg) }
}
