//! IO-APIC: routes legacy (ISA) and other global system interrupts to
//! local-APIC vectors.

use crate::acpi::{self, MAX_IOAPICS};
use crate::mm::vmm;
use crate::sync::{RacyCell, SpinLock};

const REG_VERSION: u32 = 0x01;
const REG_REDIRECTION: u32 = 0x10;
const MASKED: u32 = 1 << 16;

#[derive(Clone, Copy)]
struct Chip {
    virt: u64,
    gsi_base: u32,
    entries: u32,
}

static CHIPS: RacyCell<[Option<Chip>; MAX_IOAPICS]> = RacyCell::new([None; MAX_IOAPICS]);
static LOCK: SpinLock<()> = SpinLock::new(());

fn chips() -> &'static [Option<Chip>; MAX_IOAPICS] {
    // SAFETY: written once by `init` during single-threaded boot.
    unsafe { &*CHIPS.get() }
}

fn read(c: &Chip, reg: u32) -> u32 {
    // SAFETY: IOREGSEL at +0x00, IOWIN at +0x10 of the mapped chip.
    unsafe {
        (c.virt as *mut u32).write_volatile(reg);
        ((c.virt + 0x10) as *const u32).read_volatile()
    }
}

fn write(c: &Chip, reg: u32, value: u32) {
    // SAFETY: as for `read`.
    unsafe {
        (c.virt as *mut u32).write_volatile(reg);
        ((c.virt + 0x10) as *mut u32).write_volatile(value);
    }
}

/// Maps every IO-APIC listed in the MADT and masks all of its inputs.
/// Returns the number of chips found.
pub fn init() -> usize {
    let Some(info) = acpi::info() else { return 0 };
    // SAFETY: single-threaded boot.
    let slots = unsafe { &mut *CHIPS.get() };
    for (i, a) in info.ioapics().iter().enumerate() {
        let virt = vmm::map_mmio(a.phys, 0x20, vmm::Cache::Uncached);
        let mut chip = Chip { virt, gsi_base: a.gsi_base, entries: 0 };
        chip.entries = ((read(&chip, REG_VERSION) >> 16) & 0xFF) + 1;
        for e in 0..chip.entries {
            write(&chip, REG_REDIRECTION + 2 * e, MASKED);
            write(&chip, REG_REDIRECTION + 2 * e + 1, 0);
        }
        slots[i] = Some(chip);
    }
    info.ioapic_count as usize
}

fn chip_for(gsi: u32) -> Option<&'static Chip> {
    chips().iter().flatten().find(|c| gsi >= c.gsi_base && gsi < c.gsi_base + c.entries)
}

/// Routes ISA IRQ `irq` to `vector` on the CPU with APIC ID `dest`,
/// honouring MADT interrupt source overrides. Returns the GSI used.
pub fn route_isa_irq(irq: u8, vector: u8, dest: u32) -> Option<u32> {
    let (gsi, flags) = acpi::info()
        .and_then(|i| i.isa_override(irq))
        .map_or((u32::from(irq), 0), |o| (o.gsi, o.flags));
    // ISA defaults: active high, edge triggered.
    let active_low = flags & 0b11 == 0b11;
    let level = (flags >> 2) & 0b11 == 0b11;
    let chip = chip_for(gsi)?;
    let index = gsi - chip.gsi_base;
    let low = u32::from(vector) | (u32::from(active_low) << 13) | (u32::from(level) << 15);
    let _g = LOCK.lock();
    write(chip, REG_REDIRECTION + 2 * index + 1, dest << 24);
    write(chip, REG_REDIRECTION + 2 * index, low);
    Some(gsi)
}

/// The GSI an ISA IRQ arrives on.
pub fn isa_gsi(irq: u8) -> u32 {
    acpi::info().and_then(|i| i.isa_override(irq)).map_or(u32::from(irq), |o| o.gsi)
}

/// Raw 64-bit redirection entry for `gsi`.
pub fn redirection(gsi: u32) -> Option<u64> {
    let chip = chip_for(gsi)?;
    let index = gsi - chip.gsi_base;
    let _g = LOCK.lock();
    let low = read(chip, REG_REDIRECTION + 2 * index);
    let high = read(chip, REG_REDIRECTION + 2 * index + 1);
    Some((u64::from(high) << 32) | u64::from(low))
}
