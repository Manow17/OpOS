//! A program's shaders, from bytes to code. ARCHITECTURE.md, "Shaders on
//! their way".
//!
//! Everything here is found again: equal bytes are one [`Source`], a source
//! bound the same way is one [`Pending`]. What nobody but the cache holds is
//! forgotten once the cache has doubled.

use crate::link::Links;
use crate::nine;
use crate::sync::{Condition, Lock, Turn};
use crate::table::Table;
use crate::Workers;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::hash::{Hash, Hasher};
use opos_dxcontainer::{Container, checksum, names};
use opos_gpu::{Device, Pool};
use opos_gputypes::front::{self, Binding, Places, Refused};
use opos_gputypes::shader::Shader;
use opos_gputypes::{Buffer, Error};
use opos_sm3::{FixedPixel, FixedVertex, Linked, State};

/// A shader the program gave, and what was made of it.
pub struct Source {
    /// Of the bytes.
    pub digest: [u8; 16],
    pub program: Program,
}

#[expect(clippy::large_enum_variant, reason = "it only lies in an Arc<Source>")]
pub enum Program {
    Dxbc(opos_dxbc::Program),
    Dxil(opos_dxil::Program),
    Sm3(opos_sm3::Program),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Class {
    Dxbc,
    Dxil,
    Sm3,
}

impl Class {
    /// Which bytecode a container has: `Dxil` before `Dxbc` if it has both.
    /// None: it is no container, or has none.
    pub fn of(bytes: &[u8]) -> Option<Class> {
        let container = Container::read(bytes).ok()?;
        if container.part(names::DXIL).is_some() {
            return Some(Class::Dxil);
        }
        container.tokens().map(|_| Class::Dxbc)
    }
}

/// How a shader is bound, and what else is in it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub bindings: Arc<[Binding]>,
    pub zero: Option<u32>,
    pub data: Option<u32>,
    /// Direct3D 9's: [`Key::state`]. Else empty.
    pub state: Arc<[u32]>,
}

impl Key {
    /// The words for `state` that stand for Direct3D 9's states.
    pub fn state(state: &State) -> Arc<[u32]> {
        nine::words(state)
    }
}

/// Translated, optimized, its constants in a buffer. Compiled by a worker.
pub struct Ready {
    pub shader: Arc<Shader>,
    /// A hull shader's second part.
    pub patch: Option<Arc<Shader>>,
    /// Its address belongs into the words that `Key::data` names.
    pub data: Option<Buffer>,
    /// Of Direct3D 9, where stages are joined by meaning.
    pub(crate) nine: Option<Box<Linked>>,
}

/// What a shader is made from.
#[derive(Clone)]
enum From {
    Source(Arc<Source>),
    FixedVertex(Box<FixedVertex>),
    FixedPixel(Box<FixedPixel>),
}

impl PartialEq for From {
    fn eq(&self, other: &From) -> bool {
        match (self, other) {
            // One for the same bytes, and this key keeps it.
            (From::Source(a), From::Source(b)) => Arc::ptr_eq(a, b),
            (From::FixedVertex(a), From::FixedVertex(b)) => a == b,
            (From::FixedPixel(a), From::FixedPixel(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for From {}

impl Hash for From {
    fn hash<H: Hasher>(&self, h: &mut H) {
        match self {
            From::Source(s) => Arc::as_ptr(s).hash(h),
            From::FixedVertex(f) => f.hash(h),
            From::FixedPixel(f) => f.hash(h),
        }
    }
}

type Sources = Table<([u8; 16], Class), Arc<Source>>;
type Begun = Table<(From, Key), Arc<Pending>>;

pub struct Shaders {
    pub(crate) device: Device,
    pool: Pool,
    workers: Workers,
    sources: Lock<Sources>,
    begun: Lock<Begun>,
    pub(crate) links: Links,
}

impl Shaders {
    pub(crate) fn new(device: &Device, pool: &Pool, workers: &Workers) -> Shaders {
        Shaders {
            device: device.clone(),
            pool: pool.clone(),
            workers: workers.clone(),
            sources: Lock::new(Table::new(|_, s| Arc::strong_count(s) == 1)),
            begun: Lock::new(Table::new(|_, p| Arc::strong_count(p) == 1 && p.over())),
            links: Links::default(),
        }
    }

    /// Equal bytes give the same Arc. (Whether a container's own sum holds is
    /// for the caller to ask: Direct3D 11 refuses a wrong one, 12 does not.)
    pub fn source(&self, kind: Class, bytes: &[u8]) -> Result<Arc<Source>, Refused> {
        if bytes.len() > front::limit::BYTES {
            return Err(Refused::Large("a shader of more than 16 MiB"));
        }
        let digest = checksum(bytes);
        let key = (digest, kind);
        if let Some(there) = self.sources.lock().get(&key) {
            return Ok(there.clone());
        }
        // Without the lock: others may have shaders to read as well.
        let program = match kind {
            Class::Dxbc => Program::Dxbc(opos_dxbc::parse(bytes)?),
            Class::Dxil => Program::Dxil(opos_dxil::parse(bytes)?),
            Class::Sm3 => {
                let (words, rest) = bytes.as_chunks::<4>();
                if !rest.is_empty() {
                    return Err(Refused::Broken("no whole words"));
                }
                let words: Vec<u32> = words.iter().map(|w| u32::from_le_bytes(*w)).collect();
                Program::Sm3(opos_sm3::parse(&words)?)
            }
        };
        let source = Arc::new(Source { digest, program });
        Ok(self.sources.lock().get_or(&key, || source).clone())
    }

    /// `key`: `Places` and, for Direct3D 9, the states in the shader. Begins the
    /// work on a worker unless it is there.
    pub fn begin(&self, source: &Arc<Source>, key: &Key) -> Arc<Pending> {
        self.start(From::Source(source.clone()), key)
    }

    /// The same for Direct3D 9's fixed functions, whose states are not in `key`.
    pub fn fixed_vertex(&self, state: &FixedVertex, key: &Key) -> Arc<Pending> {
        self.start(From::FixedVertex(Box::new(*state)), key)
    }

    pub fn fixed_pixel(&self, state: &FixedPixel, key: &Key) -> Arc<Pending> {
        self.start(From::FixedPixel(Box::new(*state)), key)
    }

    fn start(&self, from: From, key: &Key) -> Arc<Pending> {
        let whole = (from, key.clone());
        let mut begun = self.begun.lock();
        if begun.get(&whole).is_some_and(|p| p.short_of_memory()) {
            begun.remove(&whole);
        }
        let mut new = false;
        let pending = begun.get_or(&whole, || {
            new = true;
            Arc::new(Pending { state: Lock::new(Stage::Waits(Box::new(Job { from: whole.0.clone(), key: whole.1.clone(), device: self.device.clone(), pool: self.pool.clone() }))), over: Condition::default() })
        });
        let pending = pending.clone();
        drop(begun);
        if new {
            let work = pending.clone();
            self.workers.run(Box::new(move || work.work()));
        }
        pending
    }
}

/// A shader that a worker makes, or has made.
pub struct Pending {
    state: Lock<Stage>,
    over: Condition,
}

enum Stage {
    Waits(Box<Job>),
    Runs(Turn),
    Over(Result<Arc<Ready>, Refused>),
}

struct Job {
    from: From,
    key: Key,
    device: Device,
    pool: Pool,
}

const NO_MEMORY: Refused = Refused::Large("no memory for a shader's constants");

impl Pending {
    /// Waits for it, or makes it here if no worker has come to it yet. A worker
    /// that is at it has the priority of who waits until it is done.
    pub fn wait(&self) -> Result<Arc<Ready>, Refused> {
        self.work();
        let mut state = self.state.lock();
        loop {
            match &mut *state {
                Stage::Over(result) => return result.clone(),
                Stage::Runs(turn) => turn.lift(),
                Stage::Waits(_) => {}
            }
            self.over.sleep(&mut state);
        }
    }

    /// Whether [`wait`](Pending::wait) would give its result at once.
    pub fn over(&self) -> bool {
        matches!(*self.state.lock(), Stage::Over(_))
    }

    fn short_of_memory(&self) -> bool {
        matches!(*self.state.lock(), Stage::Over(Err(NO_MEMORY)))
    }

    /// Makes it, unless somebody has or does.
    fn work(&self) {
        self.run(Job::make);
    }

    fn run(&self, make: impl FnOnce(&Job) -> Result<Ready, Refused>) {
        let job = {
            let mut state = self.state.lock();
            if !matches!(*state, Stage::Waits(_)) {
                return;
            }
            let Stage::Waits(job) = core::mem::replace(&mut *state, Stage::Runs(Turn::begin())) else { return };
            job
        };
        let result = make(&job).map(Arc::new);
        let turn = core::mem::replace(&mut *self.state.lock(), Stage::Over(result));
        self.over.wake_all();
        drop(turn);
    }
}

impl Job {
    fn make(&self) -> Result<Ready, Refused> {
        let k = &self.key;
        let places = Places { bindings: &k.bindings, zero: k.zero, data: k.data, fused: self.device.info().fused };
        let (front, nine) = match &self.from {
            From::Source(source) => match &source.program {
                Program::Dxbc(p) => (p.translate(&places)?, None),
                Program::Dxil(p) => (p.translate(&places)?, None),
                Program::Sm3(p) => {
                    let state = nine::state(&k.state).ok_or(Refused::Broken("no state of Direct3D 9"))?;
                    let linked = p.translate(&state, &places)?;
                    (linked.front.clone(), Some(linked))
                }
            },
            From::FixedVertex(state) => {
                let linked = opos_sm3::fixed_vertex(state, &places)?;
                (linked.front.clone(), Some(linked))
            }
            From::FixedPixel(state) => {
                let linked = opos_sm3::fixed_pixel(state, &places)?;
                (linked.front.clone(), Some(linked))
            }
        };
        let data = match front.data.is_empty() {
            true => None,
            false => Some(self.data(&front.data).map_err(|_| NO_MEMORY)?),
        };
        let optimized = |mut s: Shader| {
            opos_shader_passes::optimize(&mut s);
            Arc::new(s)
        };
        let ready = Ready { shader: optimized(front.shader), patch: front.patch.map(optimized), data, nine: nine.map(Box::new) };
        // What it says is the pipeline's to say: that is where it is asked.
        // Direct3D 9's vertex shaders are compiled once they are joined.
        if ready.nine.is_none() || ready.shader.stage == opos_gputypes::shader::Stage::Pixel {
            [Some(&ready.shader), ready.patch.as_ref()].into_iter().flatten().for_each(|s| _ = self.device.prepare(s));
        }
        Ok(ready)
    }

    /// The words in a buffer of their own, whole registers long.
    fn data(&self, words: &[u32]) -> Result<Buffer, Error> {
        let size = (words.len() * 4).next_multiple_of(16);
        let buffer = self.pool.buffer(size as u64)?;
        // SAFETY: `size` bytes of new memory at `offset` that nobody reads yet.
        unsafe {
            let to = buffer.memory.cpu.add(buffer.offset as usize);
            to.write_bytes(0, size);
            core::ptr::copy_nonoverlapping(words.as_ptr().cast(), to, words.len() * 4);
        }
        Ok(buffer)
    }
}

#[cfg(test)]
mod tests;
