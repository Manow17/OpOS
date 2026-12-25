//! The back end as the layer sees it (interface B).

use crate::compute::Compute;
use crate::graphics::Graphics;
use crate::kit::Kit;
use crate::place::{Area, Own, Piece, Pool, Space};
use crate::queue::{List, Queue};
use crate::sync::Lock;
use crate::{format, layout, surface};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::shader::{Shader, Stage};
use opos_gputypes::*;
use opos_winabi::gpu::{Adapter, BIND_WRITE, KIND_XE};

/// A shader the layer may make pipelines of. Its kernels depend on vertex
/// layouts, targets and what the other stage reads, so pipelines compile them.
struct Coded;

impl Code for Coded {
    fn any(&self) -> &dyn core::any::Any {
        self
    }
}

/// What everything made here shares.
pub struct Shared {
    pub space: Arc<Space>,
    /// Batches and their states; the back end's own views; code.
    pub states: Arc<Pool>,
    pub views: Arc<Pool>,
    pub code: Arc<Pool>,
    borders: Arc<Pool>,
    /// The border colours in use, each once; they stay.
    colors: Lock<BTreeMap<[u32; 4], Piece>>,
    /// The threads' memory of each stage and size a thread; it stays.
    scratches: Lock<BTreeMap<(u8, u32), Arc<Own>>>,
    /// The vertices' and constants' memory, in 8 KiB (4:3).
    pub urb: u32,
    /// Its own shaders.
    pub kit: Kit,
    /// Queues of the kernel's nobody uses, with their kinds.
    pub idle: Lock<Vec<(u32, u32)>>,
    /// Threads at once that compute, and that work on vertices.
    pub threads: u32,
    pub vertex_threads: u32,
}

/// Xe-LP as a back end.
pub struct Xe {
    info: Info,
    shared: Arc<Shared>,
}

/// Opens the back end (`opos_gputypes::Open`).
pub fn backend(system: Arc<dyn System>, adapter: &Adapter) -> Result<Arc<dyn Backend>, Error> {
    if adapter.kind != KIND_XE {
        return Err(Error::Unsupported);
    }
    let name = adapter.name.iter().position(|&c| c == 0).unwrap_or(adapter.name.len());
    let info = Info {
        name: String::from_utf16_lossy(&adapter.name[..name]),
        software: false,
        lanes: [8, 16],
        max_texture: layout::MOST,
        address_align: 4096,
        geometry: false,
        tessellation: false,
        doubles: false,
        fused: true,
        timer: adapter.timer,
    };
    Ok(Arc::new(Xe { info, shared: Arc::new(Shared::new(system, adapter.units)) }))
}

const _: Open = backend;

impl Shared {
    /// `units`: how many execution units the chip has.
    fn new(system: Arc<dyn System>, units: u32) -> Shared {
        let space = Space::new(system);
        let pool = |area, slab| Pool::new(&space, area, slab);
        Shared {
            states: pool(Area::Batches, 1 << 20),
            views: pool(Area::Views, 1 << 16),
            code: pool(Area::Code, 1 << 20),
            borders: pool(Area::Borders, 0x1000),
            colors: Lock::default(),
            scratches: Lock::default(),
            urb: match units {
                0..=32 => 256,
                33..=48 => 384,
                _ => 512,
            } / 8,
            kit: Kit::default(),
            idle: Lock::default(),
            // Seven each.
            threads: (units * 7).max(64),
            // The smaller chips' number is not said; 191 is the other range
            // there is (2d:147).
            vertex_threads: if units * 7 >= 546 { 546 } else { 192 },
            space,
        }
    }

    /// The memory of a stage's threads where each has 1 KiB << `size`.
    pub fn scratch(&self, stage: Stage, size: u32, bytes: u64) -> Result<Arc<Own>, Error> {
        let mut all = self.scratches.lock();
        if let Some(own) = all.get(&(stage as u8, size)) {
            return Ok(own.clone());
        }
        let own = Arc::new(Own::new(&self.space, Area::Scratch, bytes)?);
        all.insert((stage as u8, size), own.clone());
        Ok(own)
    }

    /// Where a border's colour lies, counted from HEAPS.
    fn border(&self, color: [f32; 4]) -> Result<u32, Error> {
        let bits = color.map(f32::to_bits);
        let mut colors = self.colors.lock();
        if let Some(piece) = colors.get(&bits) {
            return Ok(crate::place::offset(piece.address()));
        }
        let piece = self.borders.take(64, 64)?;
        piece.write(0, &[0; 64]);
        piece.write_words(0, &bits);
        let at = crate::place::offset(piece.address());
        colors.insert(bits, piece);
        Ok(at)
    }
}

/// A state's words as the bytes of a heap.
fn put(words: &[u32], out: &mut [u8]) {
    for (to, word) in out.chunks_exact_mut(4).zip(words) {
        to.copy_from_slice(&word.to_le_bytes());
    }
}

impl Backend for Xe {
    fn info(&self) -> &Info {
        &self.info
    }

    fn format(&self, format: Format) -> u32 {
        format::uses(format)
    }

    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        layout::layout(desc)
    }

    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        let area = match purpose {
            Purpose::Data => Area::Data,
            Purpose::Code => Area::Code,
            Purpose::Views => Area::Views,
            Purpose::Samplers => Area::Samplers,
        };
        self.shared.space.bind(memory, area, if write { BIND_WRITE } else { 0 })
    }

    fn unbind(&self, memory: &Memory) {
        self.shared.space.unbind(memory.address, memory.size);
    }

    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        put(&surface::view(desc)?, out);
        Ok(())
    }

    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        put(&surface::sampler(desc, self.shared.border(desc.border)?), out);
        Ok(())
    }

    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        opos_shader::plain(shader)?;
        Ok(Arc::new(Coded))
    }

    fn graphics(&self, desc: &GraphicsDesc, _: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Graphics::new(&self.shared, desc, true)?))
    }

    fn compute(&self, desc: &ComputeDesc, _: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Compute::new(&self.shared, &desc.shader)?))
    }

    fn translate(&self, queue: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        Ok(Arc::new(List::new(&self.shared, queue, commands)?))
    }

    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error> {
        Ok(Box::new(Queue::new(&self.shared, kind)?))
    }
}
