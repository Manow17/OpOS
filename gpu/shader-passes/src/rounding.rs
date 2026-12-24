//! How this thread rounds, and whether it flushes denormals: pipelines are
//! made on the program's threads, and it may have set both.

use core::arch::asm;

/// To the nearest, denormals kept, no exceptions.
const PLAIN: u32 = 0x1F80;

/// While it lives, the thread rounds as Rust expects it to.
pub struct Plain {
    before: u32,
}

impl Plain {
    pub fn new() -> Plain {
        let mut before = 0u32;
        // SAFETY: the control word goes to a word of ours, and the new one
        // masks all exceptions.
        unsafe { asm!("stmxcsr [{}]", "ldmxcsr [{}]", in(reg) &mut before, in(reg) &PLAIN, options(nostack)) };
        Plain { before }
    }
}

impl Drop for Plain {
    fn drop(&mut self) {
        // SAFETY: the word this thread had.
        unsafe { asm!("ldmxcsr [{}]", in(reg) &self.before, options(nostack)) };
    }
}
