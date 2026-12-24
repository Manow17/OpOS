//! `opcomp presents`: pictures in memory made for the screen, presented
//! before they are ready (OpPresentMemory). The kernel self-tests in
//! `tests/display/processes.rs` start it.
//!
//! * alone: a present whose point comes late, one whose point never comes
//!   and that an ordinary present takes the place of, a second one that
//!   does the same after the program went on, and what the kernel refuses.
//!   It exits with the number of failed checks.
//! * `killed`: one picture is shown, and a second waits for a point never
//!   reached; then the program says so in the event `OpOS-PresentCheck`'s
//!   wait, in which the self-test kills it.
//!
//! It exits with STATUS_NOT_SUPPORTED if the GPU device does not give
//! memory or fences yet.

use crate::display::{self, Display};
use crate::{say, sys};
use alloc::sync::Arc;
use opos_gputypes::backend::{Point, System};
use opos_gputypes::{Error, Memory};
use opos_winabi::gpu::{self, FencePoint};
use opos_winabi::gui::PresentMemory;

const SUCCESS: i32 = 0;
const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
const NOT_SUPPORTED: u32 = 0xC000_00BB;
/// Times in units of 100 ns.
const MS: i64 = 10_000;
const LONG: i64 = 20_000 * MS;
/// DXGI's B8G8R8X8.
const BGRX: u32 = 88;

/// What the program presents: the kernel test knows them too.
const SHOWN: u32 = 0xFF20_6040;
const NEVER: u32 = 0xFFFF_0000;

struct Test {
    display: Display,
    gpu: Arc<dyn System>,
    ready: u64,
    gone: u64,
    failed: u32,
}

/// A picture of the screen's size, all of one colour.
fn picture(gpu: &dyn System, d: &Display, color: u32) -> Result<Memory, Error> {
    let pixels = d.width() as usize * d.height() as usize;
    let m = gpu.memory((4 * pixels as u64).next_multiple_of(4096), gpu::MEMORY_SCREEN)?;
    // SAFETY: the memory is mapped, this long, and only ours.
    unsafe { core::slice::from_raw_parts_mut(m.cpu.cast::<u32>(), pixels) }.fill(color);
    Ok(m)
}

impl Test {
    fn that(&mut self, what: &str, ok: bool) {
        if !ok {
            say!("opcomp presents: FAILED {what}");
            self.failed += 1;
        }
    }

    fn status(&mut self, what: &str, got: i32, want: i32) {
        if got != want {
            say!("opcomp presents: FAILED {what}: {:#010x}, expected {:#010x}", got as u32, want as u32);
            self.failed += 1;
        }
    }

    /// `m` as a present shown at `ready` and gone at `gone` (values of the
    /// two fences; 0: no point).
    fn present(&self, m: &Memory, ready: u64, gone: u64) -> PresentMemory {
        let point = |fence: u64, value: u64| FencePoint { fence: if value == 0 { 0 } else { fence }, value };
        PresentMemory {
            memory: m.handle,
            offset: 0,
            stride: 4 * self.display.width(),
            format: BGRX,
            ready: point(self.ready, ready),
            gone: point(self.gone, gone),
            frame: self.display.current_frame(),
            count: 0,
            reserved: 0,
            rects: [[0; 4]; 16],
        }
    }

    fn show(&mut self, what: &str, p: &PresentMemory) {
        let s = self.display.present_memory(p);
        self.status(what, s, SUCCESS);
    }

    /// Whether the screen has let go of the present with this `gone` within
    /// `time`.
    fn gone(&self, value: u64, time: i64) -> bool {
        self.gpu.wait(&[Point { fence: self.gone, value }], true, time).unwrap_or(false)
    }

    /// Whether the present with this `gone`, the last one, is shown. A screen
    /// that flips reads it until it shows another: so `m` is presented once
    /// more, which returns only once the one before was taken.
    fn shown(&mut self, what: &str, m: &Memory, gone: u64) {
        let next = self.present(m, 0, 0);
        self.show("the present after it", &next);
        self.that(what, self.gone(gone, LONG));
    }

    fn late(&mut self, m: &Memory) {
        let p = self.present(m, 1, 1);
        self.show("a present to come", &p);
        self.that("not shown before its point", !self.gone(1, 50 * MS));
        self.that("its point reached", self.gpu.signal(Point { fence: self.ready, value: 1 }).is_ok());
        self.shown("shown after its point", m, 1);
    }

    /// Twice: the program goes on without the picture each time.
    fn never(&mut self, m: &Memory) {
        for value in [2, 3] {
            let p = self.present(m, 1000, value);
            self.show("a present that never comes", &p);
            self.that("not shown without its point", !self.gone(value, 30 * MS));
            self.display.back.fill(SHOWN);
            let all = [[0, 0, self.display.width() as i32, self.display.height() as i32]];
            let s = self.display.present_rects(&all);
            self.status("an ordinary present meanwhile", s, SUCCESS);
            self.that("it takes the other's place", self.gone(value, LONG));
        }
    }

    fn refused(&mut self, m: &Memory) {
        let good = self.present(m, 0, 0);
        let mut check = |what: &str, p: PresentMemory, want: i32| {
            let s = self.display.present_memory(&p);
            self.status(what, s, want);
        };
        check("no memory", PresentMemory { memory: 0, ..good }, INVALID_HANDLE);
        check("a picture outside its memory", PresentMemory { offset: 4096, ..good }, INVALID_PARAMETER);
        check("rows too short", PresentMemory { stride: good.stride - 4, ..good }, INVALID_PARAMETER);
        check("a format the screen has not", PresentMemory { format: 28, ..good }, INVALID_PARAMETER);
        check("too many rectangles", PresentMemory { count: 17, ..good }, INVALID_PARAMETER);
        check("a reserved field", PresentMemory { reserved: 1, ..good }, INVALID_PARAMETER);
        check("a fence that is none", PresentMemory { ready: FencePoint { fence: 0x7FF0, value: 1 }, ..good }, INVALID_HANDLE);
        // SAFETY: an address nothing is at: the kernel says so.
        let s = unsafe { sys::OpPresentMemory(self.display.handle, 16 as *const PresentMemory) };
        self.status("no structure", s, ACCESS_VIOLATION);
        if let Ok((viewer, _)) = display::open(false) {
            // SAFETY: a valid structure.
            let s = unsafe { sys::OpPresentMemory(viewer, &good) };
            self.status("without owning the display", s, ACCESS_DENIED);
            sys::close(viewer);
        }
    }
}

fn start(killed: bool) -> Result<u32, Error> {
    let adapter = opos_gpu::adapters().last().map(|a| a.id).ok_or(Error::Unsupported)?;
    let (gpu, _) = opos_gpu::kernel::open(adapter)?;
    let (ready, gone) = (gpu.fence(0)?, gpu.fence(0)?);
    let display = match Display::acquire() {
        Ok(d) => d,
        Err(s) => {
            say!("opcomp presents: cannot own the display: {:#010x}", s as u32);
            return Ok(1);
        }
    };
    let (shown, never) = (picture(&*gpu, &display, SHOWN)?, picture(&*gpu, &display, NEVER)?);
    let mut t = Test { display, gpu, ready, gone, failed: 0 };
    if killed {
        let p = t.present(&shown, 0, 1);
        t.show("a present", &p);
        t.shown("shown", &shown, 1);
        let p = t.present(&never, 1000, 2);
        t.show("a present that never comes", &p);
        if t.failed == 0 {
            say!("opcomp presents: waiting for the end");
            sys::wait_named_event("OpOS-PresentCheck", 60_000);
        }
        // (Nobody killed it.)
        return Ok(t.failed + 1);
    }
    t.late(&shown);
    t.never(&never);
    t.refused(&shown);
    t.that("nothing was let go too often", t.gpu.value(t.gone) == 3);
    Ok(t.failed)
}

pub fn run(killed: bool) -> u32 {
    match start(killed) {
        Ok(failed) => failed,
        Err(Error::Unsupported) => {
            say!("opcomp presents: the GPU device gives no memory yet");
            NOT_SUPPORTED
        }
        Err(e) => {
            say!("opcomp presents: FAILED {e:?}");
            1
        }
    }
}
