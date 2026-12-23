//! Time keeping based on the TSC, calibrated against the legacy PIT.

use crate::arch::cpu::rdtsc;
use crate::arch::port::{inb, outb};
use core::sync::atomic::{AtomicU64, Ordering};

static TSC_HZ: AtomicU64 = AtomicU64::new(0);
/// floor(2^64 * 1000 / TSC_HZ): milliseconds per tick as a 0.64 fixed-point
/// number, for [`ticks_to_ms_fast`].
static MS_PER_TICK: AtomicU64 = AtomicU64::new(0);

const PIT_HZ: u64 = 1_193_182;
const WINDOW_MS: u64 = 10;

/// Calibrates the TSC; returns its frequency in Hz.
pub fn init() -> u64 {
    let hz = calibrate_with_pit();
    TSC_HZ.store(hz, Ordering::Relaxed);
    MS_PER_TICK.store(((1u128 << 64) * 1000 / u128::from(hz.max(1001))) as u64, Ordering::Relaxed);
    hz
}

/// What one 10 ms window measured: the ticks it took, at least and at most.
/// It began while its count was written and ended between two reads, and a
/// virtual machine's host may hold up any of these for long.
#[derive(Clone, Copy, Debug)]
pub struct Window {
    pub least: u64,
    pub most: u64,
}

/// Windows measured at least and at most.
const WINDOWS: core::ops::RangeInclusive<usize> = 3..=12;

/// The ticks of a window, from as many as it takes to know them to a
/// thousandth. Each only narrows what is known, so the one that was held up
/// least decides, whichever and however many the others are.
pub fn window_ticks(mut measure: impl FnMut() -> Window) -> u64 {
    let (mut least, mut most) = (0, u64::MAX);
    for n in 1..=*WINDOWS.end() {
        let w = measure();
        least = least.max(w.least);
        most = most.min(w.most);
        if n >= *WINDOWS.start() && most.saturating_sub(least) <= least / 1000 {
            break;
        }
    }
    // The other way round by the PIT's own microsecond at times.
    least.midpoint(most)
}

/// The TSC's frequency, from PIT channel 2 one-shots.
pub fn calibrate_with_pit() -> u64 {
    // SAFETY: PIT channel 2 and the port-0x61 gate are standard PC hardware.
    let saved = unsafe { inb(0x61) };
    // SAFETY: as above: gate on, speaker off.
    unsafe { outb(0x61, (saved & !0x02) | 0x01) };
    let ticks = window_ticks(pit_window);
    // SAFETY: as above.
    unsafe { outb(0x61, saved) };
    (ticks * 1000 / WINDOW_MS).max(1)
}

fn pit_window() -> Window {
    let count = (PIT_HZ * WINDOW_MS / 1000) as u16;
    // SAFETY: as in `calibrate_with_pit`, which opened the gate.
    unsafe {
        outb(0x43, 0b1011_0000); // channel 2, lo/hi byte, mode 0, binary
        outb(0x42, count as u8);
        let before = rdtsc();
        outb(0x42, (count >> 8) as u8);
        let after = rdtsc();
        let mut low = after;
        let mut spins = 0u64;
        // OUT2 (bit 5 of port 0x61) goes high when the count expires: after
        // the last read that found it low began.
        loop {
            let asked = rdtsc();
            if inb(0x61) & 0x20 != 0 || spins > 50_000_000 {
                return Window { least: low - after, most: rdtsc() - before };
            }
            low = asked;
            spins += 1;
        }
    }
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

/// [`ticks_to_ms`] by one multiplication instead of a 128-bit division
/// (which costs about 80 ns under emulation): at most 1 ms less, never
/// more.
pub fn ticks_to_ms_fast(ticks: u64) -> u64 {
    ((u128::from(ticks) * u128::from(MS_PER_TICK.load(Ordering::Relaxed))) >> 64) as u64
}

/// Now, as programs compute it from QueryPerformanceCounter: the TSC in
/// units of 100 ns.
pub fn now_100ns() -> u64 {
    (u128::from(rdtsc()) * 10_000_000 / u128::from(tsc_hz().max(1))) as u64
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

// ---------------------------------------------------------- wall clock ----

/// FILETIME (100 ns since 1601, UTC) at TSC 0, from the CMOS clock.
static BOOT_FILETIME: AtomicU64 = AtomicU64::new(0);

fn cmos(reg: u8) -> u8 {
    // SAFETY: the CMOS index/data ports; NMI stays enabled (bit 7 clear).
    unsafe {
        outb(0x70, reg & 0x7F);
        inb(0x71)
    }
}

/// Reads the real-time clock (assumed to run in UTC, as QEMU's does).
/// Returns (year, month, day, hour, minute, second).
fn read_rtc() -> Option<(i64, u32, u32, u32, u32, u32)> {
    let snapshot = || {
        let deadline = rdtsc().saturating_add(us_to_ticks(10_000));
        while cmos(0x0A) & 0x80 != 0 {
            if rdtsc() > deadline {
                break;
            }
        }
        [cmos(0x00), cmos(0x02), cmos(0x04), cmos(0x07), cmos(0x08), cmos(0x09), cmos(0x32)]
    };
    // Read until two snapshots agree (an update may happen in between).
    let mut a = snapshot();
    for _ in 0..5 {
        let b = snapshot();
        if a == b {
            break;
        }
        a = b;
    }
    let status_b = cmos(0x0B);
    let bcd = status_b & 0x04 == 0;
    let conv = |v: u8| if bcd { u32::from((v >> 4) * 10 + (v & 0xF)) } else { u32::from(v) };
    let pm = a[2] & 0x80 != 0;
    let mut hour = conv(a[2] & 0x7F);
    if status_b & 0x02 == 0 {
        hour = hour % 12 + if pm { 12 } else { 0 };
    }
    let century = match conv(a[6]) {
        19..=21 => conv(a[6]),
        _ => 20,
    };
    let year = i64::from(century * 100 + conv(a[5]));
    let (month, day) = (conv(a[4]), conv(a[3]));
    let (min, sec) = (conv(a[1]), conv(a[0]));
    let valid = (1..=12).contains(&month) && (1..=31).contains(&day) && hour < 24 && min < 60 && sec < 61;
    valid.then_some((year, month, day, hour, min, sec))
}

/// Captures the wall-clock time. Call once after [`init`].
pub fn init_wall_clock() -> Option<(i64, u32, u32, u32, u32, u32)> {
    let t = read_rtc()?;
    let ft = opos_storage::time::filetime(t.0, t.1, t.2, t.3, t.4, t.5);
    let elapsed = ticks_to_ns(rdtsc()) / 100;
    BOOT_FILETIME.store(ft.saturating_sub(elapsed), Ordering::Relaxed);
    Some(t)
}

/// When the system started (a UTC FILETIME).
pub fn boot_filetime() -> u64 {
    BOOT_FILETIME.load(Ordering::Relaxed)
}

/// The current time as a FILETIME.
pub fn now_filetime() -> u64 {
    BOOT_FILETIME.load(Ordering::Relaxed) + ticks_to_ns(rdtsc()) / 100
}
