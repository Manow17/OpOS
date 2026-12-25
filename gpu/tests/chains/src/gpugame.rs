//! `gpugame.exe`: a game's windows, for the harness
//! (`xtask/src/gpu/game.rs`; Phase 9). It starts the desktop, whose compositor
//! checks what it reads and says how each frame reaches the screen; then,
//! each part ending when the harness has looked and pressed the space bar:
//!
//! 1. a window covers the screen and presents the same picture again and
//!    again. The harness has things come above it; M shows a window as a
//!    menu would be, C the pointer, N a notification;
//! 2. it presents two pictures in turn, so that a mixture of both is seen;
//! 3. windows inside a window present, over and under each other: turned,
//!    moved, sized, hidden, closed, each time told to the harness, layer by
//!    layer;
//! 4. a window that covers the screen has one inside it that presents.
//!
//! `gpugame frames` counts its late pictures and `gpugame hostile` takes all
//! it can get (`gpuload.rs`); `gpugame plain` covers the screen without a
//! chain, as any program may.
//!
//! Every pixel of a picture follows from its place and colour ([`pattern`]):
//! the harness knows what is to be seen, all of it.

#![no_std]
#![no_main]

extern crate alloc;

mod family;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use family::{Family, GDI, ROOT};
use gpu_chains::picture::{BLUE, GREEN, Pixels, RED};
use gpu_chains::raw::Pictures;
use gpu_chains::sys::{self, Window};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_dllrt::log;
use opos_gpu::Error;
use opos_winabi::gpu::KIND_SOFTWARE;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// Longest the harness takes to look at one thing.
const LOOKS_MS: u64 = 120_000;
/// `gpugame frames`: how long it runs before it counts, and then.
const SETTLES_MS: u64 = 2_000;
const COUNTED_MS: u64 = 6_000;
/// A picture this long after the one before is late: half a frame.
const LATE_US: u64 = 25_000;
/// The window that M shows.
const MENU: [i32; 4] = [300, 200, 240, 160];
const VK_C: u32 = 0x43;
const VK_M: u32 = 0x4D;
const VK_N: u32 = 0x4E;
const VK_H: u32 = 0x48;
const VK_S: u32 = 0x53;
const VK_Z: u32 = 0x5A;
const VK_SPACE: u32 = 0x20;

/// The personality routine that the prebuilt `compiler_builtins` names in its
/// unwind data. Nothing here ever unwinds, so it is never called (as in the
/// compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    let done = match sys::arguments() {
        "frames on" => frames("on"),
        "frames off" => frames("off"),
        "hostile" => hostile(),
        "plain" => plain(),
        _ => desktop(),
    };
    if let Err(e) = &done {
        log(format_args!("gpugame: FAILED: {e}"));
    }
    sys::exit(u32::from(done.is_err()))
}

fn said(e: Error) -> String {
    format!("{e:?}")
}

/// The picture of a colour: no two pixels beside each other are alike, and
/// none is where it was after a move of less than 256.
fn pattern(p: &mut Pixels, color: u32) {
    for y in 0..p.height {
        for (x, to) in p.row(y).iter_mut().enumerate() {
            *to = color ^ ((x & 15) << 16 | (y & 15) << 8 | ((x >> 4) ^ (y >> 4)) & 15) as u32;
        }
    }
}

fn adapter() -> Result<u32, String> {
    let all = opos_gpu::adapters();
    Ok(all.iter().find(|a| a.kind == KIND_SOFTWARE).ok_or("no software adapter")?.id)
}

/// How many pictures come late, a screenful drawn twice for each.
fn frames(mode: &str) -> Result<(), String> {
    let w = Window::over_the_screen("Frames");
    let mut p = Pictures::new(adapter()?, &w).map_err(said)?;
    w.front();
    let (start, mut last) = (sys::ms(), sys::ticks());
    let (mut frames, mut late, mut longest) = (0, 0, 0);
    while sys::ms() < start + SETTLES_MS + COUNTED_MS {
        w.pump();
        p.show(&[], |p| [RED, BLUE].iter().for_each(|c| pattern(p, *c))).map_err(said)?;
        let now = sys::ticks();
        let us = sys::us(now - core::mem::replace(&mut last, now));
        if sys::ms() >= start + SETTLES_MS {
            (frames, late, longest) = (frames + 1, late + u32::from(us > LATE_US), longest.max(us));
        }
    }
    log(format_args!("OPOS-METRIC game_frames mode={mode} frames={frames} late={late} longest_us={longest}"));
    Ok(())
}

/// A window over the screen, and threads of the highest priority there is
/// that only compute, three for each processor: until somebody ends it.
fn hostile() -> Result<(), String> {
    let w = Window::over_the_screen("Hostile");
    let mut p = Pictures::new(adapter()?, &w).map_err(said)?;
    w.front();
    sys::greedy(3 * sys::processors());
    log(format_args!("gpugame: takes all it can get"));
    loop {
        w.pump();
        p.show(&[], |p| pattern(p, RED)).map_err(said)?;
    }
}

/// GDI's pixels over the screen: M has a window in front of them or not, Z
/// minimizes them for a while, S has the screen larger or not, H hangs.
fn plain() -> Result<(), String> {
    let w = Window::over_the_screen("Plain");
    w.front();
    let (mut above, mut larger) = (None, false);
    loop {
        w.pump();
        match sys::key() {
            Some(VK_M) if above.is_none() => {
                let small = Window::new("Small", [200, 150, 400, 300]);
                small.front();
                above = Some(small);
            }
            Some(VK_M) => {
                above = None;
                w.front();
            }
            Some(VK_Z) => {
                w.minimize(true);
                (0..150).for_each(|_| {
                    w.pump();
                    sys::sleep(10);
                });
                w.minimize(false);
                w.front();
            }
            Some(VK_S) => {
                larger = !larger;
                sys::set_screen(larger.then_some([1600, 900]))?;
            }
            Some(VK_H) => loop {
                sys::sleep(1000);
            },
            _ => sys::sleep(10),
        }
    }
}

fn desktop() -> Result<(), String> {
    let adapter = adapter()?;
    let compositor = sys::start_desktop("opcomp desktop checks")?;
    over_the_screen(adapter)?;
    inside(adapter)?;
    inside_a_large_one(adapter)?;
    sys::end_desktop(compositor)?;
    log(format_args!("gpugame: done"));
    Ok(())
}

/// Goes on with `each`, frame by frame, until the space bar is pressed; the
/// other keys are `each`'s.
fn until_looked(what: &str, mut each: impl FnMut(Option<u32>) -> Result<(), String>) -> Result<(), String> {
    let end = sys::ms() + LOOKS_MS;
    while sys::key().is_some() {}
    log(format_args!("gpugame: {what}"));
    loop {
        let key = sys::key();
        if key == Some(VK_SPACE) {
            return Ok(());
        }
        if sys::ms() > end {
            return Err(format!("no key came after {what:?}"));
        }
        each(key)?;
    }
}

fn over_the_screen(adapter: u32) -> Result<(), String> {
    let w = Window::over_the_screen("Game");
    let mut p = Pictures::new(adapter, &w).map_err(said)?;
    w.front();
    let (mut menu, mut pointer) = (None, false);
    sys::pointer(pointer);
    until_looked(&format!("covers the screen: {}", w.place()), |key| {
        w.pump();
        match key {
            Some(VK_M) => {
                menu = if menu.is_none() { Some(Window::menu("Menu", MENU)) } else { None };
                log(format_args!("gpugame: the menu is {}", if menu.is_some() { "open" } else { "closed" }));
            }
            Some(VK_N) => {
                sys::spawn("opshell notify Game Over").ok_or("opshell.exe does not start")?;
            }
            Some(VK_C) => {
                pointer = !pointer;
                sys::pointer(pointer);
                log(format_args!("gpugame: the pointer is {}", if pointer { "there" } else { "away" }));
            }
            _ => {}
        }
        p.show(&[], |p| pattern(p, BLUE)).map_err(said)
    })?;
    let mut n = 0;
    until_looked("two pictures in turn", |_| {
        w.pump();
        n += 1;
        p.show(&[], |p| pattern(p, [BLUE, GREEN][n % 2])).map_err(said)
    })
}

fn inside(adapter: u32) -> Result<(), String> {
    let mut f = Family::new(adapter, Window::new("Family", [100, 60, 820, 600]));
    let blue = f.add(ROOT, [20, 20, 300, 200], BLUE)?;
    let green = f.add(ROOT, [200, 120, 300, 200], GREEN)?;
    f.add(green, [30, 30, 60, 40], GDI)?;
    // It reaches over the blue one's edge, and the green one lies above both.
    let red = f.add(blue, [150, 80, 200, 100], RED)?;
    f.looked("beside each other")?;
    f.raise(blue);
    f.looked("the other above")?;
    f.place(green, [600, 400, 300, 200])?; // partly outside
    f.place(blue, [77, 53, 300, 200])?;
    f.looked("moved")?;
    f.window(ROOT).put([160, 90, 700, 520]);
    f.place(blue, [31, 47, 411, 233])?;
    f.looked("sized")?;
    f.show(blue, false);
    f.looked("one hidden")?;
    f.show(blue, true);
    f.close(green);
    f.looked("shown again, the other closed")?;
    f.end_chain(blue);
    f.looked("a chain ended")?;
    f.close(red);
    f.looked("nothing but GDI")
}

fn inside_a_large_one(adapter: u32) -> Result<(), String> {
    let w = Window::over_the_screen("Engine");
    w.front();
    let (width, height) = w.client();
    let mut f = Family::new(adapter, w);
    f.add(ROOT, [0, 0, width as i32, height as i32], GREEN)?;
    f.looked("one inside covers the screen")?;
    f.add(ROOT, [500, 300, 90, 70], GDI)?;
    f.looked("another above it")
}

/// What the harness is told of windows, the lowest first.
fn layers(all: &[(u32, [i32; 4])]) -> String {
    let name = |color| match color {
        BLUE => "blue",
        GREEN => "green",
        RED => "red",
        _ => "gdi",
    };
    let told: Vec<String> = all.iter().map(|&(color, [l, t, r, b])| format!("{}:{l},{t},{r},{b}", name(color))).collect();
    told.join(" ")
}
