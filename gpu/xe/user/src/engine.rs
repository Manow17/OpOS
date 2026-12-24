//! The render engine as a batch finds and leaves it: its start, whether it
//! draws or computes, and what it has to wait for.

use crate::batch::Batch;
use crate::caches::{self, flush};
use crate::forms::*;
use crate::moves::Written;
use crate::numbers::{self, reg};
use crate::place::{Piece, offset};
use crate::surface::kind;
use crate::words::Form;
use opos_gputypes::{Error, mocs};
use opos_xe_compiler::HEAPS;

/// What the engine is set to; commands of the other are undefined
/// (2a:1131).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Draw = 0,
    Compute = 2,
}

/// Draws after which the engine has to come to rest once (14:28).
const DRAWS: u32 = 10;
/// The room for the first binding tables of a batch, and for more; their
/// pointers reach 512 KiB.
const TABLES: [u64; 2] = [0x4000, 0x4_0000];
/// Bytes from one table to the next, as `ALIGNED` wants it; eight targets
/// take 32 of them.
const TABLE: u64 = 256;
/// GT_MODE's bit for tables at multiples of 256 bytes, and the one that lets
/// it be written (2c:1098). Without it a pool's entries have 16 bits, which
/// reach only the first 4 MiB of the surface states (9:522).
const ALIGNED: u32 = 1 << 10 | 1 << 26;

/// Where the parts of a stage's constants and vertices lie in the URB, in its
/// units of 1 and 8 KiB: constants first, for vertices and for pixels.
const CONSTANTS: u32 = 16;
pub const VERTICES: u32 = 4;

/// All that stays switched off.
const OFF: &[&Form] = &[
    &hs::FORM,
    &te::FORM,
    &ds::FORM,
    &gs::FORM,
    &streamout::FORM,
    &constant_hs::FORM,
    &constant_ds::FORM,
    &constant_gs::FORM,
    &binding_table_pointers_hs::FORM,
    &binding_table_pointers_ds::FORM,
    &binding_table_pointers_gs::FORM,
    &sampler_state_pointers_vs::FORM,
    &sampler_state_pointers_ps::FORM,
    &primitive_replication::FORM,
    &vf_component_packing::FORM,
    &vf_sgvs_2::FORM,
    &wm_chromakey::FORM,
    &wm_hz_op::FORM,
    &depth_bounds::FORM,
    &clear_params::FORM,
];

/// A batch of the render engine, and what is known of the engine.
pub struct Engine {
    pub batch: Batch,
    /// Eight bytes that waiting commands write.
    pub scrap: u64,
    mode: Mode,
    /// What the next command has to wait for (`caches`).
    due: u32,
    draws: u32,
    /// What copies wrote since.
    pub written: Written,
    /// The room for binding tables, and how much of it is used.
    tables: Option<(Piece, u64)>,
}

impl Engine {
    /// Begins a batch as the manual asks for it, in no order known from
    /// before.
    pub fn new(mut batch: Batch, scrap: u64) -> Engine {
        flush(&mut batch, scrap, caches::WRITTEN);
        select(&mut batch, Mode::Draw);
        numbers::set(&mut batch, reg::GT_MODE, ALIGNED);
        // Only taken in when drawing (14:5).
        base(&mut batch);
        batch.put(&state_compute_mode::FORM, |f| {
            f.set(state_compute_mode::FORCE_NON_COHERENT, 2u32).set(state_compute_mode::MASK, 3u32 << 3);
        });
        flush(&mut batch, scrap, caches::WAIT | caches::TEXTURE | caches::VERTEX | caches::CONSTANT | caches::CODE);
        Engine { batch, scrap, mode: Mode::Draw, due: 0, draws: 0, written: Written::default(), tables: None }
    }

    /// Lets the next command that works wait for this.
    pub fn wait(&mut self, what: u32) {
        self.due |= what;
    }

    /// Waits for all that is due.
    pub fn settle(&mut self) {
        if self.due != 0 {
            self.written.clear();
        }
        flush(&mut self.batch, self.scrap, core::mem::take(&mut self.due));
    }

    /// Sets the engine; whether it was set to something else.
    pub fn mode(&mut self, mode: Mode) -> bool {
        if self.mode == mode {
            return false;
        }
        self.mode = mode;
        self.due |= match mode {
            Mode::Compute => caches::TARGET | caches::DEPTH | caches::DATA,
            Mode::Draw => caches::DATA,
        };
        self.settle();
        if mode == Mode::Draw {
            // What computing set does not go with it (2a:1131).
            self.batch.put(&pipe_control::FORM, |f| {
                f.on(&[pipe_control::COMMAND_STREAMER_STALL_ENABLE, pipe_control::GENERIC_MEDIA_STATE_CLEAR, pipe_control::HDC_PIPELINE_FLUSH]);
            });
        }
        select(&mut self.batch, mode);
        true
    }

    /// Before each draw.
    pub fn draw(&mut self) {
        self.draws += 1;
        if self.due != 0 || self.draws > DRAWS {
            self.due |= caches::WAIT;
            self.draws = 1;
        }
        self.settle();
    }

    /// Writes a binding table: states' addresses. Returns what a stage's
    /// pointer says.
    pub fn table(&mut self, states: &[u64; 8]) -> Result<u32, Error> {
        let entries = states.map(offset);
        let at = match &self.tables {
            Some((piece, used)) if used + TABLE <= piece.size() => *used,
            old => {
                let piece = self.batch.states.piece(TABLES[usize::from(old.is_some())], 4096)?;
                self.due |= caches::WAIT | caches::CONSTANT;
                self.settle();
                self.batch.put(&binding_table_pool_alloc::FORM, |f| {
                    f.set(binding_table_pool_alloc::BINDING_TABLE_POOL_BASE_ADDRESS, piece.address()).on(&[binding_table_pool_alloc::BINDING_TABLE_POOL_ENABLE]);
                    f.set(binding_table_pool_alloc::SURFACE_OBJECT_CONTROL_STATE, kind(mocs::CACHED));
                    f.set(binding_table_pool_alloc::BINDING_TABLE_POOL_BUFFER_SIZE, piece.size() >> 12);
                });
                if let Some((old, _)) = self.tables.replace((piece, 0)) {
                    self.batch.states.keep(old);
                }
                0
            }
        };
        let (piece, used) = self.tables.as_mut().expect("made above");
        piece.write_words(at, &entries);
        *used = at + TABLE;
        // The pointer's bits 15 to 5 stand for 18 to 8 (2d:1).
        Ok((at >> 3) as u32)
    }

    /// The state that no draw changes.
    pub fn fixed(&mut self) {
        let batch = &mut self.batch;
        // The first 32 KiB of the URB: half for each of the two stages.
        for (form, size, from) in [
            (&push_constant_alloc_vs::FORM, CONSTANTS, 0),
            (&push_constant_alloc_hs::FORM, 0, 0),
            (&push_constant_alloc_ds::FORM, 0, 0),
            (&push_constant_alloc_gs::FORM, 0, 0),
            (&push_constant_alloc_ps::FORM, CONSTANTS, CONSTANTS),
        ] {
            batch.put(form, |f| {
                f.set(push_constant_alloc_vs::CONSTANT_BUFFER_SIZE, size).set(push_constant_alloc_vs::CONSTANT_BUFFER_OFFSET, from);
            });
        }
        // Each stage's constants before the next command that waits (2a:87).
        for form in [&constant_vs::FORM, &constant_ps::FORM].into_iter().chain(OFF.iter().copied()) {
            batch.put(form, |_| ());
        }
        batch.put(&pipe_control::FORM, |f| {
            f.on(&[pipe_control::COMMAND_STREAMER_STALL_ENABLE]);
        });
        batch.put(&hier_depth_buffer::FORM, |f| {
            f.set(hier_depth_buffer::HIERARCHICAL_DEPTH_BUFFER_OBJECT_CONTROL_STATE, kind(mocs::CACHED));
        });
        samples(batch);
    }

    /// Ends the batch: all that it wrote is in memory.
    pub fn finish(mut self) -> Batch {
        flush(&mut self.batch, self.scrap, caches::WRITTEN);
        if let Some((tables, _)) = self.tables {
            self.batch.states.keep(tables);
        }
        self.batch
    }
}

fn select(batch: &mut Batch, mode: Mode) {
    batch.put(&pipeline_select::FORM, |f| {
        f.set(pipeline_select::PIPELINE_SELECTION, mode as u32).set(pipeline_select::MASK_BITS, 3u32);
    });
}

/// Every base is HEAPS, so that all offsets are the same.
fn base(batch: &mut Batch) {
    use state_base_address as sba;
    const PAGES: u32 = 0xf_ffff;
    let kind = kind(mocs::CACHED);
    batch.put(&sba::FORM, |f| {
        for (address, change, memory) in [
            (sba::GENERAL_STATE_BASE_ADDRESS, sba::GENERAL_STATE_BASE_ADDRESS_MODIFY_ENABLE, sba::GENERAL_STATE_MEMORY_OBJECT_CONTROL_STATE),
            (sba::SURFACE_STATE_BASE_ADDRESS, sba::SURFACE_STATE_BASE_ADDRESS_MODIFY_ENABLE, sba::SURFACE_STATE_MEMORY_OBJECT_CONTROL_STATE),
            (sba::DYNAMIC_STATE_BASE_ADDRESS, sba::DYNAMIC_STATE_BASE_ADDRESS_MODIFY_ENABLE, sba::DYNAMIC_STATE_MEMORY_OBJECT_CONTROL_STATE),
            (sba::INDIRECT_OBJECT_BASE_ADDRESS, sba::INDIRECT_OBJECT_BASE_ADDRESS_MODIFY_ENABLE, sba::INDIRECT_OBJECT_MEMORY_OBJECT_CONTROL_STATE),
            (sba::INSTRUCTION_BASE_ADDRESS, sba::INSTRUCTION_BASE_ADDRESS_MODIFY_ENABLE, sba::INSTRUCTION_MEMORY_OBJECT_CONTROL_STATE),
            (
                sba::BINDLESS_SURFACE_STATE_BASE_ADDRESS,
                sba::BINDLESS_SURFACE_STATE_BASE_ADDRESS_MODIFY_ENABLE,
                sba::BINDLESS_SURFACE_STATE_MEMORY_OBJECT_CONTROL_STATE,
            ),
            (
                sba::BINDLESS_SAMPLER_STATE_BASE_ADDRESS,
                sba::BINDLESS_SAMPLER_STATE_BASE_ADDRESS_MODIFY_ENABLE,
                sba::BINDLESS_SAMPLER_STATE_MEMORY_OBJECT_CONTROL_STATE,
            ),
        ] {
            f.set(address, HEAPS).on(&[change]).set(memory, kind);
        }
        f.set(sba::STATELESS_DATA_PORT_ACCESS_MEMORY_OBJECT_CONTROL_STATE, kind);
        for (size, change) in [
            (sba::GENERAL_STATE_BUFFER_SIZE, sba::GENERAL_STATE_BUFFER_SIZE_MODIFY_ENABLE),
            (sba::DYNAMIC_STATE_BUFFER_SIZE, sba::DYNAMIC_STATE_BUFFER_SIZE_MODIFY_ENABLE),
            (sba::INDIRECT_OBJECT_BUFFER_SIZE, sba::INDIRECT_OBJECT_BUFFER_SIZE_MODIFY_ENABLE),
            (sba::INSTRUCTION_BUFFER_SIZE, sba::INSTRUCTION_BUFFER_SIZE_MODIFY_ENABLE),
        ] {
            f.set(size, PAGES).on(&[change]);
        }
        // Views less one, and pages of samplers.
        f.set(sba::BINDLESS_SURFACE_STATE_SIZE, PAGES).set(sba::BINDLESS_SAMPLER_STATE_BUFFER_SIZE, PAGES);
    });
}

/// Direct3D's places of samples, in 16ths of a pixel from its middle.
const PLACES: [&[[i32; 2]]; 4] = [
    &[[0, 0]],
    &[[4, 4], [-4, -4]],
    &[[-2, -6], [6, -2], [-6, 2], [2, 6]],
    &[[1, -3], [-1, 3], [5, 1], [-3, -5], [-5, 5], [-7, -1], [3, 7], [7, -7]],
];

fn samples(batch: &mut Batch) {
    batch.put(&sample_pattern::FORM, |f| {
        for (form, places) in ["1x", "2x", "4x", "8x"].into_iter().zip(PLACES) {
            for (name, field) in sample_pattern::FORM.fields {
                let Some(rest) = name.strip_prefix(form).and_then(|n| n.strip_prefix(" Sample")) else { continue };
                let (n, axis) = (usize::from(rest.as_bytes()[0] - b'0'), usize::from(rest.as_bytes()[2] == b'Y'));
                f.set(*field, (places[n][axis] + 8) as u32);
            }
        }
    });
}
