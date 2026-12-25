//! Per-thread FPU/SSE/AVX state for user threads.
//!
//! The kernel itself is compiled without SSE and never touches these
//! registers, so state only has to be switched between user threads. It is
//! saved eagerly on every switch away from a user thread (XSAVE when the CPU
//! has it, FXSAVE otherwise) and restored when a user thread is switched in.

use super::cpu;
use crate::sync::RacyCell;
use alloc::alloc::{Layout, alloc_zeroed, dealloc};
use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering};

static AREA_SIZE: AtomicUsize = AtomicUsize::new(512);
static TEMPLATE: RacyCell<Option<FpuState>> = RacyCell::new(None);
/// Loaded by the AMD pointer-leak workaround in `restore`.
static ZERO: u32 = 0;

/// A 64-byte aligned XSAVE/FXSAVE area.
pub struct FpuState {
    area: *mut u8,
    size: usize,
}

// SAFETY: the area is owned by one thread and only touched by the CPU
// switching that thread.
unsafe impl Send for FpuState {}
unsafe impl Sync for FpuState {}

impl FpuState {
    fn alloc(size: usize) -> Option<Self> {
        // SAFETY: non-zero size, power-of-two alignment.
        let area = unsafe { alloc_zeroed(Layout::from_size_align(size, 64).unwrap()) };
        (!area.is_null()).then_some(Self { area, size })
    }

    /// A fresh state: every register zero, x87 initialised, all exceptions
    /// masked (MXCSR 0x1F80). None if out of memory.
    pub fn new() -> Option<Self> {
        let s = Self::alloc(AREA_SIZE.load(Ordering::Relaxed))?;
        // SAFETY: the template is written once during boot.
        if let Some(t) = unsafe { (*TEMPLATE.get()).as_ref() } {
            // SAFETY: both areas are `size` bytes.
            unsafe { core::ptr::copy_nonoverlapping(t.area, s.area, s.size) };
        }
        Some(s)
    }

    /// Saves the current CPU's FPU registers into this area.
    ///
    /// # Safety
    /// Interrupts must be disabled; the area must belong to the running thread.
    pub unsafe fn save(&self) {
        unsafe {
            if cpu::features().xsave {
                asm!("xsave64 [{}]", in(reg) self.area, in("eax") u32::MAX, in("edx") u32::MAX, options(nostack, preserves_flags));
            } else {
                asm!("fxsave64 [{}]", in(reg) self.area, options(nostack, preserves_flags));
            }
        }
    }

    /// The x87 and SSE part as it was last saved (the FXSAVE layout). Of a
    /// thread that runs meanwhile the bytes may be torn.
    pub fn legacy(&self) -> [u8; 512] {
        // SAFETY: the area has at least 512 bytes and lives as long as self.
        unsafe { (self.area as *const [u8; 512]).read_volatile() }
    }

    /// Loads this area into the current CPU's FPU registers.
    ///
    /// # Safety
    /// Interrupts must be disabled; the area must hold a valid saved state.
    pub unsafe fn restore(&self) {
        unsafe {
            if cpu::features().fxsave_leak {
                // Overwrite FIP/FDP/FOP with harmless values first: the
                // restore below keeps the previous thread's ones on these
                // CPUs unless an x87 exception is pending.
                asm!("fnclex", "emms", "fild dword ptr [{}]", in(reg) &raw const ZERO, options(nostack, preserves_flags));
            }
            if cpu::features().xsave {
                asm!("xrstor64 [{}]", in(reg) self.area, in("eax") u32::MAX, in("edx") u32::MAX, options(nostack, preserves_flags));
            } else {
                asm!("fxrstor64 [{}]", in(reg) self.area, options(nostack, preserves_flags));
            }
        }
    }
}

impl Drop for FpuState {
    fn drop(&mut self) {
        // SAFETY: allocated in `alloc` with the same layout.
        unsafe { dealloc(self.area, Layout::from_size_align(self.size, 64).unwrap()) };
    }
}

/// Sizes the save area and builds the initial state. Call once on the BSP
/// after `cpu::enable_protection_features` (which sets XCR0).
///
/// The template is written by hand rather than captured from the CPU, whose
/// XMM/YMM registers still hold whatever the firmware left there. It is the
/// legacy area with FCW = 0x037F and MXCSR = 0x1F80 and everything else zero;
/// with XSAVE, XSTATE_BV = 0 also puts every component in its init state, so
/// a new thread starts with all vector registers cleared.
pub fn init() {
    let size = if cpu::features().xsave {
        // EBX: size needed for the features currently enabled in XCR0.
        (cpu::cpuid(0xD, 0).ebx as usize).max(576)
    } else {
        512
    };
    let size = size.next_multiple_of(64);
    AREA_SIZE.store(size, Ordering::Relaxed);
    let t = FpuState::alloc(size).expect("out of memory for the FPU template");
    write_initial_state(&t);
    // SAFETY: single-threaded boot.
    unsafe { *TEMPLATE.get() = Some(t) };
}

/// Fills a zeroed area with the initial state.
fn write_initial_state(t: &FpuState) {
    // SAFETY: the area is at least 512 bytes and zeroed.
    unsafe {
        (t.area as *mut u16).write(0x037F); // FCW
        (t.area.add(24) as *mut u32).write(0x1F80); // MXCSR
    }
}

/// Self-test: builds an initial state while this CPU's vector registers
/// hold garbage, and checks that none of it gets in.
pub fn check_initial_state() -> Result<(), &'static str> {
    let t = FpuState::alloc(AREA_SIZE.load(Ordering::Relaxed)).ok_or("out of memory")?;
    // SAFETY: the kernel never uses the vector registers itself, and every
    // user thread loads its own state before it runs.
    unsafe { asm!("pcmpeqd xmm0, xmm0", "pcmpeqd xmm9, xmm9", "pcmpeqd xmm15, xmm15", options(nomem, nostack, preserves_flags)) };
    write_initial_state(&t);
    // SAFETY: reading the area we own.
    let bytes = unsafe { core::slice::from_raw_parts(t.area, t.size) };
    if bytes[160..416].iter().any(|&b| b != 0) {
        return Err("the initial state carries XMM register contents");
    }
    if t.size > 520 && bytes[512..520].iter().any(|&b| b != 0) {
        return Err("the initial state marks XSAVE components as in use");
    }
    if u16::from_le_bytes([bytes[0], bytes[1]]) != 0x037F || u32::from_le_bytes(bytes[24..28].try_into().unwrap()) != 0x1F80 {
        return Err("wrong FCW or MXCSR in the initial state");
    }
    Ok(())
}

pub fn area_size() -> usize {
    AREA_SIZE.load(Ordering::Relaxed)
}
