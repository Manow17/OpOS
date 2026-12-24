//! Xe-LP's planes as the screen (Phase 8 piece 21), on the model of the chip:
//! they need `opos.xe=model`, and pass at once without.
//!
//! * `xe_refresh_of_the_edid`: which rate is taken for the measured one.
//! * `xe_screen_on_the_model`, the joined check of the same name: the model's
//!   lit screen in the place of the real one. What its pipe shows is compared
//!   pixel by pixel: the canvas with the console, two pictures flipped to, the
//!   cursor, the canvas again. Then piece 14's tests of screens and presents
//!   run on it, and no write of all that broke a rule of the manual's.

use super::{TestResult, Tests};
use crate::drivers::xe_display;
use alloc::format;

macro_rules! check {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

pub const TESTS: Tests = &[("xe_refresh_of_the_edid", refresh_of_the_edid), ("xe_screen_on_the_model", on_the_model)];

fn refresh_of_the_edid() -> TestResult {
    let modes = [(1920, 1080, 60_000), (1920, 1080, 59_940), (1920, 1080, 144_000), (2560, 1440, 59_951)];
    for (size, measured, expected) in [
        ([1920, 1080], 59_938, 59_940),
        ([1920, 1080], 60_002, 60_000),
        ([1920, 1080], 143_900, 144_000),
        // None is near, or only another size's.
        ([1920, 1080], 75_001, 75_001),
        ([1280, 720], 60_002, 60_002),
    ] {
        let taken = xe_display::refresh(size, measured, &modes);
        check!(taken == expected, "{size:?} at {measured} mHz is taken for {taken}, not {expected}");
    }
    Ok(())
}

#[cfg(not(feature = "xe-model"))]
fn on_the_model() -> TestResult {
    Ok(())
}

/// The first pixel the model's screen shows, while it is the one in use.
#[cfg(not(feature = "xe-model"))]
pub fn first_pixel() -> Option<u32> {
    None
}

#[cfg(feature = "xe-model")]
pub use modelled::first_pixel;
#[cfg(feature = "xe-model")]
use modelled::on_the_model;

#[cfg(feature = "xe-model")]
mod modelled {
    use super::super::{TestResult, display as others};
    use crate::drivers::xe::model;
    use crate::drivers::xe_display::{self, XeScreen};
    use crate::gpu::fence::Fence;
    use crate::gui::display::{self, Display, Layout, Present};
    use crate::gui::screen::{FLIP, Screen, VBLANK};
    use crate::mm::section::{DataSection, Pages};
    use crate::mm::{PAGE_SIZE, phys_to_virt};
    use crate::ntstatus::{self as nt, NtStatus};
    use crate::{console, sched, time};
    use alloc::boxed::Box;
    use alloc::format;
    use alloc::string::String;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::Ordering;

    /// DXGI's B8G8R8X8.
    const BGRX: u32 = 88;
    /// The colours; the fourth byte of a pixel is not shown.
    const SHOWN: u32 = 0xFF_FFFF;

    fn said(what: &'static str) -> impl Fn(NtStatus) -> String {
        move |e| format!("{what}: {}", nt::name(e))
    }

    fn soon(done: impl Fn() -> bool) -> bool {
        let until = time::now_us() + 20_000_000;
        while !done() {
            if time::now_us() > until {
                return false;
            }
            sched::sleep_ms(1);
        }
        true
    }

    pub fn on_the_model() -> TestResult {
        let Some((d, s)) = display::get().zip(xe_display::get()) else {
            // (With the model there is a screen, or this has nothing to say.)
            check!(crate::fwcfg::value("opos.xe") != Some("model"), "the model's screen was not found");
            return Ok(());
        };
        // (Those of the engines' tests, which mean to break some.)
        let _ = no_breach("before");
        let real = d.current();
        display::use_screen(s.clone());
        let result = shows_what_it_should(&d, s).and_then(|()| others_tests());
        display::switch_to(real);
        result?;
        check!(soon(|| s.flipped()), "the model's screen is not back on its canvas");
        no_breach("on the screen")?;
        kprintln!("OPOS-CHECKED 21-screen-on-the-model");
        Ok(())
    }

    pub fn first_pixel() -> Option<u32> {
        let (d, s) = display::get().zip(xe_display::get())?;
        let in_use = core::ptr::addr_eq(Arc::as_ptr(&d.screen()), Arc::as_ptr(s));
        let shown = model::ask(|m| m.picture()).flatten().filter(|_| in_use)?;
        shown.pixels.first().map(|c| c | !SHOWN)
    }

    /// Piece 14's, on whatever screen is in use.
    fn others_tests() -> TestResult {
        for (name, test) in others::SCREENS.iter().chain(others::PRESENTS) {
            kprintln!("  on Xe-LP's screen: {}", name);
            test().map_err(|e| format!("{name}: {e}"))?;
            no_breach(name)?;
        }
        Ok(())
    }

    fn no_breach(when: &str) -> TestResult {
        let breaches = model::ask(|m| m.breaches()).ok_or("there is no model")?;
        check!(breaches.is_empty(), "{when}: {} rules broken, the first: {:?}", breaches.len(), breaches[0]);
        // (The model's own thread may have heard of it first.)
        let heard = model::broken();
        check!(heard.is_none(), "{when}: a rule of the manual is broken: {}", heard.unwrap_or_default());
        Ok(())
    }

    /// The first pixel that the pipe shows and `want(x, y)` is not.
    fn differs(want: impl Fn(u32, u32) -> u32) -> Option<String> {
        let Some(p) = model::ask(|m| m.picture()).flatten() else { return Some("the pipe is dark".into()) };
        let at = |i: usize| (i as u32 % p.width, i as u32 / p.width);
        let wrong = p.pixels.iter().enumerate().find(|(i, c)| *c & SHOWN != want(at(*i).0, at(*i).1) & SHOWN);
        wrong.map(|(i, c)| format!("{:?} is {:#x}, not {:#x}", at(i), c & SHOWN, want(at(i).0, at(i).1) & SHOWN))
    }

    /// Whether the pipe soon shows this: a blank may have to come first.
    fn shows(what: &str, want: impl Fn(u32, u32) -> u32) -> TestResult {
        let mut last = None;
        let shown = soon_with(&mut last, || differs(&want));
        check!(shown, "{what}: {}", last.unwrap_or_default());
        Ok(())
    }

    /// Asks a few times what is wrong, until nothing is.
    fn soon_with(last: &mut Option<String>, wrong: impl Fn() -> Option<String>) -> bool {
        for _ in 0..50 {
            *last = wrong();
            if last.is_none() {
                return true;
            }
            sched::sleep_ms(20);
        }
        false
    }

    /// A picture as programs make it: its rows begin with a page.
    struct Whole {
        section: Arc<DataSection>,
        at: Layout,
        size: [u32; 2],
    }

    impl Whole {
        fn new(size: [u32; 2], offset: u64, more: u32, colour: impl Fn(u32, u32) -> u32) -> Result<Whole, String> {
            let at = Layout { offset, stride: 4 * size[0] + more, format: BGRX };
            let section = DataSection::for_gpu(offset + u64::from(at.stride) * u64::from(size[1]), true).map_err(said("memory for the screen"))?;
            let Pages::Screen(frames) = &section.pages else { return Err("no pages for the screen".into()) };
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let to = offset + u64::from(y) * u64::from(at.stride) + 4 * u64::from(x);
                    let p = phys_to_virt(frames[(to / PAGE_SIZE) as usize]) + to % PAGE_SIZE;
                    // SAFETY: in a page of the section, which is held.
                    unsafe { (p as *mut u32).write_volatile(colour(x, y)) };
                }
            }
            Ok(Whole { section, at, size })
        }

        fn show(&self, d: &Display, gone: &Arc<Fence>, n: u64) -> TestResult {
            let present = Present::new(self.section.clone(), self.at, self.size, &[], 0, Some((gone.clone(), n))).map_err(said("a picture"))?;
            d.present_memory(present, None, || false).map_err(said("a present"))
        }
    }

    fn shows_what_it_should(d: &Display, s: &Arc<XeScreen>) -> TestResult {
        let size = d.size();
        check!(s.caps() & (FLIP | VBLANK) == FLIP | VBLANK && size == [s.mode().width, s.mode().height], "{:#x}, {size:?}", s.caps());
        // The model's clock is this machine's: its screen has 60 Hz.
        check!(s.mode().refresh_mhz.abs_diff(60_000) < 600, "{} mHz", s.mode().refresh_mhz);

        let gone = Fence::new(0);
        let owner = d.acquire().map_err(said("owning the display"))?;
        shows("the canvas", |x, y| d.read_pixel(x, y))?;
        let canvas = d.read_pixel(9, 9);
        let across = |x: u32, y: u32| x.wrapping_mul(0x01_0307) ^ y;
        let down = |x: u32, y: u32| y.wrapping_mul(0x05_0101) ^ x << 3;
        let (a, b) = (Whole::new(size, 0, 0, across)?, Whole::new(size, 2 * PAGE_SIZE, 256, down)?);
        let blanks = s.blanks.load(Ordering::Relaxed);
        for n in 0..4 {
            a.show(d, &gone, 2 * n + 1)?;
            shows("the first picture", across)?;
            b.show(d, &gone, 2 * n + 2)?;
            shows("the second picture", down)?;
            check!(soon(|| gone.value() == 2 * n + 1), "the picture before was not let go: {}", gone.value());
        }
        check!(d.read_pixel(9, 9) == canvas, "the pictures were copied to the canvas, not flipped to");
        check!(s.blanks.load(Ordering::Relaxed) > blanks, "no vertical blank made an interrupt");
        if s.caps() & crate::gui::screen::CURSOR != 0 {
            cursor(s, down)?;
        }
        drop(owner);
        shows("the console", |x, y| d.read_pixel(x, y))?;
        check!(d.read_pixel(size[0] - 1, size[1] - 1) == console::BG && soon(|| gone.value() == 8), "the last picture was not let go");
        Ok(())
    }

    /// The cursor over a picture, in two shapes, half outside, and gone.
    fn cursor(s: &XeScreen, under: impl Fn(u32, u32) -> u32) -> TestResult {
        let shape = |colour: u32| -> Result<Box<[u32; 4096]>, String> {
            // The lower half shows what is under it.
            let pixels: Vec<u32> = (0..4096).map(|i| if i < 2048 { 0xFF00_0000 | colour } else { 0 }).collect();
            pixels.into_boxed_slice().try_into().map_err(|_| "4096 pixels are 4096 pixels".into())
        };
        for (n, (colour, at, hot)) in [(0xFF_FFFF, [200, 100], [3, 5]), (0x12_3456, [0, 0], [31, 9]), (0x65_4321, [400, 300], [0, 0])].into_iter().enumerate() {
            s.move_cursor(at[0], at[1]);
            s.cursor(Some(&*shape(colour)?), hot).map_err(said("the cursor"))?;
            let [left, top] = [0, 1].map(|i| at[i] - hot[i] as i32);
            let over = |x: u32, y: u32| (left..left + 64).contains(&(x as i32)) && (top..top + 32).contains(&(y as i32));
            shows(&format!("cursor {n}"), |x, y| if over(x, y) { colour } else { under(x, y) })?;
        }
        s.cursor(None, [0; 2]).map_err(said("hiding the cursor"))?;
        shows("no cursor", under)
    }
}
