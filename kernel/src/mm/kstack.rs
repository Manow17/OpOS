//! Kernel stacks with guard pages.
//!
//! Each stack lives in its own 128 KiB slot of the kernel-stack region; the
//! top 64 KiB are mapped and the rest of the slot stays unmapped, so running
//! off the bottom of a stack faults instead of corrupting memory. Freed
//! stacks stay mapped and are reused, so freeing never needs a TLB shootdown.

use super::vmm::{self, PageSize};
use super::{PAGE_SIZE, pmm};
use crate::sync::SpinLock;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

pub const STACK_SIZE: u64 = 64 * 1024;
const SLOT_SIZE: u64 = 128 * 1024;
pub const REGION_BASE: u64 = 0xFFFF_E000_0000_0000;
const MAX_SLOTS: usize = 1 << 20;

static NEXT_SLOT: AtomicUsize = AtomicUsize::new(0);
static FREE: SpinLock<Vec<usize>> = SpinLock::new(Vec::new());
static LIVE: AtomicUsize = AtomicUsize::new(0);

pub struct KernelStack {
    slot: usize,
}

impl KernelStack {
    /// One past the highest usable byte (16-byte aligned).
    pub fn top(&self) -> u64 {
        REGION_BASE + (self.slot as u64 + 1) * SLOT_SIZE
    }

    /// Lowest mapped byte.
    pub fn bottom(&self) -> u64 {
        self.top() - STACK_SIZE
    }
}

impl Drop for KernelStack {
    fn drop(&mut self) {
        FREE.lock().push(self.slot);
        LIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

pub fn alloc() -> Option<KernelStack> {
    if let Some(slot) = FREE.lock().pop() {
        LIVE.fetch_add(1, Ordering::Relaxed);
        return Some(KernelStack { slot });
    }
    let slot = NEXT_SLOT.fetch_add(1, Ordering::Relaxed);
    if slot >= MAX_SLOTS {
        return None;
    }
    let stack = KernelStack { slot };
    let flags = vmm::flags::WRITABLE | vmm::flags::GLOBAL | vmm::nx();
    let mut v = stack.bottom();
    while v < stack.top() {
        let mapped = match pmm::alloc_frame_zeroed() {
            Some(f) => vmm::map(v, f, PageSize::Size4K, flags).is_ok() || {
                pmm::free_frame(f);
                false
            },
            None => false,
        };
        if !mapped {
            // Out of memory: give back what was mapped. The slot itself is
            // abandoned (address space is plentiful); it must not go on the
            // free list, whose slots are fully mapped.
            let mut u = stack.bottom();
            while u < v {
                if let Ok(f) = vmm::unmap(u) {
                    pmm::free_frame(f);
                }
                u += PAGE_SIZE;
            }
            core::mem::forget(stack);
            return None;
        }
        v += PAGE_SIZE;
    }
    LIVE.fetch_add(1, Ordering::Relaxed);
    Some(stack)
}

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    /// Stacks currently owned by threads or CPUs.
    pub live: usize,
    /// Slots ever mapped (live + cached for reuse).
    pub slots: usize,
}

pub fn stats() -> Stats {
    Stats { live: LIVE.load(Ordering::Relaxed), slots: NEXT_SLOT.load(Ordering::Relaxed) }
}
