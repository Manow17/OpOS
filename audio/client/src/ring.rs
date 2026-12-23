//! A stream's ring, as it lies in the section shared with the mixer: a
//! [`Ring`] of two counters, then the samples at [`RING_DATA`].
//!
//! Whoever fills the ring stores `written` and whoever empties it stores
//! `read`, each with release order after touching the samples; the other
//! side loads it with acquire order. Both only grow (but for a reset, when
//! nobody else is there); frame `n` lies at `n % frames`. The frames from
//! `read` to `written` belong to the reader, the others to the writer.

use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::audio::{RING_DATA, Ring};

/// One stretch of the ring's samples.
pub struct Part {
    at: *mut u8,
    bytes: usize,
}

impl Part {
    /// # Safety
    /// The caller's side owns these frames for as long as the slice lives.
    pub unsafe fn slice<'a>(&self) -> &'a [u8] {
        // SAFETY: inside the ring (`View::part`); owned, the caller says.
        unsafe { core::slice::from_raw_parts(self.at, self.bytes) }
    }

    /// # Safety
    /// As for `slice`, and there is no other slice of them.
    pub unsafe fn slice_mut<'a>(&self) -> &'a mut [u8] {
        // SAFETY: as above.
        unsafe { core::slice::from_raw_parts_mut(self.at, self.bytes) }
    }
}

/// Where a ring lies and what is in it. Whoever makes one keeps the memory
/// for as long as the view is used.
pub struct View {
    base: *mut u8,
    frames: u32,
    /// Bytes of a frame.
    frame: usize,
    /// The program reads and the mixer writes.
    loopback: bool,
}

// SAFETY: the pointer is to memory shared between threads and processes by
// design; the counters are atomic and say who owns which samples.
unsafe impl Send for View {}
// SAFETY: as above.
unsafe impl Sync for View {}

impl View {
    /// # Safety
    /// `base` is aligned to 8 bytes and points at `RING_DATA` bytes and
    /// `frames` (not 0) frames of `frame` bytes, readable and writable
    /// until the view is last used.
    pub unsafe fn new(base: *mut u8, frames: u32, frame: usize, loopback: bool) -> View {
        View { base, frames, frame, loopback }
    }

    fn ring(&self) -> &Ring {
        // SAFETY: `new`'s contract; any bytes are a valid Ring.
        unsafe { &*(self.base as *const Ring) }
    }

    /// Frames written and not yet read, never more than the ring holds.
    pub fn padding(&self) -> u32 {
        // `read` first: were it read last, it could have passed `written`.
        let read = self.ring().read.load(Ordering::Acquire);
        let written = self.ring().written.load(Ordering::Acquire);
        written.saturating_sub(read).min(u64::from(self.frames)) as u32
    }

    /// `count` (at most `frames`) frames from frame `n` on: up to the end of
    /// the ring, and the rest from its start.
    fn parts(&self, n: u64, count: u32) -> (Part, Part) {
        let start = (n % u64::from(self.frames)) as u32;
        let first = count.min(self.frames - start);
        (self.part(start, first), self.part(0, count - first))
    }

    fn part(&self, start: u32, count: u32) -> Part {
        // SAFETY: start + count <= frames, so this stays in the samples.
        let at = unsafe { self.base.add(RING_DATA + start as usize * self.frame) };
        Part { at, bytes: count as usize * self.frame }
    }

    // ------------------------------------------------ the program's side ----

    /// Up to `frames` free frames after what is written.
    pub fn free(&self, frames: u32) -> (Part, Part) {
        let n = if self.loopback { 0 } else { frames.min(self.frames - self.padding()) };
        self.parts(self.ring().written.load(Ordering::Relaxed), n)
    }

    pub fn commit(&self, frames: u32) {
        if !self.loopback {
            advance(&self.ring().written, frames.min(self.frames - self.padding()));
        }
    }

    /// Loopback: the frames ready to be read.
    pub fn filled(&self) -> (Part, Part) {
        let n = if self.loopback { self.padding() } else { 0 };
        self.parts(self.ring().read.load(Ordering::Relaxed), n)
    }

    pub fn consume(&self, frames: u32) {
        if self.loopback {
            advance(&self.ring().read, frames.min(self.padding()));
        }
    }

    /// Both counters to 0, on a stream that the mixer leaves alone.
    pub fn clear(&self) {
        self.ring().written.store(0, Ordering::Release);
        self.ring().read.store(0, Ordering::Release);
    }

    // ------------------------------------- the mixer's side (paced.rs) ----

    /// Takes up to `frames` frames unheard; how many there were.
    pub fn take(&self, frames: u32) -> u32 {
        let n = frames.min(self.padding());
        advance(&self.ring().read, n);
        n
    }

    /// Loopback: puts up to `frames` frames of silence in; how many fitted.
    pub fn give_silence(&self, frames: u32) -> u32 {
        let n = frames.min(self.frames - self.padding());
        let (a, b) = self.parts(self.ring().written.load(Ordering::Relaxed), n);
        // SAFETY: free frames of a loopback ring are the mixer's side's.
        unsafe {
            a.slice_mut().fill(0);
            b.slice_mut().fill(0);
        }
        advance(&self.ring().written, n);
        n
    }
}

/// Moves a counter only its owner stores.
fn advance(counter: &AtomicU64, by: u32) {
    counter.store(counter.load(Ordering::Relaxed).wrapping_add(u64::from(by)), Ordering::Release);
}
