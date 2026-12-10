//! Menus as data: handles, items, and the calls that build, change and
//! ask about them (CreateMenu, AppendMenu, InsertMenu(Item),
//! ModifyMenu, Get/SetMenuItemInfo, GetMenuState, GetMenuString,
//! CheckMenuItem, EnableMenuItem, CheckMenuRadioItem, the default item,
//! Get/SetMenuInfo, DeleteMenu, RemoveMenu, DestroyMenu), and menus from
//! MENU and MENUEX templates (LoadMenu, LoadMenuIndirect).
//!
//! Menus belong to the process (a table here; the kernel knows nothing of
//! them): a handle is `BASE | generation << 16 | slot + 1`. What was
//! measured on Windows 11 (win/tests/c/menudata.c) and is kept here:
//!
//! * A separator's state always has MFS_GRAYED (3); a string item given a
//!   NULL string becomes a separator (AppendMenu, and MIIM_STRING with
//!   NULL); AppendMenu ignores MF_DEFAULT.
//! * A popup item made by AppendMenu/InsertMenu/a MENU template has the
//!   submenu's handle as its id (one made by InsertMenuItem without
//!   MIIM_ID has 0, a MENUEX one its template's id); GetMenuItemID of a
//!   popup is -1; GetMenuState of one is its count << 8 | MF_POPUP | its
//!   flags' low byte; an item with a bitmap (hbmpItem) adds 0x20000000.
//! * MF_POPUP with something that is not a menu makes a string item with
//!   that number as its id, and sets ERROR_INVALID_MENU_HANDLE.
//! * Commands are looked for depth first, in order, inside each popup
//!   before the items after it. InsertMenu before a command that is
//!   missing, or at a position past the end, appends; InsertMenuItem fails
//!   there (ERROR_INVALID_PARAMETER).
//! * ModifyMenu keeps the item's submenu (unless given MF_POPUP) and, for
//!   MF_SEPARATOR, its text; SetMenuItemInfo with MIIM_SUBMENU destroys
//!   the submenu it replaces; DeleteMenu destroys an item's submenu,
//!   RemoveMenu does not.
//! * GetMenuItemInfo: MIIM_TYPE gives the type, the text of a string item
//!   (else a NULL pointer and no length) and the bitmap; MIIM_STRING gives
//!   the text or an empty one; a short buffer gets what fits, its length
//!   in `cch`; no buffer (or `cch` 0) gets only the length. `cbSize` must
//!   be the structure's, or the size before `hbmpItem` (Windows 98's).

pub mod accel;
pub mod bar;
pub mod track;

use crate::sys::*;
use alloc::vec::Vec;

pub const MF_GRAYED: u32 = 0x1;
pub const MF_DISABLED: u32 = 0x2;
pub const MF_BITMAP: u32 = 0x4;
pub const MF_CHECKED: u32 = 0x8;
pub const MF_POPUP: u32 = 0x10;
pub const MF_MENUBARBREAK: u32 = 0x20;
pub const MF_MENUBREAK: u32 = 0x40;
pub const MF_HILITE: u32 = 0x80;
pub const MF_END: u32 = 0x80;
pub const MF_OWNERDRAW: u32 = 0x100;
pub const MF_USECHECKBITMAPS: u32 = 0x200;
pub const MF_BYPOSITION: u32 = 0x400;
pub const MF_SEPARATOR: u32 = 0x800;
pub const MF_DEFAULT: u32 = 0x1000;
pub const MF_SYSMENU: u32 = 0x2000;
pub const MF_RIGHTJUSTIFY: u32 = 0x4000;
pub const MF_MOUSESELECT: u32 = 0x8000;

pub const MFT_BITMAP: u32 = 0x4;
pub const MFT_OWNERDRAW: u32 = 0x100;
pub const MFT_RADIOCHECK: u32 = 0x200;
pub const MFT_SEPARATOR: u32 = 0x800;
pub const MFT_RIGHTJUSTIFY: u32 = 0x4000;
pub const MFS_GRAYED: u32 = 0x3;
pub const MFS_DEFAULT: u32 = 0x1000;

const MIIM_STATE: u32 = 0x1;
const MIIM_ID: u32 = 0x2;
const MIIM_SUBMENU: u32 = 0x4;
const MIIM_CHECKMARKS: u32 = 0x8;
const MIIM_TYPE: u32 = 0x10;
const MIIM_DATA: u32 = 0x20;
const MIIM_STRING: u32 = 0x40;
const MIIM_BITMAP: u32 = 0x80;
const MIIM_FTYPE: u32 = 0x100;

/// The type bits an item keeps.
const TYPE_BITS: u32 = 0x6B64;
/// The state bits an item keeps.
const STATE_BITS: u32 = 0x108B;

pub const ERROR_INVALID_MENU_HANDLE: u32 = 1401;
pub const ERROR_MENU_ITEM_NOT_FOUND: u32 = 1456;

/// MNS_NOCHECK, MNS_NOTIFYBYPOS (MENUINFO's styles).
pub const MNS_NOCHECK: u32 = 0x8000_0000;
pub const MNS_NOTIFYBYPOS: u32 = 0x0800_0000;

/// One item.
#[derive(Clone, Default)]
pub struct Item {
    pub ty: u32,
    pub state: u32,
    pub id: u32,
    pub sub: usize,
    pub checked: usize,
    pub unchecked: usize,
    pub data: usize,
    /// The string (None: the item has none, as a separator or a bitmap).
    pub text: Option<Vec<u16>>,
    pub bmp: usize,
    /// Where the item is: in a bar, window coordinates; in a popup, the
    /// popup's (inside its 3-pixel frame).
    pub rect: [i32; 4],
    /// An owner-drawn item's size, once WM_MEASUREITEM gave it.
    pub measured: Option<(i32, i32)>,
}

impl Item {
    pub fn separator(&self) -> bool {
        self.ty & MFT_SEPARATOR != 0
    }

    pub fn disabled(&self) -> bool {
        self.state & MFS_GRAYED != 0
    }

    /// The label (before a tab) and the accelerator text (after it).
    pub fn label(&self) -> (&[u16], &[u16]) {
        let t = self.text.as_deref().unwrap_or(&[]);
        match t.iter().position(|&c| c == 9 || c == 8) {
            Some(i) => (&t[..i], &t[i + 1..]),
            None => (t, &[]),
        }
    }

    /// The item's mnemonic (the character after a single '&'), in upper
    /// case.
    pub fn mnemonic(&self) -> Option<u16> {
        let (l, _) = self.label();
        let mut i = 0;
        while i + 1 < l.len() {
            if l[i] == u16::from(b'&') {
                if l[i + 1] != u16::from(b'&') {
                    return Some(upper(l[i + 1]));
                }
                i += 1;
            }
            i += 1;
        }
        None
    }
}

pub fn upper(c: u16) -> u16 {
    opos_rtl::nls::upper(c)
}

/// One menu.
#[derive(Default)]
pub struct Menu {
    pub items: Vec<Item>,
    pub popup: bool,
    pub style: u32,
    pub max_height: u32,
    pub brush: usize,
    pub help: u32,
    pub data: usize,
    /// The size its layout gives (a popup's, inside the frame; a bar's
    /// height), and whether it is up to date.
    pub size: (i32, i32),
    pub laid: bool,
    /// The window showing it: its popup window while it is open, or the
    /// window whose bar it is.
    pub hwnd: usize,
    /// A system menu (its items send WM_SYSCOMMAND).
    pub system: bool,
}

const BASE: usize = 0x0100_0000;

struct Slot {
    era: u8,
    menu: Option<Menu>,
}

pub struct Table {
    slots: Vec<Slot>,
}

impl Table {
    fn index(&self, h: usize) -> Option<usize> {
        if h & 0xFF00_0000 != BASE {
            return None;
        }
        let slot = (h & 0xFFFF).checked_sub(1)?;
        let s = self.slots.get(slot)?;
        (s.era == ((h >> 16) & 0xFF) as u8 && s.menu.is_some()).then_some(slot)
    }

    pub fn get(&self, h: usize) -> Option<&Menu> {
        self.index(h).and_then(|i| self.slots[i].menu.as_ref())
    }

    pub fn get_mut(&mut self, h: usize) -> Option<&mut Menu> {
        self.index(h).and_then(|i| self.slots[i].menu.as_mut())
    }

    pub fn valid(&self, h: usize) -> bool {
        self.index(h).is_some()
    }

    fn alloc(&mut self, m: Menu) -> usize {
        let i = match self.slots.iter().position(|s| s.menu.is_none()) {
            Some(i) => i,
            None => {
                if self.slots.len() >= 0xFFFE {
                    return 0;
                }
                self.slots.push(Slot { era: 0, menu: None });
                self.slots.len() - 1
            }
        };
        let s = &mut self.slots[i];
        s.era = s.era.wrapping_add(1);
        s.menu = Some(m);
        BASE | (usize::from(s.era) << 16) | (i + 1)
    }

    /// Destroys a menu and its submenus.
    pub fn destroy(&mut self, h: usize, depth: u32) {
        let Some(i) = self.index(h) else { return };
        let Some(m) = self.slots[i].menu.take() else { return };
        if depth < 32 {
            for it in &m.items {
                if it.sub != 0 {
                    self.destroy(it.sub, depth + 1);
                }
            }
        }
    }

    /// The item with command `id` in `h` or its submenus: (menu, position).
    pub fn find(&self, h: usize, id: u32, depth: u32) -> Option<(usize, usize)> {
        let m = self.get(h)?;
        for (pos, it) in m.items.iter().enumerate() {
            if it.sub != 0 && depth < 32 {
                if let Some(r) = self.find(it.sub, id, depth + 1) {
                    return Some(r);
                }
            }
            if it.id == id {
                return Some((h, pos));
            }
        }
        None
    }

    /// The item `item` (a position or a command) of `h`.
    pub fn locate(&self, h: usize, item: u32, bypos: bool) -> Option<(usize, usize)> {
        if bypos {
            let m = self.get(h)?;
            ((item as usize) < m.items.len()).then_some((h, item as usize))
        } else {
            self.find(h, item, 0)
        }
    }

    pub fn item_mut(&mut self, at: (usize, usize)) -> Option<&mut Item> {
        self.get_mut(at.0).and_then(|m| m.items.get_mut(at.1))
    }

    pub fn item(&self, at: (usize, usize)) -> Option<&Item> {
        self.get(at.0).and_then(|m| m.items.get(at.1))
    }

    /// Forgets the layout of `h` (its items changed).
    pub fn changed(&mut self, h: usize) {
        if let Some(m) = self.get_mut(h) {
            m.laid = false;
        }
    }
}

pub static MENUS: Lock<Table> = Lock::new(Table { slots: Vec::new() });

pub fn with<R>(f: impl FnOnce(&mut Table) -> R) -> R {
    MENUS.with(f)
}

pub fn valid(h: usize) -> bool {
    with(|t| t.valid(h))
}

/// A copy of menu `h`'s items.
pub fn items(h: usize) -> Option<Vec<Item>> {
    with(|t| t.get(h).map(|m| m.items.clone()))
}

pub fn create(popup: bool) -> usize {
    let h = with(|t| t.alloc(Menu { popup, ..Default::default() }));
    if h == 0 {
        set_error(ERROR_NOT_ENOUGH_MEMORY);
    }
    h
}

fn bad_menu<T>(v: T) -> T {
    set_error(ERROR_INVALID_MENU_HANDLE);
    v
}

// ------------------------------------------------------------- strings ----

/// A string argument of the caller's kind.
///
/// # Safety
/// `p` is null or a terminated string.
unsafe fn arg_text(p: usize, ansi: bool) -> Option<Vec<u16>> {
    if p == 0 {
        return None;
    }
    // SAFETY: the caller's string.
    Some(unsafe { if ansi { to_wide(bytes_z(p as *const u8)) } else { wide_z(p as *const u16).to_vec() } })
}

/// Copies `text` into a caller's buffer of `cap` characters of the kind
/// `ansi` says, as GetMenuString and GetMenuItemInfo do: (characters
/// copied, the text's whole length).
///
/// # Safety
/// `buf` has room for `cap` characters.
unsafe fn put_text(buf: usize, cap: usize, text: &[u16], ansi: bool) -> (usize, usize) {
    if ansi {
        let a = to_ansi(text);
        if buf == 0 || cap == 0 {
            return (a.len(), a.len());
        }
        // SAFETY: the caller's buffer.
        (unsafe { copy_out(buf as *mut u8, cap, &a) }, a.len())
    } else {
        if buf == 0 || cap == 0 {
            return (text.len(), text.len());
        }
        // SAFETY: the caller's buffer.
        (unsafe { copy_out(buf as *mut u16, cap, text) }, text.len())
    }
}

// ---------------------------------------------------- building menus ----

#[unsafe(no_mangle)]
pub extern "system" fn CreateMenu() -> usize {
    create(false)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePopupMenu() -> usize {
    create(true)
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyMenu(h: usize) -> i32 {
    let ok = with(|t| {
        if !t.valid(h) {
            return false;
        }
        t.destroy(h, 0);
        true
    });
    if !ok {
        return bad_menu(0);
    }
    crate::menu::bar::forget_menu(h);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn IsMenu(h: usize) -> i32 {
    if valid(h) { 1 } else { bad_menu(0) }
}

/// An item made from MF_* flags and AppendMenu's "new item" argument;
/// Err(()) if MF_POPUP names something that is not a menu (the item is
/// still made, as a string with that number as its id).
///
/// # Safety
/// `new` is what the flags say: a string of the caller's kind, a bitmap,
/// or a value.
unsafe fn item_of(t: &Table, flags: u32, id: usize, new: usize, ansi: bool) -> (Item, bool) {
    let mut it = Item {
        ty: flags & (MF_BITMAP | MF_OWNERDRAW | MF_SEPARATOR | MF_MENUBARBREAK | MF_MENUBREAK | MF_RIGHTJUSTIFY | MF_USECHECKBITMAPS | 0x2000),
        state: flags & (MF_GRAYED | MF_DISABLED | MF_CHECKED | MF_HILITE),
        id: id as u32,
        ..Default::default()
    };
    let mut ok = true;
    if flags & MF_POPUP != 0 {
        if t.valid(id) {
            it.sub = id;
        } else {
            ok = false;
        }
    }
    if it.ty & MF_BITMAP != 0 {
        it.bmp = new;
    } else if it.ty & MF_OWNERDRAW != 0 {
        it.data = new;
    } else if it.ty & MF_SEPARATOR == 0 {
        // SAFETY: the caller's string.
        match unsafe { arg_text(new, ansi) } {
            Some(s) => it.text = Some(s),
            None => it.ty |= MFT_SEPARATOR,
        }
    }
    if it.separator() {
        it.state |= MFS_GRAYED;
    }
    (it, ok)
}

/// InsertMenu: before item `at` (a position or a command); past the end,
/// or before a missing command, the item is appended.
///
/// # Safety
/// As for [`item_of`].
unsafe fn insert(h: usize, at: u32, flags: u32, id: usize, new: usize, ansi: bool) -> i32 {
    let r = with(|t| {
        if !t.valid(h) {
            return Err(());
        }
        // SAFETY: as the caller says.
        let (it, ok) = unsafe { item_of(t, flags, id, new, ansi) };
        let place = if at == u32::MAX && flags & MF_BYPOSITION != 0 { None } else { t.locate(h, at, flags & MF_BYPOSITION != 0) };
        let (m, pos) = place.unwrap_or((h, usize::MAX));
        let menu = t.get_mut(m).ok_or(())?;
        let pos = pos.min(menu.items.len());
        menu.items.insert(pos, it);
        menu.laid = false;
        Ok(ok)
    });
    match r {
        Err(()) => bad_menu(0),
        Ok(ok) => {
            if !ok {
                set_error(ERROR_INVALID_MENU_HANDLE);
            }
            1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AppendMenuW(h: usize, flags: u32, id: usize, new: *const u16) -> i32 {
    // SAFETY: the caller's item.
    unsafe { insert(h, u32::MAX, (flags & !MF_DEFAULT) | MF_BYPOSITION, id, new as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AppendMenuA(h: usize, flags: u32, id: usize, new: *const u8) -> i32 {
    // SAFETY: the caller's item.
    unsafe { insert(h, u32::MAX, (flags & !MF_DEFAULT) | MF_BYPOSITION, id, new as usize, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuW(h: usize, at: u32, flags: u32, id: usize, new: *const u16) -> i32 {
    // SAFETY: the caller's item.
    unsafe { insert(h, at, flags & !MF_DEFAULT, id, new as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuA(h: usize, at: u32, flags: u32, id: usize, new: *const u8) -> i32 {
    // SAFETY: the caller's item.
    unsafe { insert(h, at, flags & !MF_DEFAULT, id, new as usize, true) }
}

/// ModifyMenu: the item gets the flags' type and state, the id, and what
/// `new` says; it keeps its submenu unless given MF_POPUP, and its text
/// when it becomes a separator.
unsafe fn modify(h: usize, at: u32, flags: u32, id: usize, new: usize, ansi: bool) -> i32 {
    let r = with(|t| {
        if !t.valid(h) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        let place = t.locate(h, at, flags & MF_BYPOSITION != 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
        // SAFETY: as the caller says.
        let (mut it, ok) = unsafe { item_of(t, flags & !MF_DEFAULT, id, new, ansi) };
        let old = t.item(place).cloned().unwrap_or_default();
        if flags & MF_POPUP == 0 {
            it.sub = old.sub;
        }
        if it.separator() && flags & MF_SEPARATOR != 0 {
            it.text = old.text;
        }
        if let Some(slot) = t.item_mut(place) {
            *slot = it;
        }
        t.changed(place.0);
        Ok(ok)
    });
    match r {
        Err(e) => {
            set_error(e);
            0
        }
        Ok(ok) => {
            if !ok {
                set_error(ERROR_INVALID_MENU_HANDLE);
            }
            1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyMenuW(h: usize, at: u32, flags: u32, id: usize, new: *const u16) -> i32 {
    // SAFETY: the caller's item.
    unsafe { modify(h, at, flags, id, new as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyMenuA(h: usize, at: u32, flags: u32, id: usize, new: *const u8) -> i32 {
    // SAFETY: the caller's item.
    unsafe { modify(h, at, flags, id, new as usize, true) }
}

fn remove(h: usize, at: u32, flags: u32, destroy: bool) -> i32 {
    let r = with(|t| {
        if !t.valid(h) {
            return Err(());
        }
        let Some((m, pos)) = t.locate(h, at, flags & MF_BYPOSITION != 0) else { return Ok(false) };
        let Some(menu) = t.get_mut(m) else { return Ok(false) };
        let it = menu.items.remove(pos);
        menu.laid = false;
        if destroy && it.sub != 0 {
            t.destroy(it.sub, 0);
        }
        Ok(true)
    });
    match r {
        Err(()) => bad_menu(0),
        Ok(ok) => i32::from(ok),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteMenu(h: usize, at: u32, flags: u32) -> i32 {
    remove(h, at, flags, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveMenu(h: usize, at: u32, flags: u32) -> i32 {
    remove(h, at, flags, false)
}

// --------------------------------------------------------- asking ----

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuItemCount(h: usize) -> i32 {
    match with(|t| t.get(h).map(|m| m.items.len() as i32)) {
        Some(n) => n,
        None => bad_menu(-1),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuItemID(h: usize, pos: i32) -> u32 {
    match with(|t| t.get(h).map(|m| m.items.get(pos as u32 as usize).map(|i| if i.sub != 0 { u32::MAX } else { i.id }))) {
        None => bad_menu(u32::MAX),
        Some(None) => {
            set_error(ERROR_INVALID_PARAMETER);
            u32::MAX
        }
        Some(Some(id)) => id,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSubMenu(h: usize, pos: i32) -> usize {
    match with(|t| t.get(h).map(|m| m.items.get(pos as u32 as usize).map_or(0, |i| i.sub))) {
        None => bad_menu(0),
        Some(s) => s,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuState(h: usize, item: u32, flags: u32) -> u32 {
    let r = with(|t| {
        t.get(h)?;
        let Some(at) = t.locate(h, item, flags & MF_BYPOSITION != 0) else { return Some(u32::MAX) };
        let it = t.item(at)?;
        if it.sub != 0 {
            let n = t.get(it.sub).map_or(0, |m| m.items.len()) as u32;
            return Some(((it.ty | it.state) & 0xFF) | MF_POPUP | (n << 8));
        }
        Some(it.ty | it.state | if it.bmp != 0 { 0x2000_0000 } else { 0 })
    });
    match r {
        None => bad_menu(u32::MAX),
        Some(v) => v,
    }
}

unsafe fn get_string(h: usize, item: u32, buf: usize, cap: i32, flags: u32, ansi: bool) -> i32 {
    let r = with(|t| {
        if !t.valid(h) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        let at = t.locate(h, item, flags & MF_BYPOSITION != 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
        Ok(t.item(at).and_then(|i| i.text.clone()).unwrap_or_default())
    });
    match r {
        Err(e) => {
            // A missing item still empties the caller's buffer.
            if e == ERROR_MENU_ITEM_NOT_FOUND && buf != 0 && cap > 0 {
                // SAFETY: the caller's buffer of `cap` characters.
                unsafe {
                    if ansi {
                        (buf as *mut u8).write(0);
                    } else {
                        (buf as *mut u16).write(0);
                    }
                }
            }
            set_error(e);
            0
        }
        Ok(text) => {
            // SAFETY: the caller's buffer of `cap` characters.
            let (n, len) = unsafe { put_text(buf, cap.max(0) as usize, &text, ansi) };
            if buf == 0 || cap <= 0 { len as i32 } else { n as i32 }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuStringW(h: usize, item: u32, buf: *mut u16, cap: i32, flags: u32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { get_string(h, item, buf as usize, cap, flags, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuStringA(h: usize, item: u32, buf: *mut u8, cap: i32, flags: u32) -> i32 {
    // SAFETY: the caller's buffer.
    unsafe { get_string(h, item, buf as usize, cap, flags, true) }
}

/// MENUITEMINFO (A and W have the same layout on x64).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ItemInfo {
    size: u32,
    mask: u32,
    ty: u32,
    state: u32,
    id: u32,
    sub: usize,
    checked: usize,
    unchecked: usize,
    data: usize,
    text: usize,
    cch: u32,
    bmp: usize,
}

const INFO_SIZE: u32 = 80;
/// The structure as it was before `hbmpItem` (Windows 98's).
const INFO_OLD_SIZE: u32 = 72;

/// Reads a caller's MENUITEMINFO: None (ERROR_INVALID_PARAMETER) for a
/// size that is neither.
///
/// # Safety
/// `p` is null or the caller's structure.
unsafe fn read_info(p: usize) -> Option<ItemInfo> {
    if p == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return None;
    }
    // SAFETY: the structure starts with its size.
    let size = unsafe { (p as *const u32).read_unaligned() };
    if size != INFO_SIZE && size != INFO_OLD_SIZE {
        set_error(ERROR_INVALID_PARAMETER);
        return None;
    }
    let mut i = ItemInfo::default();
    // SAFETY: `size` bytes of the caller's structure.
    unsafe { core::ptr::copy_nonoverlapping(p as *const u8, &mut i as *mut ItemInfo as *mut u8, size as usize) };
    Some(i)
}

unsafe fn get_item_info(h: usize, item: u32, bypos: i32, p: usize, ansi: bool) -> i32 {
    // SAFETY: the caller's structure.
    let Some(mut info) = (unsafe { read_info(p) }) else { return 0 };
    let r = with(|t| {
        if !t.valid(h) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        let at = t.locate(h, item, bypos != 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
        t.item(at).cloned().ok_or(ERROR_MENU_ITEM_NOT_FOUND)
    });
    let it = match r {
        Ok(i) => i,
        Err(e) => {
            set_error(e);
            return 0;
        }
    };
    let m = info.mask;
    if m & MIIM_STATE != 0 {
        info.state = it.state;
    }
    if m & MIIM_ID != 0 {
        info.id = it.id;
    }
    // hSubMenu is always written: NULL unless MIIM_SUBMENU asks for it.
    info.sub = 0;
    if m & MIIM_SUBMENU != 0 {
        info.sub = it.sub;
    }
    if m & MIIM_CHECKMARKS != 0 {
        info.checked = it.checked;
        info.unchecked = it.unchecked;
    }
    if m & MIIM_DATA != 0 {
        info.data = it.data;
    }
    if m & (MIIM_FTYPE | MIIM_TYPE) != 0 {
        info.ty = it.ty;
    }
    if m & (MIIM_BITMAP | MIIM_TYPE) != 0 {
        info.bmp = it.bmp;
    }
    let stringy = it.ty & (MFT_SEPARATOR | MFT_BITMAP | MFT_OWNERDRAW) == 0;
    if m & MIIM_TYPE != 0 && !stringy {
        info.text = 0;
        info.cch = 0;
    } else if m & (MIIM_STRING | MIIM_TYPE) != 0 {
        let text = it.text.clone().unwrap_or_default();
        // SAFETY: the caller's buffer of `cch` characters.
        let (n, len) = unsafe { put_text(info.text, info.cch as usize, &text, ansi) };
        info.cch = if info.text == 0 || info.cch == 0 { len as u32 } else { n as u32 };
    }
    // SAFETY: the caller's structure, `size` bytes.
    unsafe { core::ptr::copy_nonoverlapping(&info as *const ItemInfo as *const u8, p as *mut u8, info.size as usize) };
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemInfoW(h: usize, item: u32, bypos: i32, p: *mut u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { get_item_info(h, item, bypos, p as usize, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemInfoA(h: usize, item: u32, bypos: i32, p: *mut u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { get_item_info(h, item, bypos, p as usize, true) }
}

/// Applies a MENUITEMINFO to an item.
///
/// # Safety
/// The structure's pointers are the caller's.
unsafe fn apply(t: &mut Table, it: &mut Item, info: &ItemInfo, ansi: bool) {
    let m = info.mask;
    if m & MIIM_FTYPE != 0 {
        it.ty = info.ty & TYPE_BITS;
    }
    if m & MIIM_TYPE != 0 {
        it.ty = info.ty & TYPE_BITS;
        if it.ty & MFT_BITMAP != 0 {
            it.bmp = info.text & 0xFFFF_FFFF;
            it.text = None;
        } else if it.ty & (MFT_SEPARATOR | MFT_OWNERDRAW) == 0 {
            // SAFETY: the caller's string.
            it.text = Some(unsafe { arg_text(info.text, ansi) }.unwrap_or_default());
        }
    }
    if m & MIIM_STRING != 0 {
        // SAFETY: the caller's string.
        match unsafe { arg_text(info.text, ansi) } {
            Some(s) => it.text = Some(s),
            None => {
                it.text = None;
                it.ty |= MFT_SEPARATOR;
            }
        }
    }
    if m & MIIM_BITMAP != 0 && info.size >= INFO_SIZE {
        it.bmp = info.bmp;
    }
    if m & MIIM_STATE != 0 {
        it.state = info.state & STATE_BITS;
    }
    if m & MIIM_ID != 0 {
        it.id = info.id;
    }
    if m & MIIM_SUBMENU != 0 {
        if it.sub != 0 && it.sub != info.sub {
            t.destroy(it.sub, 0);
        }
        it.sub = info.sub;
    }
    if m & MIIM_CHECKMARKS != 0 {
        it.checked = info.checked;
        it.unchecked = info.unchecked;
    }
    if m & MIIM_DATA != 0 {
        it.data = info.data;
    }
    if it.separator() {
        it.state |= MFS_GRAYED;
    }
    it.measured = None;
}

/// The mask combinations Windows refuses: MIIM_TYPE with what replaced it.
fn bad_mask(info: &ItemInfo) -> bool {
    info.mask & MIIM_TYPE != 0 && info.mask & (MIIM_BITMAP | MIIM_FTYPE | MIIM_STRING) != 0
}

unsafe fn set_item_info(h: usize, item: u32, bypos: i32, p: usize, ansi: bool, new: bool) -> i32 {
    // SAFETY: the caller's structure.
    let Some(info) = (unsafe { read_info(p) }) else { return 0 };
    if bad_mask(&info) {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let r = with(|t| {
        if !t.valid(h) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        if info.mask & MIIM_SUBMENU != 0 && info.sub != 0 && !t.valid(info.sub) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        if new {
            let (m, pos) = if bypos != 0 {
                let n = t.get(h).map_or(0, |m| m.items.len());
                if item == u32::MAX {
                    (h, n)
                } else if (item as usize) <= n {
                    (h, item as usize)
                } else {
                    return Err(ERROR_INVALID_PARAMETER);
                }
            } else {
                t.find(h, item, 0).ok_or(ERROR_INVALID_PARAMETER)?
            };
            let mut it = Item::default();
            // SAFETY: the caller's pointers.
            unsafe { apply(t, &mut it, &info, ansi) };
            let menu = t.get_mut(m).ok_or(ERROR_INVALID_MENU_HANDLE)?;
            menu.items.insert(pos.min(menu.items.len()), it);
            menu.laid = false;
        } else {
            let at = t.locate(h, item, bypos != 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
            let mut it = t.item(at).cloned().ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
            // SAFETY: the caller's pointers.
            unsafe { apply(t, &mut it, &info, ansi) };
            if let Some(slot) = t.item_mut(at) {
                *slot = it;
            }
            t.changed(at.0);
        }
        Ok(())
    });
    match r {
        Ok(()) => 1,
        Err(e) => {
            set_error(e);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuItemInfoW(h: usize, item: u32, bypos: i32, p: *const u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { set_item_info(h, item, bypos, p as usize, false, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuItemInfoA(h: usize, item: u32, bypos: i32, p: *const u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { set_item_info(h, item, bypos, p as usize, true, false) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuItemW(h: usize, item: u32, bypos: i32, p: *const u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { set_item_info(h, item, bypos, p as usize, false, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuItemA(h: usize, item: u32, bypos: i32, p: *const u8) -> i32 {
    // SAFETY: the caller's structure.
    unsafe { set_item_info(h, item, bypos, p as usize, true, true) }
}

// ---------------------------------------------------------- states ----

#[unsafe(no_mangle)]
pub extern "system" fn CheckMenuItem(h: usize, item: u32, flags: u32) -> u32 {
    let r = with(|t| {
        t.get(h)?;
        let Some(at) = t.locate(h, item, flags & MF_BYPOSITION != 0) else { return Some(u32::MAX) };
        let it = t.item_mut(at)?;
        let old = it.state & MF_CHECKED;
        it.state = (it.state & !MF_CHECKED) | (flags & MF_CHECKED);
        Some(old)
    });
    r.unwrap_or_else(|| bad_menu(u32::MAX))
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableMenuItem(h: usize, item: u32, flags: u32) -> i32 {
    let r = with(|t| {
        t.get(h)?;
        let Some(at) = t.locate(h, item, flags & MF_BYPOSITION != 0) else { return Some(-1) };
        let it = t.item_mut(at)?;
        let old = (it.state & 3) as i32;
        it.state = (it.state & !3) | (flags & 3);
        Some(old)
    });
    r.unwrap_or_else(|| bad_menu(-1))
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckMenuRadioItem(h: usize, first: u32, last: u32, check: u32, flags: u32) -> i32 {
    let r = with(|t| {
        if !t.valid(h) {
            return Err(ERROR_INVALID_MENU_HANDLE);
        }
        let (m, lo, hi, target) = if flags & MF_BYPOSITION != 0 {
            let n = t.get(h).map_or(0, |m| m.items.len());
            if n == 0 {
                return Err(ERROR_MENU_ITEM_NOT_FOUND);
            }
            let hi = (last as usize).min(n - 1);
            if first as usize > hi {
                return Err(ERROR_MENU_ITEM_NOT_FOUND);
            }
            (h, first as usize, hi, check as usize)
        } else {
            let a = t.find(h, first, 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
            let b = t.find(h, last, 0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
            if a.0 != b.0 || a.1 > b.1 {
                return Err(ERROR_MENU_ITEM_NOT_FOUND);
            }
            let items = &t.get(a.0).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?.items;
            let target = (a.1..=b.1).find(|&i| items[i].id == check).unwrap_or(usize::MAX);
            (a.0, a.1, b.1, target)
        };
        if !(lo..=hi).contains(&target) {
            return Ok(false);
        }
        let menu = t.get_mut(m).ok_or(ERROR_MENU_ITEM_NOT_FOUND)?;
        for i in lo..=hi {
            let it = &mut menu.items[i];
            if i == target {
                it.ty |= MFT_RADIOCHECK;
                it.state |= MF_CHECKED;
            } else {
                it.state &= !MF_CHECKED;
            }
        }
        Ok(true)
    });
    match r {
        Ok(ok) => i32::from(ok),
        Err(e) => {
            set_error(e);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn HiliteMenuItem(hwnd: usize, h: usize, item: u32, flags: u32) -> i32 {
    let ok = with(|t| {
        let Some(at) = t.locate(h, item, flags & MF_BYPOSITION != 0) else { return false };
        let Some(it) = t.item_mut(at) else { return false };
        it.state = (it.state & !MF_HILITE) | (flags & MF_HILITE);
        true
    });
    if ok {
        crate::menu::bar::redraw(hwnd);
    }
    i32::from(ok)
}

const GMDI_USEDISABLED: u32 = 1;
const GMDI_GOINTOPOPUPS: u32 = 2;

fn default_item(t: &Table, h: usize, bypos: bool, flags: u32, depth: u32) -> Option<u32> {
    let m = t.get(h)?;
    let (pos, it) = m.items.iter().enumerate().find(|(_, i)| i.state & MFS_DEFAULT != 0)?;
    if it.disabled() && flags & GMDI_USEDISABLED == 0 {
        return None;
    }
    if it.sub != 0 && flags & GMDI_GOINTOPOPUPS != 0 && depth < 32 {
        if let Some(r) = default_item(t, it.sub, bypos, flags, depth + 1) {
            return Some(r);
        }
    }
    Some(if bypos { pos as u32 } else { it.id })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuDefaultItem(h: usize, bypos: u32, flags: u32) -> u32 {
    match with(|t| t.valid(h).then(|| default_item(t, h, bypos != 0, flags, 0))) {
        None => bad_menu(u32::MAX),
        Some(r) => r.unwrap_or(u32::MAX),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuDefaultItem(h: usize, item: u32, bypos: u32) -> i32 {
    let r = with(|t| {
        let m = t.get_mut(h)?;
        if item == u32::MAX {
            for i in &mut m.items {
                i.state &= !MFS_DEFAULT;
            }
            return Some(true);
        }
        let pos = if bypos != 0 { ((item as usize) < m.items.len()).then_some(item as usize) } else { m.items.iter().position(|i| i.id == item) };
        let Some(pos) = pos else { return Some(false) };
        for (k, i) in m.items.iter_mut().enumerate() {
            if k == pos {
                i.state |= MFS_DEFAULT;
            } else {
                i.state &= !MFS_DEFAULT;
            }
        }
        m.laid = false;
        Some(true)
    });
    match r {
        None => bad_menu(0),
        Some(ok) => i32::from(ok),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuItemBitmaps(h: usize, item: u32, flags: u32, unchecked: usize, checked: usize) -> i32 {
    let r = with(|t| {
        t.get(h)?;
        let at = t.locate(h, item, flags & MF_BYPOSITION != 0);
        let it = at.and_then(|a| t.item_mut(a));
        Some(it.map(|it| {
            it.unchecked = unchecked;
            it.checked = checked;
        }))
    });
    match r {
        None => bad_menu(0),
        Some(None) => {
            set_error(ERROR_MENU_ITEM_NOT_FOUND);
            0
        }
        Some(Some(())) => 1,
    }
}

/// GetMenuCheckMarkDimensions: SM_CXMENUCHECK and SM_CYMENUCHECK.
#[unsafe(no_mangle)]
pub extern "system" fn GetMenuCheckMarkDimensions() -> i32 {
    0x000F_000F
}

// ------------------------------------------------------ menu info ----

const MIM_MAXHEIGHT: u32 = 0x1;
const MIM_BACKGROUND: u32 = 0x2;
const MIM_HELPID: u32 = 0x4;
const MIM_MENUDATA: u32 = 0x8;
const MIM_STYLE: u32 = 0x10;
const MIM_APPLYTOSUBMENUS: u32 = 0x8000_0000;

/// MENUINFO.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MenuInfo {
    size: u32,
    mask: u32,
    style: u32,
    max: u32,
    brush: usize,
    help: u32,
    data: usize,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuInfo(h: usize, p: *mut MenuInfo) -> i32 {
    // SAFETY: the caller's structure, if its size says so.
    if p.is_null() || unsafe { (*p).size } as usize != size_of::<MenuInfo>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    let mut i = unsafe { p.read_unaligned() };
    let ok = with(|t| {
        let Some(m) = t.get(h) else { return false };
        if i.mask & MIM_STYLE != 0 {
            i.style = m.style;
        }
        if i.mask & MIM_MAXHEIGHT != 0 {
            i.max = m.max_height;
        }
        if i.mask & MIM_BACKGROUND != 0 {
            i.brush = m.brush;
        }
        if i.mask & MIM_HELPID != 0 {
            i.help = m.help;
        }
        if i.mask & MIM_MENUDATA != 0 {
            i.data = m.data;
        }
        true
    });
    if !ok {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    unsafe { p.write_unaligned(i) };
    1
}

fn set_info(t: &mut Table, h: usize, i: &MenuInfo, depth: u32) {
    let Some(m) = t.get_mut(h) else { return };
    if i.mask & MIM_STYLE != 0 {
        m.style = i.style;
    }
    if i.mask & MIM_MAXHEIGHT != 0 {
        m.max_height = i.max;
    }
    if i.mask & MIM_BACKGROUND != 0 {
        m.brush = i.brush;
    }
    if i.mask & MIM_HELPID != 0 {
        m.help = i.help;
    }
    if i.mask & MIM_MENUDATA != 0 {
        m.data = i.data;
    }
    m.laid = false;
    if i.mask & MIM_APPLYTOSUBMENUS != 0 && depth < 32 {
        let subs: Vec<usize> = m.items.iter().filter(|i| i.sub != 0).map(|i| i.sub).collect();
        for s in subs {
            set_info(t, s, i, depth + 1);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuInfo(h: usize, p: *const MenuInfo) -> i32 {
    // SAFETY: the caller's structure, if its size says so.
    if p.is_null() || unsafe { (*p).size } as usize != size_of::<MenuInfo>() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    let i = unsafe { p.read_unaligned() };
    if i.mask & !(MIM_MAXHEIGHT | MIM_BACKGROUND | MIM_HELPID | MIM_MENUDATA | MIM_STYLE | MIM_APPLYTOSUBMENUS) != 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let ok = with(|t| {
        if !t.valid(h) {
            return false;
        }
        set_info(t, h, &i, 0);
        true
    });
    if !ok {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuContextHelpId(h: usize) -> u32 {
    with(|t| t.get(h).map_or(0, |m| m.help))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuContextHelpId(h: usize, id: u32) -> i32 {
    match with(|t| t.get_mut(h).map(|m| m.help = id)) {
        Some(()) => 1,
        None => bad_menu(0),
    }
}

// ------------------------------------------------------ templates ----

const RT_MENU: usize = 4;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindResourceExW(module: usize, ty: usize, name: usize, lang: u16) -> usize;
    fn FindResourceExA(module: usize, ty: usize, name: usize, lang: u16) -> usize;
    fn LoadResource(module: usize, entry: usize) -> usize;
    fn SizeofResource(module: usize, entry: usize) -> u32;
    fn GetModuleHandleW(name: *const u16) -> usize;
}

/// The module resources come from: the program's for 0.
pub fn resource_module(module: usize) -> usize {
    // SAFETY: a plain call.
    if module == 0 { unsafe { GetModuleHandleW(core::ptr::null()) } } else { module }
}

/// The bytes of resource `name` of type `ty` in `module` (None: the
/// last error says why).
pub fn resource(module: usize, ty: usize, name: usize, ansi: bool) -> Option<&'static [u8]> {
    // SAFETY: plain calls; `name` is a number or the caller's string.
    unsafe {
        let module = if module == 0 { GetModuleHandleW(core::ptr::null()) } else { module };
        let e = if ansi { FindResourceExA(module, ty, name, 0) } else { FindResourceExW(module, ty, name, 0) };
        if e == 0 {
            return None;
        }
        let at = LoadResource(module, e);
        if at == 0 {
            return None;
        }
        Some(core::slice::from_raw_parts(at as *const u8, SizeofResource(module, e) as usize))
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u16(&mut self) -> Option<u16> {
        let v = u16::from_le_bytes(self.b.get(self.at..self.at + 2)?.try_into().ok()?);
        self.at += 2;
        Some(v)
    }

    fn u32(&mut self) -> Option<u32> {
        let v = u32::from_le_bytes(self.b.get(self.at..self.at + 4)?.try_into().ok()?);
        self.at += 4;
        Some(v)
    }

    fn string(&mut self) -> Option<Vec<u16>> {
        let mut s = Vec::new();
        loop {
            let c = self.u16()?;
            if c == 0 {
                return Some(s);
            }
            s.push(c);
        }
    }

    fn align4(&mut self) {
        self.at = (self.at + 3) & !3;
    }
}

/// The items of one level of a MENU template, into `h`.
fn parse_menu(t: &mut Table, r: &mut Reader, h: usize, depth: u32) -> Option<()> {
    if depth > 32 {
        return None;
    }
    loop {
        let flags = u32::from(r.u16()?);
        let popup = flags & MF_POPUP != 0;
        let id = if popup { 0 } else { u32::from(r.u16()?) };
        let text = r.string()?;
        let mut it = Item {
            ty: flags & (MF_BITMAP | MF_OWNERDRAW | MF_SEPARATOR | MF_MENUBARBREAK | MF_MENUBREAK | MF_RIGHTJUSTIFY | MF_USECHECKBITMAPS),
            // 0x80 here is MF_END (the last item of a level), not MF_HILITE.
            state: flags & (MF_GRAYED | MF_DISABLED | MF_CHECKED),
            id,
            ..Default::default()
        };
        // MENUITEM SEPARATOR: no flags, id 0 and no text.
        if !popup && (it.ty & MFT_SEPARATOR != 0 || (id == 0 && text.is_empty() && flags & !MF_END == 0)) {
            it.ty |= MFT_SEPARATOR;
            it.state |= MFS_GRAYED;
        } else {
            it.text = Some(text);
        }
        if popup {
            let sub = t.alloc(Menu { popup: true, ..Default::default() });
            parse_menu(t, r, sub, depth + 1)?;
            it.sub = sub;
            it.id = sub as u32;
        }
        t.get_mut(h)?.items.push(it);
        if flags & MF_END != 0 {
            return Some(());
        }
    }
}

/// The items of one level of a MENUEX template, into `h`.
fn parse_menuex(t: &mut Table, r: &mut Reader, h: usize, depth: u32) -> Option<()> {
    if depth > 32 {
        return None;
    }
    loop {
        r.align4();
        let ty = r.u32()?;
        let state = r.u32()?;
        let id = r.u32()?;
        let res = r.u16()?;
        let text = r.string()?;
        let mut it = Item { ty: ty & TYPE_BITS, state: state & STATE_BITS, id, ..Default::default() };
        if it.ty & MFT_SEPARATOR != 0 {
            it.state |= MFS_GRAYED;
        } else if it.ty & (MFT_BITMAP | MFT_OWNERDRAW) == 0 {
            it.text = Some(text);
        }
        if res & 1 != 0 {
            r.align4();
            let help = r.u32()?;
            let sub = t.alloc(Menu { popup: true, help, ..Default::default() });
            parse_menuex(t, r, sub, depth + 1)?;
            it.sub = sub;
        }
        t.get_mut(h)?.items.push(it);
        if res & 0x80 != 0 {
            return Some(());
        }
    }
}

/// A menu from a MENU or MENUEX template (0 for one that is not either).
pub fn from_template(b: &[u8]) -> usize {
    let mut r = Reader { b, at: 0 };
    let (Some(version), Some(offset)) = (r.u16(), r.u16()) else { return 0 };
    with(|t| {
        let h = t.alloc(Menu::default());
        if h == 0 {
            return 0;
        }
        let ok = match version {
            0 => {
                r.at = 4 + usize::from(offset);
                parse_menu(t, &mut r, h, 0)
            }
            1 => {
                r.at = 4 + usize::from(offset);
                parse_menuex(t, &mut r, h, 0)
            }
            _ => None,
        };
        if ok.is_none() {
            t.destroy(h, 0);
            return 0;
        }
        h
    })
}

/// LoadMenu's work: menu `name` of `instance` (the program's for 0).
/// Dialog templates name their menus so.
pub fn load(instance: usize, name: usize, ansi: bool) -> usize {
    let Some(b) = resource(instance, RT_MENU, name, ansi) else { return 0 };
    from_template(b)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadMenuW(instance: usize, name: *const u16) -> usize {
    load(instance, name as usize, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadMenuA(instance: usize, name: *const u8) -> usize {
    load(instance, name as usize, true)
}

/// LoadMenuIndirect: the template's length is not known; it is read until
/// its last item.
///
/// # Safety
/// `p` points at a whole template.
unsafe fn load_indirect(p: usize) -> usize {
    if p == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's template; nothing past its end is read but a
    // bad template may make the reader stop at this bound.
    let b = unsafe { core::slice::from_raw_parts(p as *const u8, 0x10000) };
    from_template(b)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuIndirectW(p: *const u8) -> usize {
    // SAFETY: the caller's template.
    unsafe { load_indirect(p as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuIndirectA(p: *const u8) -> usize {
    // SAFETY: the caller's template.
    unsafe { load_indirect(p as usize) }
}
