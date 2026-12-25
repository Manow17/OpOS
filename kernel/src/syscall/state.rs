//! What a synchronisation object's state is, without waiting for it:
//! NtQueryEvent, NtQueryMutant, NtQuerySemaphore and NtQueryTimer; and
//! NtAllocateLocallyUniqueId.
//!
//! Measured on Windows (k32state.c): each has one class, whose size must be
//! exact; the handle must grant the right to query, 1 for all of them.

use super::{SysResult, arg, object_access};
use crate::arch::cpu::rdtsc;
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{copy_to_user, write};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::sched;
use crate::time::ticks_to_us;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};

const QUERY_STATE: u32 = 1;

/// The object of a query (handle, class, buffer*, length, out length*) whose
/// answer has `size` bytes.
fn asked(f: &InterruptFrame, p: &Arc<Process>, size: u32) -> Result<Object, NtStatus> {
    let (h, class, length) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 3)? as u32);
    if class != 0 {
        return Err(INVALID_INFO_CLASS);
    }
    if length != size {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let (o, access) = object_access(p, h)?;
    if matches!(o, Object::Event(_) | Object::Mutant(_) | Object::Semaphore(_) | Object::Timer(_)) && access & QUERY_STATE == 0 {
        return Err(ACCESS_DENIED);
    }
    Ok(o)
}

fn answer(f: &InterruptFrame, b: &[u8]) -> SysResult {
    let (buffer, out_length) = (arg(f, 2)?, arg(f, 4)?);
    copy_to_user(buffer, b)?;
    if out_length != 0 {
        write::<u32>(out_length, b.len() as u32)?;
    }
    Ok(SUCCESS)
}

/// Two 32-bit numbers, as most answers are.
fn pair(a: i32, b: i32) -> [u8; 8] {
    (u64::from(a as u32) | u64::from(b as u32) << 32).to_le_bytes()
}

/// EVENT_BASIC_INFORMATION: whether it resets itself, whether it is set.
pub fn event(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let Object::Event(e) = asked(f, p, 8)? else { return Err(OBJECT_TYPE_MISMATCH) };
    answer(f, &pair(i32::from(!e.manual), i32::from(e.is_set())))
}

/// MUTANT_BASIC_INFORMATION: 1 if free, less for each time it is owned;
/// whether the caller owns it; whether its owner ended.
pub fn mutant(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let Object::Mutant(m) = asked(f, p, 8)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let (mine, times, abandoned) = m.state_for(&sched::current());
    answer(f, &pair(1 - times, i32::from(mine) | i32::from(abandoned) << 8))
}

/// SEMAPHORE_BASIC_INFORMATION: the count and the most it can be.
pub fn semaphore(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let Object::Semaphore(s) = asked(f, p, 8)? else { return Err(OBJECT_TYPE_MISMATCH) };
    answer(f, &pair(s.count(), s.maximum))
}

/// TIMER_BASIC_INFORMATION: the time left in 100 ns and whether it is
/// signaled. A timer that is not set was due when the system started.
pub fn timer(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let Object::Timer(t) = asked(f, p, 16)? else { return Err(OBJECT_TYPE_MISMATCH) };
    let now = rdtsc();
    let left = match t.next_due().unwrap_or(0) {
        due if due >= now => ticks_to_us(due - now) as i64,
        due => -(ticks_to_us(now - due) as i64),
    };
    let mut b = [0; 16];
    b[..8].copy_from_slice(&(left * 10).to_le_bytes());
    b[8] = u8::from(t.is_signaled());
    answer(f, &b)
}

/// NtAllocateLocallyUniqueId(LUID*): a number nobody was given since the
/// system started. (Windows keeps those up to 999 for itself.)
pub fn allocate_luid(f: &InterruptFrame) -> SysResult {
    static NEXT: AtomicU64 = AtomicU64::new(0x1_0000);
    write::<u64>(arg(f, 0)?, NEXT.fetch_add(1, Ordering::Relaxed))?;
    Ok(SUCCESS)
}
