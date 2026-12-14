//! The clipboard (one for the desktop, as win32k keeps one per window
//! station): which thread has it open and with which window, its owner,
//! its formats in the order they were set with their data copied into
//! kernel memory, the sequence number, the format listeners and the
//! clipboard viewer chain's head.
//!
//! user32 does the rest (`win/user32/src/clipboard.rs`): the handles a
//! program gives and gets, the messages that must be *sent*
//! (WM_DESTROYCLIPBOARD, WM_RENDERFORMAT, WM_RENDERALLFORMATS,
//! WM_DRAWCLIPBOARD, WM_CHANGECBCHAIN) and the conversions between the
//! text formats. The kernel only posts WM_CLIPBOARDUPDATE.
//!
//! What Windows does, as measured (win/tests/c/clipbrd.c):
//!
//! * One thread has the clipboard open at a time; it may open it again
//!   with the same window, but not with another one (ERROR_ACCESS_DENIED,
//!   as for any other thread). EmptyClipboard, CloseClipboard,
//!   GetClipboardData and EnumClipboardFormats need it open by the
//!   calling thread (else ERROR_CLIPBOARD_NOT_OPEN); SetClipboardData
//!   only needs it open, by any thread (that is how an owner renders a
//!   format for another process).
//! * The sequence number grows by one at each EmptyClipboard and
//!   SetClipboardData (but not while a delayed format is being rendered),
//!   and by one for each format synthesized at CloseClipboard.
//! * When the clipboard changed while it was open, CloseClipboard adds
//!   the text formats that are missing: CF_LOCALE first (the closing
//!   thread's input language), then CF_TEXT, CF_OEMTEXT and
//!   CF_UNICODETEXT, whichever are missing, in that order; then the
//!   viewer gets WM_DRAWCLIPBOARD (wParam the owner) and the listeners a
//!   posted WM_CLIPBOARDUPDATE. A format set again keeps its place.
//! * The owner's window going away takes its delayed formats with it,
//!   and the formats synthesized from them; if anything went, the
//!   sequence number grows by one and the viewer and listeners are told.
//!   Destroying the window that has the clipboard open closes it.
//!
//! What OpOS adds, for programs that call the system calls themselves:
//! only the thread that has the clipboard open renders a delayed format
//! (and the rendering ends with that thread), only a window's own thread
//! disowns it, and the clipboard holds at most [`MAX_TOTAL`] bytes in at
//! most [`MAX_FORMATS`] formats (more is ERROR_NOT_ENOUGH_MEMORY, as for
//! an item over [`MAX_ITEM`]).

use super::queue;
use super::wm::Wm;
use crate::ntstatus::*;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::user as abi;

pub const CF_TEXT: u32 = 1;
pub const CF_OEMTEXT: u32 = 7;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_LOCALE: u32 = 16;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;

/// The largest item the clipboard keeps.
pub const MAX_ITEM: usize = 256 << 20;
/// The most the clipboard keeps in all (its items' data).
pub const MAX_TOTAL: usize = MAX_ITEM;
/// The most formats it holds (Windows's formats are 16-bit numbers, and
/// fewer than 17000 of them can be registered).
pub const MAX_FORMATS: usize = 20_000;
/// The most renderings under way at once (nested GetClipboardData).
const MAX_RENDERING: usize = 64;

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
const ERROR_INVALID_PARAMETER: u32 = 87;
const ERROR_NOT_FOUND: u32 = 1168;
const ERROR_CLIPBOARD_NOT_OPEN: u32 = 1418;

fn werr(e: u32) -> NtStatus {
    abi::win32_error(e)
}

/// One format.
pub struct Item {
    pub format: u32,
    /// `abi::CK_*`.
    pub kind: u32,
    pub id: u64,
    pub data: Arc<Vec<u8>>,
    /// The process that set it and the handle it gave (CK_RAW: the
    /// value); 0 once that process has ended.
    pub pid: u64,
    pub handle: u64,
}

pub struct Clipboard {
    /// The thread that has it open (0: closed) and the window it gave.
    pub open_tid: u64,
    pub open_hwnd: u32,
    pub owner: u32,
    pub items: Vec<Item>,
    pub sequence: u32,
    /// Something changed since it was opened.
    changed: bool,
    /// The threads rendering a delayed format, one entry a rendering
    /// (sets then change nothing). A thread that ends stops rendering.
    rendering: Vec<u64>,
    pub listeners: Vec<u32>,
    pub viewer: u32,
    next_id: u64,
    /// [`MAX_TOTAL`] (smaller in the self-tests).
    pub limit: usize,
    /// The bytes of data the items hold.
    bytes: usize,
}

impl Clipboard {
    pub const fn new() -> Self {
        Clipboard { open_tid: 0, open_hwnd: 0, owner: 0, items: Vec::new(), sequence: 1, changed: false, rendering: Vec::new(), listeners: Vec::new(), viewer: 0, next_id: 1, limit: MAX_TOTAL, bytes: 0 }
    }

    fn find(&self, format: u32) -> Option<usize> {
        self.items.iter().position(|i| i.format == format)
    }

    fn opened_by(&self, tid: u64) -> Result<(), NtStatus> {
        if self.open_tid != tid || tid == 0 { Err(werr(ERROR_CLIPBOARD_NOT_OPEN)) } else { Ok(()) }
    }

    pub fn open(&mut self, tid: u64, hwnd: u32) -> Result<(), NtStatus> {
        if self.open_tid != 0 && !(self.open_tid == tid && self.open_hwnd == hwnd) {
            return Err(werr(ERROR_ACCESS_DENIED));
        }
        if self.open_tid == 0 {
            self.changed = false;
        }
        self.open_tid = tid;
        self.open_hwnd = hwnd;
        Ok(())
    }

    /// The format a synthesized `format` is made from: a real one, the
    /// Unicode text if there is one.
    pub fn source(&self, format: u32) -> u32 {
        let order: &[u32] = match format {
            CF_TEXT => &[CF_UNICODETEXT, CF_OEMTEXT],
            CF_OEMTEXT => &[CF_UNICODETEXT, CF_TEXT],
            _ => &[CF_TEXT, CF_OEMTEXT],
        };
        order.iter().copied().find(|&f| self.find(f).is_some_and(|i| self.items[i].kind != abi::CK_SYNTH)).unwrap_or(0)
    }

    fn has_text(&self) -> bool {
        self.items.iter().any(|i| matches!(i.format, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT) && i.kind != abi::CK_SYNTH)
    }

    fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// The text formats missing, synthesized (CloseClipboard).
    fn synthesize(&mut self, lcid: u32) {
        if !self.has_text() {
            return;
        }
        if self.find(CF_LOCALE).is_none() && self.items.try_reserve(1).is_ok() {
            let mut d = Vec::new();
            if d.try_reserve_exact(4).is_ok() {
                d.extend_from_slice(&lcid.to_le_bytes());
                self.bytes += d.len();
                let id = self.new_id();
                self.items.push(Item { format: CF_LOCALE, kind: abi::CK_DATA, id, data: Arc::new(d), pid: 0, handle: 0 });
                self.sequence = self.sequence.wrapping_add(1);
            }
        }
        for f in [CF_TEXT, CF_OEMTEXT, CF_UNICODETEXT] {
            if self.find(f).is_none() && self.items.try_reserve(1).is_ok() {
                let id = self.new_id();
                self.items.push(Item { format: f, kind: abi::CK_SYNTH, id, data: Arc::new(Vec::new()), pid: 0, handle: 0 });
                self.sequence = self.sequence.wrapping_add(1);
            }
        }
    }

    /// Takes the formats synthesized from text that is no longer there.
    fn drop_orphans(&mut self) -> bool {
        if self.has_text() {
            return false;
        }
        let before = self.items.len();
        self.items.retain(|i| !(i.kind == abi::CK_SYNTH && matches!(i.format, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT)));
        self.items.len() != before
    }

    pub fn set(&mut self, s: &abi::ClipSet, data: Vec<u8>, pid: u64) -> Result<u64, NtStatus> {
        if self.open_tid == 0 || s.format == 0 {
            return Err(werr(ERROR_CLIPBOARD_NOT_OPEN));
        }
        if !matches!(s.kind, abi::CK_DATA | abi::CK_DELAYED | abi::CK_RAW) {
            return Err(werr(ERROR_INVALID_PARAMETER));
        }
        // The limits: what stays (all but the format replaced) and this.
        let at = self.find(s.format);
        if at.is_none() && self.items.len() >= MAX_FORMATS {
            return Err(werr(ERROR_NOT_ENOUGH_MEMORY));
        }
        let kept = self.bytes - at.map_or(0, |i| self.items[i].data.len());
        if kept.saturating_add(data.len()) > self.limit {
            return Err(werr(ERROR_NOT_ENOUGH_MEMORY));
        }
        if matches!(s.format, CF_TEXT | CF_OEMTEXT | CF_UNICODETEXT | CF_LOCALE) {
            for i in 0..self.items.len() {
                if self.items[i].kind == abi::CK_SYNTH {
                    self.items[i].id = self.new_id();
                }
            }
        }
        let id = self.new_id();
        let len = data.len();
        let item = Item { format: s.format, kind: s.kind, id, data: Arc::new(data), pid, handle: s.handle };
        match at {
            Some(i) => self.items[i] = item,
            None => {
                self.items.try_reserve(1).map_err(|_| NO_MEMORY)?;
                self.items.push(item);
            }
        }
        self.bytes = kept + len;
        if self.rendering.is_empty() {
            self.sequence = self.sequence.wrapping_add(1);
            self.changed = true;
        }
        Ok(id)
    }

    pub fn get(&self, tid: u64, format: u32) -> Result<abi::ClipItem, NtStatus> {
        self.opened_by(tid)?;
        let i = self.find(format).ok_or(werr(ERROR_NOT_FOUND))?;
        let it = &self.items[i];
        Ok(abi::ClipItem {
            id: it.id,
            kind: it.kind,
            source: if it.kind == abi::CK_SYNTH { self.source(format) } else { 0 },
            len: it.data.len() as u64,
            pid: it.pid,
            handle: it.handle,
            owner: u64::from(self.owner),
        })
    }

    pub fn data(&self, id: u64) -> Option<Arc<Vec<u8>>> {
        self.items.iter().find(|i| i.id == id).map(|i| i.data.clone())
    }

    pub fn next(&self, tid: u64, after: u32) -> Result<u32, NtStatus> {
        self.opened_by(tid)?;
        if after == 0 {
            return Ok(self.items.first().map_or(0, |i| i.format));
        }
        Ok(self.find(after).and_then(|i| self.items.get(i + 1)).map_or(0, |i| i.format))
    }

    pub fn entries(&self) -> Vec<abi::ClipEntry> {
        self.items.iter().map(|i| abi::ClipEntry { format: i.format, kind: i.kind, id: i.id }).collect()
    }

    pub fn state(&self) -> abi::ClipState {
        abi::ClipState {
            owner: u64::from(self.owner),
            open: u64::from(self.open_hwnd),
            open_tid: self.open_tid,
            viewer: u64::from(self.viewer),
            sequence: self.sequence,
            changed: 0,
        }
    }

    /// Thread `tid`, which has the clipboard open, asks the owner to render
    /// a delayed format: the owner.
    pub fn begin_render(&mut self, tid: u64) -> Result<u32, NtStatus> {
        self.opened_by(tid)?;
        if self.rendering.len() >= MAX_RENDERING {
            return Err(werr(ERROR_NOT_ENOUGH_MEMORY));
        }
        self.rendering.try_reserve(1).map_err(|_| NO_MEMORY)?;
        self.rendering.push(tid);
        Ok(self.owner)
    }

    /// Thread `tid`'s rendering ended (nothing if it had none).
    pub fn end_render(&mut self, tid: u64) {
        if let Some(i) = self.rendering.iter().rposition(|&t| t == tid) {
            self.rendering.remove(i);
        }
    }

    /// The window is going (freed without messages): it no longer owns,
    /// opens, listens or views.
    pub fn window_gone(&mut self, hwnd: u32) {
        if self.owner == hwnd {
            self.owner = 0;
            let before = self.items.len();
            self.items.retain(|i| i.kind != abi::CK_DELAYED);
            if self.items.len() != before {
                self.drop_orphans();
                self.sequence = self.sequence.wrapping_add(1);
            }
        }
        if self.open_tid != 0 && self.open_hwnd == hwnd {
            self.open_tid = 0;
            self.open_hwnd = 0;
        }
        self.listeners.retain(|&l| l != hwnd);
        if self.viewer == hwnd {
            self.viewer = 0;
        }
    }

    /// Thread `tid` ended: it no longer has the clipboard open, nor
    /// renders.
    pub fn thread_gone(&mut self, tid: u64) {
        if self.open_tid == tid {
            self.open_tid = 0;
            self.open_hwnd = 0;
        }
        self.rendering.retain(|&t| t != tid);
    }

    /// Process `pid` ended: its handles mean nothing any more.
    pub fn process_gone(&mut self, pid: u64) {
        for i in &mut self.items {
            if i.pid == pid && i.kind != abi::CK_RAW {
                i.pid = 0;
                i.handle = 0;
            }
        }
    }
}

impl Default for Clipboard {
    fn default() -> Self {
        Self::new()
    }
}

/// Posts WM_CLIPBOARDUPDATE to every listener.
fn tell_listeners(m: &Wm) {
    for &l in &m.clip.listeners {
        if let Some(w) = m.get(u64::from(l)) {
            let _ = queue::post(&w.queue, l, WM_CLIPBOARDUPDATE, 0, 0);
        }
    }
}

/// The state, with `changed` set as given.
fn told(m: &Wm, changed: bool) -> abi::ClipState {
    let mut s = m.clip.state();
    s.changed = u32::from(changed);
    s
}

/// CloseClipboard by thread `tid`.
pub fn close(m: &mut Wm, tid: u64, lcid: u32) -> Result<abi::ClipState, NtStatus> {
    m.clip.opened_by(tid)?;
    let changed = m.clip.changed;
    if changed {
        m.clip.synthesize(lcid);
    }
    m.clip.open_tid = 0;
    m.clip.open_hwnd = 0;
    m.clip.changed = false;
    if changed {
        tell_listeners(m);
    }
    Ok(told(m, changed))
}

/// EmptyClipboard's first step: the owner to tell.
pub fn owner_for_empty(m: &Wm, tid: u64) -> Result<u32, NtStatus> {
    m.clip.opened_by(tid)?;
    Ok(m.clip.owner)
}

pub fn empty(m: &mut Wm, tid: u64) -> Result<(), NtStatus> {
    let c = &mut m.clip;
    c.opened_by(tid)?;
    c.items.clear();
    c.bytes = 0;
    c.owner = c.open_hwnd;
    c.sequence = c.sequence.wrapping_add(1);
    c.changed = true;
    Ok(())
}

/// Add or RemoveClipboardFormatListener.
pub fn listener(m: &mut Wm, hwnd: u32, add: bool) -> Result<(), NtStatus> {
    let c = &mut m.clip;
    let there = c.listeners.contains(&hwnd);
    if add == there {
        return Err(werr(ERROR_INVALID_PARAMETER));
    }
    if add {
        c.listeners.try_reserve(1).map_err(|_| NO_MEMORY)?;
        c.listeners.push(hwnd);
    } else {
        c.listeners.retain(|&l| l != hwnd);
    }
    Ok(())
}

/// SetClipboardViewer: the viewer before.
pub fn set_viewer(m: &mut Wm, hwnd: u32) -> u32 {
    let old = core::mem::replace(&mut m.clip.viewer, hwnd);
    tell_listeners(m);
    old
}

/// ChangeClipboardChain: 0 if `gone` was the head (now `next`), else the
/// head to send WM_CHANGECBCHAIN.
pub fn chain(m: &mut Wm, gone: u32, next: u32) -> u32 {
    if m.clip.viewer == gone {
        m.clip.viewer = next;
        return 0;
    }
    m.clip.viewer
}

/// Window `hwnd` is being destroyed (its WM_RENDERALLFORMATS answered).
pub fn disown(m: &mut Wm, hwnd: u32, lcid: u32) -> abi::ClipState {
    let mut changed = false;
    if m.clip.open_tid != 0 && m.clip.open_hwnd == hwnd {
        let tid = m.clip.open_tid;
        if let Ok(s) = close(m, tid, lcid) {
            changed = s.changed != 0;
        }
    }
    let c = &mut m.clip;
    if c.owner == hwnd && hwnd != 0 {
        c.owner = 0;
        let before = c.items.len();
        c.items.retain(|i| i.kind != abi::CK_DELAYED);
        if c.items.len() != before {
            c.drop_orphans();
            c.sequence = c.sequence.wrapping_add(1);
            tell_listeners(m);
            changed = true;
        }
    }
    told(m, changed)
}
