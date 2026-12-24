//! The cursor plane: the owner gives an image, and from then on the kernel
//! moves the hardware cursor wherever the raw input thread puts the cursor,
//! and hides it while the cursor's shape is 0, without the compositor (as
//! win32k moves a hardware pointer).

use super::{Device, WORK_CURSOR, kick};
use crate::arch::cpu;
use crate::gui::router;
use crate::gui::screen::CURSOR;
use crate::ntstatus::*;
use crate::sched::Mutex;
use crate::time;
use alloc::boxed::Box;
use alloc::vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_winabi::gui::{self as abi, PlaneInfo};

/// A plane's images are this wide and high.
pub const SIZE: u32 = 64;

/// The cursor plane's state.
struct Plane {
    /// The owner's image (premultiplied), while it has the plane on.
    image: Option<Box<[u32; 4096]>>,
    /// The screen shows one, with its hot spot at (x, y).
    shown: bool,
    /// The screen does not have the image yet.
    stale: bool,
    x: i32,
    y: i32,
    hot: [u32; 2],
    size: (u32, u32),
    hash: u64,
    figures: Figures,
    errors: u64,
    /// The cursor's raw event time when the plane was last looked at.
    last_event: u64,
}

/// What was done, and the moves' times from their raw events to the device.
#[derive(Clone, Copy)]
pub struct Figures {
    pub updates: u64,
    pub moves: u64,
    pub latency_us: u64,
    pub latency_n: u64,
    pub latency_max_us: u64,
}

static PLANE: Mutex<Plane> = Mutex::new(Plane {
    image: None,
    shown: false,
    stale: false,
    x: 0,
    y: 0,
    hot: [0; 2],
    size: (0, 0),
    hash: 0,
    figures: Figures { updates: 0, moves: 0, latency_us: 0, latency_n: 0, latency_max_us: 0 },
    errors: 0,
    last_event: 0,
});
/// The owner has the plane on: cursor changes wake the display thread.
static ON: AtomicBool = AtomicBool::new(false);

/// The raw input thread published the cursor: wakes the display thread if
/// the plane is on and the hot spot moved or the cursor was shown or hidden.
pub fn cursor_changed(x: i32, y: i32, shown: bool) {
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    let now = u64::from(x as u32 & 0x7FFF_FFFF) | (u64::from(y as u32 & 0x7FFF_FFFF) << 31) | (u64::from(shown) << 62);
    if LAST.swap(now, Ordering::AcqRel) != now && ON.load(Ordering::Acquire) {
        kick(WORK_CURSOR);
    }
}

pub fn figures() -> Figures {
    PLANE.lock().figures
}

/// The owner is gone: the display thread hides the plane.
pub fn off() {
    if ON.swap(false, Ordering::AcqRel) {
        kick(WORK_CURSOR);
    }
}

/// Another screen, or another size: it is shown anew.
pub fn again() {
    PLANE.lock().stale = true;
    kick(WORK_CURSOR);
}

/// Puts the plane where the raw input thread put the cursor: shown, moved
/// or hidden as needed.
pub fn sync(d: &Device) -> Result<(), NtStatus> {
    let screen = d.screen();
    if screen.caps() & CURSOR == 0 {
        return Ok(());
    }
    let mut guard = PLANE.lock();
    let p = &mut *guard;
    let c = router::cursor();
    // A move is timed from its raw event only if that event is new since
    // the plane was last looked at (SetCursorPos moves the cursor without
    // one).
    let fresh = c.time != 0 && c.time != p.last_event;
    p.last_event = c.time;
    let image = p.image.as_deref().filter(|_| ON.load(Ordering::Acquire) && c.shape != 0);
    let moved = (p.x, p.y) != (c.x, c.y);
    let r = match image {
        None => {
            if !core::mem::take(&mut p.shown) {
                return Ok(());
            }
            screen.cursor(None, [0; 2])
        }
        Some(image) if !p.shown || p.stale => {
            (p.shown, p.stale) = (true, false);
            (p.x, p.y) = (c.x, c.y);
            p.figures.updates += 1;
            screen.move_cursor(c.x, c.y);
            screen.cursor(Some(image), p.hot)
        }
        Some(_) if moved => {
            (p.x, p.y) = (c.x, c.y);
            p.figures.moves += 1;
            screen.move_cursor(c.x, c.y);
            // From the raw event to the device having the move.
            if fresh {
                let us = time::ticks_to_us(cpu::rdtsc().saturating_sub(c.time));
                p.figures.latency_us += us;
                p.figures.latency_n += 1;
                p.figures.latency_max_us = p.figures.latency_max_us.max(us);
            }
            Ok(())
        }
        Some(_) => Ok(()),
    };
    if let Err(e) = r {
        p.errors += 1;
        if p.errors == 1 {
            kwarn!("Display: cursor plane: {}", crate::ntstatus::name(e));
        }
    }
    r
}

/// The pixels of a cursor image, its size and its hot spot.
pub struct Image<'a> {
    pub pixels: &'a [u32],
    pub size: (u32, u32),
    pub hot: [u32; 2],
}

/// OpSetCursorPlane: shows `image` (premultiplied BGRA, at most 64x64) as
/// the hardware cursor, or hides the plane (None).
pub fn set(d: &Device, image: Option<Image>) -> Result<(), NtStatus> {
    if d.screen().caps() & CURSOR == 0 {
        return Err(NOT_SUPPORTED);
    }
    {
        let mut p = PLANE.lock();
        match image {
            None => {
                p.image = None;
                ON.store(false, Ordering::Release);
            }
            Some(Image { pixels, size: (w, h), hot }) => {
                if w == 0 || h == 0 || w > SIZE || h > SIZE || hot[0] >= w || hot[1] >= h || pixels.len() < (w * h) as usize {
                    return Err(INVALID_PARAMETER);
                }
                let mut whole: Box<[u32]> = vec![0u32; (SIZE * SIZE) as usize].into_boxed_slice();
                for (to, from) in whole.chunks_exact_mut(SIZE as usize).zip(pixels.chunks_exact(w as usize)).take(h as usize) {
                    to[..w as usize].copy_from_slice(from);
                }
                p.image = whole.try_into().ok();
                p.stale = true;
                p.hot = hot;
                p.size = (w, h);
                p.hash = image_hash(&pixels[..(w * h) as usize]);
                ON.store(true, Ordering::Release);
            }
        }
    }
    sync(d)
}

/// The plane as the screen has it (after applying the cursor's latest
/// position).
pub fn info(d: &Device) -> PlaneInfo {
    let _ = sync(d);
    let p = PLANE.lock();
    PlaneInfo {
        flags: if p.shown { abi::PLANE_SHOWN } else { 0 } | if p.image.is_some() && ON.load(Ordering::Acquire) { abi::PLANE_ENABLED } else { 0 },
        x: p.x,
        y: p.y,
        hot_x: p.hot[0],
        hot_y: p.hot[1],
        width: p.size.0,
        height: p.size.1,
        reserved: 0,
        image_hash: p.hash,
        updates: p.figures.updates,
        moves: p.figures.moves,
        move_us_total: p.figures.latency_us,
        move_us_max: p.figures.latency_max_us,
        move_count: p.figures.latency_n,
    }
}

/// FNV-1a (64 bits) of pixels as little-endian bytes ([`PlaneInfo`]).
fn image_hash(pixels: &[u32]) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for p in pixels {
        for b in p.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
    }
    h
}
