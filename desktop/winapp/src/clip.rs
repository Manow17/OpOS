//! The clipboard: text (CF_UNICODETEXT) and files (CF_HDROP).
//!
//! Files go on the clipboard the way Windows's Explorer puts them there,
//! so any program that reads CF_HDROP can paste them: a DROPFILES header
//! (20 bytes: the offset of the names, a point, whether in the non-client
//! area, whether wide) followed by the full paths in UTF-16, each ended by
//! a NUL, the list ended by another; and the registered format "Preferred
//! DropEffect", a DWORD saying whether the files were copied (1,
//! DROPEFFECT_COPY) or cut (2, DROPEFFECT_MOVE).

use crate::sys::*;
use alloc::string::String;
use alloc::vec::Vec;

pub const CF_UNICODETEXT: u32 = 13;
pub const CF_HDROP: u32 = 15;
const GMEM_MOVEABLE: u32 = 0x2;
pub const DROPEFFECT_COPY: u32 = 1;
pub const DROPEFFECT_MOVE: u32 = 2;

/// Moveable memory holding `bytes` (0 on failure).
fn global(bytes: &[u8]) -> usize {
    // SAFETY: plain calls; the block is at least bytes.len() long.
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1));
        if h == 0 {
            return 0;
        }
        let p = GlobalLock(h);
        if p.is_null() {
            GlobalFree(h);
            return 0;
        }
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        GlobalUnlock(h);
        h
    }
}

/// The bytes of clipboard memory `h`.
fn bytes_of(h: usize) -> Option<Vec<u8>> {
    if h == 0 {
        return None;
    }
    // SAFETY: a block the clipboard gave; GlobalSize bytes are readable
    // while it is locked.
    unsafe {
        let n = GlobalSize(h);
        let p = GlobalLock(h);
        if p.is_null() {
            return None;
        }
        let v = core::slice::from_raw_parts(p, n).to_vec();
        GlobalUnlock(h);
        Some(v)
    }
}

/// Replaces what is on the clipboard with `items` (format, bytes); owner
/// `owner`. Whether it worked.
fn put(owner: usize, items: &[(u32, Vec<u8>)]) -> bool {
    // SAFETY: plain calls; the memory given to SetClipboardData becomes
    // the clipboard's.
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        let mut ok = EmptyClipboard() != 0;
        for (format, data) in items {
            let h = global(data);
            if h == 0 || SetClipboardData(*format, h) == 0 {
                if h != 0 {
                    GlobalFree(h);
                }
                ok = false;
            }
        }
        CloseClipboard();
        ok
    }
}

/// Puts `text` on the clipboard.
pub fn set_text(owner: usize, text: &str) -> bool {
    let mut b: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    b.extend([0, 0]);
    put(owner, &[(CF_UNICODETEXT, b)])
}

/// The clipboard's text, if it has any.
pub fn text(owner: usize) -> Option<String> {
    // SAFETY: plain calls.
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 || OpenClipboard(owner) == 0 {
            return None;
        }
        let b = bytes_of(GetClipboardData(CF_UNICODETEXT));
        CloseClipboard();
        let units: Vec<u16> = b?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }
}

fn drop_effect_format() -> u32 {
    let n = wide("Preferred DropEffect");
    // SAFETY: a terminated name.
    unsafe { RegisterClipboardFormatW(n.as_ptr()) }
}

/// Puts files `paths` on the clipboard, copied or cut (`effect`).
pub fn set_files(owner: usize, paths: &[String], effect: u32) -> bool {
    let mut b = Vec::new();
    b.extend(20u32.to_le_bytes()); // pFiles
    b.extend([0u8; 8]); // pt
    b.extend(0u32.to_le_bytes()); // fNC
    b.extend(1u32.to_le_bytes()); // fWide
    for p in paths {
        b.extend(p.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    b.extend([0, 0]);
    let mut items = alloc::vec![(CF_HDROP, b)];
    let f = drop_effect_format();
    if f != 0 {
        items.push((f, effect.to_le_bytes().to_vec()));
    }
    put(owner, &items)
}

/// Files on the clipboard, and whether they were copied or cut (the
/// "Preferred DropEffect"; copied if it says nothing).
pub fn files(owner: usize) -> Option<(Vec<String>, u32)> {
    // SAFETY: plain calls.
    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 || OpenClipboard(owner) == 0 {
            return None;
        }
        let drop = bytes_of(GetClipboardData(CF_HDROP));
        let f = drop_effect_format();
        let effect = if f != 0 && IsClipboardFormatAvailable(f) != 0 { bytes_of(GetClipboardData(f)) } else { None };
        CloseClipboard();
        let paths = parse_drop(&drop?)?;
        let effect = effect.filter(|e| e.len() >= 4).map_or(DROPEFFECT_COPY, |e| u32::from_le_bytes([e[0], e[1], e[2], e[3]]));
        Some((paths, if effect & DROPEFFECT_MOVE != 0 { DROPEFFECT_MOVE } else { DROPEFFECT_COPY }))
    }
}

/// The paths of a DROPFILES block (wide or not).
pub fn parse_drop(b: &[u8]) -> Option<Vec<String>> {
    if b.len() < 20 {
        return None;
    }
    let at = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let wide = u32::from_le_bytes([b[16], b[17], b[18], b[19]]) != 0;
    let names = b.get(at..)?;
    let mut out = Vec::new();
    if wide {
        let units: Vec<u16> = names.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        for s in units.split(|&u| u == 0) {
            if s.is_empty() {
                break;
            }
            out.push(String::from_utf16_lossy(s));
        }
    } else {
        for s in names.split(|&c| c == 0) {
            if s.is_empty() {
                break;
            }
            out.push(s.iter().map(|&c| char::from(c)).collect());
        }
    }
    Some(out)
}
