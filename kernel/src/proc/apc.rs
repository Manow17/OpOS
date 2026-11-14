//! User-mode asynchronous procedure calls (APCs).
//!
//! A thread can queue an APC (a routine and three arguments) to any thread
//! of its own process (NtQueueApcThread). The APC runs in that thread, in
//! user mode, the next time the thread waits alertably (an alertable
//! NtWaitForSingleObject, NtWaitForMultipleObjects,
//! NtSignalAndWaitForSingleObject or NtDelayExecution) or calls
//! NtTestAlert. As on Windows:
//!
//! * an alertable wait whose objects are signaled is satisfied, and the
//!   APCs stay queued; one that would have to block (or has blocked) with
//!   APCs queued returns STATUS_USER_APC instead, before its timeout is
//!   even looked at;
//! * on the way back to user mode from that wait the kernel writes the
//!   thread's registers (a CONTEXT, RAX = the wait's status) and a machine
//!   frame below its stack pointer and continues it at
//!   `ntdll!KiUserApcDispatcher`, with the first APC in the CONTEXT's home
//!   area (`opos_winabi::apc`). The dispatcher calls
//!   `routine(argument 1, argument 2, argument 3, context)` and then
//!   `NtContinue(context, TRUE)`; the TRUE ("test alert") delivers the next
//!   queued APC the same way, so all of them run, in the order they were
//!   queued, and then the thread returns from its wait;
//! * APCs still queued when a thread ends never run.

use super::except;
use crate::arch::idt::InterruptFrame;
use crate::ntstatus::*;
use crate::sched::{self, Thread};
use alloc::sync::Arc;
use core::sync::atomic::{Ordering, fence};
use opos_winabi::{apc as A, context as C};

/// A queued APC.
#[derive(Clone, Copy)]
pub struct Apc {
    pub routine: u64,
    pub arguments: [u64; 3],
    /// The waitable timer that queued it (its address), or 0. A timer has
    /// at most one APC queued at a time, and setting or cancelling the
    /// timer takes it back out of the queue, as on Windows.
    pub timer: usize,
}

/// Most APCs that may wait in one thread's queue.
pub const MAX_QUEUED: usize = 1 << 16;

/// Queues `apc` to user thread `t`, and ends its wait if it waits
/// alertably. Fails for a thread that is ending (STATUS_UNSUCCESSFUL, as
/// on Windows). A timer's APC is not queued again while one is waiting.
pub fn queue(t: &Arc<Thread>, apc: Apc) -> Result<(), NtStatus> {
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    if u.process.apc_dispatcher == 0 {
        return Err(NOT_SUPPORTED);
    }
    if !crate::mm::pmm::user_headroom(1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    {
        let mut q = u.apcs.lock();
        // Checked under the lock: an ending thread empties its queue after
        // setting `kill`.
        if u.kill.load(Ordering::Acquire) {
            return Err(UNSUCCESSFUL);
        }
        if apc.timer != 0 && q.iter().any(|a| a.timer == apc.timer) {
            return Ok(());
        }
        if q.len() >= MAX_QUEUED || q.try_reserve(1).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        q.push_back(apc);
    }
    // Pairs with the fence a waiter passes before it blocks (see
    // sched::block_releasing): either it sees the APC, or we see it blocked
    // and wake it. A thread in a wait that is not alertable just waits on.
    fence(Ordering::SeqCst);
    sched::wake(t);
    Ok(())
}

/// Takes the APC that timer `timer` queued to `t` (if it has not run yet)
/// back out of the queue.
pub fn remove_timer_apc(t: &Thread, timer: usize) {
    if let Some(u) = t.user.as_ref() {
        u.apcs.lock().retain(|a| a.timer != timer);
    }
}

/// True if user APCs are queued to the running thread.
pub fn pending() -> bool {
    pending_for(&sched::current())
}

/// True if user APCs are queued to `t`.
pub fn pending_for(t: &Thread) -> bool {
    t.user.as_ref().is_some_and(|u| !u.apcs.lock().is_empty())
}

/// Continues the running thread at the APC dispatcher with its first
/// queued APC, the registers in `f` (with RAX = `rax`, the status of the
/// call it returns from) saved on its stack. Does nothing if no APC is
/// queued. A thread whose stack cannot take the frame ends its process
/// with STATUS_ACCESS_VIOLATION.
pub fn deliver(f: &mut InterruptFrame, rax: NtStatus) {
    let (apc, dispatcher) = {
        let t = sched::current();
        let Some(u) = t.user.as_ref() else { return };
        let Some(apc) = u.apcs.lock().pop_front() else { return };
        (apc, u.process.apc_dispatcher)
    };
    f.rax = u64::from(rax as u32);
    let mut context = except::context_of(f);
    let [a1, a2, a3] = apc.arguments;
    for (at, v) in [(A::ROUTINE, apc.routine), (A::ARGUMENT_1, a1), (A::ARGUMENT_2, a2), (A::ARGUMENT_3, a3)] {
        context[C::P1_HOME + at..C::P1_HOME + at + 8].copy_from_slice(&v.to_le_bytes());
    }
    let mut frame = [0u8; A::FRAME_SIZE];
    frame[A::FRAME_CONTEXT..A::FRAME_CONTEXT + C::SIZE].copy_from_slice(&context);
    if except::enter_user_frame(f, &mut frame, A::FRAME_MACHINE, &context, dispatcher) {
        // The return to user mode keeps every register (iretq).
        f.vector = except::CONTEXT_LOADED;
        return;
    }
    if let Some(p) = super::current_process() {
        kprintln!("process {} ({}): no room on the stack for an APC at rsp {:#x}", p.pid, p.name, f.rsp);
        super::terminate(&p, ACCESS_VIOLATION);
    }
}

/// Ends the current system call for an APC if the call's status is
/// STATUS_USER_APC (an alertable wait that one ended).
pub fn deliver_if_alerted(f: &mut InterruptFrame, r: Result<NtStatus, NtStatus>) -> Result<NtStatus, NtStatus> {
    if r == Ok(USER_APC) {
        deliver(f, USER_APC);
    }
    r
}
