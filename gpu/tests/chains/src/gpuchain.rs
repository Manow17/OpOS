//! `gpuchain.exe`: windows that present whole pictures, drawn by the
//! processor, for the harness (`xtask/src/gpu/chains.rs`; Phase 8 piece 15).
//!
//! It starts the desktop and has the compositor check every picture it
//! reads (the event `OpOS-ChainCheck`, `desktop/compositor/src/chains/check.rs`).
//! Then, each part ending when the harness has looked and pressed the space bar:
//!
//! 1. two windows present: one as fast as it can, over the graphics layer,
//!    the other a picture a frame, saying only what changed. Each picture is
//!    presented *before* it is drawn, so one read early or given back early
//!    has other pixels when the compositor looks again;
//! 2. a program that shows a picture and then presents one that is never
//!    ready hangs beside them (`gpuchain hung`), and is killed;
//! 3. a third window shows what GDI drew in it until its first picture is
//!    ready, and again once its chain has ended;
//! 4. the first window is sized forty times while it presents, half of them
//!    faster than it makes new pictures, and at last keeps one of another size.
//!
//! Windows' pictures have a border four pixels wide, and a square of a
//! colour in the middle: the harness finds them in a picture of the screen.

#![no_std]
#![no_main]

extern crate alloc;

mod picture;
mod raw;
mod sys;

use alloc::string::String;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_dllrt::log;
use opos_gpu::Error;
use opos_winabi::gpu::KIND_SOFTWARE;
use picture::{BLUE, GREEN, RED, Presenter};
use sys::Window;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// How long the first two windows are timed.
const TIMED_MS: u64 = 3000;
/// Longest the harness takes to look.
const LOOKS_MS: u64 = 25_000;

/// The second window's thread goes on until this is set.
static ENOUGH: AtomicBool = AtomicBool::new(false);
/// Pictures the second window presented.
static SECOND: AtomicU32 = AtomicU32::new(0);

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
        "hung" => hung(),
        _ => desktop(),
    };
    if let Err(e) = &done {
        log(format_args!("gpuchain: FAILED: {e}"));
    }
    sys::exit(u32::from(done.is_err()))
}

fn said(e: Error) -> String {
    alloc::format!("{e:?}")
}

/// Presents, and keeps the window answering, until the space bar is pressed.
fn until_looked(p: &mut Presenter, w: &Window, what: &str) -> Result<(), String> {
    let end = sys::ms() + LOOKS_MS;
    sys::keys();
    log(format_args!("gpuchain: {what}"));
    while sys::keys() == 0 {
        if sys::ms() > end {
            return Err(alloc::format!("no key came after {what:?}"));
        }
        w.pump();
        p.show(1).map_err(said)?;
    }
    Ok(())
}

fn desktop() -> Result<(), String> {
    let adapter = opos_gpu::adapters().iter().find(|a| a.kind == KIND_SOFTWARE).map(|a| a.id).ok_or("no software adapter")?;
    let _checks = sys::event("OpOS-ChainCheck");
    let compositor = sys::spawn("opcomp desktop").ok_or("opcomp.exe does not start")?;
    let up = sys::ms() + 60_000;
    while !sys::has_window("OpShell") {
        if sys::ms() > up {
            return Err("the desktop did not start".into());
        }
        sys::sleep(50);
    }

    // Two windows.
    let w = Window::new("Pictures", [40, 60, 600, 440]);
    let second = sys::thread(second_window, adapter);
    let mut p = Presenter::new(adapter, &w, w.client(), BLUE).map_err(said)?;
    w.front();
    p.show(1).map_err(said)?;
    let (start, before) = (sys::ms(), (p.shown, SECOND.load(Ordering::Acquire)));
    while sys::ms() < start + TIMED_MS {
        w.pump();
        p.show(0).map_err(said)?;
    }
    let took = (sys::ms() - start).max(1);
    let per_second = |n: u64| n * 1000 / took;
    log(format_args!("OPOS-METRIC chain_pictures per_s={} a_frame_each_per_s={}", per_second(p.shown - before.0), per_second(u64::from(SECOND.load(Ordering::Acquire) - before.1))));
    until_looked(&mut p, &w, &alloc::format!("two windows: {}", w.place()))?;

    // One that hangs.
    let hangs = sys::spawn("gpuchain hung").ok_or("gpuchain.exe does not start again")?;
    let there = sys::event("OpOS-ChainHangs");
    let end = sys::ms() + 20_000;
    while !sys::is_set(there) {
        if sys::ms() > end {
            return Err("the program that hangs did not start".into());
        }
        w.pump();
        p.show(1).map_err(said)?;
    }
    let from = p.shown;
    until_looked(&mut p, &w, "one hangs")?;
    if p.shown < from + 5 {
        return Err("the others stood still beside a program that hangs".into());
    }
    sys::kill(hangs);
    until_looked(&mut p, &w, "it was killed")?;

    // GDI's pixels, before the first picture and after the last.
    {
        let third = Window::new("Ends", [700, 400, 420, 300]);
        let mut ends = Presenter::new(adapter, &third, third.client(), GREEN).map_err(said)?;
        ends.begin(1).map_err(said)?;
        until_looked(&mut p, &w, &alloc::format!("none is ready: {}", third.place()))?;
        ends.finish().map_err(said)?;
        until_looked(&mut p, &w, "the first is ready")?;
        drop(ends);
        until_looked(&mut p, &w, "its chain ended")?;
    }
    w.front();

    // Sized while it presents: a new chain for each second size, and the
    // pictures there are for the others.
    for i in 0..40 {
        let (cx, cy) = (420 + (i * 37) % 260, 300 + (i * 53) % 220);
        w.size(cx, cy);
        w.pump();
        if i % 2 == 0 {
            p.resize(&w, w.client()).map_err(said)?;
        }
        for n in 0..3 {
            p.show(n % 2).map_err(said)?;
        }
    }
    w.size(600, 440);
    p.resize(&w, w.client()).map_err(said)?;
    until_looked(&mut p, &w, &alloc::format!("sized: {}", w.place()))?;
    w.size(500, 380);
    until_looked(&mut p, &w, &alloc::format!("stretched: {}", w.place()))?;

    ENOUGH.store(true, Ordering::Release);
    sys::wait(second);
    drop(p);
    drop(w);
    // The closing windows' last pictures.
    sys::sleep(600);
    sys::spawn("opshell exit").ok_or("opshell.exe does not start")?;
    if !sys::wait_for(compositor, 30_000) {
        return Err("the desktop did not end".into());
    }
    log(format_args!("gpuchain: done"));
    Ok(())
}

/// A window whose pictures come one a frame, and say what changed.
extern "system" fn second_window(adapter: usize) -> u32 {
    let run = || -> Result<(), String> {
        let w = Window::new("Bars", [700, 60, 420, 300]);
        let mut bars = raw::Bars::new(adapter as u32, &w).map_err(said)?;
        while !ENOUGH.load(Ordering::Acquire) {
            w.pump();
            bars.show().map_err(said)?;
            SECOND.fetch_add(1, Ordering::AcqRel);
        }
        Ok(())
    };
    if let Err(e) = run() {
        log(format_args!("gpuchain: FAILED: the second window: {e}"));
    }
    0
}

/// Shows a green picture, then presents red ones that are never ready, more
/// than may wait: it hangs in the kernel until it is killed.
fn hung() -> Result<(), String> {
    let adapter = opos_gpu::adapters().iter().find(|a| a.kind == KIND_SOFTWARE).map(|a| a.id).ok_or("no software adapter")?;
    let w = Window::new("Hung", [700, 400, 420, 300]);
    let mut p = Presenter::new(adapter, &w, w.client(), GREEN).map_err(said)?;
    p.show(1).map_err(said)?;
    w.pump();
    log(format_args!("gpuchain: hangs: {}", w.place()));
    p.color = RED;
    p.hang(sys::event("OpOS-ChainHangs")).map_err(said)
}
