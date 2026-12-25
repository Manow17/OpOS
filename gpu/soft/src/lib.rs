//! `opos-soft`: the software GPU, a back end of the graphics layer. Its
//! pictures are the reference for every other back end's.
//!
//! A GPU address is the program's own pointer. Commands run one after
//! another on their queue's thread, which shares the work of each with the
//! crew; so barriers have nothing to do.
//!
//! * `pipeline.rs`: shaders made ready to run;
//! * `list.rs`: commands translated, and run: state, draws, queries, indirect
//!   commands;
//! * `grid.rs`: copies, clears, fills and resolves; `crew.rs`: shared among
//!   threads;
//! * `compute.rs`: groups of threads and their barriers; `fiber.rs`: changing
//!   stacks for them;
//! * `queue.rs`: a queue's threads and its fences; `watch.rs`: shaders that
//!   never end;
//! * `format.rs`: what each format can do;
//! * `sys.rs`: locks, threads, stacks and the clock.
//!
//! Drawing is `opos-raster`, texels and sampling `opos-texture`, shaders
//! `opos-jit` or, without AVX2 and FMA, `opos-shader`'s interpreter.
//!
//! Where the layer leaves something open:
//!
//! * An indirect dispatch of more than 65535 groups on a side does nothing.
//! * Colours of a clear are cut off and held to the range for whole numbers.
//! * A plane of depth with 24 bits is four bytes a texel in a buffer, the
//!   highest 0 when written and ignored when read; stencil is one byte.
//! * Shared and scratch memory start as zeros.
//! * A shader that never ends is stopped after two seconds, and its device is
//!   lost: what it wrote is anything, its queues run nothing more, but signal
//!   what they were to. Other devices go on.

#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod compute;
mod crew;
mod fiber;
mod format;
mod grid;
mod list;
mod pipeline;
mod queue;
mod sys;
mod watch;

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::backend::{BackQueue, Backend, Crew, Info, Purpose, Ready, System};
use opos_gputypes::shader::Shader;
use opos_gputypes::{Code, Codes, Command, ComputeDesc, Error, Format, GraphicsDesc, Layout, Memory, Pipeline, SAMPLER_BYTES, SamplerDesc, TextureDesc, VIEW_BYTES, ViewDesc};
use opos_shader::run::LANES;
use opos_winabi::gpu::{Adapter, DEVICE_HUNG, DeviceState, KIND_SOFTWARE};

/// The longest side of a texture.
const MOST: u32 = 16384;
const PAGE: u64 = 4096;

/// Opens the back end (`opos_gputypes::Open`).
pub fn backend(system: Arc<dyn System>, adapter: &Adapter) -> Result<Arc<dyn Backend>, Error> {
    if adapter.kind != KIND_SOFTWARE {
        return Err(Error::Unsupported);
    }
    let end = adapter.name.iter().position(|&c| c == 0).unwrap_or(adapter.name.len());
    let info = Info {
        name: String::from_utf16_lossy(&adapter.name[..end]),
        software: true,
        lanes: [LANES as u32; 2],
        max_texture: MOST,
        address_align: PAGE,
        geometry: false,
        tessellation: false,
        doubles: true,
        fused: has_fma(),
        timer: sys::frequency(),
    };
    Ok(Arc::new(Soft { crew: system.crew(), system, info, lost: Arc::default() }))
}

const _: opos_gputypes::Open = backend;

/// Whether the processor multiplies and adds in one step.
fn has_fma() -> bool {
    core::arch::x86_64::__cpuid(1).ecx >> 12 & 1 != 0
}

struct Soft {
    system: Arc<dyn System>,
    crew: Arc<dyn Crew>,
    info: Info,
    /// A shader of one of its queues did not end.
    lost: Arc<AtomicBool>,
}

impl Backend for Soft {
    fn info(&self) -> &Info {
        &self.info
    }

    fn format(&self, format: Format) -> u32 {
        format::uses(format)
    }

    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        opos_texture::layout(desc)
    }

    fn bind(&self, memory: &Memory, _: Purpose, _: bool) -> Result<u64, Error> {
        if memory.cpu.is_null() { Err(Error::Invalid("memory without a place in the program")) } else { Ok(memory.cpu as u64) }
    }

    fn unbind(&self, _: &Memory) {}

    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        *out = opos_texture::pack_view(desc)?;
        Ok(())
    }

    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        *out = opos_texture::pack_sampler(desc, opos_texture::borders().add(desc.border));
        Ok(())
    }

    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        Ok(Arc::new(pipeline::Coded(pipeline::program(shader)?)))
    }

    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(pipeline::Graphics::new(desc, codes)?))
    }

    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(compute::Compute::over(&desc.shader, pipeline::coded(code)?)))
    }

    fn translate(&self, _: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        Ok(Arc::new(list::List::new(commands)?))
    }

    fn queue(&self, _: u32) -> Result<Box<dyn BackQueue>, Error> {
        Ok(Box::new(queue::Queue::new(&self.system, &self.crew, &self.lost)?))
    }

    fn state(&self) -> Option<DeviceState> {
        self.lost.load(Ordering::Acquire).then_some(DeviceState { state: DEVICE_HUNG, queue: 0, address: 0 })
    }
}
