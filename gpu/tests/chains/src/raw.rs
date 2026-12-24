//! A chain made with the kernel's own calls: a white bar moves over a grey
//! picture, one step a frame, and each present names only the two places
//! that changed. Where a compositor drew less, bars stay behind; the harness
//! looks for exactly one.

use crate::picture::Pixels;
use crate::sys::Window;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::backend::{Point, System};
use opos_gpu::{Error, Memory};
use opos_winabi::gpu::{self as abi, FencePoint, NewChain, Present};
use opos_winabi::plain::Plain;

const GREY: u32 = 0xFF30_3030;
const WHITE: u32 = 0xFFFF_FFFF;
const BUFFERS: usize = 4;
/// The bar's width, and its step.
const BAR: usize = 20;
const STEP: usize = 7;
const FORMAT: u32 = 88; // BGRX
const LONG: i64 = 50_000_000;

pub struct Bars {
    system: Arc<dyn System>,
    /// Kept while the kernel has them.
    _memory: Vec<Memory>,
    pictures: Vec<Pixels>,
    chain: u32,
    released: u64,
    ready: u64,
    serial: u64,
}

impl Bars {
    pub fn new(adapter: u32, w: &Window) -> Result<Bars, Error> {
        let system = opos_gpu::kernel::open(adapter)?.0;
        let (width, height) = w.client();
        let stride = (width * 4).next_multiple_of(64);
        let size = u64::from(stride * height).next_multiple_of(4096);
        let mut how = NewChain::zeroed();
        (how.window, how.width, how.height, how.stride, how.format, how.buffers) = (w.handle as u64, width, height, stride, FORMAT, BUFFERS as u32);
        let mut memory = Vec::new();
        for place in &mut how.memory {
            let m = system.memory(size, abi::MEMORY_SCREEN)?;
            *place = m.handle;
            memory.push(m);
        }
        let pictures = memory.iter().map(|m| Pixels { base: m.cpu, stride: stride as usize, width: width as usize, height: height as usize }).collect();
        let (released, ready) = (system.fence(0)?, system.fence(0)?);
        how.released = released;
        let chain = system.chain(&how)?;
        Ok(Bars { system, _memory: memory, pictures, chain, released, ready, serial: 0 })
    }

    /// Where the bar is in picture `n`.
    fn bar(&self, n: u64) -> usize {
        n as usize * STEP % (self.pictures[0].width - BAR)
    }

    pub fn show(&mut self) -> Result<(), Error> {
        self.serial += 1;
        let n = self.serial;
        // The picture whose turn it is was presented `BUFFERS` ago.
        let last = n.saturating_sub(BUFFERS as u64);
        if !self.system.wait(&[Point { fence: self.released, value: last }], true, LONG)? {
            return Err(Error::Invalid("a picture did not come back in five seconds"));
        }
        let mut how = Present::zeroed();
        (how.chain, how.buffer, how.interval, how.serial) = (self.chain, (n % BUFFERS as u64) as u32, 1, n);
        how.ready = FencePoint { fence: self.ready, value: n };
        let height = self.pictures[0].height as i32;
        how.count = 2;
        for (r, n) in how.damage.iter_mut().zip([n - 1, n]) {
            let x = self.bar(n) as i32;
            *r = [x, 0, x + BAR as i32, height];
        }
        self.system.present(&how)?;
        let x = self.bar(n);
        let p = &mut self.pictures[how.buffer as usize];
        for y in 0..p.height {
            let row = p.row(y);
            row.fill(GREY);
            row[x..x + BAR].fill(WHITE);
        }
        self.system.signal(Point { fence: self.ready, value: n })
    }
}
