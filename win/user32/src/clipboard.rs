//! The clipboard: OpenClipboard, SetClipboardData, GetClipboardData and
//! the rest, over the kernel's clipboard (`kernel/src/gui/clipboard.rs`,
//! which keeps the formats and their data). user32 keeps what is per
//! process: the handles a program gave (they stay valid, and
//! GetClipboardData gives them back to that process, until the clipboard
//! lets go of them) and the copies it made for GetClipboardData; it sends
//! the clipboard's messages and converts between the text formats.
//!
//! Measured on Windows 11 (win/tests/c/clipbrd.c, globalmem.c,
//! ctlclip.c):
//!
//! * SetClipboardData copies nothing the program can see change: the
//!   handle stays the program's to read, GetClipboardData in that process
//!   gives the same handle back while one of its windows owns the
//!   clipboard, and the clipboard frees it (GlobalFree) when the format is
//!   replaced or the clipboard emptied, by any process. With no owner, or
//!   once the owner is gone, that process too gets a copy, and its handle
//!   is freed then.
//!   GDI objects (CF_BITMAP, CF_PALETTE, 0x300-0x3FF) are not deleted.
//!   Another process gets a copy: fixed memory (`h & 15` is 0, GlobalFlags
//!   0), the same block at each call. A synthesized format is converted
//!   again at each call (a new fixed block each time, in every process);
//!   those blocks last until the process opens the clipboard again.
//! * SetClipboardData writes a terminator into the program's own memory:
//!   the last byte of CF_TEXT, CF_OEMTEXT, CF_LOCALE and CF_DSPTEXT, the
//!   last two bytes of CF_UNICODETEXT. CF_UNICODETEXT under two bytes,
//!   and any memory of size 0, are refused (NULL, the error left alone); a
//!   bad handle gives ERROR_INVALID_HANDLE; format 0
//!   ERROR_CLIPBOARD_NOT_OPEN. CF_BITMAP, CF_PALETTE, CF_OWNERDISPLAY,
//!   CF_DSPBITMAP and the private and GDI-object ranges (0x200-0x3FF) are
//!   handles, not memory. SetClipboardData(format, NULL) promises the
//!   format (delayed rendering) and returns NULL.
//! * Text formats convert: the whole data (past NULs), in the code pages
//!   of the clipboard's CF_LOCALE, with the last character made a NUL;
//!   CF_TEXT and CF_OEMTEXT come from CF_UNICODETEXT if it is there,
//!   CF_UNICODETEXT from CF_TEXT, then CF_OEMTEXT.
//! * GetClipboardData of a delayed format sends WM_RENDERFORMAT to the
//!   owner (in its thread, whatever process: the owner's SetClipboardData
//!   then works although the clipboard is open by someone else), and gives
//!   NULL if the owner set nothing. A missing format: NULL and
//!   ERROR_NOT_FOUND (1168). SetClipboardData calls that fail leave the
//!   sequence number alone.
//! * EmptyClipboard sends WM_DESTROYCLIPBOARD to the owner (also when that
//!   is the window emptying it) while it still owns it. DestroyWindow of
//!   the owner sends it WM_RENDERALLFORMATS before WM_DESTROY (also with
//!   nothing delayed). SetClipboardViewer sends the new viewer
//!   WM_DRAWCLIPBOARD (wParam the owner) and posts WM_CLIPBOARDUPDATE to
//!   the listeners; ChangeClipboardChain sends WM_CHANGECBCHAIN to the
//!   head unless the head is the one leaving, and returns its answer (TRUE
//!   when the head left).
//! * EnumClipboardFormats sets error 0 at the end; GetPriorityClipboardFormat
//!   gives 0 for an empty clipboard and -1 when none is there;
//!   GetClipboardFormatName of a predefined format is 0 with
//!   ERROR_INVALID_PARAMETER, into a buffer under two characters 0 with
//!   ERROR_INSUFFICIENT_BUFFER; RegisterClipboardFormat("") is 0 with the
//!   error left alone. AddClipboardFormatListener twice and
//!   RemoveClipboardFormatListener of a window not listening fail with
//!   ERROR_INVALID_PARAMETER.

use crate::sys::*;
use alloc::vec::Vec;
use opos_winabi::user as abi;

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserClipboard(op: usize, a: usize, b: usize, c: usize, out: usize) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    fn GlobalLock(h: usize) -> usize;
    fn GlobalUnlock(h: usize) -> i32;
    fn GlobalSize(h: usize) -> usize;
    fn GlobalFree(h: usize) -> usize;
}

pub const CF_TEXT: u32 = 1;
pub const CF_OEMTEXT: u32 = 7;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_LOCALE: u32 = 16;
const CF_METAFILEPICT: u32 = 3;
const CF_ENHMETAFILE: u32 = 14;
const CF_DSPTEXT: u32 = 0x81;
const CF_DSPMETAFILEPICT: u32 = 0x83;
const CF_DSPENHMETAFILE: u32 = 0x8E;

pub const WM_RENDERFORMAT: u32 = 0x0305;
pub const WM_RENDERALLFORMATS: u32 = 0x0306;
pub const WM_DESTROYCLIPBOARD: u32 = 0x0307;
pub const WM_DRAWCLIPBOARD: u32 = 0x0308;
pub const WM_CHANGECBCHAIN: u32 = 0x030D;

const GMEM_FIXED: u32 = 0;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_NOT_FOUND: u32 = 1168;

/// Formats whose "data" is a handle value, not memory.
fn raw(f: u32) -> bool {
    matches!(f, 2 | 9 | 0x80 | 0x82 | 0x200..=0x3FF)
}

fn call(op: u32, a: usize, b: usize, c: usize, out: usize) -> Result<(), ()> {
    // SAFETY: the kernel checks every pointer.
    check(unsafe { NtUserClipboard(op as usize, a, b, c, out) })
}

fn call_value(op: u32, a: usize, b: usize, c: usize) -> Result<u64, ()> {
    let mut v = 0u64;
    call(op, a, b, c, &mut v as *mut u64 as usize).map(|_| v)
}

pub fn state() -> abi::ClipState {
    let mut s = abi::ClipState::default();
    let _ = call(abi::CB_STATE, 0, 0, 0, &mut s as *mut _ as usize);
    s
}

fn entries() -> Vec<abi::ClipEntry> {
    let mut cap = 16usize;
    loop {
        let mut v = alloc::vec![abi::ClipEntry::default(); cap];
        let Ok(n) = call_value(abi::CB_LIST, v.as_mut_ptr() as usize, cap, 0) else { return Vec::new() };
        if n as usize <= cap {
            v.truncate(n as usize);
            return v;
        }
        cap = n as usize + 8;
    }
}

// ------------------------------------------------ the process's handles ----

/// A handle this process gave the clipboard (item `id`).
struct Held {
    id: u64,
    handle: usize,
    /// Memory (freed when the clipboard lets go of it); a handle value
    /// (GDI objects too, as measured) is left alone.
    memory: bool,
}

/// A copy made for GetClipboardData (fixed memory).
struct Got {
    id: u64,
    handle: usize,
    /// Of a synthesized format: made again at each call, and freed at the
    /// next OpenClipboard (as measured: Windows frees them there).
    synth: bool,
}

/// What this process gave and what it was given.
struct Local {
    held: Vec<Held>,
    got: Vec<Got>,
}

static LOCAL: Lock<Local> = Lock::new(Local { held: Vec::new(), got: Vec::new() });

fn free_held(h: &Held) {
    if h.memory {
        // SAFETY: memory the program gave the clipboard.
        unsafe { GlobalFree(h.handle) };
    }
}

/// Lets go of the handles of items no longer on the clipboard (all of
/// them with `all`).
fn sweep_with(all: bool) {
    let live: Vec<u64> = if all { Vec::new() } else { entries().iter().map(|e| e.id).collect() };
    let (held, got) = LOCAL.with(|l| {
        let mut held = Vec::new();
        let mut i = 0;
        while i < l.held.len() {
            if live.contains(&l.held[i].id) {
                i += 1;
            } else {
                held.push(l.held.swap_remove(i));
            }
        }
        let mut got = Vec::new();
        l.got.retain(|g| {
            let keep = live.contains(&g.id);
            if !keep {
                got.push(g.handle);
            }
            keep
        });
        (held, got)
    });
    for h in &held {
        free_held(h);
    }
    for h in got {
        // SAFETY: a copy user32 made.
        unsafe { GlobalFree(h) };
    }
}

fn sweep() {
    if LOCAL.with(|l| !l.held.is_empty() || !l.got.is_empty()) {
        sweep_with(false);
    }
}

/// A window of this process got WM_DESTROYCLIPBOARD: the clipboard is
/// being emptied, so whatever this process gave or was given goes.
pub fn destroyed() {
    sweep_with(true);
}

/// The input language a synthesized CF_LOCALE gets.
fn lcid() -> u32 {
    (crate::keyboard::GetKeyboardLayout(0) & 0xFFFF) as u32
}

// ------------------------------------------------------------- opening ----

#[unsafe(no_mangle)]
pub extern "system" fn OpenClipboard(hwnd: usize) -> i32 {
    let Ok(v) = call_value(abi::CB_OPEN, hwnd, 0, 0) else { return 0 };
    if v == 2 {
        return 1; // open already
    }
    // The synthesized copies of the sessions before go.
    let old = LOCAL.with(|l| {
        let mut old = Vec::new();
        l.got.retain(|g| {
            if g.synth {
                old.push(g.handle);
            }
            !g.synth
        });
        old
    });
    for h in old {
        // SAFETY: a copy user32 made.
        unsafe { GlobalFree(h) };
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseClipboard() -> i32 {
    let mut s = abi::ClipState::default();
    if call(abi::CB_CLOSE, 0, lcid() as usize, 0, &mut s as *mut _ as usize).is_err() {
        return 0;
    }
    if s.changed != 0 && s.viewer != 0 {
        crate::window::send(s.viewer as usize, WM_DRAWCLIPBOARD, s.owner as usize, 0, false);
    }
    sweep();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn EmptyClipboard() -> i32 {
    let Ok(owner) = call_value(abi::CB_EMPTY_BEGIN, 0, 0, 0) else { return 0 };
    if owner != 0 {
        crate::window::send(owner as usize, WM_DESTROYCLIPBOARD, 0, 0, false);
    }
    if call(abi::CB_EMPTY, 0, 0, 0, 0).is_err() {
        return 0;
    }
    sweep_with(true);
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardOwner() -> usize {
    state().owner as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetOpenClipboardWindow() -> usize {
    state().open as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardSequenceNumber() -> u32 {
    state().sequence
}

// ---------------------------------------------------------------- data ----

/// Writes the terminator SetClipboardData puts into text formats.
///
/// # Safety
/// `p` points at `n` bytes.
unsafe fn terminate(f: u32, p: *mut u8, n: usize) {
    // SAFETY: inside the block.
    unsafe {
        match f {
            CF_TEXT | CF_OEMTEXT | CF_LOCALE | CF_DSPTEXT if n >= 1 => p.add(n - 1).write(0),
            CF_UNICODETEXT if n >= 2 => {
                p.add(n - 2).write(0);
                p.add(n - 1).write(0);
            }
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClipboardData(format: u32, handle: usize) -> usize {
    let mut s = abi::ClipSet { format, kind: abi::CK_DATA, handle: handle as u64, data: 0, len: 0 };
    let mut locked = 0usize;
    if handle == 0 {
        s.kind = abi::CK_DELAYED;
    } else if matches!(format, CF_ENHMETAFILE | CF_DSPENHMETAFILE) {
        // OpOS has no enhanced metafiles: no handle is one.
        set_error(ERROR_INVALID_HANDLE);
        return 0;
    } else if matches!(format, CF_METAFILEPICT | CF_DSPMETAFILEPICT) {
        // Nor metafiles (the picture's handle is checked, and fails).
        return 0;
    } else if raw(format) {
        s.kind = abi::CK_RAW;
    } else {
        // SAFETY: plain calls; GlobalSize checks the handle.
        let n = unsafe { GlobalSize(handle) };
        if n == 0 || (format == CF_UNICODETEXT && n < 2) {
            return 0;
        }
        // SAFETY: as above.
        let p = unsafe { GlobalLock(handle) };
        if p == 0 {
            return 0;
        }
        // SAFETY: the block's `n` bytes.
        unsafe { terminate(format, p as *mut u8, n) };
        s.data = p as u64;
        s.len = n as u64;
        locked = handle;
    }
    let r = call_value(abi::CB_SET, &s as *const _ as usize, 0, 0);
    if locked != 0 {
        // (GlobalUnlock sets the last error: the kernel's is kept.)
        // SAFETY: a plain call; locked above.
        unsafe {
            let e = GetLastError();
            GlobalUnlock(locked);
            SetLastError(e);
        }
    }
    let Ok(id) = r else { return 0 };
    if s.kind != abi::CK_DELAYED {
        LOCAL.with(|l| l.held.push(Held { id, handle, memory: s.kind == abi::CK_DATA }));
    }
    // What this replaced goes now.
    sweep();
    if s.kind == abi::CK_DELAYED { 0 } else { handle }
}

fn item(format: u32) -> Result<abi::ClipItem, ()> {
    let mut it = abi::ClipItem::default();
    call(abi::CB_GET, format as usize, 0, 0, &mut it as *mut _ as usize).map(|_| it)
}

/// Asks the owner to render delayed `format` (WM_RENDERFORMAT).
fn render(format: u32) {
    let owner = call_value(abi::CB_RENDER, 1, format as usize, 0).unwrap_or(0);
    if owner != 0 {
        crate::window::send(owner as usize, WM_RENDERFORMAT, format as usize, 0, false);
    }
    let _ = call(abi::CB_RENDER, 0, 0, 0, 0);
}

/// A copy of item `it`'s data in fixed memory (kept, and given again,
/// until the clipboard lets go of the item).
fn copy_of(it: &abi::ClipItem) -> usize {
    if let Some(h) = LOCAL.with(|l| l.got.iter().find(|g| g.id == it.id).map(|g| g.handle)) {
        return h;
    }
    let n = it.len as usize;
    // SAFETY: plain call.
    let h = unsafe { GlobalAlloc(GMEM_FIXED, n.max(1)) };
    if h == 0 {
        return 0;
    }
    if call(abi::CB_READ, it.id as usize, h, n, 0).is_err() {
        // SAFETY: the block just made.
        unsafe { GlobalFree(h) };
        return 0;
    }
    LOCAL.with(|l| l.got.push(Got { id: it.id, handle: h, synth: false }));
    h
}

/// The bytes of a handle GetClipboardData gave.
fn bytes_of(h: usize) -> Vec<u8> {
    // SAFETY: plain calls on a clipboard block.
    unsafe {
        let n = GlobalSize(h);
        let p = GlobalLock(h);
        if p == 0 {
            return Vec::new();
        }
        let v = core::slice::from_raw_parts(p as *const u8, n).to_vec();
        GlobalUnlock(h);
        v
    }
}

fn get(format: u32, depth: u32) -> usize {
    let Ok(mut it) = item(format) else { return 0 };
    if it.kind == abi::CK_DELAYED {
        render(format);
        let Ok(again) = item(format) else { return 0 };
        if again.kind == abi::CK_DELAYED {
            return 0;
        }
        it = again;
    }
    match it.kind {
        abi::CK_RAW => it.handle as usize,
        abi::CK_DATA => {
            // The handle this process gave, while one of its windows owns
            // the clipboard; else a copy, and the handle this process gave
            // is the clipboard's no more (measured: freed then).
            // SAFETY: a plain call.
            let me = u64::from(unsafe { GetCurrentProcessId() });
            let mine = it.pid == me;
            if mine && it.owner != 0 && query(it.owner as usize).is_some_and(|i| u64::from(i.process) == me) {
                if let Some(h) = LOCAL.with(|l| l.held.iter().find(|x| x.id == it.id).map(|x| x.handle)) {
                    return h;
                }
            }
            let c = copy_of(&it);
            if mine && c != 0 {
                let gave = LOCAL.with(|l| l.held.iter().position(|x| x.id == it.id).map(|i| l.held.swap_remove(i)));
                if let Some(g) = gave {
                    free_held(&g);
                }
            }
            c
        }
        abi::CK_SYNTH => {
            // Converted again at each call (measured: a new block each
            // time).
            if it.source == 0 || depth > 2 {
                set_error(ERROR_NOT_FOUND);
                return 0;
            }
            let src = get(it.source, depth + 1);
            if src == 0 {
                return 0;
            }
            let data = bytes_of(src);
            let loc = match get(CF_LOCALE, depth + 1) {
                0 => lcid(),
                h => {
                    let b = bytes_of(h);
                    let mut v = [0u8; 4];
                    for (d, s) in v.iter_mut().zip(&b) {
                        *d = *s;
                    }
                    u32::from_le_bytes(v)
                }
            };
            let out = convert(format, it.source, &data, loc);
            // SAFETY: plain calls; the new block holds `out`.
            unsafe {
                let h = GlobalAlloc(GMEM_FIXED, out.len().max(1));
                if h == 0 {
                    return 0;
                }
                core::ptr::copy_nonoverlapping(out.as_ptr(), h as *mut u8, out.len());
                LOCAL.with(|l| l.got.push(Got { id: it.id, handle: h, synth: true }));
                h
            }
        }
        _ => 0,
    }
}

/// The ANSI and OEM code pages of locale `lcid` (the system's for a
/// locale OpOS does not know).
fn code_pages(lcid: u32) -> (u32, u32) {
    opos_rtl::locale::by_lcid(lcid & 0xFFFF)
        .filter(|l| opos_rtl::nls::supported(l.ansi_cp) && opos_rtl::nls::supported(l.oem_cp))
        .map_or((opos_rtl::nls::ANSI, opos_rtl::nls::OEM), |l| (l.ansi_cp, l.oem_cp))
}

/// Text format `to` from `from`'s bytes: every character (NULs too), the
/// last one made a NUL.
pub fn convert(to: u32, from: u32, data: &[u8], lcid: u32) -> Vec<u8> {
    let (acp, ocp) = code_pages(lcid);
    let mut w: Vec<u16> = if from == CF_UNICODETEXT {
        data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
    } else {
        let cp = if from == CF_TEXT { acp } else { ocp };
        data.iter().map(|&b| opos_rtl::nls::sb_to_wide(cp, b)).collect()
    };
    if let Some(l) = w.last_mut() {
        *l = 0;
    }
    if to == CF_UNICODETEXT {
        return w.iter().flat_map(|c| c.to_le_bytes()).collect();
    }
    let cp = if to == CF_TEXT { acp } else { ocp };
    w.iter().map(|&c| opos_rtl::locale::best_fit(cp, c).unwrap_or(b'?')).collect()
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardData(format: u32) -> usize {
    sweep();
    get(format, 0)
}

// --------------------------------------------------------- the formats ----

#[unsafe(no_mangle)]
pub extern "system" fn EnumClipboardFormats(format: u32) -> u32 {
    match call_value(abi::CB_ENUM, format as usize, 0, 0) {
        Ok(0) => {
            set_error(0);
            0
        }
        Ok(f) => f as u32,
        Err(()) => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CountClipboardFormats() -> i32 {
    entries().len() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn IsClipboardFormatAvailable(format: u32) -> i32 {
    i32::from(format != 0 && entries().iter().any(|e| e.format == format))
}

/// GetPriorityClipboardFormat: the first of `list` on the clipboard, 0
/// if the clipboard is empty, -1 if none is there.
///
/// # Safety
/// `list` holds `n` formats.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPriorityClipboardFormat(list: *const u32, n: i32) -> i32 {
    let e = entries();
    if e.is_empty() {
        return 0;
    }
    if list.is_null() || n <= 0 {
        return -1;
    }
    // SAFETY: the caller's `n` formats.
    let l = unsafe { core::slice::from_raw_parts(list, n as usize) };
    l.iter().copied().find(|&f| e.iter().any(|x| x.format == f)).map_or(-1, |f| f as i32)
}

/// GetUpdatedClipboardFormats: every format, in order.
///
/// # Safety
/// `list` has room for `cap` formats; `count` is a UINT.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUpdatedClipboardFormats(list: *mut u32, cap: u32, count: *mut u32) -> i32 {
    if count.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let e = entries();
    // SAFETY: the caller's out value.
    unsafe { count.write(e.len() as u32) };
    if e.len() > cap as usize || (list.is_null() && !e.is_empty()) {
        set_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    for (i, x) in e.iter().enumerate() {
        // SAFETY: inside the caller's list.
        unsafe { list.add(i).write(x.format) };
    }
    1
}

unsafe fn register(name: usize, ansi: bool) -> u32 {
    if name == 0 {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's string.
    let n = unsafe { NameArg::new(name, ansi) };
    let NameArg::Text(t) = &n else {
        set_error(ERROR_INVALID_PARAMETER);
        return 0;
    };
    if t.is_empty() {
        return 0;
    }
    let mut out = 0u64;
    // SAFETY: the name's units.
    let s = unsafe { NtUserAtom(abi::ATOM_USER as usize, abi::ATOM_ADD as usize, t.as_ptr() as usize, t.len(), 0, &mut out as *mut u64 as usize) };
    if check(s).is_err() {
        return 0;
    }
    out as u32
}

/// RegisterClipboardFormat: the name's number in the table that
/// RegisterWindowMessage also uses (0xC000 up).
///
/// # Safety
/// `name` is a terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClipboardFormatW(name: *const u16) -> u32 {
    // SAFETY: forwarded.
    unsafe { register(name as usize, false) }
}

/// # Safety
/// As RegisterClipboardFormatW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClipboardFormatA(name: *const u8) -> u32 {
    // SAFETY: forwarded.
    unsafe { register(name as usize, true) }
}

/// A registered format's name.
fn format_name(format: u32) -> Option<Vec<u16>> {
    if !(0xC000..=0xFFFF).contains(&format) {
        set_error(ERROR_INVALID_PARAMETER);
        return None;
    }
    let mut buf = alloc::vec![0u16; 256];
    let mut len = 0u64;
    // SAFETY: a buffer of 256 units.
    let s = unsafe { NtUserAtom(abi::ATOM_USER as usize, abi::ATOM_NAME as usize, format as usize, buf.len(), buf.as_mut_ptr() as usize, &mut len as *mut u64 as usize) };
    check(s).ok()?;
    buf.truncate((len as usize).min(256));
    Some(buf)
}

/// # Safety
/// `buf` has room for `cap` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipboardFormatNameW(format: u32, buf: *mut u16, cap: i32) -> i32 {
    let Some(name) = format_name(format) else { return 0 };
    if cap < 2 || buf.is_null() {
        set_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer.
    unsafe { copy_out(buf, cap as usize, &name) as i32 }
}

/// # Safety
/// `buf` has room for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipboardFormatNameA(format: u32, buf: *mut u8, cap: i32) -> i32 {
    let Some(name) = format_name(format) else { return 0 };
    if cap < 2 || buf.is_null() {
        set_error(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer.
    unsafe { copy_out(buf, cap as usize, &to_ansi(&name)) as i32 }
}

// ------------------------------------------------ listeners and viewers ----

#[unsafe(no_mangle)]
pub extern "system" fn AddClipboardFormatListener(hwnd: usize) -> i32 {
    i32::from(call(abi::CB_LISTENER, hwnd, 1, 0, 0).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveClipboardFormatListener(hwnd: usize) -> i32 {
    i32::from(call(abi::CB_LISTENER, hwnd, 0, 0, 0).is_ok())
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClipboardViewer(hwnd: usize) -> usize {
    let Ok(old) = call_value(abi::CB_SET_VIEWER, hwnd, 0, 0) else { return 0 };
    if hwnd != 0 {
        let owner = state().owner;
        crate::window::send(hwnd, WM_DRAWCLIPBOARD, owner as usize, 0, false);
    }
    old as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardViewer() -> usize {
    state().viewer as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn ChangeClipboardChain(remove: usize, next: usize) -> i32 {
    let Ok(head) = call_value(abi::CB_CHAIN, remove, next, 0) else { return 0 };
    if head == 0 {
        return 1;
    }
    crate::window::send(head as usize, WM_CHANGECBCHAIN, remove, next as isize, false) as i32
}

// -------------------------------------------------- windows that go ----

/// DestroyWindow is about to send WM_DESTROY to `hwnd`: the owner renders
/// what it promised (WM_RENDERALLFORMATS); what it still has not goes, and
/// a clipboard it has open is closed.
pub fn destroying(hwnd: usize, st: &abi::ClipState) {
    if st.owner as usize != hwnd && st.open as usize != hwnd {
        return;
    }
    if st.owner as usize == hwnd {
        crate::window::send(hwnd, WM_RENDERALLFORMATS, 0, 0, false);
    }
    let mut s = abi::ClipState::default();
    if call(abi::CB_DISOWN, hwnd, lcid() as usize, 0, &mut s as *mut _ as usize).is_ok() && s.changed != 0 && s.viewer != 0 {
        crate::window::send(s.viewer as usize, WM_DRAWCLIPBOARD, s.owner as usize, 0, false);
    }
}

// ------------------------------------------------- for the controls ----

const GMEM_MOVEABLE: u32 = 2;

/// An edit control's copy: `text` as CF_TEXT (`ansi`) or CF_UNICODETEXT,
/// owned by `hwnd`; the bytes of text put there (0 if the clipboard could
/// not be opened).
pub fn put_text(hwnd: usize, ansi: bool, text: &[u16]) -> usize {
    let (format, mut bytes) = if ansi { (CF_TEXT, to_ansi(text)) } else { (CF_UNICODETEXT, text.iter().flat_map(|c| c.to_le_bytes()).collect()) };
    let n = bytes.len();
    bytes.extend_from_slice(if ansi { &[0] } else { &[0, 0] });
    if OpenClipboard(hwnd) == 0 {
        return 0;
    }
    EmptyClipboard();
    // SAFETY: plain calls; the block holds `bytes`.
    unsafe {
        let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
        if g != 0 {
            let p = GlobalLock(g);
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), p as *mut u8, bytes.len());
            GlobalUnlock(g);
            if SetClipboardData(format, g) == 0 {
                GlobalFree(g);
            }
        }
    }
    CloseClipboard();
    n
}

/// An edit control's paste: the clipboard's text up to its first NUL, as
/// CF_TEXT (`ansi`) or CF_UNICODETEXT gives it; empty if there is none
/// or the clipboard could not be opened.
pub fn get_text(hwnd: usize, ansi: bool) -> Vec<u16> {
    if OpenClipboard(hwnd) == 0 {
        return Vec::new();
    }
    let h = GetClipboardData(if ansi { CF_TEXT } else { CF_UNICODETEXT });
    let mut t = Vec::new();
    if h != 0 {
        let b = bytes_of(h);
        if ansi {
            let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            t = to_wide(&b[..end]);
        } else {
            t = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
        }
    }
    CloseClipboard();
    t
}
