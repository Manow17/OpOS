//! What the tests share, and those of the crate as a whole.

use crate::{Gpu, gpu};
use opos_gpu::Device;
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use std::boxed::Box;
use std::sync::{Arc, Mutex};
use std::vec::Vec;

/// The host's software adapter.
pub const SOFTWARE: u32 = 1;

pub fn device() -> Device {
    Device::open(SOFTWARE).unwrap()
}

/// xorshift64*
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 8
    }

    pub fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n.max(1))) as u32
    }

    pub fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u32) as usize]
    }
}

/// Two devices of a process are one opening, with one crew of workers and one
/// cache of shaders; it ends with the last of them. (One test, since the
/// openings are the process's.)
#[test]
fn devices_share_one_gpu() {
    let all: Vec<Arc<Gpu>> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8).map(|_| s.spawn(|| gpu(SOFTWARE).unwrap())).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(all.iter().all(|g| Arc::ptr_eq(g, &all[0])));
    assert!(gpu(77).is_err());
    let old = Arc::downgrade(&all[0]);
    drop(all);
    assert!(old.upgrade().is_none(), "something keeps it");
    assert!(gpu(SOFTWARE).is_ok());
}

/// A back end that draws nothing and keeps the last list it was given.
pub struct Spy {
    inner: Arc<dyn Backend>,
    last: Mutex<Vec<Command>>,
}

impl Spy {
    pub fn device() -> (Device, Arc<Spy>) {
        let system = opos_gpu::host::system();
        let spy = Arc::new(Spy { inner: opos_gpu::null::open(system.clone()), last: Mutex::default() });
        (Device::over(system, spy.clone()), spy)
    }

    pub fn last(&self) -> Vec<Command> {
        std::mem::take(&mut *self.last.lock().unwrap())
    }
}

impl Backend for Spy {
    fn info(&self) -> &Info {
        self.inner.info()
    }
    fn format(&self, format: Format) -> u32 {
        self.inner.format(format)
    }
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        self.inner.layout(desc)
    }
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        self.inner.bind(memory, purpose, write)
    }
    fn unbind(&self, memory: &Memory) {
        self.inner.unbind(memory);
    }
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        self.inner.view(desc, out)
    }
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        self.inner.sampler(desc, out)
    }
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        self.inner.code(shader)
    }
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        self.inner.graphics(desc, codes)
    }
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        self.inner.compute(desc, code)
    }
    fn translate(&self, queue: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        *self.last.lock().unwrap() = commands.to_vec();
        self.inner.translate(queue, commands)
    }
    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error> {
        self.inner.queue(kind)
    }
}
