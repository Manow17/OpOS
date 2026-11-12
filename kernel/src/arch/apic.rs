//! Local APIC: x2APIC (MSR interface) when the CPU supports it, otherwise
//! xAPIC through an uncached MMIO mapping.

use super::cpu;
use super::vectors;
use crate::mm::vmm;
use core::sync::atomic::{AtomicU64, AtomicU8, Ordering};

const MSR_APIC_BASE: u32 = 0x1B;
pub const MSR_TSC_DEADLINE: u32 = 0x6E0;
const BASE_ENABLE: u64 = 1 << 11;
const BASE_X2APIC: u64 = 1 << 10;
const X2APIC_MSR_BASE: u32 = 0x800;
const X2APIC_SELF_IPI: u32 = 0x83F;

pub mod reg {
    pub const ID: u32 = 0x20;
    pub const TPR: u32 = 0x80;
    pub const EOI: u32 = 0xB0;
    pub const SVR: u32 = 0xF0;
    pub const ESR: u32 = 0x280;
    pub const ICR_LOW: u32 = 0x300;
    pub const ICR_HIGH: u32 = 0x310;
    pub const LVT_TIMER: u32 = 0x320;
    pub const LVT_LINT0: u32 = 0x350;
    pub const LVT_LINT1: u32 = 0x360;
    pub const LVT_ERROR: u32 = 0x370;
    pub const TIMER_INITIAL: u32 = 0x380;
    pub const TIMER_CURRENT: u32 = 0x390;
    pub const TIMER_DIVIDE: u32 = 0x3E0;
}

pub const LVT_MASKED: u32 = 1 << 16;
pub const TIMER_MODE_TSC_DEADLINE: u32 = 0b10 << 17;

const ICR_DELIVERY_PENDING: u32 = 1 << 12;
const ICR_ASSERT: u32 = 1 << 14;
const ICR_FIXED: u32 = 0b000 << 8;
const ICR_NMI: u32 = 0b100 << 8;
const ICR_INIT: u32 = 0b101 << 8;
const ICR_STARTUP: u32 = 0b110 << 8;
const ICR_SELF: u32 = 0b01 << 18;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Disabled,
    XApic,
    X2Apic,
}

static MODE: AtomicU8 = AtomicU8::new(0);
static MMIO: AtomicU64 = AtomicU64::new(0);

pub fn mode() -> Mode {
    match MODE.load(Ordering::Relaxed) {
        1 => Mode::XApic,
        2 => Mode::X2Apic,
        _ => Mode::Disabled,
    }
}

#[inline]
fn read(r: u32) -> u32 {
    match mode() {
        // SAFETY: x2APIC registers exist once x2APIC mode is enabled.
        Mode::X2Apic => unsafe { cpu::rdmsr(X2APIC_MSR_BASE + (r >> 4)) as u32 },
        // SAFETY: MMIO points at the mapped xAPIC page.
        Mode::XApic => unsafe { ((MMIO.load(Ordering::Relaxed) + u64::from(r)) as *const u32).read_volatile() },
        Mode::Disabled => 0,
    }
}

#[inline]
fn write(r: u32, v: u32) {
    match mode() {
        // SAFETY: as for `read`.
        Mode::X2Apic => unsafe { cpu::wrmsr(X2APIC_MSR_BASE + (r >> 4), u64::from(v)) },
        Mode::XApic => unsafe { ((MMIO.load(Ordering::Relaxed) + u64::from(r)) as *mut u32).write_volatile(v) },
        Mode::Disabled => {}
    }
}

/// Picks the APIC mode and enables the bootstrap processor's APIC.
pub fn init_bsp(lapic_phys: u64) -> Mode {
    let f = cpu::features();
    assert!(f.apic, "this CPU has no local APIC");
    if f.x2apic {
        MODE.store(2, Ordering::Relaxed);
    } else {
        let phys = if lapic_phys != 0 { lapic_phys } else { 0xFEE0_0000 };
        MMIO.store(vmm::map_mmio(phys, 0x1000, vmm::Cache::Uncached), Ordering::Relaxed);
        MODE.store(1, Ordering::Relaxed);
    }
    init_local();
    mode()
}

/// Enables and configures the current CPU's APIC (all LVTs masked).
pub fn init_local() {
    // SAFETY: IA32_APIC_BASE exists on every CPU with an APIC. x2APIC must
    // be entered from xAPIC mode, so the enable bits are set one at a time.
    unsafe {
        let base = cpu::rdmsr(MSR_APIC_BASE);
        if base & BASE_ENABLE == 0 {
            cpu::wrmsr(MSR_APIC_BASE, base | BASE_ENABLE);
        }
        if mode() == Mode::X2Apic && base & BASE_X2APIC == 0 {
            cpu::wrmsr(MSR_APIC_BASE, cpu::rdmsr(MSR_APIC_BASE) | BASE_ENABLE | BASE_X2APIC);
        }
    }
    // Software-enable first: while the APIC is software-disabled (as an AP's
    // is after INIT) writes that clear LVT mask bits are ignored.
    write(reg::SVR, 0x100 | u32::from(vectors::SPURIOUS));
    write(reg::TPR, 0);
    write(reg::LVT_LINT0, LVT_MASKED);
    write(reg::LVT_LINT1, LVT_MASKED);
    write(reg::LVT_TIMER, LVT_MASKED);
    write(reg::LVT_ERROR, u32::from(vectors::APIC_ERROR));
    write(reg::ESR, 0);
    write(reg::ESR, 0);
    eoi();
}

/// Orders earlier memory writes before an x2APIC WRMSR. Writes to the
/// x2APIC ICR are not serialising, so without this an IPI could reach
/// another CPU before the data it announces (Intel SDM 11.12.3).
#[inline]
fn x2apic_write_fence() {
    // SAFETY: fences have no side effects.
    unsafe { core::arch::asm!("mfence", "lfence", options(nostack, preserves_flags)) };
}

/// The current CPU's APIC ID.
pub fn id() -> u32 {
    match mode() {
        Mode::X2Apic => read(reg::ID),
        _ => read(reg::ID) >> 24,
    }
}

#[inline]
pub fn eoi() {
    write(reg::EOI, 0);
}

fn send_icr(dest: u32, low: u32) {
    let irq = cpu::interrupts_enabled();
    cpu::disable_interrupts();
    match mode() {
        Mode::X2Apic => {
            x2apic_write_fence();
            // SAFETY: x2APIC ICR is a single 64-bit MSR.
            unsafe { cpu::wrmsr(X2APIC_MSR_BASE + (reg::ICR_LOW >> 4), (u64::from(dest) << 32) | u64::from(low)) }
        }
        Mode::XApic => {
            write(reg::ICR_HIGH, dest << 24);
            write(reg::ICR_LOW, low);
            while read(reg::ICR_LOW) & ICR_DELIVERY_PENDING != 0 {
                core::hint::spin_loop();
            }
        }
        Mode::Disabled => {}
    }
    if irq {
        cpu::enable_interrupts();
    }
}

pub fn send_ipi(dest_apic: u32, vector: u8) {
    send_icr(dest_apic, ICR_FIXED | ICR_ASSERT | u32::from(vector));
}

pub fn send_self_ipi(vector: u8) {
    match mode() {
        Mode::X2Apic => {
            x2apic_write_fence();
            // SAFETY: x2APIC SELF IPI register.
            unsafe { cpu::wrmsr(X2APIC_SELF_IPI, u64::from(vector)) }
        }
        _ => send_icr(0, ICR_FIXED | ICR_ASSERT | ICR_SELF | u32::from(vector)),
    }
}

pub fn send_nmi(dest_apic: u32) {
    send_icr(dest_apic, ICR_NMI | ICR_ASSERT);
}

pub fn send_init(dest_apic: u32) {
    send_icr(dest_apic, ICR_INIT | ICR_ASSERT);
}

pub fn send_startup(dest_apic: u32, page: u8) {
    send_icr(dest_apic, ICR_STARTUP | ICR_ASSERT | u32::from(page));
}

pub fn set_timer_lvt(value: u32) {
    write(reg::LVT_TIMER, value);
}

pub fn set_timer_divide(code: u32) {
    write(reg::TIMER_DIVIDE, code);
}

pub fn set_timer_initial(count: u32) {
    write(reg::TIMER_INITIAL, count);
}

pub fn timer_current() -> u32 {
    read(reg::TIMER_CURRENT)
}
