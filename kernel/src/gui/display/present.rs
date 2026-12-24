//! Presenting from memory (`OpPresentMemory`): a picture in a section made
//! for the screen, shown once its `ready` point is reached.
//!
//! * The call returns at once. One present may wait for its point; the next
//!   call sleeps until that one was taken. What the program presents with
//!   `OpPresentDisplay` is newer than one that waits, and takes its place:
//!   so a program whose GPU hangs can go on without it.
//! * The display's thread shows it. A screen that can flip shows the memory
//!   itself from its next vertical blank; for the others the damage is
//!   copied to the canvas.
//! * A [`Present`] holds its section, and signals its `gone` point when it
//!   is dropped: once it was copied, once the screen shows another one, or
//!   when it was never shown (another took its place, the owner is gone).

use super::{Current, Device, OnScreen, WORK_PRESENT, clipped, get, kick};
use crate::arch::cpu;
use crate::gpu::fence::Fence;
use crate::gui::screen::{Canvas, FLIP, Picture};
use crate::mm::section::{DataSection, Pages};
use crate::mm::{PAGE_SIZE, phys_to_virt};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_winabi::gpu::FencePoint;
use opos_winabi::gui::{self as abi, PresentMemory};

/// DXGI's numbers of the two formats: B8G8R8A8 and B8G8R8X8.
const FORMATS: [u32; 2] = [87, 88];
/// Most bytes from a row to the next.
const MAX_STRIDE: u64 = 1 << 20;
/// Most points not reached yet that the display listens for: a program
/// could name new ones for ever.
const MAX_LISTED: u32 = 1024;

/// A point on a fence; None is reached from the start.
pub type Point = Option<(Arc<Fence>, u64)>;

fn point(process: &Process, p: &FencePoint) -> Result<Point, NtStatus> {
    if p.fence == 0 { Ok(None) } else { Ok(Some((crate::gpu::fence_of(process, p.fence)?, p.value))) }
}

/// A picture to show.
pub struct Present {
    /// It holds the pages, `frames` in order.
    _section: Arc<DataSection>,
    frames: Arc<[u64]>,
    offset: u64,
    stride: u32,
    format: u32,
    /// The screen it was made for.
    size: [u32; 2],
    /// What changed since the present before; none: everything.
    rects: Vec<[i32; 4]>,
    /// The frame it was made for.
    frame: u64,
    /// Signalled when the screen no longer reads it.
    gone: Point,
}

impl Drop for Present {
    fn drop(&mut self) {
        if let Some((fence, value)) = self.gone.take() {
            // A fence past the value says it already.
            let _ = fence.signal(value);
        }
    }
}

/// Where a picture lies in its section, and how.
#[derive(Clone, Copy)]
pub struct Layout {
    pub offset: u64,
    pub stride: u32,
    pub format: u32,
}

impl Present {
    /// What `process` asks for with `p` on a screen of `size`, and when it
    /// is to be shown.
    pub fn asked(process: &Process, p: &PresentMemory, size: [u32; 2]) -> Result<(Present, Point), NtStatus> {
        let (section, _) = crate::gpu::memory_of(process, p.memory, false)?;
        let rects = p.rects.get(..p.count as usize).ok_or(INVALID_PARAMETER)?;
        if p.reserved != 0 {
            return Err(INVALID_PARAMETER);
        }
        let (ready, gone) = (point(process, &p.ready)?, point(process, &p.gone)?);
        let layout = Layout { offset: p.offset, stride: p.stride, format: p.format };
        Ok((Present::new(section, layout, size, rects, p.frame, gone)?, ready))
    }

    /// A picture of `size` in `section`, of which `rects` changed. It is an
    /// error if the section is not for the screen or the picture does not
    /// lie in it.
    pub fn new(section: Arc<DataSection>, at: Layout, size: [u32; 2], rects: &[[i32; 4]], frame: u64, gone: Point) -> Result<Present, NtStatus> {
        let Pages::Screen(frames) = &section.pages else { return Err(INVALID_PARAMETER) };
        let ([w, h], stride) = (size.map(u64::from), u64::from(at.stride));
        // (The stride and the height have limits, so the product has.)
        let sane = FORMATS.contains(&at.format) && (4 * w..=MAX_STRIDE).contains(&stride) && stride % 4 == 0 && at.offset % 4 == 0;
        if !sane || at.offset.checked_add(stride * (h - 1) + 4 * w).is_none_or(|end| end > section.size) {
            return Err(INVALID_PARAMETER);
        }
        let frames = frames.clone();
        Ok(Present { _section: section, frames, offset: at.offset, stride: at.stride, format: at.format, size, rects: rects.to_vec(), frame, gone })
    }

    /// Copies `rects`, which lie on both, to the canvas.
    pub(super) fn copy(&self, canvas: &Canvas, rects: &[[u32; 4]]) {
        let swap = canvas.format == abi::FORMAT_RGBX;
        for &[x0, y0, x1, y1] in rects {
            for y in y0..y1 {
                let mut from = self.offset + u64::from(y) * u64::from(self.stride) + 4 * u64::from(x0);
                let mut to = canvas.base + 4 * (u64::from(y) * u64::from(canvas.stride) + u64::from(x0));
                let mut left = 4 * u64::from(x1 - x0);
                while left > 0 {
                    let n = left.min(PAGE_SIZE - from % PAGE_SIZE);
                    let src = (phys_to_virt(self.frames[(from / PAGE_SIZE) as usize]) + from % PAGE_SIZE) as *const u32;
                    let dst = to as *mut u32;
                    // SAFETY: the source is in one page of the section, which
                    // is held; the target is on the canvas. A program that
                    // writes meanwhile spoils its own picture.
                    unsafe {
                        if swap {
                            for i in 0..n as usize / 4 {
                                let p = src.add(i).read_volatile();
                                dst.add(i).write((p & 0xFF00_FF00) | ((p >> 16) & 0xFF) | ((p & 0xFF) << 16));
                            }
                        } else {
                            core::ptr::copy_nonoverlapping(src, dst, n as usize / 4);
                        }
                    }
                    (from, to, left) = (from + n, to + n, left - n);
                }
            }
        }
    }

    /// What of it a screen of `size` can show.
    pub(super) fn whole(&self, size: [u32; 2]) -> [u32; 4] {
        [0, 0, self.size[0].min(size[0]), self.size[1].min(size[1])]
    }
}

/// Counts a point listened for, until it is reached or its fence goes.
struct Listed;
static LISTED: AtomicU32 = AtomicU32::new(0);

impl Listed {
    fn new() -> Result<Listed, NtStatus> {
        let more = |n: u32| (n < MAX_LISTED).then_some(n + 1);
        LISTED.try_update(Ordering::Relaxed, Ordering::Relaxed, more).map(|_| Listed).map_err(|_| INSUFFICIENT_RESOURCES)
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        LISTED.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The present that waits to be shown.
pub struct Waiting {
    state: SpinLock<State>,
    /// Who wants to put the next one there.
    room: WaitQueue,
}

struct State {
    /// The number of the last one.
    last: u64,
    next: Option<Next>,
}

struct Next {
    number: u64,
    ready: bool,
    present: Present,
}

impl Waiting {
    pub const fn new() -> Waiting {
        Waiting { state: SpinLock::new(State { last: 0, next: None }), room: WaitQueue::new() }
    }

    /// Sleeps until no other waits, or `interrupted`.
    fn put(&self, present: Present, ready: Point, interrupted: impl Fn() -> bool) -> Result<(), NtStatus> {
        let ready = match ready {
            Some((fence, value)) if fence.value() < value => Some((fence, value, Listed::new()?)),
            _ => None,
        };
        let (mut present, mut number) = (Some(present), 0);
        let put = || {
            let mut s = self.state.lock();
            if s.next.is_some() {
                return false;
            }
            s.last += 1;
            number = s.last;
            s.next = present.take().map(|present| Next { number, ready: false, present });
            true
        };
        if self.room.wait_timeout(put, None, interrupted) != WaitResult::Satisfied {
            return Err(THREAD_IS_TERMINATING);
        }
        match ready {
            // The fence holds the number, not the picture.
            Some((fence, value, listed)) => fence.when(
                value,
                Box::new(move || {
                    drop(listed);
                    if let Some(d) = get() {
                        d.waiting.reached(number);
                    }
                }),
            ),
            None => self.reached(number),
        }
        Ok(())
    }

    fn reached(&self, number: u64) {
        if let Some(n) = self.state.lock().next.as_mut().filter(|n| n.number == number) {
            n.ready = true;
        }
        kick(WORK_PRESENT);
    }

    fn take(&self, which: impl Fn(&Next) -> bool) -> Option<Present> {
        let next = self.state.lock().next.take_if(|n| which(n))?;
        self.room.wake_all();
        Some(next.present)
    }

    /// Drops the one that waits; whether there was one.
    pub(super) fn cancel(&self) -> bool {
        self.take(|_| true).is_some()
    }

    /// Whether one waits (for the self-tests).
    pub fn is_some(&self) -> bool {
        self.state.lock().next.is_some()
    }
}

impl Device {
    /// Shows `present` once `ready` is reached (at once if there is no such
    /// point). Sleeps only while another one waits.
    pub fn present_memory(&self, present: Present, ready: Point, interrupted: impl Fn() -> bool) -> Result<(), NtStatus> {
        let c = self.current().canvas;
        if c.format == abi::FORMAT_MASKS && c.masks != [0xFF_0000, 0xFF00, 0xFF] {
            return Err(NOT_SUPPORTED);
        }
        self.waiting.put(present, ready, interrupted)
    }

    /// The display's thread: lets go of pictures the screen has left, and
    /// shows the one that waits if its point is reached.
    pub(super) fn show_ready(&self) {
        let mut on = self.draw.lock();
        self.let_go(&mut on);
        // A screen takes one flip at a time.
        if !on.flipping
            && let Some(p) = self.waiting.take(|n| n.ready)
        {
            self.show(&mut on, p);
        }
    }

    fn show(&self, on: &mut OnScreen, p: Present) {
        let (c, size, frame) = (self.current(), self.size(), p.frame);
        let t0 = cpu::rdtsc();
        if c.screen.caps() & FLIP != 0 && p.size == size {
            let picture = Picture { frames: &p.frames, offset: p.offset, stride: p.stride, format: p.format };
            if c.screen.flip(&picture).is_ok() {
                on.leaving.extend(on.shown.replace(p));
                self.turning(on);
                self.count(frame, &[[0, 0, size[0], size[1]]], [0, cpu::rdtsc() - t0]);
                return;
            }
        }
        // The canvas has the picture before, unless another was flipped to
        // or something was left out.
        let everything = on.shown.is_some() || core::mem::take(&mut on.missed) || p.rects.is_empty();
        let whole = p.whole(size);
        let rects: Vec<[u32; 4]> = if everything { [whole].to_vec() } else { p.rects.iter().filter_map(|r| clipped(r, [whole[2], whole[3]])).collect() };
        p.copy(&c.canvas, &rects);
        // It is no longer read.
        drop(p);
        let t1 = cpu::rdtsc();
        let _ = self.flush(&c, &rects); // it says so once
        self.leave_flip(on, &c);
        self.count(frame, &rects, [t1 - t0, cpu::rdtsc() - t1]);
    }

    /// Before something is drawn on the canvas: it gets the picture that was
    /// flipped to.
    pub(super) fn fill_canvas(&self, on: &OnScreen, c: &Current) {
        if let Some(p) = &on.shown {
            p.copy(&c.canvas, &[p.whole(self.size())]);
        }
    }

    /// After it was drawn and flushed: the screen shows the canvas again.
    pub(super) fn leave_flip(&self, on: &mut OnScreen, c: &Current) {
        if let Some(p) = on.shown.take() {
            c.screen.unflip();
            on.leaving.push(p);
            self.turning(on);
        }
    }

    /// A flip is on its way.
    fn turning(&self, on: &mut OnScreen) {
        on.flipping = true;
        self.flipping.store(true, Ordering::Release);
        self.want_vblank();
    }

    /// Lets go of the pictures the screen has left.
    pub(super) fn let_go(&self, on: &mut OnScreen) {
        if on.flipping && self.screen().flipped() {
            on.flipping = false;
            self.flipping.store(false, Ordering::Release);
            on.leaving.clear();
        }
    }
}
