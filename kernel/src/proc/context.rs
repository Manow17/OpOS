//! A thread's registers from outside: NtGetContextThread and
//! NtSetContextThread.
//!
//! A thread's user registers lie in the frame at the top of its kernel stack
//! and in its FPU area while it does not run. To read them, the thread is
//! *held* (it stops before it next enters user mode, as a suspended one
//! does) until it is at rest: asleep in the kernel, preempted in user mode,
//! or stopped. What was read counts only if the thread did not run meanwhile
//! (its count of switches is the same).
//!
//! Nobody writes another thread's frame. New registers are left with the
//! thread, which takes them over right before it next enters user mode, so
//! they also win over the result of a system call it is in; until then they
//! are what a reader sees.
//!
//! Measured on Windows (k32ctx.c): a running thread is read and set like a
//! suspended one; a thread in a wait gets its new registers when the wait
//! ends; an ended thread is STATUS_UNSUCCESSFUL; each part of a CONTEXT is
//! left alone unless its flag asks for it. Differences: an instruction or
//! stack pointer outside user space is refused (Windows takes it, and the
//! thread then faults), and so are breakpoints in the debug registers.

use super::UserThread;
use super::except::{self, USER_TOP};
use crate::arch::idt::InterruptFrame;
use crate::arch::syscall::user_frame;
use crate::ntstatus::*;
use crate::sched::{self, State, Thread};
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::ops::Range;
use core::sync::atomic::{Ordering, fence};
use opos_winabi::context as C;

pub type Context = [u8; C::SIZE];

/// `UserThread::suspend_count` keeps the suspend count in its low half, how
/// often the thread is held above that, and in the top bit whether registers
/// wait for it: one word to look at on the way to user mode.
pub(super) const COUNT: u32 = 0xFFFF;
const HOLD: u32 = 1 << 16;
/// Most readers that hold a thread at a time: far below the top bit.
const MAX_HELD: u32 = 0x4000 * HOLD;
pub(super) const PENDING: u32 = 1 << 31;

/// The CONTEXT_ flags of the parts a CONTEXT has.
pub const PARTS: u32 = 0x1F;
const DEBUG: u32 = C::CONTEXT_DEBUG_REGISTERS & PARTS;
const CONTROL: u32 = C::CONTEXT_CONTROL & PARTS;
const FLOATING: u32 = C::CONTEXT_FLOATING_POINT & PARTS;

/// Which bytes of a CONTEXT belong to which part.
const LAYOUT: [(u32, Range<usize>); 9] = [
    (CONTROL, C::SEG_CS..C::SEG_DS),
    (CONTROL, C::SEG_SS..C::DR0),
    (CONTROL, C::RSP..C::RBP),
    (CONTROL, C::RIP..C::FLT_SAVE),
    (C::CONTEXT_INTEGER & PARTS, C::RAX..C::RSP),
    (C::CONTEXT_INTEGER & PARTS, C::RBP..C::RIP),
    (C::CONTEXT_SEGMENTS & PARTS, C::SEG_DS..C::SEG_SS),
    (FLOATING, C::MX_CSR..C::SEG_CS),
    (DEBUG, C::DR0..C::RAX),
];
const FLOATING_AREA: Range<usize> = C::FLT_SAVE..C::FLT_SAVE + 512;

/// Where the bytes of the parts `parts` are.
pub fn ranges(parts: u32) -> impl Iterator<Item = Range<usize>> {
    let area = (parts & FLOATING != 0).then_some(FLOATING_AREA);
    LAYOUT.into_iter().filter(move |(part, _)| parts & part != 0).map(|(_, r)| r).chain(area)
}

fn flags_of(c: &Context) -> u32 {
    u32::from_le_bytes(c[C::CONTEXT_FLAGS..C::CONTEXT_FLAGS + 4].try_into().unwrap())
}

/// Copies the parts `from` says it has over those of `to`.
fn overlay(to: &mut Context, from: &Context) {
    let parts = flags_of(from);
    for r in ranges(parts) {
        to[r.clone()].copy_from_slice(&from[r]);
    }
    let all = flags_of(to) | parts;
    to[C::CONTEXT_FLAGS..C::CONTEXT_FLAGS + 4].copy_from_slice(&all.to_le_bytes());
}

/// What the kernel was doing for a thread when its registers were read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    None,
    /// It is in a system call.
    Service,
    /// It is in the handling of an exception, or has not started yet.
    Exception,
}

/// A thread kept from entering user mode.
struct Held<'a>(&'a UserThread);

impl<'a> Held<'a> {
    fn new(t: &Arc<Thread>, u: &'a UserThread) -> Result<Held<'a>, NtStatus> {
        let one_more = |n: u32| (n & !PENDING < MAX_HELD).then(|| n + HOLD);
        u.suspend_count.try_update(Ordering::AcqRel, Ordering::Acquire, one_more).map_err(|_| INSUFFICIENT_RESOURCES)?;
        // Pairs with the fence in start_user_thread (see kill_thread).
        fence(Ordering::SeqCst);
        sched::kick(t);
        Ok(Held(u))
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let before = self.0.suspend_count.fetch_sub(HOLD, Ordering::AcqRel);
        if (before - HOLD) & !PENDING == 0 {
            self.0.resume_waiters.wake_all();
        }
    }
}

/// The registers of `t` and what it was doing, if it is at rest.
fn at_rest(t: &Thread, u: &UserThread) -> Option<(Box<Context>, Activity)> {
    let switches = t.switches.load(Ordering::Acquire);
    if !t.is_switched_out() {
        return None;
    }
    let (frame, activity) = if u.has_entered_user() {
        let at = t.stack_top()? - size_of::<InterruptFrame>() as u64;
        // SAFETY: the stack lives as long as the thread, and every entry
        // from user mode puts such a frame there. Should the thread run now
        // after all, a torn copy is thrown away below; any bytes are a frame.
        let frame = unsafe { (at as *const InterruptFrame).read_volatile() };
        let activity = match frame.vector {
            0..32 => Activity::Exception,
            32..0x100 => Activity::None,
            _ => Activity::Service,
        };
        // In the kernel and neither asleep nor stopped, it may be about to
        // change its frame.
        if activity != Activity::None && !matches!(t.state(), State::Blocked | State::Sleeping) {
            return None;
        }
        (frame, activity)
    } else {
        let (rip, rsp, rcx, rdx) = u.start;
        (user_frame(rip, rsp, rcx, rdx), Activity::Exception)
    };
    let mut c = Box::new(except::registers(&frame, &u.fpu.legacy()));
    if let Some(p) = u.pending_context.lock().as_deref() {
        overlay(&mut c, p);
    }
    fence(Ordering::Acquire);
    (t.is_switched_out() && t.switches.load(Ordering::Acquire) == switches).then_some((c, activity))
}

/// The registers of `t`, another thread than the caller, and what it was
/// doing. The caller may sleep.
pub fn get(t: &Arc<Thread>) -> Result<(Box<Context>, Activity), NtStatus> {
    /// Looks before the caller sleeps between them.
    const AT_ONCE: u32 = 100;
    const PAUSE_US: u64 = 50;
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    let _held = Held::new(t, u)?;
    let mut looks = 0;
    loop {
        if u.kill.load(Ordering::Acquire) {
            return Err(UNSUCCESSFUL);
        }
        if let Some(found) = at_rest(t, u) {
            return Ok(found);
        }
        if super::current_killed() {
            return Err(THREAD_IS_TERMINATING);
        }
        // Asleep the caller is at rest itself, so two threads that read each
        // other both get on.
        looks += 1;
        if looks < AT_ONCE { core::hint::spin_loop() } else { sched::sleep_us(PAUSE_US) }
    }
}

/// Makes of `c`, whose flags say which parts it has, what a thread may be
/// given.
pub fn check(c: &mut Context) -> Result<(), NtStatus> {
    let word = |c: &Context, at: usize| u64::from_le_bytes(c[at..at + 8].try_into().unwrap());
    let parts = flags_of(c);
    if parts & CONTROL != 0 {
        if word(c, C::RIP) >= USER_TOP || word(c, C::RSP) >= USER_TOP {
            return Err(INVALID_PARAMETER);
        }
        let flags = u32::from_le_bytes(c[C::EFLAGS..C::EFLAGS + 4].try_into().unwrap());
        c[C::EFLAGS..C::EFLAGS + 4].copy_from_slice(&except::user_flags(flags).to_le_bytes());
    }
    if parts & FLOATING != 0 {
        let mx = u32::from_le_bytes(c[C::MX_CSR..C::MX_CSR + 4].try_into().unwrap()) & except::mxcsr_mask();
        for at in [C::MX_CSR, C::FLT_SAVE + 24] {
            c[at..at + 4].copy_from_slice(&mx.to_le_bytes());
        }
    }
    /// DR7: the switches of the four breakpoints.
    const ENABLED: u64 = 0xFF;
    if parts & DEBUG != 0 && word(c, C::DR7) & ENABLED != 0 {
        return Err(NOT_SUPPORTED);
    }
    Ok(())
}

/// Leaves the parts of `c` (which [`check`] has seen) with `t`, another
/// thread than the caller.
pub fn set(t: &Arc<Thread>, c: Box<Context>) -> Result<(), NtStatus> {
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    if u.kill.load(Ordering::Acquire) {
        return Err(UNSUCCESSFUL);
    }
    let merged = {
        let mut pending = u.pending_context.lock();
        u.suspend_count.fetch_or(PENDING, Ordering::AcqRel);
        match pending.as_mut() {
            Some(p) => {
                overlay(p, &c);
                Some(c)
            }
            None => {
                *pending = Some(c);
                None
            }
        }
    };
    drop(merged);
    // Pairs with the fence in start_user_thread (see kill_thread).
    fence(Ordering::SeqCst);
    sched::kick(t);
    Ok(())
}

/// Takes over the registers left with the running thread; `f` is its frame.
/// Interrupts are off, so that no reader finds the thread at rest between
/// the two steps. Before the thread first enters user mode its frame is not
/// where readers look, so the registers stay with it for them.
pub(super) fn take_pending(u: &UserThread, f: &mut InterruptFrame) {
    let taken = {
        let mut p = u.pending_context.lock();
        u.suspend_count.fetch_and(!PENDING, Ordering::AcqRel);
        if let Some(c) = p.as_deref() {
            // `check` refused what this refuses.
            let _ = except::load_context(f, c);
        }
        if u.has_entered_user() { p.take() } else { None }
    };
    drop(taken);
}

/// The running thread is about to enter user mode for the first time; false
/// if it was given registers meanwhile, which it has to take over before.
pub(super) fn enters(u: &UserThread) -> bool {
    let taken = {
        let mut p = u.pending_context.lock();
        if u.suspend_count.load(Ordering::Acquire) & PENDING != 0 {
            return false;
        }
        u.entered.store(true, Ordering::Release);
        p.take()
    };
    drop(taken);
    true
}
