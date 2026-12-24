//! Interrupt vectors for devices (MSI and MSI-X).
//!
//! A driver asks for a vector with [`allocate`] and gets a handler slot:
//! the interrupt dispatcher calls `handler(context)` for that vector and
//! sends the EOI afterwards. Interrupts go to the boot CPU, or to the one
//! the driver chose with [`allocate_on`] (without interrupt remapping, only
//! APIC IDs up to 254 can be the target of an MSI).

use crate::arch::apic;
use crate::percpu;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

/// Vectors handed out to devices. 0x30-0x4F are the kernel's own (timer,
/// IPIs, legacy devices); 0xF0 and above are reserved for APIC events.
const FIRST: u8 = 0x50;
const LAST: u8 = 0xEF;

static NEXT: AtomicU8 = AtomicU8::new(FIRST);
static HANDLERS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
static CONTEXTS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];
static COUNTS: [AtomicUsize; 256] = [const { AtomicUsize::new(0) }; 256];

/// Where an MSI or MSI-X message must be written to raise `vector`.
#[derive(Clone, Copy, Debug)]
pub struct Message {
    pub vector: u8,
    pub address: u64,
    pub data: u32,
}

/// Allocates a vector that calls `handler(context)` on the boot CPU. Returns
/// None when all device vectors are taken.
pub fn allocate(handler: fn(usize), context: usize) -> Option<Message> {
    let dest = percpu::get(0).map_or_else(apic::id, |c| c.apic_id);
    allocate_for(dest, handler, context)
}

/// The same with the interrupt sent to processor `cpu` (its index). None
/// also if there is no such processor online, or no message can reach it.
pub fn allocate_on(cpu: usize, handler: fn(usize), context: usize) -> Option<Message> {
    let dest = percpu::online().find(|c| c.index == cpu)?.apic_id;
    allocate_for(dest, handler, context)
}

fn allocate_for(dest: u32, handler: fn(usize), context: usize) -> Option<Message> {
    if dest > 254 {
        return None;
    }
    let vector = NEXT.try_update(Ordering::AcqRel, Ordering::Acquire, |v| (v <= LAST).then(|| v + 1)).ok()?;
    CONTEXTS[usize::from(vector)].store(context, Ordering::Relaxed);
    HANDLERS[usize::from(vector)].store(handler as usize, Ordering::Release);
    Some(Message { vector, address: 0xFEE0_0000 | (u64::from(dest) << 12), data: u32::from(vector) })
}

/// Runs the handler registered for `vector`. Returns false if there is none.
pub fn dispatch(vector: u8) -> bool {
    let h = HANDLERS[usize::from(vector)].load(Ordering::Acquire);
    if h == 0 {
        return false;
    }
    COUNTS[usize::from(vector)].fetch_add(1, Ordering::Relaxed);
    // SAFETY: only `allocate` stores into HANDLERS, always a `fn(usize)`.
    let f: fn(usize) = unsafe { core::mem::transmute(h) };
    f(CONTEXTS[usize::from(vector)].load(Ordering::Relaxed));
    true
}

/// Interrupts taken on `vector` so far.
pub fn count(vector: u8) -> usize {
    COUNTS[usize::from(vector)].load(Ordering::Relaxed)
}
