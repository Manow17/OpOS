//! Legacy 8259 PIC: remapped away from the exception vectors and masked.
//! OpOS uses the local APIC / IO-APIC instead (Phase 1).

use super::port::{io_wait, outb};

const PIC1_CMD: u16 = 0x20;
const PIC1_DATA: u16 = 0x21;
const PIC2_CMD: u16 = 0xA0;
const PIC2_DATA: u16 = 0xA1;

pub const PIC1_VECTOR: u8 = 0x20;
pub const PIC2_VECTOR: u8 = 0x28;

pub fn remap_and_mask() {
    // SAFETY: standard 8259 initialisation sequence.
    unsafe {
        outb(PIC1_CMD, 0x11); // ICW1: init, expect ICW4
        io_wait();
        outb(PIC2_CMD, 0x11);
        io_wait();
        outb(PIC1_DATA, PIC1_VECTOR); // ICW2: vector offsets
        io_wait();
        outb(PIC2_DATA, PIC2_VECTOR);
        io_wait();
        outb(PIC1_DATA, 4); // ICW3: slave on IRQ2
        io_wait();
        outb(PIC2_DATA, 2);
        io_wait();
        outb(PIC1_DATA, 1); // ICW4: 8086 mode
        io_wait();
        outb(PIC2_DATA, 1);
        io_wait();
        outb(PIC1_DATA, 0xFF); // mask every line
        outb(PIC2_DATA, 0xFF);
    }
}
