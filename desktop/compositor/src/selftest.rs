//! `opcomp selftest`: the display services checked from user mode. The
//! kernel self-test `compositor_owns_and_presents_to_the_display` starts
//! it and checks the framebuffer while it waits; it exits with the number
//! of failed checks.
//!
//! 1. Open without owning: the information, a present refused.
//! 2. Own the display; a second owner refused; flags as seen by each.
//! 3. Frame waits: consecutive frames, a timeout.
//! 4. A full-screen present of one colour, then a pattern presented in
//!    rectangles that overlap, leave the screen, are empty or start at
//!    negative coordinates. Then it waits for the named event
//!    `OpOS-DisplayCheck` while the kernel compares the framebuffer with
//!    the same pattern.
//! 5. Bad arguments: flags, classes, buffer sizes, pitches, rectangle
//!    counts, pointers.
//! 6. The cursor: only the owner reads it; a read of the serial it has
//!    returns at once, one past it times out (at once, or after its
//!    timeout) with the cursor as it is, on the screen; bad pointers and
//!    handles.
//! 7. The scene: only the owner reads it or maps surfaces; a poll and a
//!    wait with no change time out; bad pointers and handles; windows
//!    without a surface.
//! 8. A window at the end of the numbers covers nothing.

use crate::display::{self, Display};
use crate::theme::Geometry;
use crate::{say, sys};
use alloc::vec;
use opos_gfx::Rect;
use opos_winabi::frame::{WS_CAPTION, WS_THICKFRAME};
use opos_winabi::gui::{self as abi, CursorInfo, DisplayInfo, DisplayStats, FrameInfo};

const SUCCESS: i32 = 0;
const TIMEOUT: i32 = 0x102;
const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
const BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const INVALID_INFO_CLASS: i32 = 0xC000_0003u32 as i32;
const SHARING_VIOLATION: i32 = 0xC000_0043u32 as i32;
/// ERROR_INVALID_WINDOW_HANDLE as a status (0xC007xxxx).
const INVALID_WINDOW: i32 = 0xC007_0578u32 as i32;

/// The background colour presented first (the kernel test knows it too).
pub const FIRST: u32 = 0xFF10_2030;
/// The rectangles of the pattern (the kernel test knows them too).
pub const RECTS: [[i32; 4]; 5] = [[10, 20, 300, 200], [250, 150, 600, 420], [1200, 700, 1400, 900], [500, 500, 500, 600], [-50, -50, 40, 30]];

/// The pattern's pixel at (x, y) (the kernel test computes the same).
pub fn pattern(x: u32, y: u32) -> u32 {
    0xFF00_0000 | (((x * 7 + y * 13) & 0xFF) << 16) | (((x ^ y) & 0xFF) << 8) | ((x + 3 * y) & 0xFF)
}

struct Checks(u32);

impl Checks {
    fn status(&mut self, what: &str, got: i32, want: i32) {
        if got != want {
            say!("opcomp selftest: FAILED {what}: {:#010x}, expected {:#010x}", got as u32, want as u32);
            self.0 += 1;
        }
    }

    fn that(&mut self, what: &str, ok: bool) {
        if !ok {
            say!("opcomp selftest: FAILED {what}");
            self.0 += 1;
        }
    }
}

fn query<T: Default>(h: usize, class: u32) -> (i32, T, u32) {
    let mut v = T::default();
    let mut n = 0u32;
    // SAFETY: a valid out buffer of its size.
    let s = unsafe { sys::OpQueryDisplay(h, class, (&raw mut v).cast(), size_of::<T>() as u32, &mut n) };
    (s, v, n)
}

fn wait(h: usize, after: u64, timeout: Option<i64>) -> (i32, FrameInfo) {
    let mut f = FrameInfo::default();
    let t = timeout.unwrap_or(0);
    // SAFETY: valid pointers.
    let s = unsafe { sys::OpWaitForFrame(h, after, (&raw mut f).cast(), if timeout.is_some() { &t } else { core::ptr::null() }) };
    (s, f)
}

pub fn run() -> u32 {
    let mut c = Checks(0);

    // 1. Opened without owning.
    let (viewer, info) = match display::open(false) {
        Ok(v) => v,
        Err(s) => {
            say!("opcomp selftest: cannot open the display: {:#010x}", s as u32);
            return 1;
        }
    };
    c.that("display size", info.width >= 640 && info.height >= 480 && info.stride >= info.width);
    c.that("refresh rate", info.refresh_mhz == 60_000 && info.frame_period > 0 && info.frequency > 0);
    c.that("frame period", info.frame_period.abs_diff(info.frequency / 60) <= 1);
    c.that("not owned yet", info.flags == 0);
    let px = [0u32; 4];
    // SAFETY: valid pointers.
    let s = unsafe { sys::OpPresentDisplay(viewer, px.as_ptr().cast(), 4 * info.width as usize, RECTS.as_ptr().cast(), 1, 0) };
    c.status("present without owning", s, ACCESS_DENIED);

    // 2. Owning it.
    let mut d = match Display::acquire() {
        Ok(d) => d,
        Err(s) => {
            say!("opcomp selftest: cannot own the display: {:#010x}", s as u32);
            return c.0 + 1;
        }
    };
    c.that("owner flags", d.info.flags == abi::OWNED | abi::OWNER);
    c.status("a second owner", display::open(true).map(|_| 0).unwrap_or_else(|e| e), SHARING_VIOLATION);
    let (s, i, n): (i32, DisplayInfo, u32) = query(viewer, abi::INFO);
    c.status("query info", s, SUCCESS);
    c.that("info length", n == 64);
    c.that("viewer sees the owner", i.flags == abi::OWNED);
    let (s, stats0, n): (i32, DisplayStats, u32) = query(d.handle, abi::STATS);
    c.status("query stats", s, SUCCESS);
    c.that("stats length", n == 64 && stats0.acquisitions >= 1);

    // 3. Frames.
    let (s, first) = wait(d.handle, u64::MAX, None);
    c.status("wait for the next frame", s, SUCCESS);
    let mut prev = first;
    for k in 0..10 {
        let (s, f) = wait(viewer, prev.frame, None);
        c.status("wait for a frame", s, SUCCESS);
        c.that("frames follow each other", f.frame == prev.frame + 1 + f.skipped);
        c.that("a frame starts one period after the last", f.start == first.start + (f.frame - first.frame) * info.frame_period);
        c.that("returned after the frame began", f.now >= f.start);
        if c.0 > 0 {
            say!("opcomp selftest: frame {k}: {:?} after {:?}", f, prev);
            break;
        }
        prev = f;
    }
    let (s, _) = wait(viewer, prev.frame + 600, Some(-10_000)); // 1 ms
    c.status("a wait that times out", s, TIMEOUT);

    // 4. Presents the kernel checks.
    let (w, h) = (d.width(), d.height());
    d.back.fill(FIRST);
    let full = [[0, 0, w as i32, h as i32]];
    c.status("full-screen present", d.present_rects(&full), SUCCESS);
    for y in 0..h {
        for x in 0..w {
            d.back[(y * w + x) as usize] = pattern(x, y);
        }
    }
    c.status("pattern present", d.present_rects(&RECTS), SUCCESS);
    let (_, stats1, _): (i32, DisplayStats, u32) = query(d.handle, abi::STATS);
    c.that("two presents counted", stats1.presents == stats0.presents + 2);
    if !sys::wait_named_event("OpOS-DisplayCheck", 60_000) {
        say!("opcomp selftest: no OpOS-DisplayCheck event (not started by the kernel test)");
    }

    // 5. Bad arguments.
    let mut hh = 0usize;
    // SAFETY: valid pointers or deliberately bad ones the kernel checks.
    unsafe {
        c.status("unknown flag", sys::OpOpenDisplay(&mut hh, 2, core::ptr::null_mut(), 0), INVALID_PARAMETER);
        let mut small = [0u8; 16];
        c.status("short info buffer", sys::OpOpenDisplay(&mut hh, 0, small.as_mut_ptr(), 16), BUFFER_TOO_SMALL);
        let mut n = 0u32;
        c.status("short query buffer", sys::OpQueryDisplay(viewer, abi::INFO, small.as_mut_ptr(), 16, &mut n), BUFFER_TOO_SMALL);
        c.that("needed length reported", n == 64);
        c.status("unknown class", sys::OpQueryDisplay(viewer, 7, small.as_mut_ptr(), 16, &mut n), INVALID_INFO_CLASS);
        let src = d.back.as_ptr().cast::<u8>();
        let pitch = 4 * w as usize;
        c.status("pitch too small", sys::OpPresentDisplay(d.handle, src, pitch - 4, full.as_ptr().cast(), 1, 0), INVALID_PARAMETER);
        c.status("unaligned pitch", sys::OpPresentDisplay(d.handle, src, pitch + 2, full.as_ptr().cast(), 1, 0), INVALID_PARAMETER);
        let many = vec![[0i32; 4]; abi::MAX_PRESENT_RECTS + 1];
        c.status("too many rectangles", sys::OpPresentDisplay(d.handle, src, pitch, many.as_ptr().cast(), many.len() as u32, 0), INVALID_PARAMETER);
        c.status("bad rectangle pointer", sys::OpPresentDisplay(d.handle, src, pitch, 0x10 as *const i32, 1, 0), ACCESS_VIOLATION);
        c.status("kernel source", sys::OpPresentDisplay(d.handle, 0xFFFF_8000_0000_0000u64 as *const u8, pitch, full.as_ptr().cast(), 1, 0), ACCESS_VIOLATION);
        c.status("unmapped source", sys::OpPresentDisplay(d.handle, 0x1000 as *const u8, pitch, full.as_ptr().cast(), 1, 0), ACCESS_VIOLATION);
        c.status("bad frame pointer", sys::OpWaitForFrame(viewer, 0, 0x10 as *mut u8, core::ptr::null()), ACCESS_VIOLATION);
        c.status("bad handle", sys::OpWaitForFrame(0x7FF0, 0, core::ptr::null_mut(), core::ptr::null()), 0xC000_0008u32 as i32);
    }

    // 6. The cursor.
    let mut cur = CursorInfo::default();
    let cp = (&raw mut cur).cast::<u8>();
    let zero = 0i64;
    // SAFETY: valid pointers or deliberately bad ones the kernel checks.
    unsafe {
        c.status("cursor read by a non-owner", sys::OpReadCursor(viewer, 0, cp, &zero), ACCESS_DENIED);
        c.status("cursor read", sys::OpReadCursor(d.handle, 0, cp, &zero), SUCCESS);
        let info = d.info;
        c.that("the cursor is on the screen", cur.serial > 0 && (0..info.width as i32).contains(&cur.x) && (0..info.height as i32).contains(&cur.y));
        let serial = cur.serial;
        c.status("cursor poll", sys::OpReadCursor(d.handle, serial, cp, &zero), TIMEOUT);
        c.that("the poll says where the cursor is", cur.serial == serial);
        let t0 = sys::now();
        let ms = -10_000i64;
        c.status("cursor wait that times out", sys::OpReadCursor(d.handle, serial, cp, &ms), TIMEOUT);
        c.that("the cursor wait lasted its timeout", sys::us(sys::now() - t0) >= 1_000);
        c.status("kernel cursor buffer", sys::OpReadCursor(d.handle, 0, 0xFFFF_8000_0000_0000u64 as *mut u8, &zero), ACCESS_VIOLATION);
        c.status("bad cursor timeout pointer", sys::OpReadCursor(d.handle, serial, cp, 0x10 as *const i64), ACCESS_VIOLATION);
        c.status("cursor from a bad handle", sys::OpReadCursor(0x7FF0, 0, cp, &zero), 0xC000_0008u32 as i32);
    }

    // 7. The scene and window surfaces (the windows themselves are the GUI
    // test's windows scene).
    let mut hdr = abi::SceneHeader::default();
    let mut ents = [abi::SceneWindow::default(); 4];
    let mut surf = abi::SceneSurface::default();
    let hp = (&raw mut hdr).cast::<u8>();
    let ep = ents.as_mut_ptr().cast::<u8>();
    let sp = (&raw mut surf).cast::<u8>();
    // SAFETY: valid pointers or deliberately bad ones the kernel checks.
    unsafe {
        c.status("scene read by a non-owner", sys::OpReadScene(viewer, 0, hp, ep, 4, &zero), ACCESS_DENIED);
        // A serial the scene has not reached: a poll times out, and says
        // where the scene is.
        c.status("scene poll", sys::OpReadScene(d.handle, u64::MAX, hp, ep, 4, &zero), TIMEOUT);
        let now = hdr.serial;
        let t0 = sys::now();
        let ms = -10_000i64;
        c.status("scene wait that times out", sys::OpReadScene(d.handle, now, hp, ep, 4, &ms), TIMEOUT);
        c.that("the scene wait lasted its timeout", sys::us(sys::now() - t0) >= 1_000);
        c.that("the serial did not move", hdr.serial == now);
        c.status("kernel scene header", sys::OpReadScene(d.handle, u64::MAX, 0xFFFF_8000_0000_0000u64 as *mut u8, ep, 4, &zero), ACCESS_VIOLATION);
        c.status("bad scene timeout pointer", sys::OpReadScene(d.handle, u64::MAX, hp, ep, 4, 0x10 as *const i64), ACCESS_VIOLATION);
        c.status("scene from a bad handle", sys::OpReadScene(0x7FF0, 0, hp, ep, 4, &zero), 0xC000_0008u32 as i32);
        c.status("surface mapped by a non-owner", sys::OpMapSurface(viewer, 0x0001_0001, sp), ACCESS_DENIED);
        // The desktop window is not one of the window table's windows, and
        // a window that does not exist is refused the same way: with
        // ERROR_INVALID_WINDOW_HANDLE's status.
        c.status("surface of the desktop window", sys::OpMapSurface(d.handle, 0x0001_0001, sp), INVALID_WINDOW);
        c.status("surface of no window", sys::OpMapSurface(d.handle, 0x7FFF_FFFE, sp), INVALID_WINDOW);
    }

    // 8. Its frame would begin behind the last number.
    let far = abi::SceneWindow { rect: [i32::MAX - 3, 100, i32::MAX, 300], style: WS_THICKFRAME | WS_CAPTION, ..Default::default() };
    let geometry = Geometry::of(&far, Rect::from_edges(0, 0, info.width as i32, info.height as i32));
    c.that("a window at the end of the numbers covers nothing", geometry.visible.is_empty());

    sys::close(viewer);
    drop(d);
    // The display is free again.
    match display::open(true) {
        Ok((h, info)) => {
            c.that("owned again after the owner closed", info.flags == abi::OWNED | abi::OWNER);
            sys::close(h);
        }
        Err(s) => c.status("own again", s, SUCCESS),
    }
    say!("opcomp selftest: {} failure(s)", c.0);
    c.0
}
