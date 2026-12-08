//! System information, time, pointer encoding, debugging hooks.

use crate::error::SetLastError;
use crate::nt::{self, peb};
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::peb as P;

static COOKIE: AtomicU64 = AtomicU64::new(0);

pub fn init() {
    // A per-process secret: the time stamp counter mixed with our ids.
    let tsc = unsafe { core::arch::x86_64::_rdtsc() };
    let c = tsc ^ (u64::from(crate::process::GetCurrentProcessId()) << 32) ^ 0x9E37_79B9_7F4A_7C15;
    COOKIE.store(c | 1, Ordering::Relaxed);
}

fn encode(p: usize, cookie: u64) -> usize {
    ((p as u64 ^ cookie).rotate_right((cookie & 0x3F) as u32)) as usize
}

fn decode(p: usize, cookie: u64) -> usize {
    ((p as u64).rotate_left((cookie & 0x3F) as u32) ^ cookie) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn EncodePointer(p: usize) -> usize {
    encode(p, COOKIE.load(Ordering::Relaxed))
}

#[unsafe(no_mangle)]
pub extern "system" fn DecodePointer(p: usize) -> usize {
    decode(p, COOKIE.load(Ordering::Relaxed))
}

#[unsafe(no_mangle)]
pub extern "system" fn EncodeSystemPointer(p: usize) -> usize {
    encode(p, 0x5DEE_CE66_D)
}

#[unsafe(no_mangle)]
pub extern "system" fn DecodeSystemPointer(p: usize) -> usize {
    decode(p, 0x5DEE_CE66_D)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsDebuggerPresent() -> i32 {
    // SAFETY: a PEB field.
    i32::from(unsafe { peb().add(P::BEING_DEBUGGED).read() } != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn OutputDebugStringA(s: *const u8) {
    if s.is_null() {
        return;
    }
    let mut n = 0;
    // SAFETY: the caller's NUL-terminated string.
    while unsafe { s.add(n).read() } != 0 {
        n += 1;
    }
    // SAFETY: `n` bytes.
    let b = unsafe { core::slice::from_raw_parts(s, n) };
    opos_dllrt::debug_print(core::str::from_utf8(b).unwrap_or("<non-UTF-8 debug string>"));
}

#[unsafe(no_mangle)]
pub extern "system" fn OutputDebugStringW(s: *const u16) {
    if s.is_null() {
        return;
    }
    let mut buf = opos_dllrt::LineBuf::new();
    let mut i = 0;
    loop {
        // SAFETY: the caller's NUL-terminated string.
        let c = unsafe { s.add(i).read() };
        if c == 0 {
            break;
        }
        let _ = core::fmt::Write::write_char(&mut buf, char::from_u32(u32::from(c)).unwrap_or('?'));
        i += 1;
    }
    opos_dllrt::debug_print(buf.as_str());
}

fn cpuid(leaf: u32, sub: u32) -> core::arch::x86_64::CpuidResult {
    // SAFETY: CPUID is available on every x86-64 CPU.
    core::arch::x86_64::__cpuid_count(leaf, sub)
}

fn xgetbv0() -> u64 {
    let (lo, hi): (u32, u32);
    // SAFETY: only called when the CPU reports OSXSAVE.
    unsafe { core::arch::asm!("xgetbv", in("ecx") 0, out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    u64::from(hi) << 32 | u64::from(lo)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsProcessorFeaturePresent(feature: u32) -> i32 {
    let l1 = cpuid(1, 0);
    let l7 = cpuid(7, 0);
    let ext = cpuid(0x8000_0001, 0);
    let os_avx = l1.ecx & (1 << 27) != 0 && xgetbv0() & 6 == 6;
    let os_avx512 = os_avx && xgetbv0() & 0xE6 == 0xE6;
    let present = match feature {
        // PF_FLOATING_POINT_PRECISION_ERRATA, PF_FLOATING_POINT_EMULATED
        0 | 1 => false,
        // PF_COMPARE_EXCHANGE_DOUBLE, PF_MMX_INSTRUCTIONS_AVAILABLE
        2 | 3 => true,
        // PF_XMMI_INSTRUCTIONS_AVAILABLE (SSE), PF_RDTSC_INSTRUCTION_AVAILABLE
        6 | 8 => true,
        // PF_3DNOW_INSTRUCTIONS_AVAILABLE
        7 => ext.edx & (1 << 31) != 0,
        // PF_PAE_ENABLED, PF_XMMI64 (SSE2), PF_NX_ENABLED
        9 | 10 | 12 => true,
        // PF_SSE3_INSTRUCTIONS_AVAILABLE
        13 => l1.ecx & 1 != 0,
        // PF_COMPARE_EXCHANGE128, PF_COMPARE64_EXCHANGE128
        14 | 15 => l1.ecx & (1 << 13) != 0,
        // PF_XSAVE_ENABLED
        17 => l1.ecx & (1 << 27) != 0,
        // PF_SECOND_LEVEL_ADDRESS_TRANSLATION, PF_VIRT_FIRMWARE_ENABLED
        20 | 21 => false,
        // PF_RDWRFSGSBASE_AVAILABLE (OpOS does not enable it for user mode)
        22 => false,
        // PF_FASTFAIL_AVAILABLE: int 0x29 ends the process at once.
        23 => true,
        // PF_RDRAND_INSTRUCTION_AVAILABLE
        28 => l1.ecx & (1 << 30) != 0,
        // PF_RDTSCP_INSTRUCTION_AVAILABLE
        32 => ext.edx & (1 << 27) != 0,
        // PF_RDPID_INSTRUCTION_AVAILABLE
        33 => l7.ecx & (1 << 22) != 0,
        // PF_SSSE3, PF_SSE4_1, PF_SSE4_2
        36 => l1.ecx & (1 << 9) != 0,
        37 => l1.ecx & (1 << 19) != 0,
        38 => l1.ecx & (1 << 20) != 0,
        // PF_AVX, PF_AVX2, PF_AVX512F
        39 => os_avx && l1.ecx & (1 << 28) != 0,
        40 => os_avx && l7.ebx & (1 << 5) != 0,
        41 => os_avx512 && l7.ebx & (1 << 16) != 0,
        // PF_ERMS_AVAILABLE
        42 => l7.ebx & (1 << 9) != 0,
        _ => false,
    };
    i32::from(present)
}

/// SYSTEM_INFO (48 bytes).
#[repr(C)]
pub struct SystemInfo {
    architecture: u16,
    reserved: u16,
    page_size: u32,
    minimum_address: usize,
    maximum_address: usize,
    active_processor_mask: usize,
    number_of_processors: u32,
    processor_type: u32,
    allocation_granularity: u32,
    processor_level: u16,
    processor_revision: u16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemInfo(info: *mut SystemInfo) {
    // SAFETY: PEB fields.
    let (n, mask) = unsafe { ((peb().add(P::NUMBER_OF_PROCESSORS) as *const u32).read(), (peb().add(P::ACTIVE_PROCESS_AFFINITY_MASK) as *const usize).read()) };
    let l1 = cpuid(1, 0);
    let family = (l1.eax >> 8) & 0xF;
    let model = ((l1.eax >> 4) & 0xF) | (((l1.eax >> 16) & 0xF) << 4);
    // SAFETY: the caller's SYSTEM_INFO.
    unsafe {
        info.write(SystemInfo {
            architecture: 9, // PROCESSOR_ARCHITECTURE_AMD64
            reserved: 0,
            page_size: 4096,
            minimum_address: 0x1_0000,
            maximum_address: 0x7FFF_FFFE_FFFF,
            active_processor_mask: mask,
            number_of_processors: n,
            processor_type: 8664,
            allocation_granularity: 0x1_0000,
            processor_level: if family == 0xF { (family + ((l1.eax >> 20) & 0xFF)) as u16 } else { family as u16 },
            processor_revision: ((model << 8) | (l1.eax & 0xF)) as u16,
        });
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNativeSystemInfo(info: *mut SystemInfo) {
    // SAFETY: forwarded.
    unsafe { GetSystemInfo(info) };
}

/// The processors the process may run on (the PEB's mask) and the
/// processors there are. The process handle is not looked at: only this
/// process's can be asked.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessAffinityMask(_process: usize, process_mask: *mut usize, system_mask: *mut usize) -> i32 {
    // SAFETY: PEB fields.
    let (n, mask) = unsafe { ((peb().add(P::NUMBER_OF_PROCESSORS) as *const u32).read(), (peb().add(P::ACTIVE_PROCESS_AFFINITY_MASK) as *const usize).read()) };
    let all = if n >= usize::BITS { usize::MAX } else { (1usize << n) - 1 };
    if process_mask.is_null() || system_mask.is_null() {
        crate::error::SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: the caller's out pointers.
    unsafe {
        process_mask.write(mask);
        system_mask.write(all);
    }
    1
}

const RELATION_NUMA_NODE: u32 = 1;
const RELATION_PROCESSOR_PACKAGE: u32 = 3;
const RELATION_GROUP: u32 = 4;
const RELATION_NUMA_NODE_EX: u32 = 6;
const RELATION_ALL: u32 = 0xFFFF;
/// The relations Windows knows (RelationProcessorCore to
/// RelationProcessorModule, and RelationAll).
const RELATION_LAST: u32 = 7;
const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_GEN_FAILURE: u32 = 31;
const ERROR_NOACCESS: u32 = 998;

/// The SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX entry for `relation` on a
/// machine with `n` processors, and its size; None for a relation not
/// answered. Every entry starts with Relationship and Size.
fn processor_entry(relation: u32, n: u32) -> Option<([u8; 80], usize)> {
    let all = if n >= u64::BITS { u64::MAX } else { (1u64 << n) - 1 };
    let mut e = [0u8; 80];
    let (kind, size) = match relation {
        // GROUP_RELATIONSHIP: MaximumGroupCount and ActiveGroupCount (1),
        // 20 reserved bytes, then PROCESSOR_GROUP_INFO at 32:
        // MaximumProcessorCount, ActiveProcessorCount, 38 reserved bytes,
        // ActiveProcessorMask at 72.
        RELATION_GROUP => {
            e[8] = 1;
            e[10..12].copy_from_slice(&1u16.to_le_bytes());
            e[32] = n.min(64) as u8;
            e[33] = n.min(64) as u8;
            e[72..80].copy_from_slice(&all.to_le_bytes());
            (RELATION_GROUP, 80)
        }
        // PROCESSOR_RELATIONSHIP (Flags, EfficiencyClass, 20 reserved
        // bytes) and NUMA_NODE_RELATIONSHIP (NodeNumber 0, 18 reserved
        // bytes) both end with GroupCount at 30 and one GROUP_AFFINITY at
        // 32: the mask, then the group (0). RelationNumaNodeEx answers with
        // RelationNumaNode entries, as on Windows.
        RELATION_PROCESSOR_PACKAGE | RELATION_NUMA_NODE | RELATION_NUMA_NODE_EX => {
            e[30..32].copy_from_slice(&1u16.to_le_bytes());
            e[32..40].copy_from_slice(&all.to_le_bytes());
            (if relation == RELATION_PROCESSOR_PACKAGE { RELATION_PROCESSOR_PACKAGE } else { RELATION_NUMA_NODE }, 48)
        }
        _ => return None,
    };
    e[0..4].copy_from_slice(&kind.to_le_bytes());
    e[4..8].copy_from_slice(&(size as u32).to_le_bytes());
    Some((e, size))
}

/// The processors' layout, for three relations: RelationGroup, one
/// processor group holding every processor (Windows too has a single group
/// on machines with up to 64 processors); RelationNumaNode(Ex), one node
/// (OpOS does not tell memory nodes apart); RelationProcessorPackage, one
/// package holding every processor (the machine's topology is not read, so
/// a machine with several sockets is still described as one; the count of
/// processors, which is what the C++ library's hardware_concurrency adds
/// up, is right). Cores, caches, dies, modules and RelationAll would need
/// that topology: they fail with ERROR_CALL_NOT_IMPLEMENTED.
///
/// The length rules are Windows's (measured): no `length` is
/// ERROR_INVALID_PARAMETER; a relation that does not exist is
/// ERROR_GEN_FAILURE with a length of 0; a buffer too short is
/// ERROR_INSUFFICIENT_BUFFER with the length needed, and nothing written; a
/// null buffer long enough is ERROR_NOACCESS. Success leaves the last
/// error alone.
///
/// # Safety
/// `buffer` is null or has `*length` writable bytes; `length` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalProcessorInformationEx(relation: u32, buffer: *mut u8, length: *mut u32) -> i32 {
    if length.is_null() {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    if relation > RELATION_LAST && relation != RELATION_ALL {
        // SAFETY: the caller's length.
        unsafe { length.write(0) };
        SetLastError(ERROR_GEN_FAILURE);
        return 0;
    }
    // SAFETY: a PEB field.
    let n = unsafe { (peb().add(P::NUMBER_OF_PROCESSORS) as *const u32).read() };
    let Some((entry, size)) = processor_entry(relation, n) else {
        SetLastError(crate::error::ERROR_CALL_NOT_IMPLEMENTED);
        return 0;
    };
    // SAFETY: the caller's length.
    if (unsafe { length.read() } as usize) < size {
        // SAFETY: as above.
        unsafe { length.write(size as u32) };
        SetLastError(ERROR_INSUFFICIENT_BUFFER);
        return 0;
    }
    if buffer.is_null() {
        SetLastError(ERROR_NOACCESS);
        return 0;
    }
    // SAFETY: the caller's buffer has room (checked above), and its length.
    unsafe {
        core::ptr::copy_nonoverlapping(entry.as_ptr(), buffer, size);
        length.write(size as u32);
    }
    1
}

/// Setting the mask it already has succeeds; restricting a process to
/// fewer processors is not supported.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessAffinityMask(_process: usize, mask: usize) -> i32 {
    // SAFETY: a PEB field.
    let current = unsafe { (peb().add(P::ACTIVE_PROCESS_AFFINITY_MASK) as *const usize).read() };
    if mask == current {
        return 1;
    }
    crate::error::SetLastError(crate::error::ERROR_CALL_NOT_IMPLEMENTED);
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimeAsFileTime(ft: *mut u64) {
    let mut t = 0u64;
    // SAFETY: a valid out pointer.
    unsafe {
        nt::NtQuerySystemTime(&mut t);
        ft.write_unaligned(t);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimePreciseAsFileTime(ft: *mut u64) {
    // SAFETY: forwarded.
    unsafe { GetSystemTimeAsFileTime(ft) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryPerformanceCounter(counter: *mut i64) -> i32 {
    let mut c = 0i64;
    // SAFETY: valid out pointers.
    unsafe {
        nt::NtQueryPerformanceCounter(&mut c, core::ptr::null_mut());
        counter.write_unaligned(c);
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryPerformanceFrequency(frequency: *mut i64) -> i32 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid out pointers.
    unsafe {
        nt::NtQueryPerformanceCounter(&mut c, &mut f);
        frequency.write_unaligned(f);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTickCount64() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid out pointers.
    unsafe { nt::NtQueryPerformanceCounter(&mut c, &mut f) };
    if f <= 0 { 0 } else { (c as u128 * 1000 / f as u128) as u64 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTickCount() -> u32 {
    GetTickCount64() as u32
}

/// OSVERSIONINFOEXW.
#[repr(C)]
pub struct OsVersionInfo {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
    sp_major: u16,
    sp_minor: u16,
    suite: u16,
    product_type: u8,
    reserved: u8,
}

/// GetVersion/GetVersionEx report what Windows 10 reports to programs that
/// do not declare Windows 10 support in a manifest: 6.2, build 9200.
const COMPAT_VERSION: (u32, u32, u32) = (6, 2, 9200);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetVersionExW(info: *mut OsVersionInfo) -> i32 {
    // SAFETY: the caller's structure with its size filled in.
    unsafe {
        let size = (*info).size;
        if size != 276 && size != 284 {
            crate::error::SetLastError(122); // ERROR_INSUFFICIENT_BUFFER
            return 0;
        }
        (*info).major = COMPAT_VERSION.0;
        (*info).minor = COMPAT_VERSION.1;
        (*info).build = COMPAT_VERSION.2;
        (*info).platform = 2;
        (*info).csd = [0; 128];
        if size == 284 {
            (*info).sp_major = 0;
            (*info).sp_minor = 0;
            (*info).suite = 0x100; // VER_SUITE_SINGLEUSERTS
            (*info).product_type = 1; // VER_NT_WORKSTATION
            (*info).reserved = 0;
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetVersion() -> u32 {
    COMPAT_VERSION.2 << 16 | COMPAT_VERSION.1 << 8 | COMPAT_VERSION.0
}

// ---------------------------------------------------------- calendar time ----

const TICKS_PER_DAY: u64 = 864_000_000_000;
const TICKS_PER_MS: u64 = 10_000;
/// Days from 1601-01-01 (where FILETIME starts) to 1970-01-01.
const DAYS_1601_TO_1970: i64 = 134_774;

/// SYSTEMTIME.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

/// The proleptic Gregorian date of a day count from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// The day count from 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn system_time_of(ticks: u64) -> SystemTime {
    let days = ticks / TICKS_PER_DAY;
    let (y, m, d) = civil_from_days(days as i64 - DAYS_1601_TO_1970);
    let in_day = ticks % TICKS_PER_DAY;
    let ms = in_day / TICKS_PER_MS;
    SystemTime {
        year: y as u16,
        month: m as u16,
        // 1601-01-01 was a Monday.
        day_of_week: ((days + 1) % 7) as u16,
        day: d as u16,
        hour: (ms / 3_600_000) as u16,
        minute: (ms / 60_000 % 60) as u16,
        second: (ms / 1000 % 60) as u16,
        milliseconds: (ms % 1000) as u16,
    }
}

/// Converts a FILETIME to a SYSTEMTIME; fails for times before 1601 and
/// after the year 30827.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTime) -> i32 {
    // SAFETY: the caller's FILETIME (4-byte aligned) and SYSTEMTIME.
    let ticks = unsafe { ft.read_unaligned() };
    if ticks >= 1 << 63 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    // SAFETY: as above.
    unsafe { st.write_unaligned(system_time_of(ticks)) };
    1
}

/// Converts a SYSTEMTIME to a FILETIME; fails for a date that does not
/// exist (the day of the week is ignored).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemTimeToFileTime(st: *const SystemTime, ft: *mut u64) -> i32 {
    // SAFETY: the caller's SYSTEMTIME.
    let t = unsafe { st.read_unaligned() };
    let (y, m, d) = (i64::from(t.year), u32::from(t.month), u32::from(t.day));
    if !(1601..=30_827).contains(&y) || !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) || t.hour > 23 || t.minute > 59 || t.second > 59 || t.milliseconds > 999 {
        SetLastError(crate::error::ERROR_INVALID_PARAMETER);
        return 0;
    }
    let days = (days_from_civil(y, m, d) + DAYS_1601_TO_1970) as u64;
    let ms = ((u64::from(t.hour) * 60 + u64::from(t.minute)) * 60 + u64::from(t.second)) * 1000 + u64::from(t.milliseconds);
    // SAFETY: the caller's FILETIME.
    unsafe { ft.write_unaligned(days * TICKS_PER_DAY + ms * TICKS_PER_MS) };
    1
}

/// The current UTC date and time.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTime(st: *mut SystemTime) {
    let mut t = 0u64;
    // SAFETY: a valid out pointer; the caller's SYSTEMTIME.
    unsafe {
        nt::NtQuerySystemTime(&mut t);
        st.write_unaligned(system_time_of(t));
    }
}

/// The clock is not adjusted: 15.625 ms ticks (the Windows default), and
/// the adjustment is disabled.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSystemTimeAdjustment(adjustment: *mut u32, increment: *mut u32, disabled: *mut i32) -> i32 {
    // SAFETY: the caller's out pointers.
    unsafe {
        adjustment.write(156_250);
        increment.write(156_250);
        disabled.write(1);
    }
    1
}

/// The local date and time: OpOS has no time zones, so UTC.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLocalTime(st: *mut SystemTime) {
    // SAFETY: forwarded.
    unsafe { GetSystemTime(st) };
}
