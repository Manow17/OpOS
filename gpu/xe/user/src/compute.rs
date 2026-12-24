//! Compute pipelines, and what a dispatch of one takes (2a:465, 9:316).

use crate::batch::Batch;
use crate::device::Shared;
use crate::forms::*;
use crate::place::{Piece, offset};
use crate::program::Program;
use crate::words::state;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::shader::{Shader, Stage};
use opos_gputypes::{Error, Pipeline};
use opos_xe_compiler::Key;

/// The room for a dispatch's constants, in 32 bytes: 11 registers of the root
/// and three for each of 64 threads.
const CONSTANTS: u32 = 256;
/// Threads of a group that its walker counts (2a:466).
const MOST_THREADS: u32 = 64;

pub struct Compute {
    pub program: Program,
    /// 0: 8 lanes a thread, 1: 16.
    width: usize,
    threads: u32,
    /// The lanes of a group's last thread that are there.
    last: u32,
    /// Its threads' lanes' places in the group, 24 words each.
    ids: Vec<u32>,
    descriptor: Piece,
}

impl Pipeline for Compute {
    fn any(&self) -> &dyn core::any::Any {
        self
    }
}

/// How many groups, by number or already in the engine's registers.
#[derive(Clone, Copy)]
pub enum Groups {
    Are([u32; 3]),
    Told,
}

/// What a dispatch's threads are given, in memory: the root's words first.
#[derive(Clone, Copy)]
pub struct Constants {
    pub address: u64,
    bytes: u32,
}

impl Compute {
    pub fn new(shared: &Shared, shader: &Arc<Shader>) -> Result<Compute, Error> {
        let key = Key { stage: Stage::Compute, elements: Vec::new(), inputs: Vec::new(), targets: 0, samples: 1, dual: false };
        let program = Program::new(shared, shader, &key)?;
        let size: u32 = shader.group.iter().product();
        let width = usize::from(program.start(1).is_some());
        let lanes = 8 << width;
        let threads = size.div_ceil(lanes);
        if threads > MOST_THREADS {
            return Err(Error::Unsupported);
        }
        let rest = size % lanes;
        let last = if rest == 0 { u32::MAX } else { (1 << rest) - 1 };
        let k = &program.kernel;
        let ids = if k.local_ids { places(shader.group, lanes, threads) } else { Vec::new() };
        let (start, _) = program.start(width).expect("a kernel has one width at least");
        let words: [u32; 16] = state(|f| {
            use interface_descriptor_data as idd;
            f.set(idd::KERNEL_START_POINTER, start).set(idd::NUMBER_OF_THREADS_IN_GPGPU_THREAD_GROUP, threads);
            f.set(idd::CROSS_THREAD_CONSTANT_DATA_READ_LENGTH, k.root.len().div_ceil(8) as u32);
            f.set(idd::CONSTANT_INDIRECT_URB_ENTRY_READ_LENGTH, if k.local_ids { 3u32 } else { 0 });
            f.set(idd::BARRIER_ENABLE, u32::from(k.barrier)).set(idd::SHARED_LOCAL_MEMORY_SIZE, shared_size(k.shared));
        });
        let descriptor = shared.states.take(64, 64)?;
        descriptor.write_words(0, &words);
        Ok(Compute { program, width, threads, last, ids, descriptor })
    }

    /// The memory of its threads as MEDIA_VFE_STATE names it.
    pub fn scratch(&self) -> (u32, u32) {
        self.program.scratch()
    }

    /// Writes what the threads are given; `word`: what the root's words are.
    pub fn constants(&self, batch: &mut Batch, word: impl Fn(u32) -> u32) -> Result<Constants, Error> {
        let mut words = Vec::new();
        self.program.constants(word, &mut words);
        words.extend(&self.ids);
        words.resize(words.len().next_multiple_of(16), 0);
        let address = if words.is_empty() { 0 } else { batch.states.write(&words, 64)? };
        Ok(Constants { address, bytes: 4 * words.len() as u32 })
    }

    /// Starts groups; `asked`: only if the predicate holds.
    pub fn walk(&self, batch: &mut Batch, constants: Constants, groups: Groups, asked: bool) {
        // Those of the last walker may still be read (9:318).
        batch.put(&media_state_flush::FORM, |_| ());
        if constants.bytes != 0 {
            batch.put(&media_curbe_load::FORM, |f| {
                f.set(media_curbe_load::CURBE_TOTAL_DATA_LENGTH, constants.bytes).set(media_curbe_load::CURBE_DATA_START_ADDRESS, offset(constants.address));
            });
        }
        batch.put(&media_interface_descriptor_load::FORM, |f| {
            use media_interface_descriptor_load as load;
            f.set(load::INTERFACE_DESCRIPTOR_TOTAL_LENGTH, 32u32).set(load::INTERFACE_DESCRIPTOR_DATA_START_ADDRESS, offset(self.descriptor.address()));
        });
        batch.put(&gpgpu_walker::FORM, |f| {
            use gpgpu_walker as w;
            f.set(w::PREDICATE_ENABLE, u32::from(asked)).set(w::SIMD_SIZE, self.width as u32).set(w::THREAD_WIDTH_COUNTER_MAXIMUM, self.threads - 1);
            f.set(w::RIGHT_EXECUTION_MASK, self.last).set(w::BOTTOM_EXECUTION_MASK, u32::MAX);
            match groups {
                Groups::Told => {
                    f.on(&[w::INDIRECT_PARAMETER_ENABLE]);
                }
                Groups::Are([x, y, z]) => {
                    f.set(w::THREAD_GROUP_ID_X_DIMENSION, x).set(w::THREAD_GROUP_ID_Y_DIMENSION, y).set(w::THREAD_GROUP_ID_Z_DIMENSION, z);
                }
            }
        });
        batch.put(&media_state_flush::FORM, |_| ());
    }
}

/// Sets what all threads share, with everything before at rest.
pub fn threads(batch: &mut Batch, most: u32, (scratch, size): (u32, u32)) {
    use media_vfe_state as vfe;
    batch.put(&vfe::FORM, |f| {
        f.set(vfe::SCRATCH_SPACE_BASE_POINTER, scratch).set(vfe::PER_THREAD_SCRATCH_SPACE, size);
        // The compiler knows of no pairs of units that run as one.
        f.on(&[vfe::FUSED_EU_DISPATCH]).set(vfe::MAXIMUM_NUMBER_OF_THREADS, most - 1);
        f.set(vfe::NUMBER_OF_URB_ENTRIES, 2u32).set(vfe::URB_ENTRY_ALLOCATION_SIZE, 2u32).set(vfe::CURBE_ALLOCATION_SIZE, CONSTANTS);
    });
}

/// The code of shared memory's size (2d:651). The table is out of order in the
/// manual's text: to be measured on the chip.
fn shared_size(bytes: u32) -> u32 {
    if bytes == 0 { 0 } else { bytes.max(1024).next_power_of_two().ilog2() - 9 }
}

/// X, Y and Z of each lane, 16 bits each: three registers a thread.
fn places([x, y, z]: [u32; 3], lanes: u32, threads: u32) -> Vec<u32> {
    let mut words = Vec::with_capacity(24 * threads as usize);
    for thread in 0..threads {
        for axis in 0..3 {
            let place = |lane: u32| {
                let n = thread * lanes + lane;
                match axis {
                    _ if lane >= lanes => 0,
                    0 => n % x,
                    1 => n / x % y,
                    _ => n / (x * y) % z,
                }
            };
            words.extend((0..8).map(|w| place(2 * w) | place(2 * w + 1) << 16));
        }
    }
    words
}
