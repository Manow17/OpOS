//! System-wide services: NtQuerySystemInformation (the classes below),
//! NtFlushInstructionCache and NtFlushProcessWriteBuffers.

use super::{SysResult, arg};
use crate::mm::uaccess::{copy_to_user, write};
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;
use alloc::vec::Vec;

const SYSTEM_BASIC_INFORMATION: u32 = 0;
const SYSTEM_PROCESSOR_INFORMATION: u32 = 1;
const SYSTEM_TIME_OF_DAY_INFORMATION: u32 = 3;
const SYSTEM_KERNEL_DEBUGGER_INFORMATION: u32 = 35;

/// How a class takes the caller's length (as measured on Windows).
enum Fit {
    /// Exactly the size.
    Exact,
    /// Up to the size: that many bytes are returned.
    UpTo,
    /// At least the size.
    AtLeast,
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn cpus() -> u32 {
    crate::percpu::online().count() as u32
}

fn affinity() -> u64 {
    let n = cpus();
    if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }
}

/// NtQuerySystemInformation(class, buffer, length, out length*):
/// SystemBasicInformation, SystemProcessorInformation,
/// SystemTimeOfDayInformation and SystemKernelDebuggerInformation, with
/// Windows's sizes and length rules; any other class is
/// STATUS_INVALID_INFO_CLASS (the out length untouched, as on Windows).
pub fn query_system_information(f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    let (class, buf, len, out_len) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)? as u32 as usize, arg(f, 3)?);
    let (data, fit): (Vec<u8>, Fit) = match class {
        SYSTEM_BASIC_INFORMATION => {
            let mut b = alloc::vec![0u8; 64];
            let pages = (crate::mm::pmm::stats().managed / crate::mm::PAGE_SIZE) as u32;
            put32(&mut b, 4, 156_250); // the clock tick, 15.625 ms in 100 ns
            put32(&mut b, 8, crate::mm::PAGE_SIZE as u32);
            put32(&mut b, 12, pages);
            put32(&mut b, 16, 1);
            put32(&mut b, 20, pages);
            put32(&mut b, 24, 0x1_0000);
            // The user range kernel32's GetSystemInfo reports.
            put64(&mut b, 32, 0x1_0000);
            put64(&mut b, 40, 0x7FFF_FFFE_FFFF);
            put64(&mut b, 48, affinity());
            b[56] = cpus().min(127) as u8;
            (b, Fit::Exact)
        }
        SYSTEM_PROCESSOR_INFORMATION => {
            let mut b = alloc::vec![0u8; 12];
            // PROCESSOR_ARCHITECTURE_AMD64, level 6, revision 0.
            b[0..2].copy_from_slice(&9u16.to_le_bytes());
            b[2..4].copy_from_slice(&6u16.to_le_bytes());
            b[6..8].copy_from_slice(&(cpus() as u16).to_le_bytes());
            (b, Fit::Exact)
        }
        SYSTEM_TIME_OF_DAY_INFORMATION => {
            let mut b = alloc::vec![0u8; 48];
            put64(&mut b, 0, crate::time::boot_filetime());
            put64(&mut b, 8, crate::time::now_filetime());
            // Time zone bias 0 and id 0 (UTC; no time zones yet).
            (b, Fit::UpTo)
        }
        SYSTEM_KERNEL_DEBUGGER_INFORMATION => {
            // Not enabled, not present.
            (alloc::vec![0u8, 1u8], Fit::AtLeast)
        }
        _ => return Err(INVALID_INFO_CLASS),
    };
    let size = data.len();
    let n = match fit {
        Fit::Exact if len == size => size,
        Fit::UpTo if len <= size => len,
        Fit::AtLeast if len >= size => size,
        _ => {
            if out_len != 0 {
                write::<u32>(out_len, size as u32)?;
            }
            return Err(INFO_LENGTH_MISMATCH);
        }
    };
    copy_to_user(buf, &data[..n])?;
    if out_len != 0 {
        write::<u32>(out_len, n as u32)?;
    }
    Ok(SUCCESS)
}

/// NtFlushInstructionCache(process, base, length): x86 instruction caches
/// follow writes to code by themselves; as on Windows x64 this succeeds
/// whatever it is given.
pub fn flush_instruction_cache(_f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    Ok(SUCCESS)
}

/// NtFlushProcessWriteBuffers: every other CPU takes an interrupt (which
/// drains its store buffer) before the call returns.
pub fn flush_process_write_buffers(_f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    crate::smp::serialize_all_cpus();
    Ok(SUCCESS)
}
