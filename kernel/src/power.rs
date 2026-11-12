//! Machine reset.

use crate::acpi;
use crate::arch::cpu;
use crate::arch::port::outb;
use crate::mm::vmm;

/// Resets the machine: ACPI reset register first, then the PCI reset
/// control port, the keyboard controller and finally a triple fault.
pub fn reboot() -> ! {
    cpu::disable_interrupts();
    if let Some((reg, value)) = acpi::info().and_then(|i| i.reset) {
        match reg.space {
            // SAFETY: the firmware says writing `value` here resets the machine.
            1 => unsafe { outb(reg.address as u16, value) },
            0 => unsafe {
                let p = vmm::map_mmio(reg.address, 1, vmm::Cache::Uncached) as *mut u8;
                p.write_volatile(value);
            },
            _ => {}
        }
    }
    crate::time::busy_wait_us(50_000);
    // SAFETY: standard PC reset mechanisms.
    unsafe {
        outb(0xCF9, 0x02);
        outb(0xCF9, 0x06);
        crate::time::busy_wait_us(50_000);
        outb(0x64, 0xFE);
        crate::time::busy_wait_us(50_000);
        // Triple fault: load an empty IDT and raise an exception.
        let null = crate::arch::gdt::DescriptorPointer { limit: 0, base: 0 };
        core::arch::asm!("lidt [{}]", "int3", in(reg) &raw const null, options(noreturn));
    }
}
