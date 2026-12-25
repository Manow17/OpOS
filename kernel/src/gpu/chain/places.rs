//! Where the pictures of child windows go (PLACES).
//!
//! The compositor's scene knows top-level windows. A window inside another
//! that has a chain is told of here: the top-level window it is in, and what
//! of its client area is to be seen there. Its siblings above it, its own
//! children and the borders of all around it cut pieces out, whatever its
//! style says: a picture that lies over the window's surface would hide
//! what GDI drew there for the others.
//!
//! The windows are locked for one chain at a time, and only so much is looked
//! at for each: the whole system waits meanwhile. They may change in between;
//! the scene has changed then too, and the compositor asks again.
//!
//! The numbers count from the top-level window's corner, so they stay right
//! when that moves.

use super::live;
use crate::gpu::abi;
use crate::gui::wm::{DESKTOP, WM, WS_VISIBLE, Window, Wm};
use crate::ntstatus::*;
use alloc::vec::Vec;
use opos_gdi::region::Op;
use opos_gdi::{Rect, Rgn};
use opos_winabi::plain::Plain;

/// Most rectangles of one window, most windows that cut pieces out of it, and
/// most that are looked at for that. One that lies under more is not told of,
/// and shows what GDI drew.
const MAX_RECTS: usize = 256;
const MOST_CUTS: usize = 256;
const MOST_LOOKED: usize = 4_096;
/// Most rectangles of all windows, and most windows: an answer always fits
/// into what one call can return. If there are more rectangles, the windows
/// with the most lose some, so nobody's many leave others without.
const ALL_RECTS: usize = 16_384;
const ALL_PLACES: usize = 8_192;

/// What is seen of the client area of window `w`, on the screen. None: nothing,
/// or it is cut by more than is looked at here.
fn seen(wm: &Wm, w: &Window) -> Option<Rgn> {
    let rect = |[l, t, r, b]: [i32; 4]| Rect::new(l, t, r, b);
    // The windows around it, from the inside out.
    let mut around = Vec::new();
    let mut next = wm.get(u64::from(w.parent));
    while let Some(a) = next.filter(|_| around.len() < MOST_CUTS) {
        around.push(a);
        next = wm.get(u64::from(a.parent));
    }
    if next.is_some() || !wm.visible(w.hwnd) {
        return None;
    }
    let area = around.iter().fold(rect(wm.screen_rects(w).1), |r, a| r.intersect(&rect(wm.screen_rects(a).1)));
    let mut region = Rgn::rect(area);
    let (mut looked, mut cuts) = (0, 0);
    // Windows inside `parent`, which lie above.
    let mut cut = |parent: u32, windows: &mut dyn Iterator<Item = &u32>| {
        let (x, y) = wm.origin(parent);
        for &h in windows {
            looked += 1;
            if looked > MOST_LOOKED {
                return None;
            }
            let Some(c) = wm.get(u64::from(h)).filter(|c| c.style & WS_VISIBLE != 0) else { continue };
            let [l, t, r, b] = c.window;
            let r = Rect::new(l + x, t + y, r + x, b + y).intersect(&area);
            if r.is_empty() {
                continue;
            }
            cuts += 1;
            region = Rgn::combine(&region, &Rgn::rect(r), Op::Diff);
            if region.is_empty() || cuts > MOST_CUTS || region.count() > MAX_RECTS {
                return None;
            }
        }
        Some(())
    };
    // Its children, then its siblings above it, and what lies above a window
    // around it.
    cut(w.hwnd, &mut w.children.iter())?;
    for a in core::iter::once(w).chain(around).take_while(|a| a.parent != DESKTOP) {
        let siblings = wm.children(a.parent)?;
        cut(a.parent, &mut siblings.iter().take_while(|&&s| s != a.hwnd))?;
    }
    (!region.is_empty()).then_some(region)
}

fn place(wm: &Wm, id: u32, window: u64) -> Option<(abi::Place, Vec<[i32; 4]>)> {
    let w = wm.get(window).filter(|w| w.chains.shown == id && w.parent != DESKTOP)?;
    let root = wm.get(u64::from(wm.root(w.hwnd)))?;
    let ([x, y, ..], client) = (root.window, wm.screen_rects(w).1);
    let seen: Vec<_> = seen(wm, w)?.rects().map(|r| [r.left - x, r.top - y, r.right - x, r.bottom - y]).collect();
    let client = [client[0] - x, client[1] - y, client[2] - x, client[3] - y];
    Some((abi::Place { window, root: u64::from(root.hwnd), chain: id, count: seen.len() as u32, client }, seen))
}

/// Takes rectangles from those with the most until all of them fit.
pub fn thin_out(all: &mut [(abi::Place, Vec<[i32; 4]>)]) {
    let mut most = MAX_RECTS;
    while all.iter().map(|(_, r)| r.len()).sum::<usize>() > ALL_RECTS {
        most /= 2;
        for (p, r) in &mut *all {
            r.truncate(most);
            p.count = r.len() as u32;
        }
    }
}

/// The answer: how many, each of them, and the rectangles of all.
pub fn places(out: &mut [u8]) -> Result<usize, NtStatus> {
    let shown = live::windows();
    let mut all: Vec<_> = shown.iter().filter_map(|&(id, window)| place(&WM.lock(), id, window)).take(ALL_PLACES).collect();
    thin_out(&mut all);
    let rects = all.iter().map(|(_, r)| r.len()).sum::<usize>();
    let head = abi::Places { count: all.len() as u32, rects: rects as u32 };
    let mut at = 0;
    let mut put = |bytes: &[u8]| {
        let to = out.get_mut(at..at + bytes.len()).ok_or(BUFFER_TOO_SMALL)?;
        to.copy_from_slice(bytes);
        at += bytes.len();
        Ok::<(), NtStatus>(())
    };
    put(head.as_bytes())?;
    all.iter().try_for_each(|(p, _)| put(p.as_bytes()))?;
    all.iter().flat_map(|(_, r)| r).try_for_each(|r| put(r.as_bytes()))?;
    Ok(at)
}
