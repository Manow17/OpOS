//! Random bytes for `rand_s` and `RtlGenRandom`: the processor's generator
//! (RDRAND) when it has one, else a xorshift generator seeded from the time
//! stamp counter and an address (not secure).

use core::sync::atomic::{AtomicU64, Ordering};

/// RDRAND's 64 bits, if the processor has it and it gives them.
fn hardware() -> Option<u64> {
    // SAFETY: CPUID leaf 1 exists on every x86-64 processor.
    if core::arch::x86_64::__cpuid(1).ecx & (1 << 30) == 0 {
        return None;
    }
    for _ in 0..10 {
        let (v, ok): (u64, u8);
        // SAFETY: RDRAND is there (CPUID.1:ECX.30).
        unsafe { core::arch::asm!("rdrand {v}", "setc {ok}", v = out(reg) v, ok = out(reg_byte) ok, options(nomem, nostack)) };
        if ok != 0 {
            return Some(v);
        }
    }
    None
}

fn software() -> u64 {
    static STATE: AtomicU64 = AtomicU64::new(0);
    let here = 0u8;
    // SAFETY: reading the time stamp counter.
    let mut x = STATE.load(Ordering::Relaxed) ^ unsafe { core::arch::x86_64::_rdtsc() } ^ (&here as *const u8 as u64).rotate_left(32) ^ 0x9E37_79B9_7F4A_7C15;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    STATE.store(x, Ordering::Relaxed);
    x.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// 64 random bits.
pub fn next_u64() -> u64 {
    hardware().unwrap_or_else(software)
}

/// Fills `buf` with random bytes.
pub fn fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(8) {
        let bytes = next_u64().to_le_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_every_byte_differently_each_time() {
        let (mut a, mut b) = ([0u8; 37], [0u8; 37]);
        fill(&mut a);
        fill(&mut b);
        assert_ne!(a, b);
        assert!(a.iter().any(|&x| x != 0));
        assert_ne!(next_u64(), next_u64());
    }

    #[test]
    fn the_software_generator_moves() {
        assert_ne!(software(), software());
    }
}
