//! Window classes: RegisterClass(Ex), UnregisterClass, GetClassInfo(Ex),
//! the class longs and GetClassName. The classes themselves are kept by
//! the kernel; class names are atoms of the window manager's own atom
//! table, the one RegisterWindowMessage uses (measured on Windows: a class
//! and a registered message of the same name have the same number).
//!
//! A class's menu name is copied when it is registered or set, in both
//! kinds: each caller reads it back in its own kind (an ANSI class read
//! with GetClassInfoW gives wide text, measured). Resource ids are kept as
//! they are.

use crate::procs;
use crate::sys::*;
use alloc::vec;
use alloc::vec::Vec;
use opos_winabi::user as abi;

/// WNDCLASSEXW and WNDCLASSEXA (the strings differ in kind only).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WndClassEx {
    pub size: u32,
    pub style: u32,
    pub wndproc: usize,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu_name: usize,
    pub class_name: usize,
    pub icon_small: usize,
}

/// WNDCLASSW and WNDCLASSA.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WndClass {
    pub style: u32,
    pub wndproc: usize,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu_name: usize,
    pub class_name: usize,
}

const GCLP_WNDPROC: i32 = -24;
const GCLP_MENUNAME: i32 = -8;

// --------------------------------------------------------- menu names ----

/// A class's menu name, copied in both kinds. The kernel keeps the address
/// of `ansi`; the copies are never freed (Windows's old name stays
/// readable after SetClassLongPtr, measured).
struct MenuName {
    ansi: Vec<u8>,
    wide: Vec<u16>,
}

static MENU_NAMES: Lock<Vec<MenuName>> = Lock::new(Vec::new());

/// Copies a caller's menu name of kind `ansi` and gives the value the
/// kernel keeps for it.
///
/// # Safety
/// `p` is a resource id or a terminated string of that kind.
unsafe fn keep_menu_name(p: usize, ansi: bool) -> u64 {
    if p < 0x10000 {
        return p as u64;
    }
    let m = if ansi {
        // SAFETY: the caller's string.
        let b = unsafe { bytes_z(p as *const u8) };
        let mut a = b.to_vec();
        a.push(0);
        MenuName { ansi: a, wide: to_wide_z(b) }
    } else {
        // SAFETY: the caller's string.
        let w = unsafe { wide_z(p as *const u16) };
        let mut v = w.to_vec();
        v.push(0);
        MenuName { ansi: to_ansi_z(w), wide: v }
    };
    let key = m.ansi.as_ptr() as u64;
    MENU_NAMES.with(|t| t.push(m));
    key
}

/// The menu name the kernel keeps, as a caller of kind `ansi` sees it.
fn menu_name_for(v: u64, ansi: bool) -> u64 {
    if v < 0x10000 {
        return v;
    }
    MENU_NAMES.with(|t| {
        t.iter()
            .find(|m| m.ansi.as_ptr() as u64 == v)
            .map_or(v, |m| if ansi { m.ansi.as_ptr() as u64 } else { m.wide.as_ptr() as u64 })
    })
}

fn register(c: &WndClassEx, ansi: bool) -> u16 {
    if c.class_name == 0 || c.wndproc == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // Windows refuses classes registered for user32 itself (its own
    // classes live there).
    if c.instance != 0 && c.instance == crate::module() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    if c.class_name < 0x10000 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's class name.
    let name = unsafe { NameArg::new(c.class_name, ansi) };
    let (proc_, unicode) = procs::real(c.wndproc, !ansi);
    let info = abi::ClassInfo {
        style: c.style,
        flags: if unicode { abi::UNICODE } else { 0 },
        wndproc: proc_ as u64,
        cls_extra: c.cls_extra,
        wnd_extra: c.wnd_extra,
        instance: c.instance as u64,
        icon: c.icon as u64,
        cursor: c.cursor as u64,
        background: c.background as u64,
        // SAFETY: the caller's menu name.
        menu_name: unsafe { keep_menu_name(c.menu_name, ansi) },
        icon_small: c.icon_small as u64,
        ..Default::default()
    };
    let (p, len) = name.args();
    let mut atom = 0u64;
    // SAFETY: valid structures and the name's units.
    let s = unsafe { NtUserRegisterClass(&info as *const _ as usize, p, len, &mut atom as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    atom as u16
}

unsafe fn register_ex(c: *const WndClassEx, ansi: bool) -> u16 {
    if c.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    let c = unsafe { c.read() };
    if c.size as usize != size_of::<WndClassEx>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    register(&c, ansi)
}

unsafe fn register_plain(c: *const WndClass, ansi: bool) -> u16 {
    if c.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's structure.
    let c = unsafe { c.read() };
    let ex = WndClassEx {
        size: size_of::<WndClassEx>() as u32,
        style: c.style,
        wndproc: c.wndproc,
        cls_extra: c.cls_extra,
        wnd_extra: c.wnd_extra,
        instance: c.instance,
        icon: c.icon,
        cursor: c.cursor,
        background: c.background,
        menu_name: c.menu_name,
        class_name: c.class_name,
        icon_small: 0,
    };
    register(&ex, ansi)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassExW(c: *const WndClassEx) -> u16 {
    // SAFETY: forwarded.
    unsafe { register_ex(c, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassExA(c: *const WndClassEx) -> u16 {
    // SAFETY: forwarded.
    unsafe { register_ex(c, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassW(c: *const WndClass) -> u16 {
    // SAFETY: forwarded.
    unsafe { register_plain(c, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClassA(c: *const WndClass) -> u16 {
    // SAFETY: forwarded.
    unsafe { register_plain(c, true) }
}

unsafe fn unregister(name: usize, instance: usize, ansi: bool) -> i32 {
    // SAFETY: the caller's name.
    let n = unsafe { NameArg::new(name, ansi) };
    let (p, len) = n.args();
    // SAFETY: the name's units.
    let s = unsafe { NtUserUnregisterClass(p, len, instance) };
    i32::from(check(s).is_ok())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterClassW(name: *const u16, instance: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { unregister(name as usize, instance, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UnregisterClassA(name: *const u8, instance: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { unregister(name as usize, instance, true) }
}

/// The class's information as a caller of kind `ansi` sees it.
unsafe fn info_of(instance: usize, name: usize, ansi: bool) -> Option<abi::ClassInfo> {
    // SAFETY: the caller's name.
    let n = unsafe { NameArg::new(name, ansi) };
    let (p, len) = n.args();
    let mut info = abi::ClassInfo::default();
    // SAFETY: the name's units and a valid out structure.
    let s = unsafe { NtUserGetClassInfo(p, len, instance, &mut info as *mut _ as usize) };
    check(s).ok()?;
    // A system class with an ANSI procedure gives it to ANSI callers
    // (#32770: DefDlgProcA, measured).
    info.menu_name = menu_name_for(info.menu_name, ansi);
    info.wndproc = if ansi && info.wndproc_ansi != 0 { info.wndproc_ansi } else { procs::visible(info.wndproc as usize, info.flags & abi::UNICODE != 0, !ansi) as u64 };
    Some(info)
}

unsafe fn class_info_ex(instance: usize, name: usize, out: *mut WndClassEx, ansi: bool) -> u32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: forwarded.
    let Some(i) = (unsafe { info_of(instance, name, ansi) }) else { return 0 };
    // SAFETY: the caller's structure (its size field is left alone).
    unsafe {
        let o = &mut *out;
        o.style = i.style;
        o.wndproc = i.wndproc as usize;
        o.cls_extra = i.cls_extra;
        o.wnd_extra = i.wnd_extra;
        o.instance = i.instance as usize;
        o.icon = i.icon as usize;
        o.cursor = i.cursor as usize;
        o.background = i.background as usize;
        o.menu_name = i.menu_name as usize;
        o.class_name = name;
        o.icon_small = i.icon_small as usize;
    }
    i.atom
}

unsafe fn class_info(instance: usize, name: usize, out: *mut WndClass, ansi: bool) -> u32 {
    if out.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: forwarded.
    let Some(i) = (unsafe { info_of(instance, name, ansi) }) else { return 0 };
    // SAFETY: the caller's structure.
    unsafe {
        out.write(WndClass {
            style: i.style,
            wndproc: i.wndproc as usize,
            cls_extra: i.cls_extra,
            wnd_extra: i.wnd_extra,
            instance: i.instance as usize,
            icon: i.icon as usize,
            cursor: i.cursor as usize,
            background: i.background as usize,
            menu_name: i.menu_name as usize,
            class_name: name,
        });
    }
    i.atom
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoExW(instance: usize, name: *const u16, out: *mut WndClassEx) -> u32 {
    // SAFETY: forwarded.
    unsafe { class_info_ex(instance, name as usize, out, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoExA(instance: usize, name: *const u8, out: *mut WndClassEx) -> u32 {
    // SAFETY: forwarded.
    unsafe { class_info_ex(instance, name as usize, out, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoW(instance: usize, name: *const u16, out: *mut WndClass) -> u32 {
    // SAFETY: forwarded.
    unsafe { class_info(instance, name as usize, out, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassInfoA(instance: usize, name: *const u8, out: *mut WndClass) -> u32 {
    // SAFETY: forwarded.
    unsafe { class_info(instance, name as usize, out, true) }
}

// -------------------------------------------------------- class longs ----

/// Gets or sets a class long of `size` bytes for a caller of kind `ansi`.
fn class_long(hwnd: usize, index: i32, value: usize, set: bool, size: u32, ansi: bool) -> usize {
    let mut flags = size;
    if set {
        flags |= abi::LONG_SET;
    }
    let mut v = value;
    if index == GCLP_WNDPROC && set {
        let (p, u) = procs::real(value, !ansi);
        v = p;
        if !u {
            flags |= abi::LONG_ANSI;
        }
    } else if ansi {
        flags |= abi::LONG_ANSI;
    }
    if index == GCLP_MENUNAME && set {
        // SAFETY: the caller's menu name.
        v = unsafe { keep_menu_name(value, ansi) } as usize;
    }
    let mut out = [0u64; 2];
    // SAFETY: a valid out pair.
    let s = unsafe { NtUserClassLong(hwnd, index as isize as usize, v, flags as usize, out.as_mut_ptr() as usize) };
    if check(s).is_err() {
        return 0;
    }
    if index == GCLP_WNDPROC {
        return procs::visible(out[0] as usize, out[1] != 0, !ansi);
    }
    if index == GCLP_MENUNAME {
        return menu_name_for(out[0], ansi) as usize;
    }
    out[0] as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongPtrW(hwnd: usize, index: i32) -> usize {
    class_long(hwnd, index, 0, false, 8, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongPtrA(hwnd: usize, index: i32) -> usize {
    class_long(hwnd, index, 0, false, 8, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongPtrW(hwnd: usize, index: i32, value: isize) -> usize {
    class_long(hwnd, index, value as usize, true, 8, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongPtrA(hwnd: usize, index: i32, value: isize) -> usize {
    class_long(hwnd, index, value as usize, true, 8, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongW(hwnd: usize, index: i32) -> u32 {
    class_long(hwnd, index, 0, false, 4, false) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassLongA(hwnd: usize, index: i32) -> u32 {
    class_long(hwnd, index, 0, false, 4, true) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongW(hwnd: usize, index: i32, value: i32) -> u32 {
    class_long(hwnd, index, value as isize as usize, true, 4, false) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassLongA(hwnd: usize, index: i32, value: i32) -> u32 {
    class_long(hwnd, index, value as isize as usize, true, 4, true) as u32
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClassWord(hwnd: usize, index: i32) -> u16 {
    class_long(hwnd, index, 0, false, 2, false) as u16
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClassWord(hwnd: usize, index: i32, value: u16) -> u16 {
    class_long(hwnd, index, usize::from(value), true, 2, false) as u16
}

// --------------------------------------------------------- class names ----

/// The class name of `hwnd`, or None with the last error set.
pub fn class_name(hwnd: usize) -> Option<Vec<u16>> {
    let mut buf = vec![0u16; 256];
    let mut n = 0u64;
    // SAFETY: a buffer of 256 units.
    let s = unsafe { NtUserGetClassName(hwnd, buf.as_mut_ptr() as usize, buf.len(), &mut n as *mut u64 as usize) };
    check(s).ok()?;
    buf.truncate((n as usize).min(256));
    Some(buf)
}

unsafe fn get_class_name(hwnd: usize, buf: usize, cap: i32, ansi: bool) -> i32 {
    let Some(name) = class_name(hwnd) else { return 0 };
    if cap <= 0 || buf == 0 {
        return 0;
    }
    // SAFETY: the caller's buffer of `cap` units.
    unsafe {
        if ansi { copy_out(buf as *mut u8, cap as usize, &to_ansi(&name)) as i32 } else { copy_out(buf as *mut u16, cap as usize, &name) as i32 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassNameW(hwnd: usize, buf: *mut u16, cap: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get_class_name(hwnd, buf as usize, cap, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClassNameA(hwnd: usize, buf: *mut u8, cap: i32) -> i32 {
    // SAFETY: forwarded.
    unsafe { get_class_name(hwnd, buf as usize, cap, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RealGetWindowClassW(hwnd: usize, buf: *mut u16, cap: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { get_class_name(hwnd, buf as usize, cap as i32, false) as u32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RealGetWindowClassA(hwnd: usize, buf: *mut u8, cap: u32) -> u32 {
    // SAFETY: forwarded.
    unsafe { get_class_name(hwnd, buf as usize, cap as i32, true) as u32 }
}
