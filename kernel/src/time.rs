//! Time keeping based on the TSC, calibrated against the legacy PIT.

use crate::arch::cpu::rdtsc;
use crate::arch::port::{inb, outb};
use core::sync::atomic::{AtomicU64, Ordering};

static TSC_HZ: AtomicU64 = AtomicU64::new(0);

const PIT_HZ: u64 = 1_193_182;
const WINDOW_MS: u64 = 10;

/// Calibrates the TSC; returns its frequency in Hz.
pub fn init() -> u64 {
    let hz = calibrate_with_pit();
    TSC_HZ.store(hz, Ordering::Relaxed);
    hz
}

/// Counts TSC ticks across three 10 ms PIT channel-2 one-shots and keeps
/// the median.
fn calibrate_with_pit() -> u64 {
    let count = (PIT_HZ * WINDOW_MS / 1000) as u16;
    let mut samples = [0u64; 3];
    // SAFETY: PIT channel 2 and the port-0x61 gate are standard PC hardware.
    unsafe {
        let saved = inb(0x61);
        outb(0x61, (saved & !0x02) | 0x01); // gate on, speaker off
        for s in samples.iter_mut() {
            outb(0x43, 0b1011_0000); // channel 2, lo/hi byte, mode 0, binary
            outb(0x42, count as u8);
            outb(0x42, (count >> 8) as u8);
            let start = rdtsc();
            let mut spins = 0u64;
            // OUT2 (bit 5 of port 0x61) goes high when the count expires.
            while inb(0x61) & 0x20 == 0 {
                spins += 1;
                if spins > 50_000_000 {
                    break;
                }
            }
            *s = rdtsc() - start;
        }
        outb(0x61, saved);
    }
    samples.sort_unstable();
    (samples[1] * 1000 / WINDOW_MS).max(1)
}

pub fn tsc_hz() -> u64 {
    TSC_HZ.load(Ordering::Relaxed)
}

pub fn ticks_to_us(ticks: u64) -> u64 {
    let hz = tsc_hz().max(1);
    (u128::from(ticks) * 1_000_000 / u128::from(hz)) as u64
}

pub fn ticks_to_ns(ticks: u64) -> u64 {
    let hz = tsc_hz().max(1);
    (u128::from(ticks) * 1_000_000_000 / u128::from(hz)) as u64
}

/// Microseconds to TSC ticks, saturating instead of overflowing.
pub fn us_to_ticks(us: u64) -> u64 {
    (u128::from(us) * u128::from(tsc_hz()) / 1_000_000).min(u128::from(u64::MAX)) as u64
}

pub fn ticks_to_ms(ticks: u64) -> u64 {
    ticks_to_us(ticks) / 1000
}

/// Microseconds since the TSC was last reset (normally power-on).
pub fn now_us() -> u64 {
    ticks_to_us(rdtsc())
}

pub fn busy_wait_us(us: u64) {
    let end = rdtsc() + us * tsc_hz() / 1_000_000;
    while rdtsc() < end {
        core::hint::spin_loop();
    }
}
