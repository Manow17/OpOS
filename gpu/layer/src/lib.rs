//! `opos-gpu`: the graphics layer (interface L), in Direct3D 12's shape. It
//! records commands, checks them and keeps memory alive; a back end
//! (`opos-soft`, `opos-xe-user`) draws. ARCHITECTURE.md, "The graphics
//! layer", has the rules.

#![no_std]

extern crate alloc;

pub use opos_gputypes::*;

use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::gpu as abi;

/// The machine's adapters, the software one last.
pub fn adapters() -> Vec<abi::Adapter> {
    Vec::new() // piece 4
}

/// One adapter opened. Everything made from it keeps it alive.
#[derive(Clone)]
pub struct Device {
    inner: Arc<Inner>,
}

struct Inner {
    system: Arc<dyn System>,
    back: Arc<dyn Backend>,
}

impl Device {
    pub fn open(adapter: u32) -> Result<Device, Error> {
        let _ = adapter;
        Err(Error::Unsupported)
    }
    /// For host tests and for running over a given system and back end.
    pub fn over(system: Arc<dyn System>, back: Arc<dyn Backend>) -> Device {
        Device { inner: Arc::new(Inner { system, back }) }
    }
    pub fn info(&self) -> &Info {
        self.inner.back.info()
    }
    pub fn lost(&self) -> Option<abi::DeviceState> {
        self.inner.system.state()
    }

    pub fn memory(&self, size: u64) -> Result<Arc<Memory>, Error> {
        let _ = size;
        Err(Error::Unsupported)
    }
    pub fn buffer(&self, size: u64) -> Result<Buffer, Error> {
        let _ = size;
        Err(Error::Unsupported)
    }
    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error> {
        let _ = desc;
        Err(Error::Unsupported)
    }
    pub fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        let _ = desc;
        Err(Error::Unsupported)
    }
    pub fn place(&self, desc: &TextureDesc, memory: &Arc<Memory>, offset: u64) -> Result<Texture, Error> {
        let _ = (desc, memory, offset);
        Err(Error::Unsupported)
    }
    /// GPU memory of another process or device, by a section's handle.
    pub fn import(&self, section: u64, size: u64, write: bool) -> Result<Arc<Memory>, Error> {
        let _ = (section, size, write);
        Err(Error::Unsupported)
    }

    pub fn views(&self, count: u32) -> Result<ViewHeap, Error> {
        let _ = count;
        Err(Error::Unsupported)
    }
    pub fn samplers(&self, count: u32) -> Result<SamplerHeap, Error> {
        let _ = count;
        Err(Error::Unsupported)
    }
    pub fn graphics(&self, desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
        let _ = desc;
        Err(Error::Unsupported)
    }
    pub fn compute(&self, desc: &ComputeDesc) -> Result<Arc<dyn Pipeline>, Error> {
        let _ = desc;
        Err(Error::Unsupported)
    }
    /// QUEUE_*.
    pub fn list(&self, queue: u32, hold: Hold) -> List {
        let _ = (queue, hold);
        unimplemented!("Phase 8 piece 4")
    }
    pub fn queue(&self, kind: u32) -> Result<Queue, Error> {
        let _ = kind;
        Err(Error::Unsupported)
    }
    pub fn fence(&self, value: u64) -> Result<Fence, Error> {
        let _ = value;
        Err(Error::Unsupported)
    }
    /// A fence of another process or device, by its handle, which becomes the layer's.
    pub fn import_fence(&self, handle: u64) -> Fence {
        let _ = handle;
        unimplemented!("Phase 8 piece 4")
    }
    pub fn chain(&self, window: usize, width: u32, height: u32, format: Format, buffers: u32) -> Result<Chain, Error> {
        let _ = (window, width, height, format, buffers);
        Err(Error::Unsupported)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hold { Everything, Nothing }

pub struct ViewHeap(());
impl ViewHeap {
    pub fn address(&self) -> u64 {
        unimplemented!("Phase 8 piece 4")
    }
    pub fn set(&self, index: u32, desc: &ViewDesc) -> Result<(), Error> {
        let _ = (index, desc);
        Err(Error::Unsupported)
    }
    pub fn copy(&self, index: u32, from: &ViewHeap, first: u32, count: u32) {
        let _ = (index, from, first, count);
        unimplemented!("Phase 8 piece 4")
    }
}

pub struct SamplerHeap(());
impl SamplerHeap {
    pub fn address(&self) -> u64 {
        unimplemented!("Phase 8 piece 4")
    }
    pub fn set(&self, index: u32, desc: &SamplerDesc) -> Result<(), Error> {
        let _ = (index, desc);
        Err(Error::Unsupported)
    }
    pub fn copy(&self, index: u32, from: &SamplerHeap, first: u32, count: u32) {
        let _ = (index, from, first, count);
        unimplemented!("Phase 8 piece 4")
    }
}

/// Records commands; the first mistake comes out of `finish`.
pub struct List(());
impl List {
    pub fn push(&mut self, command: Command) {
        let _ = command;
        unimplemented!("Phase 8 piece 4")
    }
    pub fn root(&mut self, compute: bool, first: u32, words: &[u32]) {
        let _ = (compute, first, words);
        unimplemented!("Phase 8 piece 4")
    }
    pub fn root_address(&mut self, compute: bool, first: u32, address: u64) {
        let _ = (compute, first, address);
        unimplemented!("Phase 8 piece 4")
    }
    /// Mip 0, layer 0; viewport and scissor to their size.
    pub fn targets(&mut self, color: &[&Texture], depth: Option<&Texture>) {
        let _ = (color, depth);
        unimplemented!("Phase 8 piece 4")
    }
    pub fn finish(self) -> Result<Finished, Error> {
        Err(Error::Unsupported)
    }
}

#[derive(Clone)]
pub struct Finished(());

#[derive(Clone)]
pub struct Queue(());
impl Queue {
    pub fn submit(&self, lists: &[&Finished], wait: &[(&Fence, u64)], signal: &[(&Fence, u64)]) -> Result<(), Error> {
        let _ = (lists, wait, signal);
        Err(Error::Unsupported)
    }
    /// Until everything submitted so far is over.
    pub fn idle(&self) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
}

#[derive(Clone)]
pub struct Fence(());
impl Fence {
    pub fn handle(&self) -> u64 {
        unimplemented!("Phase 8 piece 4")
    }
    pub fn value(&self) -> u64 {
        unimplemented!("Phase 8 piece 4")
    }
    pub fn signal(&self, value: u64) -> Result<(), Error> {
        let _ = value;
        Err(Error::Unsupported)
    }
    pub fn wait(&self, value: u64, timeout: i64) -> Result<bool, Error> {
        let _ = (value, timeout);
        Err(Error::Unsupported)
    }
    pub fn event(&self, value: u64, event: usize) -> Result<(), Error> {
        let _ = (value, event);
        Err(Error::Unsupported)
    }
}

/// A window's pictures.
pub struct Chain(());
impl Chain {
    pub fn texture(&self, buffer: u32) -> &Texture {
        let _ = buffer;
        unimplemented!("Phase 8 piece 4")
    }
    /// Waits for a picture the screen is done with.
    pub fn next(&mut self) -> Result<u32, Error> {
        Err(Error::Unsupported)
    }
    pub fn present(&mut self, buffer: u32, ready: (&Fence, u64), interval: u32) -> Result<(), Error> {
        let _ = (buffer, ready, interval);
        Err(Error::Unsupported)
    }
}
