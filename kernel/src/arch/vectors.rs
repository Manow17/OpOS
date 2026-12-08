//! Interrupt vector assignments.
//!
//! 0x00-0x1F are CPU exceptions and 0x20-0x2F are left to the (masked)
//! legacy PIC. The local-APIC priority class is `vector >> 4`, so related
//! sources share a class.

pub const TIMER: u8 = 0x30;
pub const RESCHEDULE: u8 = 0x31;
pub const TLB_SHOOTDOWN: u8 = 0x32;
pub const KEYBOARD: u8 = 0x40;
pub const SERIAL: u8 = 0x41;
pub const MOUSE: u8 = 0x42;
pub const APIC_ERROR: u8 = 0xFE;
pub const SPURIOUS: u8 = 0xFF;
