//! What programs learn about processes and the processor: OpenProcess by
//! id, the times of processes, threads and the system, the process list
//! (`K32EnumProcesses`), memory counters (`K32GetProcessMemoryInfo`,
//! `K32GetPerformanceInfo`, `GlobalMemoryStatusEx`) and image names
//! (`QueryFullProcessImageName`, `K32GetProcessImageFileName`). psapi.dll
//! forwards its functions here, as Windows's does.
//!
//! The rules (buffer sizes, which call fails with which error) were
//! measured on Windows 11:
//! * `K32EnumProcesses` always succeeds; it fills as many whole ids as fit
//!   and says how many bytes it wrote.
//! * `QueryFullProcessImageName` needs room for the name and its NUL
//!   (else ERROR_INSUFFICIENT_BUFFER, the size left as it was); flags other
//!   than 0 and PROCESS_NAME_NATIVE are ERROR_INVALID_PARAMETER.
//! * `K32GetProcessMemoryInfo` takes 72, 80 or 96 bytes (the three
//!   structures), less is ERROR_INSUFFICIENT_BUFFER; `cb` says which it
//!   filled.

use crate::error::{SetLastError, fail};
use crate::nt;
use alloc::vec::Vec;

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_INVALID_PARAMETER: u32 = 87;
const PROCESS_NAME_NATIVE: u32 = 1;
const SYSTEM_BASIC_INFORMATION: u32 = 0;
const SYSTEM_PERFORMANCE_INFORMATION: u32 = 2;
pub(crate) const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
const MEMORY_WORKING_SET_EX_INFORMATION: u32 = 4;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004u32 as i32;

/// CLIENT_ID: a process id and a thread id.
#[repr(C)]
pub struct ClientIdArg {
    pub process: usize,
    pub thread: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileTime {
    low: u32,
    high: u32,
}

fn put_time(out: *mut FileTime, v: u64) {
    if !out.is_null() {
        // SAFETY: the caller's FILETIME.
        unsafe { out.write(FileTime { low: v as u32, high: (v >> 32) as u32 }) };
    }
}

pub(crate) fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenProcess(access: u32, inherit: i32, id: u32) -> usize {
    let attributes = nt::ObjectAttributes::unnamed(inherit != 0);
    let cid = ClientIdArg { process: id as usize, thread: 0 };
    let mut h = 0usize;
    // SAFETY: valid pointers.
    let s = unsafe { nt::NtOpenProcess(&mut h, access, &attributes, &cid) };
    if s < 0 {
        fail(s);
        return 0;
    }
    h
}

/// KERNEL_USER_TIMES of a process (class 4) or thread (class 1).
fn times(h: usize, thread: bool) -> Option<[u64; 4]> {
    let mut b = [0u64; 4];
    // SAFETY: a buffer of the class's size.
    let s = unsafe {
        if thread {
            nt::NtQueryInformationThread(h, 1, b.as_mut_ptr().cast(), 32, core::ptr::null_mut())
        } else {
            nt::NtQueryInformationProcess(h, 4, b.as_mut_ptr().cast(), 32, core::ptr::null_mut())
        }
    };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(b)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessTimes(h: usize, creation: *mut FileTime, exit: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32 {
    let Some(t) = times(h, false) else { return 0 };
    for (out, v) in [creation, exit, kernel, user].into_iter().zip(t) {
        put_time(out, v);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadTimes(h: usize, creation: *mut FileTime, exit: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32 {
    let Some(t) = times(h, true) else { return 0 };
    for (out, v) in [creation, exit, kernel, user].into_iter().zip(t) {
        put_time(out, v);
    }
    1
}

/// A system information class into a buffer that grows until it fits, and the
/// bytes used of it. Pointers in the answer point into the buffer.
pub(crate) fn system_buffer(class: u32, first: usize) -> Option<(Vec<u64>, usize)> {
    let mut size = first;
    loop {
        // Eight-byte aligned (the class wants at least four).
        let mut v: Vec<u64> = alloc::vec![0; size.div_ceil(8)];
        let mut need = 0u32;
        // SAFETY: a buffer of `size` bytes.
        let s = unsafe { nt::NtQuerySystemInformation(class, v.as_mut_ptr().cast(), size as u32, &mut need) };
        if s == STATUS_INFO_LENGTH_MISMATCH && (need as usize) > size {
            size = need as usize + 4096;
            continue;
        }
        if s < 0 {
            fail(s);
            return None;
        }
        return Some((v, need as usize));
    }
}

/// The bytes of a system information class that has no pointers.
pub(crate) fn system_information(class: u32, first: usize) -> Option<Vec<u8>> {
    let (v, used) = system_buffer(class, first)?;
    // SAFETY: the u64s as bytes.
    Some(unsafe { core::slice::from_raw_parts(v.as_ptr().cast::<u8>(), used) }.to_vec())
}

/// Bytes of physical memory nobody uses.
pub(crate) fn available_memory() -> Option<u64> {
    let perf = system_information(SYSTEM_PERFORMANCE_INFORMATION, 0x178)?;
    Some(u64::from(u32_at(&perf, 0x2C)) * 4096)
}

/// GetSystemTimes: the sums over the processors of their idle, kernel
/// (with the idle time, as on Windows) and user time.
#[unsafe(no_mangle)]
pub extern "system" fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32 {
    let Some(b) = system_information(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, 48 * 64) else { return 0 };
    let (mut i, mut k, mut u) = (0u64, 0u64, 0u64);
    for e in b.chunks_exact(48) {
        i += u64_at(e, 0);
        k += u64_at(e, 8);
        u += u64_at(e, 16);
    }
    put_time(idle, i);
    put_time(kernel, k);
    put_time(user, u);
    1
}

/// The ids of every process, in the process list's order.
fn process_ids() -> Option<Vec<u32>> {
    let b = system_information(SYSTEM_PROCESS_INFORMATION, 64 * 1024)?;
    let mut ids = Vec::new();
    let mut at = 0;
    while at + 0x58 <= b.len() {
        ids.push(u64_at(&b, at + 0x50) as u32);
        let next = u32_at(&b, at) as usize;
        if next == 0 {
            break;
        }
        at += next;
    }
    Some(ids)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32EnumProcesses(ids: *mut u32, cb: u32, needed: *mut u32) -> i32 {
    let Some(all) = process_ids() else { return 0 };
    let n = all.len().min(cb as usize / 4);
    // SAFETY: the caller's array of `cb` bytes and out pointer.
    unsafe {
        if n > 0 {
            core::ptr::copy_nonoverlapping(all.as_ptr(), ids, n);
        }
        needed.write((n * 4) as u32);
    }
    1
}

/// The VM counters of a process (VM_COUNTERS_EX2).
fn vm_counters(h: usize) -> Option<[u64; 14]> {
    let mut b = [0u64; 14];
    // SAFETY: a buffer of the class's largest size.
    let s = unsafe { nt::NtQueryInformationProcess(h, 3, b.as_mut_ptr().cast(), 112, core::ptr::null_mut()) };
    if s < 0 {
        fail(s);
        return None;
    }
    Some(b)
}

/// K32GetProcessMemoryInfo: PROCESS_MEMORY_COUNTERS (72 bytes), _EX (80,
/// with PrivateUsage) or _EX2 (96, with PrivateWorkingSetSize and
/// SharedCommitUsage), whichever the size allows.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessMemoryInfo(h: usize, out: *mut u8, cb: u32) -> i32 {
    if cb < 72 {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    let Some(v) = vm_counters(h) else { return 0 };
    let size: u32 = if cb >= 96 { 96 } else if cb >= 80 { 80 } else { 72 };
    let mut b = [0u8; 96];
    b[0..4].copy_from_slice(&size.to_le_bytes());
    // PageFaultCount, then the SIZE_Ts from PeakWorkingSetSize on.
    b[4..8].copy_from_slice(&(v[2] as u32).to_le_bytes());
    for (i, &x) in v[3..14].iter().enumerate() {
        b[8 + 8 * i..16 + 8 * i].copy_from_slice(&x.to_le_bytes());
    }
    // SAFETY: the caller's structure of at least `size` bytes.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, size as usize) };
    1
}

/// PERFORMANCE_INFORMATION (104 bytes): the commit charge, limit and peak,
/// physical memory, the cache (0), kernel pools (0), the page size and the
/// numbers of handles, processes and threads.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetPerformanceInfo(out: *mut u8, cb: u32) -> i32 {
    if cb < 104 {
        SetLastError(24); // ERROR_BAD_LENGTH
        return 0;
    }
    let Some(perf) = system_information(SYSTEM_PERFORMANCE_INFORMATION, 0x178) else { return 0 };
    let Some(basic) = system_information(SYSTEM_BASIC_INFORMATION, 64) else { return 0 };
    let Some(list) = system_information(SYSTEM_PROCESS_INFORMATION, 64 * 1024) else { return 0 };
    let (mut processes, mut threads, mut handles) = (0u32, 0u32, 0u32);
    let mut at = 0;
    while at + 0x100 <= list.len() {
        processes += 1;
        threads += u32_at(&list, at + 4);
        handles += u32_at(&list, at + 0x60);
        let next = u32_at(&list, at) as usize;
        if next == 0 {
            break;
        }
        at += next;
    }
    let mut b = [0u8; 104];
    let mut put = |i: usize, v: u64| b[8 + 8 * i..16 + 8 * i].copy_from_slice(&v.to_le_bytes());
    put(0, u64::from(u32_at(&perf, 0x30)));
    put(1, u64::from(u32_at(&perf, 0x34)));
    put(2, u64::from(u32_at(&perf, 0x38)));
    put(3, u64::from(u32_at(&basic, 0x0C)));
    put(4, u64::from(u32_at(&perf, 0x2C)));
    put(9, 4096);
    b[0..4].copy_from_slice(&104u32.to_le_bytes());
    b[88..92].copy_from_slice(&handles.to_le_bytes());
    b[92..96].copy_from_slice(&processes.to_le_bytes());
    b[96..100].copy_from_slice(&threads.to_le_bytes());
    // SAFETY: the caller's structure of `cb` bytes.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 104) };
    1
}

/// MEMORYSTATUSEX (64 bytes): memory load, physical memory, the commit
/// limit as the page file and the user address range.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalMemoryStatusEx(out: *mut u8) -> i32 {
    // SAFETY: the caller's structure starts with its length.
    if unsafe { (out as *const u32).read() } != 64 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(perf) = system_information(SYSTEM_PERFORMANCE_INFORMATION, 0x178) else { return 0 };
    let Some(basic) = system_information(SYSTEM_BASIC_INFORMATION, 64) else { return 0 };
    let total = u64::from(u32_at(&basic, 0x0C)) * 4096;
    let avail = (u64::from(u32_at(&perf, 0x2C)) * 4096).min(total);
    let committed = u64::from(u32_at(&perf, 0x30)) * 4096;
    let limit = u64::from(u32_at(&perf, 0x34)) * 4096;
    let virt = 0x7FFF_FFFE_0000u64;
    let load = if total == 0 { 0 } else { ((total - avail) * 100 / total) as u32 };
    let mut b = [0u8; 64];
    b[0..4].copy_from_slice(&64u32.to_le_bytes());
    b[4..8].copy_from_slice(&load.to_le_bytes());
    for (i, v) in [total, avail, limit, limit.saturating_sub(committed), virt, virt, 0].into_iter().enumerate() {
        b[8 + 8 * i..16 + 8 * i].copy_from_slice(&v.to_le_bytes());
    }
    // SAFETY: the caller's 64 bytes.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 64) };
    1
}

/// MEMORYSTATUS: the same in 56 bytes, whose length the caller need not say.
///
/// # Safety
/// `out` has 56 bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GlobalMemoryStatus(out: *mut u8) {
    let mut b = [0u8; 64];
    b[0..4].copy_from_slice(&64u32.to_le_bytes());
    // SAFETY: `b` is a whole MEMORYSTATUSEX.
    if unsafe { GlobalMemoryStatusEx(b.as_mut_ptr()) } == 0 {
        return;
    }
    b[0..4].copy_from_slice(&56u32.to_le_bytes());
    // SAFETY: the caller's structure.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, 56) };
}

/// In KiB. (What the firmware keeps for itself is not known, so this is what
/// the system has.)
///
/// # Safety
/// `kilobytes` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> i32 {
    if kilobytes.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(basic) = system_information(SYSTEM_BASIC_INFORMATION, 64) else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { kilobytes.write(u64::from(u32_at(&basic, 0x0C)) * 4) };
    1
}

/// # Safety
/// `entries` has `length` bytes of PSAPI_WORKING_SET_EX_INFORMATION.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32QueryWorkingSetEx(process: usize, entries: *mut u8, length: u32) -> i32 {
    // SAFETY: the caller's contract.
    let s = unsafe { nt::NtQueryVirtualMemory(process, 0, MEMORY_WORKING_SET_EX_INFORMATION, entries, length as usize, core::ptr::null_mut()) };
    if s < 0 { fail(s) } else { 1 }
}

/// The process's program as a Win32 path (class 43) or the kernel's
/// device path (class 27).
pub(crate) fn image_name(h: usize, native: bool) -> Option<Vec<u16>> {
    let mut b: Vec<u64> = alloc::vec![0; 128];
    loop {
        let mut need = 0u32;
        let size = (b.len() * 8) as u32;
        // SAFETY: a buffer of `size` bytes.
        let s = unsafe { nt::NtQueryInformationProcess(h, if native { 27 } else { 43 }, b.as_mut_ptr().cast(), size, &mut need) };
        if s == STATUS_INFO_LENGTH_MISMATCH && need > size {
            b = alloc::vec![0; (need as usize).div_ceil(8)];
            continue;
        }
        if s < 0 {
            fail(s);
            return None;
        }
        // SAFETY: the UNICODE_STRING the kernel wrote and its text after it.
        let units = unsafe {
            let bytes = b.as_ptr().cast::<u8>();
            let len = (bytes as *const u16).read() as usize / 2;
            core::slice::from_raw_parts(bytes.add(16).cast::<u16>(), len).to_vec()
        };
        return Some(units);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryFullProcessImageNameW(h: usize, flags: u32, out: *mut u16, size: *mut u32) -> i32 {
    if flags & !PROCESS_NAME_NATIVE != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(name) = image_name(h, flags & PROCESS_NAME_NATIVE != 0) else { return 0 };
    // SAFETY: the caller's size and buffer of that many units.
    unsafe {
        if (size.read() as usize) <= name.len() {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
        out.add(name.len()).write(0);
        size.write(name.len() as u32);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryFullProcessImageNameA(h: usize, flags: u32, out: *mut u8, size: *mut u32) -> i32 {
    if flags & !PROCESS_NAME_NATIVE != 0 {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let Some(name) = image_name(h, flags & PROCESS_NAME_NATIVE != 0) else { return 0 };
    let a = crate::nls::to_ansi(&name);
    // SAFETY: the caller's size and buffer of that many bytes.
    unsafe {
        if (size.read() as usize) <= a.len() {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        core::ptr::copy_nonoverlapping(a.as_ptr(), out, a.len());
        out.add(a.len()).write(0);
        size.write(a.len() as u32);
    }
    1
}

/// Copies `name` and a NUL into `out` (`size` units) if they fit; if not,
/// nothing is written and the call fails with ERROR_INSUFFICIENT_BUFFER
/// (as K32GetProcessImageFileName does on Windows, unlike
/// GetModuleFileName, which cuts).
fn copy_whole<T: Copy + Default>(name: &[T], out: *mut T, size: u32) -> u32 {
    if (size as usize) <= name.len() {
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    // SAFETY: the caller's buffer of `size` units, more than the name.
    unsafe {
        core::ptr::copy_nonoverlapping(name.as_ptr(), out, name.len());
        out.add(name.len()).write(T::default());
    }
    name.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessImageFileNameW(h: usize, out: *mut u16, size: u32) -> u32 {
    let Some(name) = image_name(h, true) else { return 0 };
    copy_whole(&name, out, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn K32GetProcessImageFileNameA(h: usize, out: *mut u8, size: u32) -> u32 {
    let Some(name) = image_name(h, true) else { return 0 };
    copy_whole(&crate::nls::to_ansi(&name), out, size)
}
