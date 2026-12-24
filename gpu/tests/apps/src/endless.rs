//! Work that never ends, for a program that is to hang.

use crate::kit;
use crate::write::shader;
use opos_gpu::{Command, ComputeDesc, Device, Error, Finished, Hold};
use opos_shader::{Op, Place, Stage};
use opos_winabi::gpu::QUEUE_GRAPHICS;

/// How many groups run at once: more than the machines of the tests have
/// processors.
const GROUPS: u32 = 16;

/// Counts for ever, on every processor; for the graphics queue.
pub fn endless(device: &Device) -> Result<Finished, Error> {
    let count = kit::buffer(device, &[0; GROUPS as usize])?;
    let forever = shader(Stage::Compute, |w| {
        let group = w.system(opos_shader::SysValue::GroupX);
        let four = w.i(4);
        let at = w.mul(group, four);
        // (Without the store the passes would take the loop away.)
        w.0.repeat(&mut |b| {
            let was = b.one(Op::Load { from: Place::Root(0), at });
            let one = b.i32(1);
            let now = b.bin(opos_shader::Bin::Add, was, one);
            b.op(0, Op::Store { to: Place::Root(0), at, values: [now; 4], count: 1 });
        });
    })?;
    let mut list = device.list(QUEUE_GRAPHICS, Hold::Everything);
    list.push(Command::Pipeline(device.compute(&ComputeDesc { shader: forever })?));
    list.root_address(true, 0, kit::address(&count));
    list.push(Command::Dispatch { groups: [GROUPS, 1, 1] });
    list.finish()
}
