//! The kernel's random numbers: an entropy pool fed by RDSEED, RDRAND and
//! TSC jitter seeds a fast-key-erasure ChaCha20 generator
//! ([`opos_crypto::rng`]). Everything that an attacker must not guess
//! comes from here: the network's sequence numbers, ports and transaction
//! ids, GUIDs, and `RtlGenRandom` (through `OpGenRandom`).
//!
//! The generator reseeds itself after every [`RESEED_BYTES`] of output
//! with fresh hardware bits (where the processor has them) and the TSC.

use crate::arch::cpu;
use crate::sync::SpinLock;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_crypto::rng::{Generator, Pool};

/// Output after which the generator mixes in new entropy.
pub const RESEED_BYTES: u64 = 1 << 20;
/// TSC samples taken at boot.
const JITTER_SAMPLES: usize = 4096;

static GENERATOR: SpinLock<Generator> = SpinLock::new(Generator::unseeded());
static RESEEDS: AtomicU64 = AtomicU64::new(0);
static OUTPUT: AtomicU64 = AtomicU64::new(0);

/// Where the seed came from.
#[derive(Clone, Copy, Default, Debug)]
pub struct Sources {
    pub rdseed_bytes: usize,
    pub rdrand_bytes: usize,
    pub jitter_samples: usize,
}

fn has_rdrand() -> bool {
    cpu::cpuid(1, 0).ecx & (1 << 30) != 0
}

fn has_rdseed() -> bool {
    cpu::cpuid(0, 0).eax >= 7 && cpu::cpuid(7, 0).ebx & (1 << 18) != 0
}

/// One RDSEED, retried a few times (it may run dry for a moment).
fn rdseed() -> Option<u64> {
    for _ in 0..32 {
        let (v, ok): (u64, u8);
        // SAFETY: RDSEED is supported (CPUID.7.0:EBX.18).
        unsafe { core::arch::asm!("rdseed {v}", "setc {ok}", v = out(reg) v, ok = out(reg_byte) ok, options(nomem, nostack)) };
        if ok != 0 {
            return Some(v);
        }
        core::hint::spin_loop();
    }
    None
}

/// One RDRAND, retried as Intel's guidance says (ten times).
fn rdrand() -> Option<u64> {
    for _ in 0..10 {
        let (v, ok): (u64, u8);
        // SAFETY: RDRAND is supported (CPUID.1:ECX.30).
        unsafe { core::arch::asm!("rdrand {v}", "setc {ok}", v = out(reg) v, ok = out(reg_byte) ok, options(nomem, nostack)) };
        if ok != 0 {
            return Some(v);
        }
    }
    None
}

/// Up to `words` 64-bit values from the processor's generators into `pool`;
/// returns (RDSEED bytes, RDRAND bytes).
fn hardware(pool: &mut Pool, words: usize) -> (usize, usize) {
    let (mut seed, mut rand) = (0, 0);
    if has_rdseed() {
        for _ in 0..words {
            if let Some(v) = rdseed() {
                pool.absorb(&v.to_le_bytes());
                seed += 8;
            }
        }
    }
    if has_rdrand() {
        for _ in 0..words {
            if let Some(v) = rdrand() {
                pool.absorb(&v.to_le_bytes());
                rand += 8;
            }
        }
    }
    (seed, rand)
}

/// TSC jitter: the time of a small piece of work whose length depends on
/// the last measurement, `samples` times. Every delta is absorbed whole;
/// the pool does not need to know how much of it is unpredictable.
fn jitter(pool: &mut Pool, samples: usize) {
    let mut scratch = [0u64; 64];
    let mut last = cpu::rdtsc();
    let mut batch = [0u8; 256];
    let mut used = 0;
    for i in 0..samples {
        let rounds = 8 + (last & 15) as usize;
        for r in 0..rounds {
            let j = (last as usize).wrapping_add(r * 7) % scratch.len();
            scratch[j] = scratch[j].rotate_left(9) ^ last ^ i as u64;
        }
        let now = cpu::rdtsc();
        let delta = now.wrapping_sub(last) ^ scratch[i % scratch.len()].rotate_left(32);
        last = now;
        batch[used..used + 8].copy_from_slice(&delta.to_le_bytes());
        used += 8;
        if used == batch.len() {
            pool.absorb(&batch);
            used = 0;
        }
    }
    pool.absorb(&batch[..used]);
}

/// Seeds the generator. Called once at boot, before anything asks for
/// random numbers.
pub fn init() -> Sources {
    let mut pool = Pool::new();
    let (rdseed_bytes, rdrand_bytes) = hardware(&mut pool, 8);
    jitter(&mut pool, JITTER_SAMPLES);
    pool.absorb(&crate::time::now_filetime().to_le_bytes());
    let seed = pool.extract();
    GENERATOR.lock().reseed(&seed);
    Sources { rdseed_bytes, rdrand_bytes, jitter_samples: JITTER_SAMPLES }
}

fn reseed(g: &mut Generator) {
    let mut pool = Pool::new();
    hardware(&mut pool, 4);
    jitter(&mut pool, 64);
    g.reseed(&pool.extract());
    RESEEDS.fetch_add(1, Ordering::Relaxed);
}

/// Fills `buf` with random bytes (any context: the lock is a spin lock
/// held for at most 256 bytes at a time).
pub fn fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(256) {
        let mut g = GENERATOR.lock();
        if g.since_seed() >= RESEED_BYTES {
            reseed(&mut g);
        }
        g.fill(chunk);
    }
    OUTPUT.fetch_add(buf.len() as u64, Ordering::Relaxed);
}

pub fn u64() -> u64 {
    let mut b = [0u8; 8];
    fill(&mut b);
    u64::from_le_bytes(b)
}

/// (bytes handed out, reseeds since boot).
pub fn stats() -> (u64, u64) {
    (OUTPUT.load(Ordering::Relaxed), RESEEDS.load(Ordering::Relaxed))
}
