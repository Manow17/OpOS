//! What is asked and set about a thread: NtQueryInformationThread and
//! NtSetInformationThread.

use super::sync::thread;
use super::{SysResult, arg};
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess::{read, write};
use crate::ntstatus::*;
use crate::proc::{self, Process};
use alloc::sync::Arc;

const THREAD_TIMES: u32 = 1;

/// NtQueryInformationThread(thread, class, out, length, out length):
/// ThreadBasicInformation (class 0) and ThreadTimes (1).
pub fn query_information_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let (h, class, buf, len, out_len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32, arg(f, 4)?);
    let t = thread(p, h)?;
    if class == THREAD_TIMES {
        // KERNEL_USER_TIMES: creation, exit, kernel and user time.
        if len != 32 {
            return Err(INFO_LENGTH_MISMATCH);
        }
        let (k, u) = t.times();
        let mut b = [0u8; 32];
        b[0..8].copy_from_slice(&t.created.to_le_bytes());
        b[8..16].copy_from_slice(&t.exit_time.load(core::sync::atomic::Ordering::Relaxed).to_le_bytes());
        b[16..24].copy_from_slice(&super::process::ticks_100ns(k).to_le_bytes());
        b[24..32].copy_from_slice(&super::process::ticks_100ns(u).to_le_bytes());
        crate::mm::uaccess::copy_to_user(buf, &b)?;
        if out_len != 0 {
            write::<u32>(out_len, 32)?;
        }
        return Ok(SUCCESS);
    }
    if class != 0 {
        return Err(INVALID_INFO_CLASS);
    }
    const SIZE: u32 = 48;
    if len < SIZE {
        return Err(INFO_LENGTH_MISMATCH);
    }
    let u = t.user.as_ref().ok_or(INVALID_HANDLE)?;
    let cpus = crate::percpu::online().count() as u32;
    let affinity: u64 = if cpus >= 64 { u64::MAX } else { (1u64 << cpus) - 1 };
    let mut b = [0u8; SIZE as usize];
    b[0..4].copy_from_slice(&u.exit_status().to_le_bytes());
    b[8..16].copy_from_slice(&u.teb.to_le_bytes());
    b[16..24].copy_from_slice(&u.process.pid.to_le_bytes());
    b[24..32].copy_from_slice(&t.id.to_le_bytes());
    b[32..40].copy_from_slice(&affinity.to_le_bytes());
    b[40..44].copy_from_slice(&i32::from(t.priority).to_le_bytes());
    b[44..48].copy_from_slice(&i32::from(t.priority).to_le_bytes());
    crate::mm::uaccess::copy_to_user(buf, &b)?;
    if out_len != 0 {
        write::<u32>(out_len, SIZE)?;
    }
    Ok(SUCCESS)
}

const THREAD_ZERO_TLS_CELL: u32 = 10;
const THREAD_HIDE_FROM_DEBUGGER: u32 = 17;

/// NtSetInformationThread: ThreadZeroTlsCell (TlsFree: the TLS slot is
/// cleared in every thread of the caller's process, as on Windows) and
/// ThreadHideFromDebugger (accepted; there is no debugger).
pub fn set_information_thread(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    use opos_winabi::teb::{TLS_EXPANSION_SLOT_COUNT, TLS_EXPANSION_SLOTS, TLS_SLOT_COUNT, TLS_SLOTS};
    let (h, class, buf, len) = (arg(f, 0)?, arg(f, 1)? as u32, arg(f, 2)?, arg(f, 3)? as u32);
    let t = thread(p, h)?;
    match class {
        THREAD_ZERO_TLS_CELL => {
            if len != 4 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            if !t.user.as_ref().is_some_and(|u| Arc::ptr_eq(&u.process, p)) {
                return Err(INVALID_PARAMETER);
            }
            let index = u64::from(read::<u32>(buf)?);
            if index >= (TLS_SLOT_COUNT + TLS_EXPANSION_SLOT_COUNT) as u64 {
                return Err(INVALID_PARAMETER);
            }
            proc::with_tebs(p, |tebs| {
                for &(_, teb) in tebs {
                    let at = if index < TLS_SLOT_COUNT as u64 {
                        teb + TLS_SLOTS as u64 + 8 * index
                    } else {
                        match read::<u64>(teb + TLS_EXPANSION_SLOTS as u64)? {
                            0 => continue,
                            exp => exp + 8 * (index - TLS_SLOT_COUNT as u64),
                        }
                    };
                    write::<u64>(at, 0)?;
                }
                Ok(SUCCESS)
            })
        }
        THREAD_HIDE_FROM_DEBUGGER => {
            if len != 0 {
                return Err(INFO_LENGTH_MISMATCH);
            }
            Ok(SUCCESS)
        }
        _ => Err(INVALID_INFO_CLASS),
    }
}
