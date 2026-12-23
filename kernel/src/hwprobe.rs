//! `opos.probe`: a start that mounts nothing and writes to no disk, reads
//! the PCI list and the graphics chip's identification and display
//! registers, and shows them on the screen (Phase 8 piece 22).

use crate::arch::cpu;

pub fn run() -> ! {
    kwarn!("Probe: not there yet; nothing was read, nothing is started");
    cpu::halt_forever()
}
