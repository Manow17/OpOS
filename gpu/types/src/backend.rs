//! Interface B: what a back end (the software GPU, Xe-LP) does for the
//! graphics layer, and the system under both.

use crate::*;
use opos_winabi::gpu as abi;

#[derive(Clone, Debug)]
pub struct Info {
    pub name: String,
    pub software: bool,
    pub lanes: [u32; 2], // fewest and most a shader may see
    pub max_texture: u32, // side
    pub address_align: u64, // of Memory
    pub geometry: bool, // geometry shaders and stream output
    pub tessellation: bool,
    pub doubles: bool,
    pub fused: bool, // Fma is the fast one, else Mad
    pub timer: u64, // timestamps a second
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose { Data, Code, Views, Samplers } // a back end may keep heaps in a place of their own
pub trait Backend: Send + Sync {
    fn info(&self) -> &Info;
    /// `usage` bits the format can have.
    fn format(&self, format: Format) -> u32;
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error>;
    /// Makes `memory` reachable and returns its GPU address.
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error>;
    /// Called once nothing submitted uses it.
    fn unbind(&self, memory: &Memory);
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error>;
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error>;
    /// The slow part. Any thread.
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error>;
    /// Microseconds, where the codes need nothing of the state.
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error>;
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error>;
    /// Called by `List::finish`, on its thread, with commands that were checked.
    fn translate(&self, queue: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error>;
    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error>;
    /// A loss the system does not know of: a software GPU's. None: well.
    fn state(&self) -> Option<abi::DeviceState> { None }
}
/// A shader as a back end compiled it, with no state in it.
pub trait Code: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
/// The codes of a description's shaders, in its order.
pub struct Codes<'a> {
    pub vertex: &'a Arc<dyn Code>,
    pub hull: Option<[&'a Arc<dyn Code>; 2]>,
    pub domain: Option<&'a Arc<dyn Code>>,
    pub geometry: Option<&'a Arc<dyn Code>>,
    pub pixel: Option<&'a Arc<dyn Code>>,
}
/// A list as the back end runs it.
pub trait Ready: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
pub trait BackQueue: Send + Sync {
    /// Runs `lists` in order after `wait`, then signals. Does not block.
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error>;
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Point { pub fence: u64, pub value: u64 } // a fence's handle

/// The system under the layer: `\Device\Gpu` in OpOS, plain memory and
/// threads in host tests (`opos-gpu`'s feature `host`).
pub trait System: Send + Sync {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error>; // mapped; its address is 0 until bound
    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error>; // made by MEMORY, here or in another process
    fn free(&self, memory: &Memory);
    fn bind(&self, memory: &Memory, address: u64, flags: u32) -> Result<(), Error>;
    fn unbind(&self, address: u64, size: u64);
    fn queue(&self, kind: u32) -> Result<u32, Error>;
    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error>;
    fn fence(&self, value: u64) -> Result<u64, Error>;
    fn close_fence(&self, fence: u64);
    fn value(&self, fence: u64) -> u64;
    fn signal(&self, point: Point) -> Result<(), Error>;
    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error>; // false: time is up
    fn event(&self, point: Point, event: u64) -> Result<(), Error>;
    fn state(&self) -> Option<abi::DeviceState>; // None: well
    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error>; // Unsupported on the host
    fn present(&self, present: &abi::Present) -> Result<(), Error>;
    fn crew(&self) -> Arc<dyn Crew>;
}
/// `opos_soft::backend` and `opos_xe_user::backend` have this form.
pub type Open = fn(system: Arc<dyn System>, adapter: &abi::Adapter) -> Result<Arc<dyn Backend>, Error>;

/// Threads that share a piece of work (`desktop/crew`, `opos-crew`; piece 12).
pub trait Crew: Send + Sync {
    fn threads(&self) -> usize;
    /// Calls `work(i)` once for each `i` below `jobs`, on any thread, the
    /// caller's included; returns when all are done. Not from inside `work`.
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync));
}
