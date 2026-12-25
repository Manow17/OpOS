//! Self-tests of the display device: the frame clock, and the compositor
//! process owning the display and presenting to it (Phase 5); its screens and
//! presents from memory (Phase 8, `screens.rs` and `processes.rs`).

use super::TestResult;
use crate::arch::cpu;
use crate::gui::display;
use crate::ntstatus as nt;
use crate::proc::event::Event;
use crate::proc::handle::Object;
use crate::proc::{self, names};
use crate::{console, percpu, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

mod processes;
mod screens;

pub use processes::TESTS as PRESENTS;
pub use screens::TESTS as SCREENS;
pub use screens::{Flipper, on_a_flipper};

pub fn frame_clock_paces_waiters() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no framebuffer: nothing to test)");
        return Ok(());
    };
    let entries = || (0..percpu::all().count()).map(sched::timer_entries).sum::<usize>();
    let base = entries();
    let first = d.wait_frame(u64::MAX, None, || false).ok_or("the first frame wait returned no frame")?;
    check!(first.now >= first.start && first.start == d.frame_start(first.frame), "first frame {first:?}");
    let mut prev = first;
    let (mut late_sum, mut late_max, mut skipped) = (0u64, 0u64, 0u64);
    const N: u64 = 30;
    for _ in 0..N {
        let f = d.wait_frame(prev.frame, None, || false).ok_or("a frame wait returned before its frame")?;
        check!(f.frame == prev.frame + 1 + f.skipped, "frame {} after {} with {} skipped", f.frame, prev.frame, f.skipped);
        check!(f.start == d.frame_start(f.frame), "frame {} starts at {} instead of {}", f.frame, f.start, d.frame_start(f.frame));
        check!(f.now >= d.frame_start(prev.frame + 1), "returned before the frame it waited for began");
        let late = time::ticks_to_us(f.now - d.frame_start(prev.frame + 1));
        late_sum += late;
        late_max = late_max.max(late);
        skipped += f.skipped;
        prev = f;
    }
    let frames = prev.frame - first.frame;
    check!(frames >= N, "{frames} frames for {N} waits");
    let period_us = time::ticks_to_us(prev.start - first.start) / frames;
    check!(period_us.abs_diff(16_666) <= 1, "a frame lasts {period_us} us");

    // A wait for a frame far ahead ends at its deadline; an interrupted
    // one at once.
    let t0 = cpu::rdtsc();
    let r = d.wait_frame(d.current_frame() + 600, Some(t0 + time::us_to_ticks(2_000)), || false);
    let waited = time::ticks_to_us(cpu::rdtsc() - t0);
    check!(r.is_none(), "a wait for a frame 10 s away returned {r:?}");
    check!((2_000..1_000_000).contains(&waited), "a 2 ms deadline ended the wait after {waited} us");
    let t0 = cpu::rdtsc();
    check!(d.wait_frame(d.current_frame() + 600, None, || true).is_none(), "an interrupted wait returned a frame");
    check!(time::ticks_to_us(cpu::rdtsc() - t0) < 100_000, "an interrupted wait slept");
    let left = entries();
    check!(left <= base, "{} timer entries left behind by frame waits", left - base);
    kprintln!(
        "OPOS-METRIC frame_clock period_us={period_us} waits={N} skipped={skipped} late_us_avg={} late_us_max={late_max}",
        late_sum / N
    );
    Ok(())
}

/// The background opcomp.exe's self-test presents first.
const FIRST: u32 = 0xFF10_2030;
/// The rectangles it then presents its pattern in.
const RECTS: [[i64; 4]; 5] = [[10, 20, 300, 200], [250, 150, 600, 420], [1200, 700, 1400, 900], [500, 500, 500, 600], [-50, -50, 40, 30]];

fn pattern(x: u32, y: u32) -> u32 {
    0xFF00_0000 | (((x * 7 + y * 13) & 0xFF) << 16) | (((x ^ y) & 0xFF) << 8) | ((x + 3 * y) & 0xFF)
}

pub fn compositor_owns_and_presents_to_the_display() -> TestResult {
    let Some(d) = display::get() else {
        kprintln!("  (no framebuffer: nothing to test)");
        return Ok(());
    };
    check!(!d.is_owned(), "the display is owned before the test");
    let event = Arc::new(Event::new(true, false));
    let (name, _) = names::create("OpOS-DisplayCheck", false, false, names::Kind::Event, || Object::Event(event.clone()))
        .map_err(|e| format!("creating the event: {}", nt::name(e)))?;
    let before = d.stats();
    let p = proc::spawn_args("opcomp.exe", "selftest").map_err(|e| format!("spawn opcomp.exe: {}", nt::name(e)))?;
    let checked = (|| -> TestResult {
        // opcomp.exe presents a colour over the whole screen, then a
        // pattern in five rectangles, then waits for the event.
        let deadline = cpu::rdtsc() + time::us_to_ticks(60_000_000);
        while d.stats().presents < before.presents + 2 {
            check!(!p.has_exited(), "opcomp.exe exited ({:#x}) before presenting", p.exit_status() as u32);
            check!(cpu::rdtsc() < deadline, "opcomp.exe presented nothing within 60 s");
            sched::sleep_ms(10);
        }
        check!(d.is_owned() && console::is_suspended(), "the console still draws while opcomp.exe owns the display");
        kprintln!("  (the console must not draw this line over the compositor)");
        let (w, h) = (i64::from(d.width), i64::from(d.height));
        let clipped = RECTS.map(|r| {
            let (x0, y0) = (r[0].clamp(0, w), r[1].clamp(0, h));
            [x0, y0, r[2].clamp(x0, w), r[3].clamp(y0, h)]
        });
        let mut bad = 0u64;
        let mut first_bad = String::new();
        for y in 0..d.height {
            for x in 0..d.width {
                let (xi, yi) = (i64::from(x), i64::from(y));
                let inside = clipped.iter().any(|r| xi >= r[0] && xi < r[2] && yi >= r[1] && yi < r[3]);
                let want = if inside { pattern(x, y) } else { FIRST };
                let got = d.read_pixel(x, y);
                if got != want {
                    if bad == 0 {
                        first_bad = format!("({x},{y}): {got:08x} instead of {want:08x}");
                    }
                    bad += 1;
                }
            }
        }
        check!(bad == 0, "{bad} framebuffer pixels differ from what was presented, first at {first_bad}");
        let s = d.stats();
        let area: i64 = clipped.iter().map(|r| (r[2] - r[0]) * (r[3] - r[1])).sum();
        check!(s.presents - before.presents == 2, "{} presents", s.presents - before.presents);
        check!(s.pixels - before.pixels == (w * h + area) as u64, "{} pixels counted for {} presented", s.pixels - before.pixels, w * h + area);
        check!(s.rects - before.rects == 5, "{} rectangles counted (the empty one does not count)", s.rects - before.rects);
        Ok(())
    })();
    event.set();
    let status = proc::wait_exit(&p, 60_000);
    if status.is_none() {
        proc::terminate(&p, 1);
    }
    checked?;
    let status = status.ok_or("opcomp.exe selftest did not exit within 60 s")?;
    check!(status == 0, "opcomp.exe selftest: {} check(s) failed", status);
    check!(!d.is_owned() && !console::is_suspended(), "the display was not given back to the console");
    // Owned and given back from the kernel too.
    let owner = d.acquire().map_err(|e| format!("acquiring after the compositor: {}", nt::name(e)))?;
    check!(d.acquire().is_err(), "two owners at once");
    check!(console::is_suspended());
    drop(owner);
    check!(!d.is_owned() && !console::is_suspended(), "the kernel's handle did not give the display back");
    drop(name);
    Ok(())
}
