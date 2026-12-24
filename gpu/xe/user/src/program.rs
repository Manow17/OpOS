//! Shaders' code in memory, and the memory their threads work in.

use crate::device::Shared;
use crate::place::{Own, Piece, offset};
use alloc::sync::Arc;
use opos_gputypes::Error;
use opos_gputypes::shader::{Shader, Stage, Sys};
use opos_xe_compiler::{Kernel, Key, compile_xe};

/// The threads whose memory a stage may ask for at once: what their numbers
/// reach. Pixels' are counted as if every slice were whole (2d:60).
fn threads(stage: Stage) -> u64 {
    if stage == Stage::Pixel { 2048 } else { 1024 }
}

pub struct Program {
    pub kernel: Kernel,
    /// Its vertices say how wide their points are.
    pub widths: bool,
    code: Piece,
    /// The threads' memory and its size a thread as states name it.
    scratch: Option<(Arc<Own>, u32)>,
}

impl Program {
    pub fn new(shared: &Shared, shader: &Shader, key: &Key) -> Result<Program, Error> {
        let kernel = compile_xe(shader, key)?;
        let code = shared.code.take(kernel.code.len() as u64, 64)?;
        code.write(0, &kernel.code);
        let scratch = match kernel.scratch {
            0 => None,
            bytes => {
                let size = bytes.max(1024).next_power_of_two().ilog2() - 10;
                if size > 11 {
                    return Err(Error::Unsupported);
                }
                Some((shared.scratch(key.stage, size, threads(key.stage) << (size + 10))?, size))
            }
        };
        let widths = key.stage == Stage::Vertex && shader.outputs.iter().any(|io| io.system == Some(Sys::PointSize));
        Ok(Program { kernel, widths, code, scratch })
    }

    /// Where the code for a width (0: 8 lanes, 1: 16) starts, counted from
    /// HEAPS, and its first register after the header.
    pub fn start(&self, width: usize) -> Option<(u32, u8)> {
        let start = self.kernel.starts[width]?;
        Some((offset(self.code.address()) + start.offset, start.payload))
    }

    /// The threads' memory, counted from HEAPS, and its size a thread.
    pub fn scratch(&self) -> (u32, u32) {
        self.scratch.as_ref().map_or((0, 0), |(own, size)| (offset(own.address()), *size))
    }

    /// The words pushed into registers, out of the root's and the two that tell
    /// where the heaps begin.
    pub fn constants(&self, word: impl Fn(u32) -> u32, out: &mut alloc::vec::Vec<u32>) {
        out.clear();
        out.extend(self.kernel.root.iter().map(|&n| word(n)));
        out.resize(out.len().next_multiple_of(8), 0);
    }
}
