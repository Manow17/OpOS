//! The CPU renderer: `opos-gfx` composes the damage into the display's
//! back buffer, on every processor, and the kernel copies it from there to
//! the screen. The compositor's threads are here too.

use crate::display::Display;
use crate::render::{Drawn, Lost, Renderer, When};
use crate::sys;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};
use opos_gfx::Scene;
use opos_gputypes::Crew;

struct Cpu;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetSystemInfo(info: *mut SystemInfo);
}

/// SYSTEM_INFO.
#[repr(C)]
#[derive(Default)]
struct SystemInfo {
    architecture: u32,
    page_size: u32,
    lowest: usize,
    highest: usize,
    mask: usize,
    processors: u32,
    kind: u32,
    granularity: u32,
    level: u32,
}

/// The compositor's threads, one for each processor, the caller counted.
/// They start with the first call and sleep while there is nothing to draw.
pub fn crew() -> &'static dyn Crew {
    static CREW: AtomicPtr<Arc<dyn Crew>> = AtomicPtr::new(ptr::null_mut());
    let mut crew = CREW.load(Ordering::Acquire);
    if crew.is_null() {
        let mut info = SystemInfo::default();
        // SAFETY: a valid out structure.
        unsafe { GetSystemInfo(&mut info) };
        let new = Box::into_raw(Box::new(opos_crew::start(info.processors as usize)));
        crew = match CREW.compare_exchange(ptr::null_mut(), new, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => new,
            Err(first) => {
                // SAFETY: made above, and nobody else has seen it.
                drop(unsafe { Box::from_raw(new) });
                first
            }
        };
    }
    // SAFETY: made by `Box::into_raw` and never freed.
    unsafe { &**crew }
}

pub fn open(_display: &Display) -> Box<dyn Renderer> {
    Box::new(Cpu)
}

impl Renderer for Cpu {
    fn name(&self) -> &'static str {
        "cpu"
    }

    fn frame(&mut self, scene: &mut Scene, display: &mut Display, when: When) -> Result<Drawn, Lost> {
        let t0 = sys::now();
        let region = scene.compose_with(&mut display.target(), crew());
        scene.seen();
        let t1 = sys::now();
        match when {
            When::Tick => display.present(&region),
            When::Now => display.present_now(&region),
        };
        Ok(Drawn { region, compose: t1 - t0, present: sys::now() - t1 })
    }

    /// Chains' pictures are read only while a frame is composed: all are
    /// free but the one that shows, which `chains.rs` keeps.
    fn released(&mut self, _chain: u32) -> u64 {
        u64::MAX
    }

    fn picture(&mut self, display: &Display, out: &mut Vec<u32>) {
        out.clear();
        out.extend_from_slice(&display.back);
    }
}
