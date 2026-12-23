//! Per-CPU one-shot timer on the local APIC.
//!
//! Prefers TSC-deadline mode (the deadline is an absolute TSC value, so no
//! calibration or drift). Falls back to the APIC's own one-shot counter,
//! calibrated against the TSC, if the CPU lacks TSC-deadline mode or it does
//! not fire.

use crate::arch::{apic, cpu, vectors};
use crate::{percpu, sched, time};
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    TscDeadline,
    OneShot,
}

static MODE: AtomicU8 = AtomicU8::new(0);
static LAPIC_HZ: AtomicU64 = AtomicU64::new(0);
static FIRED: AtomicU64 = AtomicU64::new(0);

pub fn mode() -> Mode {
    if MODE.load(Ordering::Relaxed) == 1 { Mode::TscDeadline } else { Mode::OneShot }
}

/// Frequency of the APIC timer input after the /16 divider (one-shot mode).
pub fn lapic_hz() -> u64 {
    LAPIC_HZ.load(Ordering::Relaxed)
}

fn mfence() {
    // Required between switching the LVT to TSC-deadline mode and writing
    // the deadline MSR (Intel SDM 10.5.4.1).
    // SAFETY: a fence has no side effects.
    unsafe { core::arch::asm!("mfence", options(nostack, preserves_flags)) };
}

/// Chooses the timer mode on the boot CPU. Interrupts must be off; they are
/// briefly enabled to check that the timer really fires.
pub fn init_bsp() -> Mode {
    let deadline = cpu::features().tsc_deadline && probe_tsc_deadline();
    if !deadline {
        calibrate_oneshot();
    }
    MODE.store(if deadline { 1 } else { 2 }, Ordering::Relaxed);
    init_local();
    mode()
}

fn probe_tsc_deadline() -> bool {
    apic::set_timer_lvt(u32::from(vectors::TIMER) | apic::TIMER_MODE_TSC_DEADLINE);
    mfence();
    let before = FIRED.load(Ordering::Relaxed);
    // SAFETY: TSC-deadline support was checked via CPUID.
    unsafe { cpu::wrmsr(apic::MSR_TSC_DEADLINE, cpu::rdtsc() + time::tsc_hz() / 1000) };
    cpu::enable_interrupts();
    time::busy_wait_us(20_000);
    cpu::disable_interrupts();
    let fired = FIRED.load(Ordering::Relaxed) > before;
    // SAFETY: as above; 0 disarms.
    unsafe { cpu::wrmsr(apic::MSR_TSC_DEADLINE, 0) };
    apic::set_timer_lvt(apic::LVT_MASKED);
    fired
}

fn calibrate_oneshot() {
    apic::set_timer_divide(0b0011); // divide by 16
    apic::set_timer_lvt(apic::LVT_MASKED | u32::from(vectors::TIMER));
    // Against the ticks that really passed: a virtual machine's host may
    // hold up any of this. Again if it did so where that cannot be told.
    for _ in 0..10 {
        let before = cpu::rdtsc();
        apic::set_timer_initial(u32::MAX);
        let started = cpu::rdtsc();
        time::busy_wait_us(10_000);
        let ended = cpu::rdtsc();
        let elapsed = u32::MAX - apic::timer_current();
        let (least, most) = (ended - started, cpu::rdtsc() - before);
        let hz = u128::from(elapsed) * u128::from(time::tsc_hz()) / u128::from(least.midpoint(most).max(1));
        LAPIC_HZ.store(hz as u64, Ordering::Relaxed);
        if most - least <= least / 1000 {
            break;
        }
    }
    apic::set_timer_initial(0);
}

/// Configures the current CPU's timer (disarmed).
pub fn init_local() {
    match mode() {
        Mode::TscDeadline => {
            apic::set_timer_lvt(u32::from(vectors::TIMER) | apic::TIMER_MODE_TSC_DEADLINE);
            mfence();
        }
        Mode::OneShot => {
            apic::set_timer_divide(0b0011);
            apic::set_timer_initial(0);
            apic::set_timer_lvt(u32::from(vectors::TIMER));
        }
    }
}

/// Fires the timer interrupt at TSC value `deadline` (immediately if past).
pub fn arm(deadline: u64) {
    match mode() {
        // SAFETY: the deadline MSR exists in this mode.
        Mode::TscDeadline => unsafe { cpu::wrmsr(apic::MSR_TSC_DEADLINE, deadline.max(1)) },
        Mode::OneShot => {
            let delta = deadline.saturating_sub(cpu::rdtsc());
            // Rounded up: an interrupt before the deadline would find
            // nothing due and only arm the timer again.
            let ticks = (u128::from(delta) * u128::from(lapic_hz()))
                .div_ceil(u128::from(time::tsc_hz().max(1)))
                .clamp(1, u128::from(u32::MAX));
            apic::set_timer_initial(ticks as u32);
        }
    }
}

pub fn disarm() {
    match mode() {
        // SAFETY: as above.
        Mode::TscDeadline => unsafe { cpu::wrmsr(apic::MSR_TSC_DEADLINE, 0) },
        Mode::OneShot => apic::set_timer_initial(0),
    }
}

pub(crate) fn on_interrupt() {
    FIRED.fetch_add(1, Ordering::Relaxed);
    if percpu::ready() {
        percpu::this().stats.timer_interrupts.fetch_add(1, Ordering::Relaxed);
        sched::on_timer();
    }
}
