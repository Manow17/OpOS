//! A window's pictures over the graphics layer, drawn by the processor.

use crate::sys::{self, Window};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::{Chain, Device, Error, Fence, Format};

pub const BLUE: u32 = 0xFF20_60E0;
pub const GREEN: u32 = 0xFF20_A040;
pub const RED: u32 = 0xFFE0_2020;
const BORDER: u32 = 0xFFFF_00FF;
/// The border's width, and half the side of the square in the middle.
const EDGE: usize = 4;
const HALF: usize = 24;

/// Rows of pixels, `stride` bytes apart.
#[derive(Clone, Copy)]
pub struct Pixels {
    pub base: *mut u8,
    pub stride: usize,
    pub width: usize,
    pub height: usize,
}

impl Pixels {
    pub fn row(&mut self, y: usize) -> &mut [u32] {
        assert!(y < self.height);
        // SAFETY: a row of a picture that is ours until it is ready again
        // for the screen; aligned to 64 bytes.
        unsafe { core::slice::from_raw_parts_mut(self.base.add(y * self.stride).cast(), self.width) }
    }

    /// Writes when the picture was ready, for the compositor's figures.
    fn stamp(&mut self) {
        let t = sys::ticks();
        for (y, t) in [t, !t].into_iter().enumerate() {
            self.row(y)[..2].copy_from_slice(&[t as u32, (t >> 32) as u32]);
        }
    }

    /// Picture `n`: no two after each other have a pixel in common but the
    /// border and the square.
    fn draw(&mut self, n: u64, color: u32) {
        let (w, h) = (self.width, self.height);
        let shade = n as u32 * 0x0003_0501;
        for y in 0..h {
            let row = self.row(y);
            if y < EDGE || y >= h - EDGE {
                row.fill(BORDER);
                continue;
            }
            for (x, p) in row.iter_mut().enumerate() {
                *p = 0xFF00_0000 | (shade.wrapping_add((x as u32) << 8 | y as u32) & 0x003F_3F3F);
            }
            row[..EDGE].fill(BORDER);
            row[w - EDGE..].fill(BORDER);
            if y.abs_diff(h / 2) < HALF {
                row[w / 2 - HALF..w / 2 + HALF].fill(color);
            }
        }
    }
}

pub struct Presenter {
    device: Device,
    chain: Chain,
    ready: Arc<Fence>,
    /// Of `ready`.
    value: u64,
    /// The picture presented last.
    last: u32,
    pub color: u32,
    /// Pictures presented so far.
    pub shown: u64,
}

fn chain(device: &Device, w: &Window, size: (u32, u32)) -> Result<Chain, Error> {
    device.chain(w.handle, size.0, size.1, Format::Bgra8Unorm, 3)
}

impl Presenter {
    pub fn new(adapter: u32, w: &Window, size: (u32, u32), color: u32) -> Result<Presenter, Error> {
        let device = Device::open(adapter)?;
        let (chain, ready) = (chain(&device, w, size)?, Arc::new(device.fence(0)?));
        Ok(Presenter { device, chain, ready, value: 0, last: 0, color, shown: 0 })
    }

    /// Pictures of another size from now on.
    pub fn resize(&mut self, w: &Window, size: (u32, u32)) -> Result<(), Error> {
        self.chain = chain(&self.device, w, size)?;
        Ok(())
    }

    fn pixels(&self, buffer: u32) -> Pixels {
        let t = self.chain.texture(buffer);
        let place = &t.layout.mips[0];
        // SAFETY: inside the picture's memory.
        let base = unsafe { t.memory.cpu.add((t.offset + place.offset) as usize) };
        Pixels { base, stride: place.row as usize, width: t.desc.width as usize, height: t.desc.height as usize }
    }

    /// Presents the next picture, then draws it, then says it is ready.
    pub fn show(&mut self, interval: u32) -> Result<(), Error> {
        self.begin(interval)?;
        self.finish()
    }

    /// Presents the next picture and draws it, but does not say it is ready.
    pub fn begin(&mut self, interval: u32) -> Result<(), Error> {
        let buffer = self.chain.next()?;
        self.value += 1;
        self.chain.present(buffer, (&self.ready, self.value), interval)?;
        self.shown += 1;
        self.last = buffer;
        self.pixels(buffer).draw(self.shown, self.color);
        Ok(())
    }

    /// Says that all presented so far are ready.
    pub fn finish(&self) -> Result<(), Error> {
        self.pixels(self.last).stamp();
        self.ready.signal(self.value)
    }

    /// Presents pictures that are never ready; the call that has no room
    /// does not come back. Sets `there` before it.
    pub fn hang(&mut self, there: usize) -> Result<(), Error> {
        // (Two are free; the third shows. The layer's own chain would wait
        // for one, so these are all it can present.)
        let taken: Vec<u32> = (0..2).map(|_| self.chain.next()).collect::<Result<_, _>>()?;
        for buffer in taken {
            self.shown += 1;
            self.pixels(buffer).draw(self.shown, self.color);
            self.chain.present(buffer, (&self.ready, u64::MAX), 1)?;
        }
        sys::set(there);
        self.chain.next().map(|_| ())
    }
}
