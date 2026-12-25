//! Self-tests of the screens behind the display, and of presents from
//! memory (Phase 8, piece 14). The GPU step's machine has a virtio-gpu as
//! its only screen.
//!
//! * `screen_takes_every_size`: each size from 640x480 to 3840x2160 on
//!   virtio-gpu, with the scan-out's memory in as few pieces as there are
//!   and in single pages: the display's data, the canvas, the console on
//!   it; sizes it does not take leave everything as it was; the memory is
//!   given back.
//! * `presents_from_memory_reach_the_canvas`: whole pictures and damage,
//!   `ready` reached late, one more present than may wait, another size
//!   while the display is owned, and an owner that goes while its point is
//!   never reached.
//! * `presents_check_their_numbers`: layouts that leave the memory.
//! * `pictures_are_flipped_to`: on a made-up screen that flips at its
//!   vertical blank: which picture it shows, when each is let go, the frame
//!   clock on the blank, and the way back to the canvas and to the real
//!   screen.
//! * `console_comes_back_after_each_owner`: the console is on the screen
//!   soon after each owner goes.

use super::super::{TestResult, Tests};
use crate::arch::cpu;
use crate::drivers::virtio_gpu::{IN_SINGLE_PAGES, MAX_SIZE, MIN_SIZE};
use crate::gpu::fence::Fence;
use crate::gui::display::{self, Display, Layout, Point, Present};
use crate::gui::screen::{Canvas, FLIP, Picture, Screen, ScreenMode, VBLANK};
use crate::mm::section::{DataSection, Pages};
use crate::mm::{PAGE_SIZE, phys_to_virt, pmm};
use crate::ntstatus::{self as nt, NtStatus};
use crate::sync::SpinLock;
use crate::{console, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::gui as abi;

pub const TESTS: Tests = &[
    ("screen_takes_every_size", screen_takes_every_size),
    ("presents_from_memory_reach_the_canvas", presents_from_memory_reach_the_canvas),
    ("presents_check_their_numbers", presents_check_their_numbers),
    ("pictures_are_flipped_to", pictures_are_flipped_to),
    ("console_comes_back_after_each_owner", console_comes_back_after_each_owner),
];

/// DXGI's B8G8R8X8.
const BGRX: u32 = 88;
const BLACK: u32 = 0xFF00_0000;

fn said(what: &'static str) -> impl Fn(NtStatus) -> String {
    move |e| format!("{what}: {}", nt::name(e))
}

/// Whether `done` comes true within a time that a busy host needs too.
pub fn soon(done: impl Fn() -> bool) -> bool {
    let until = cpu::rdtsc() + time::us_to_ticks(20_000_000);
    while !done() {
        if cpu::rdtsc() > until {
            return false;
        }
        sched::sleep_ms(1);
    }
    true
}

fn size(width: u32, height: u32) -> ScreenMode {
    ScreenMode { width, height, refresh_mhz: 60_000 }
}

/// What the display says after it was asked for `m`.
fn check_size(d: &Display, m: ScreenMode, serial: u32) -> TestResult {
    let info = d.info(false);
    check!((info.width, info.height) == (m.width, m.height), "{}x{} is {}x{}", m.width, m.height, info.width, info.height);
    check!(info.mode_serial != serial, "{}x{}: the serial stayed {serial}", m.width, m.height);
    check!(info.stride >= m.width && info.format == abi::FORMAT_BGRX, "{}x{}: {info:?}", m.width, m.height);
    // The console is on the new canvas: a character of it, and its colour
    // in the far corner.
    let on = console::with_surface(|s| (s.width as u32, s.height as u32));
    check!(on == Some((m.width, m.height)), "the console is on {on:?} at {}x{}", m.width, m.height);
    check!(d.read_pixel(m.width - 1, m.height - 1) == console::BG, "{}x{}: the last pixel is {:#x}", m.width, m.height, d.read_pixel(m.width - 1, m.height - 1));
    d.current().screen.flush(&[[0, 0, m.width as i32, m.height as i32]]).map_err(said("a flush of everything"))
}

fn screen_takes_every_size() -> TestResult {
    let Some((d, screen)) = display::get().and_then(|d| Some((d, d.virtio()?))) else {
        kprintln!("  (the screen is no virtio-gpu: nothing to test)");
        return Ok(());
    };
    let first = d.screen().mode();
    // The EDID, where there is one, starts as each does.
    let edid = screen.gpu.edid(0).map_err(|e| format!("EDID: {e:?}"))?;
    check!(edid.is_empty() || edid.starts_with(&[0, 255, 255, 255, 255, 255, 255, 0]), "EDID: {:x?}", &edid[..edid.len().min(8)]);
    let mut sizes = display::modes();
    check!(sizes.iter().any(|m| (m.width, m.height) == (first.width, first.height)), "the size in use is not offered");
    sizes.retain(|m| m.width <= 3840 && m.height <= 2160);
    for (w, h) in [(640, 480), (1024, 768), (1920, 1080), (3840, 2160)] {
        check!(sizes.iter().any(|m| (m.width, m.height) == (w, h)), "{w}x{h} is not offered");
    }
    // A width that no row of pages holds evenly.
    sizes.push(size(1001, 701));
    let errors = screen.gpu.stats.errors.load(Ordering::Relaxed);
    let free = pmm::stats().free;
    let result = [false, true].into_iter().try_for_each(|single| {
        IN_SINGLE_PAGES.store(single, Ordering::Relaxed);
        let (mut most, mut longest) = (0, 0);
        for &m in &sizes {
            let serial = d.info(false).mode_serial;
            let [w, h] = d.size();
            let t0 = cpu::rdtsc();
            display::set_mode(m).map_err(|e| format!("{}x{}: {}", m.width, m.height, nt::name(e)))?;
            longest = longest.max(time::ticks_to_us(cpu::rdtsc() - t0));
            if [w, h] != [m.width, m.height] {
                check_size(&d, m, serial)?;
                let pages = (4 * m.width as usize * m.height as usize).div_ceil(4096);
                check!(!single || screen.pieces() == pages, "{} pieces for {pages} single pages", screen.pieces());
                most = most.max(screen.pieces());
            }
        }
        kprintln!("OPOS-METRIC screen_sizes single_pages={single} sizes={} pieces_max={most} set_us_max={longest}", sizes.len());
        Ok(())
    });
    IN_SINGLE_PAGES.store(false, Ordering::Relaxed);
    // Those it does not take change nothing.
    let serial = d.info(false).mode_serial;
    let refused = [size(MIN_SIZE[0] - 1, 480), size(640, MIN_SIZE[1] - 1), size(MAX_SIZE[0] + 1, 1080), size(1920, MAX_SIZE[1] + 1), size(0, 0), size(u32::MAX, u32::MAX)];
    let taken = refused.iter().filter(|m| display::set_mode(**m).is_ok()).count();
    let same = d.info(false).mode_serial == serial;
    display::set_mode(first).map_err(said("back to the first size"))?;
    result?;
    check!(taken == 0 && same, "{taken} impossible sizes were taken");
    check!(screen.gpu.stats.errors.load(Ordering::Relaxed) == errors, "the device refused something");
    // (Other threads use some memory meanwhile: far less than a screen.)
    let lost = free.saturating_sub(pmm::stats().free);
    check!(lost < 2 << 20, "{lost} bytes did not come back");
    Ok(())
}

/// Memory for the screen that holds a picture of the display's size, in
/// rows with a little room, after some bytes that are not its own.
struct Canvases {
    section: Arc<DataSection>,
    at: Layout,
    size: [u32; 2],
}

impl Canvases {
    fn new(size: [u32; 2]) -> Result<Canvases, String> {
        let at = Layout { offset: 4096 + 64, stride: 4 * size[0] + 128, format: BGRX };
        let section = DataSection::for_gpu(at.offset + u64::from(at.stride) * u64::from(size[1]), true).map_err(said("memory for the screen"))?;
        Ok(Canvases { section, at, size })
    }

    /// Draws `color(x, y)` everywhere.
    fn draw(&self, color: impl Fn(u32, u32) -> u32) {
        let Pages::Screen(frames) = &self.section.pages else { return };
        for y in 0..self.size[1] {
            for x in 0..self.size[0] {
                let at = self.at.offset + u64::from(y) * u64::from(self.at.stride) + 4 * u64::from(x);
                let p = phys_to_virt(frames[(at / 4096) as usize]) + at % 4096;
                // SAFETY: in a page of the section, which is held.
                unsafe { (p as *mut u32).write_volatile(color(x, y)) };
            }
        }
    }

    fn present(&self, rects: &[[i32; 4]], gone: Point) -> Result<Present, String> {
        Present::new(self.section.clone(), self.at, self.size, rects, 0, gone).map_err(said("a picture"))
    }

    fn first_frame(&self) -> u64 {
        match &self.section.pages {
            Pages::Screen(frames) => frames[(self.at.offset / PAGE_SIZE) as usize],
            _ => 0,
        }
    }
}

fn pattern(x: u32, y: u32) -> u32 {
    BLACK | (x.wrapping_mul(31) ^ y.wrapping_mul(17)) & 0xFF_FFFF
}

/// The first pixel on the canvas that is not `want(x, y)`, of every one in
/// some rows.
fn differs(d: &Display, want: impl Fn(u32, u32) -> u32) -> Option<String> {
    let [w, h] = d.size();
    let mut at = (0..h).step_by(7).chain([h - 1]).flat_map(|y| (0..w).map(move |x| (x, y)));
    at.find(|&(x, y)| d.read_pixel(x, y) != want(x, y)).map(|(x, y)| format!("({x}, {y}) is {:#x}, not {:#x}", d.read_pixel(x, y), want(x, y)))
}

fn never() -> bool {
    false
}

fn presents_from_memory_reach_the_canvas() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let first = d.screen().mode();
    let (ready, gone) = (Fence::new(0), Fence::new(0));
    let left = |n: u64| soon(|| gone.value() >= n);
    let owner = d.acquire().map_err(said("owning the display"))?;
    let c = Canvases::new(d.size())?;
    let show = |rects: &[[i32; 4]], point: Point, n: u64| d.present_memory(c.present(rects, Some((gone.clone(), n)))?, point, never).map_err(said("a present"));

    // The whole picture, then only what is said to have changed.
    c.draw(pattern);
    show(&[], None, 1)?;
    check!(left(1), "a picture was never copied");
    if let Some(e) = differs(&d, pattern) {
        return Err(format!("after a whole picture: {e}"));
    }
    c.draw(|_, _| BLACK);
    let damage = [[10, 20, 30, 40], [-50, -50, 5, 5], [i32::MIN, 100, i32::MAX, 102], [50, 50, 40, 60]];
    show(&damage, None, 2)?;
    check!(left(2), "damage was never copied");
    let changed = |x: u32, y: u32| ((10..30).contains(&x) && (20..40).contains(&y)) || (x < 5 && y < 5) || (100..102).contains(&y);
    if let Some(e) = differs(&d, |x, y| if changed(x, y) { BLACK } else { pattern(x, y) }) {
        return Err(format!("after damage: {e}"));
    }

    // One whose point is reached late is not shown before; meanwhile no
    // other can wait.
    show(&[], Some((ready.clone(), 1)), 3)?;
    let r = d.present_memory(c.present(&[], None)?, None, || true);
    check!(r == Err(nt::THREAD_IS_TERMINATING), "a second one waited: {r:?}");
    sched::sleep_ms(20);
    check!(gone.value() == 2 && d.read_pixel(200, 200) == pattern(200, 200), "it was shown before its point");
    let _ = ready.signal(1);
    check!(left(3) && d.read_pixel(200, 200) == BLACK, "it was not shown after its point");

    // The screen changes under its owner, who presents for the old size.
    if display::set_mode(size(800, 600)).is_ok() {
        c.draw(pattern);
        let r = show(&[[0, 0, 1, 1]], None, 4);
        let bad = if left(4) { differs(&d, pattern) } else { Some("it never was".into()) };
        display::set_mode(first).map_err(said("back to the first size"))?;
        r?;
        check!(bad.is_none(), "a picture larger than the screen: {}", bad.unwrap_or_default());
        check!(console::is_suspended(), "the console draws after a change of the size");
    } else {
        let _ = gone.signal(4);
    }

    // The owner goes while its picture waits for a point never reached.
    show(&[], Some((ready.clone(), 99)), 5)?;
    sched::sleep_ms(20);
    check!(gone.value() == 4 && d.present_waits(), "a picture did not wait for its point");
    drop(owner);
    check!(gone.value() == 5 && !d.present_waits(), "the picture outlived its owner");
    check!(soon(|| d.console_waits().is_none()) && !console::is_suspended(), "the console did not come back");
    let [w, h] = d.size();
    check!(d.read_pixel(w - 1, h - 1) == console::BG, "the owner's picture is still there");
    // Its point reached after all: nothing happens.
    let _ = ready.signal(99);
    sched::sleep_ms(20);
    check!(d.read_pixel(w - 1, h - 1) == console::BG, "a picture was shown over the console");
    Ok(())
}

fn presents_check_their_numbers() -> TestResult {
    let screen = [64u32, 48];
    let bytes = 4 * 64 * 48;
    let memory = DataSection::for_gpu(bytes, true).map_err(said("memory for the screen"))?;
    let new = |offset: u64, stride: u32, format: u32| Present::new(memory.clone(), Layout { offset, stride, format }, screen, &[], 0, None).map(|_| ());
    check!(new(0, 256, BGRX).is_ok() && new(0, 256, 87).is_ok(), "a picture that fits was refused");
    let bad = [
        (4, 256, BGRX),              // the last row's end lies outside
        (0, 260, BGRX),              //
        (0, 252, BGRX),              // rows shorter than the screen's
        (0, 0, BGRX),
        (0, 257, BGRX),              // not whole pixels
        (2, 256, BGRX),
        (u64::MAX - 3, 256, BGRX),   // sums that wrap
        (u64::MAX - bytes + 1, 256, BGRX),
        (0, u32::MAX - 3, BGRX),
        (0, 256, 28),                // formats the screen does not have
        (0, 256, 0),
    ];
    for (offset, stride, format) in bad {
        check!(new(offset, stride, format) == Err(nt::INVALID_PARAMETER), "offset {offset}, stride {stride}, format {format} were taken");
    }
    // Memory that is not for the screen.
    let plain = DataSection::for_gpu(bytes, false).map_err(said("memory"))?;
    let at = Layout { offset: 0, stride: 256, format: BGRX };
    check!(Present::new(plain, at, screen, &[], 0, None).is_err(), "memory that cannot be shown was taken");
    Ok(())
}

/// A screen that flips at its vertical blank, which the test makes.
pub struct Flipper {
    mode: ScreenMode,
    pixels: SpinLock<Vec<u32>>,
    base: u64,
    state: SpinLock<Flips>,
    /// How often its blank was turned on and off.
    asked: [AtomicU32; 2],
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Flips {
    /// The first page of the picture shown; 0: the canvas.
    pub shown: u64,
    /// The one it changes to at the next blank.
    pub next: Option<u64>,
    flushes: u32,
}

impl Flipper {
    fn new(mode: ScreenMode) -> Arc<Flipper> {
        let mut pixels = alloc::vec![0u32; (mode.width * mode.height) as usize];
        let base = pixels.as_mut_ptr() as u64;
        Arc::new(Flipper { mode, pixels: SpinLock::new(pixels), base, state: SpinLock::new(Flips::default()), asked: Default::default() })
    }

    /// A vertical blank at `now`.
    pub fn blank(&self, now: u64) {
        {
            let mut s = self.state.lock();
            if let Some(next) = s.next.take() {
                s.shown = next;
            }
        }
        display::vblank(now);
    }

    pub fn flips(&self) -> Flips {
        *self.state.lock()
    }
}

impl Screen for Flipper {
    fn caps(&self) -> u32 {
        FLIP | VBLANK
    }
    fn mode(&self) -> ScreenMode {
        self.mode
    }
    fn modes(&self) -> Vec<ScreenMode> {
        alloc::vec![self.mode]
    }
    fn canvas(&self) -> Canvas {
        Canvas { base: self.base, stride: self.mode.width, format: abi::FORMAT_BGRX, masks: [0xFF_0000, 0xFF00, 0xFF] }
    }
    fn flush(&self, _: &[[i32; 4]]) -> Result<(), NtStatus> {
        self.state.lock().flushes += 1;
        Ok(())
    }
    fn flip(&self, picture: &Picture) -> Result<(), NtStatus> {
        self.state.lock().next = Some(picture.frames[(picture.offset / PAGE_SIZE) as usize]);
        Ok(())
    }
    fn flipped(&self) -> bool {
        self.state.lock().next.is_none()
    }
    fn unflip(&self) {
        self.state.lock().next = Some(0);
    }
    fn set_mode(&self, _: ScreenMode) -> Result<(), NtStatus> {
        Err(nt::NOT_SUPPORTED)
    }
    fn vblank(&self, on: bool) {
        self.asked[usize::from(!on)].fetch_add(1, Ordering::Relaxed);
    }
    fn cursor(&self, _: Option<&[u32; 4096]>, _: [u32; 2]) -> Result<(), NtStatus> {
        Err(nt::NOT_SUPPORTED)
    }
    fn move_cursor(&self, _: i32, _: i32) {}
}

fn pictures_are_flipped_to() -> TestResult {
    on_a_flipper(flips)
}

/// Runs `test` while the display's screen is a made-up one that flips.
pub fn on_a_flipper(test: impl FnOnce(&Display, &Flipper) -> TestResult) -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let real = d.current();
    let made_up = Flipper::new(size(640, 480));
    display::use_screen(made_up.clone());
    let result = test(&d, &made_up);
    // (A blank still to come lets the change go on at once.)
    made_up.blank(cpu::rdtsc());
    display::switch_to(real);
    result?;
    check!(made_up.pixels.lock().len() == 640 * 480 && d.size() == [d.screen().mode().width, d.screen().mode().height], "the real screen is not back");
    check!(soon(|| Arc::strong_count(&made_up) == 1), "something still holds the screen left behind");
    Ok(())
}

fn flips(d: &Display, s: &Flipper) -> TestResult {
    let info = d.info(false);
    check!(info.flags & (abi::FLIP | abi::VBLANK | abi::MODES) == abi::FLIP | abi::VBLANK && (info.width, info.height) == (640, 480), "{info:?}");
    check!(d.read_pixel(639, 479) == console::BG, "the console is not on the new screen");
    let gone = Fence::new(0);
    let owner = d.acquire().map_err(said("owning the display"))?;
    let (a, b) = (Canvases::new([640, 480])?, Canvases::new([640, 480])?);
    a.draw(pattern);
    b.draw(|x, y| pattern(y, x));
    let show = |c: &Canvases, rects: &[[i32; 4]], n: u64| d.present_memory(c.present(rects, Some((gone.clone(), n)))?, None, never).map_err(said("a present"));

    // A picture is shown from the blank after it on; the one before is let
    // go then, not sooner. Its damage does not matter.
    show(&a, &[], 1)?;
    check!(soon(|| s.flips().next == Some(a.first_frame())), "no flip came: {:?}", s.flips());
    // The next one is not given to the screen before that blank.
    show(&b, &[[0, 0, 1, 1]], 2)?;
    sched::sleep_ms(20);
    check!(s.flips().next == Some(a.first_frame()) && d.present_waits(), "two flips at once: {:?}", s.flips());
    s.blank(cpu::rdtsc());
    check!(soon(|| s.flips().next == Some(b.first_frame())), "the second flip did not come: {:?}", s.flips());
    check!(s.flips().shown == a.first_frame() && gone.value() == 0, "a picture was let go while the screen showed it");
    s.blank(cpu::rdtsc());
    check!(soon(|| gone.value() == 1) && s.flips().shown == b.first_frame(), "the first picture was not let go");
    check!(s.asked[0].load(Ordering::Relaxed) >= 1, "the blank was never asked for");

    // The clock follows the blank, one frame each, also when they come at
    // uneven times.
    let period = d.info(false).frame_period;
    let mut at = d.frame_start(d.current_frame() + 2);
    s.blank(at);
    let from = d.current_frame().max(1);
    let numbered = |t: u64| (from.saturating_sub(4)..from + 16).find(|&n| d.frame_start(n) == t);
    let mut last = numbered(at).ok_or("no frame begins with the blank")?;
    for off in [40, -70, 120, 0, -20i64] {
        at = at.wrapping_add_signed(period as i64 + period as i64 * off / 1000);
        s.blank(at);
        let n = numbered(at).ok_or("no frame begins with a blank")?;
        check!(n == last + 1, "frame {n} after frame {last}");
        last = n;
    }

    // What a panic does while a flip is on its way and another picture
    // waits: the canvas is next.
    show(&a, &[], 3)?;
    check!(soon(|| s.flips().next == Some(a.first_frame())), "no third flip: {:?}", s.flips());
    show(&b, &[], 4)?;
    let interrupts = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    display::panic_flush();
    let next = s.flips().next;
    if interrupts {
        cpu::enable_interrupts();
    }
    check!(next == Some(0), "after a panic the screen changes to {next:?}");
    // (Nobody panicked: the presents go on.)
    s.blank(cpu::rdtsc());
    check!(soon(|| gone.value() == 2 && s.flips().next == Some(b.first_frame())), "presents do not go on: {:?}", s.flips());
    s.blank(cpu::rdtsc());
    check!(soon(|| gone.value() == 3), "the third picture was not let go");

    // The owner goes: the screen shows the canvas, with the console, from
    // the next blank on; only then is the picture let go.
    let flushes = s.flips().flushes;
    drop(owner);
    check!(s.flips().next == Some(0) && s.flips().flushes > flushes, "no way back to the canvas: {:?}", s.flips());
    check!(d.read_pixel(639, 479) == console::BG, "the console is not on the canvas");
    sched::sleep_ms(20);
    check!(gone.value() == 3, "the picture was let go while the screen showed it");
    s.blank(cpu::rdtsc());
    check!(soon(|| gone.value() == 4) && s.flips().shown == 0, "the last picture was not let go");
    check!(soon(|| s.asked[1].load(Ordering::Relaxed) >= 1), "the blank was never turned off");
    Ok(())
}

fn console_comes_back_after_each_owner() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no display: nothing to test)");
        return Ok(());
    };
    let c = Canvases::new(d.size())?;
    c.draw(pattern);
    let (mut sum, mut longest) = (0, 0);
    const N: u64 = 40;
    for i in 0..N {
        let owner = d.acquire().map_err(said("owning the display"))?;
        d.present_memory(c.present(&[], None)?, None, never).map_err(said("a present"))?;
        // Now while it is copied, now after.
        sched::sleep_ms(i % 4 * 5);
        kprintln!("  (owner {i}: this line is not on the screen)");
        let t0 = cpu::rdtsc();
        drop(owner);
        check!(soon(|| d.console_waits().is_none()), "the console was not flushed after owner {i}");
        let us = time::ticks_to_us(cpu::rdtsc() - t0);
        (sum, longest) = (sum + us, longest.max(us));
        check!(!d.present_waits(), "a picture still waits");
    }
    kprintln!("OPOS-METRIC console_back owners={N} us_avg={} us_max={longest}", sum / N);
    Ok(())
}
