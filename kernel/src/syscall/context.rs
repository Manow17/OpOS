//! NtGetContextThread and NtSetContextThread (the rules are in
//! `proc::context`). Both need the matching right on the handle; a thread of
//! a process other programs may not reach into is closed to them.

use super::threadinfo::{THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, thread_with};
use super::{SysResult, arg};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{copy_from_user, copy_to_user, read, write};
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::context::{self, Activity, Context, PARTS};
use crate::proc::except;
use crate::sched::{self, Thread};
use alloc::boxed::Box;
use alloc::sync::Arc;
use opos_winabi::context as C;

/// The extended state, which only a longer CONTEXT holds.
const XSTATE: u32 = 0x40;
/// What a thread was doing: asked for with REQUEST, told with REPORTING.
const EXCEPTION_ACTIVE: u32 = 0x0800_0000;
const SERVICE_ACTIVE: u32 = 0x1000_0000;
const REQUEST: u32 = 0x4000_0000;
const REPORTING: u32 = 0x8000_0000;

/// The thread, the CONTEXT's address and its flags.
fn target(f: &InterruptFrame, p: &Arc<Process>, right: u32) -> Result<(Arc<Thread>, u64, u32), NtStatus> {
    let (h, at) = (arg(f, 0)?, arg(f, 1)?);
    let t = thread_with(p, h, right)?;
    let owner = &t.user.as_ref().ok_or(INVALID_HANDLE)?.process;
    if !Arc::ptr_eq(owner, p) && super::process::is_trusted(owner) {
        return Err(ACCESS_DENIED);
    }
    if at & 15 != 0 {
        return Err(DATATYPE_MISALIGNMENT);
    }
    let flags = read::<u32>(at.checked_add(C::CONTEXT_FLAGS as u64).ok_or(ACCESS_VIOLATION)?)?;
    if flags & XSTATE != 0 {
        return Err(INVALID_PARAMETER);
    }
    Ok((t, at, flags))
}

/// NtGetContextThread(thread, CONTEXT*): the parts its flags ask for.
pub fn get(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (t, at, flags) = target(f, p, THREAD_GET_CONTEXT)?;
    let (registers, activity) = if Arc::ptr_eq(&t, &sched::current()) {
        (Box::new(except::context_of(f)), Activity::Service)
    } else {
        context::get(&t)?
    };
    for r in context::ranges(flags) {
        copy_to_user(at + r.start as u64, &registers[r])?;
    }
    let told = match activity {
        _ if flags & REQUEST == 0 => 0,
        Activity::None => REQUEST | REPORTING,
        Activity::Service => REQUEST | REPORTING | SERVICE_ACTIVE,
        Activity::Exception => REQUEST | REPORTING | EXCEPTION_ACTIVE,
    };
    write::<u32>(at + C::CONTEXT_FLAGS as u64, flags & PARTS | C::CONTEXT_AMD64 | told)?;
    Ok(SUCCESS)
}

/// NtSetContextThread(thread, CONTEXT*): the parts its flags name. The
/// caller itself goes on with the new registers at once.
pub fn set(f: &mut InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (t, at, flags) = target(f, p, THREAD_SET_CONTEXT)?;
    let mut c: Box<Context> = Box::new([0; C::SIZE]);
    copy_from_user(&mut c[..], at)?;
    let flags = flags & PARTS | C::CONTEXT_AMD64;
    c[C::CONTEXT_FLAGS..C::CONTEXT_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
    context::check(&mut c)?;
    if Arc::ptr_eq(&t, &sched::current()) {
        f.rax = SUCCESS as u64;
        except::load_context(f, &c)?;
    } else {
        context::set(&t, c)?;
    }
    Ok(SUCCESS)
}
