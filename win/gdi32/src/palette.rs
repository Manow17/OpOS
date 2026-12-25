//! Palettes. OpOS's screen shows every colour, so realizing one changes
//! nothing and there is no system palette to share.

use crate::paint::target;
use crate::state::*;
use alloc::vec::Vec;
use opos_gdi::pixel::Kind;

const CLR_INVALID: u32 = 0xFFFF_FFFF;
/// The most entries a palette is resized to.
const MOST: u32 = 1024;

/// # Safety
/// `lp` points at a LOGPALETTE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePalette(lp: *const u8) -> usize {
    if lp.is_null() {
        return 0;
    }
    // SAFETY: the caller's LOGPALETTE: version, count, entries.
    let n = unsafe { (lp.add(2) as *const u16).read_unaligned() } as usize;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        // SAFETY: as above.
        entries.push(unsafe { (lp.add(4 + 4 * i) as *const u32).read_unaligned() });
    }
    with(|g| g.add(Obj::Palette(Palette { entries }))) as usize
}

/// # Safety
/// `out` holds `n` PALETTEENTRYs (or is null).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPaletteEntries(h: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    with(|g| match g.get(h) {
        Some(Obj::Palette(p)) => {
            if out.is_null() {
                return p.entries.len() as u32;
            }
            let mut k = 0;
            for i in start..start.saturating_add(n) {
                let Some(&e) = p.entries.get(i as usize) else { break };
                // SAFETY: the caller's array of `n` entries.
                unsafe { out.add(k).write_unaligned(e) };
                k += 1;
            }
            k as u32
        }
        _ => 0,
    })
}

/// # Safety
/// `entries` holds `n` PALETTEENTRYs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPaletteEntries(h: usize, start: u32, n: u32, entries: *const u32) -> u32 {
    with(|g| match g.get_mut(h) {
        Some(Obj::Palette(p)) => {
            let mut k = 0;
            for i in start..start.saturating_add(n) {
                let Some(e) = p.entries.get_mut(i as usize) else { break };
                // SAFETY: the caller's array of `n` entries.
                *e = unsafe { entries.add(k).read_unaligned() };
                k += 1;
            }
            k as u32
        }
        _ => 0,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNearestPaletteIndex(h: usize, color: u32) -> u32 {
    with(|g| match g.get(h) {
        Some(Obj::Palette(p)) => {
            let pal: Vec<u32> = p.entries.iter().map(|e| e & 0xFF_FFFF).collect();
            opos_gdi::pixel::nearest(&pal, rgb_of(color))
        }
        _ => u32::MAX,
    })
}

/// # Safety
/// `out` holds `n` PALETTEENTRYs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemPaletteEntries(_dc: usize, start: u32, n: u32, out: *mut u32) -> u32 {
    if out.is_null() {
        return 0;
    }
    let mut k = 0;
    for i in start..start.saturating_add(n).min(256) {
        let e = if i < 10 { DEFAULT_PALETTE[i as usize] } else if i >= 246 { DEFAULT_PALETTE[(i - 236) as usize] } else { 0 };
        // SAFETY: the caller's array.
        unsafe { out.add(k).write_unaligned(e) };
        k += 1;
    }
    k as u32
}

/// More entries are black. Stock palettes and sizes of 0 or more than 1024
/// are refused (measured).
#[unsafe(no_mangle)]
pub extern "system" fn ResizePalette(h: usize, n: u32) -> i32 {
    with(|g| match g.get_mut(h) {
        Some(Obj::Palette(p)) if h != stock(15) as usize && (1..=MOST).contains(&n) => {
            p.entries.resize(n as usize, 0);
            1
        }
        _ => 0,
    })
}

/// The colour a DC shows for `color`: the closest of two or of a bitmap's
/// table, otherwise the colour itself, in 16 bits too (measured).
#[unsafe(no_mangle)]
pub extern "system" fn GetNearestColor(hdc: usize, color: u32) -> u32 {
    with(|g| {
        let Some(dc) = g.dc(hdc) else { return CLR_INVALID };
        match target(g, dc) {
            Some(t) if matches!(t.bits.kind, Kind::Mono | Kind::Index) => t.color(t.px(color)),
            _ => rgb_of(color),
        }
    })
}

/// SYSPAL_ERROR: the screen has no palette.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemPaletteUse(_hdc: usize) -> u32 {
    0
}

/// As [`GetSystemPaletteUse`].
#[unsafe(no_mangle)]
pub extern "system" fn SetSystemPaletteUse(_hdc: usize, _usage: u32) -> u32 {
    0
}

/// There is nothing to forget: brushes take their origin from the DC, and
/// palettes are never realized. Other objects are refused.
#[unsafe(no_mangle)]
pub extern "system" fn UnrealizeObject(h: usize) -> i32 {
    with(|g| i32::from(matches!(g.get(h), Some(Obj::Palette(_) | Obj::Brush(_)))))
}

/// Refused, as on every screen without a palette.
#[unsafe(no_mangle)]
pub extern "system" fn UpdateColors(_hdc: usize) -> i32 {
    0
}
