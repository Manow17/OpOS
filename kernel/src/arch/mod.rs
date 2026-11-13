//! x86-64 architecture support.

pub mod apic;
pub mod cpu;
pub mod fpu;
pub mod gdt;
pub mod idt;
pub mod ioapic;
pub mod pic;
pub mod port;
pub mod syscall;
pub mod vectors;

/// Brings up the bootstrap processor's descriptor tables and CPU features.
pub fn init_bsp() {
    cpu::detect_features();
    gdt::init_bsp();
    idt::init();
    pic::remap_and_mask();
    // SAFETY: called once, on the BSP, before any page tables use NX/global bits.
    unsafe { cpu::enable_protection_features() };
}
