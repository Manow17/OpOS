//! The processors: how many there are, which share a core or a cache, and the
//! one group and one memory node they are all in.
//!
//! Cores and caches are what CPUID tells the processor that is asked; the
//! others are taken to be like it, numbered in the order of their cores. All
//! are said to be in one package, and OpOS does not tell memory nodes apart.
//!
//! Measured on Windows 11 (k32cpu.c): a relation that does not exist is
//! ERROR_GEN_FAILURE with a length of 0; a buffer too short is
//! ERROR_INSUFFICIENT_BUFFER with the length needed, and nothing written; a
//! null one that is long enough is ERROR_NOACCESS.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError};
use crate::nt::peb;
use crate::system::cpuid;
use alloc::vec::Vec;
use opos_winabi::peb as P;

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
const ERROR_GEN_FAILURE: u32 = 31;
const ERROR_NOACCESS: u32 = 998;
const ERROR_NOT_FOUND: u32 = 1168;

/// LOGICAL_PROCESSOR_RELATIONSHIP.
mod relation {
    pub const CORE: u32 = 0;
    pub const NUMA_NODE: u32 = 1;
    pub const CACHE: u32 = 2;
    pub const PACKAGE: u32 = 3;
    pub const GROUP: u32 = 4;
    pub const DIE: u32 = 5;
    pub const NUMA_NODE_EX: u32 = 6;
    pub const MODULE: u32 = 7;
    pub const ALL: u32 = 0xFFFF;
}

/// ALL_PROCESSOR_GROUPS.
const ALL_GROUPS: u16 = 0xFFFF;
/// NUMA_NO_PREFERRED_NODE.
const NO_NODE: u32 = u32::MAX;

pub fn processor_count() -> u32 {
    // SAFETY: a PEB field.
    unsafe { (peb().add(P::NUMBER_OF_PROCESSORS) as *const u32).read() }.clamp(1, usize::BITS)
}

/// The processors `from..to` as a mask.
fn mask(from: u32, to: u32) -> u64 {
    (from..to.min(u64::BITS)).fold(0, |m, i| m | 1 << i)
}

/// A mask of all processors.
pub fn all_processors() -> u64 {
    mask(0, processor_count())
}

// ------------------------------------------------------------ CPUID ----

/// A cache, and the number of processors that share one.
struct Cache {
    level: u8,
    /// PROCESSOR_CACHE_TYPE.
    kind: u8,
    /// 0xFF: a line can be anywhere.
    ways: u8,
    line: u16,
    size: u32,
    shared_by: u32,
}

/// AMD's topology leaves are there.
fn has_amd_topology() -> bool {
    cpuid(0x8000_0000, 0).eax >= 0x8000_001E && cpuid(0x8000_0001, 0).ecx & (1 << 22) != 0
}

pub(crate) fn threads_per_core() -> u32 {
    let last = cpuid(0, 0).eax;
    let by_level = if last >= 0xB { cpuid(0xB, 0).ebx & 0xFFFF } else { 0 };
    let threads = if by_level != 0 {
        by_level
    } else if has_amd_topology() {
        (cpuid(0x8000_001E, 0).ebx >> 8 & 0xFF) + 1
    } else {
        1
    };
    threads.clamp(1, processor_count())
}

/// The caches the processor reaches.
fn caches() -> Vec<Cache> {
    let leaf = if has_amd_topology() { 0x8000_001D } else { 4 };
    let told = if leaf == 4 && cpuid(0, 0).eax < 4 { Vec::new() } else { caches_of(leaf) };
    if told.is_empty() { old_amd_caches() } else { told }
}

/// The caches of leaf 4 or AMD's leaf like it.
fn caches_of(leaf: u32) -> Vec<Cache> {
    const MAX_CACHES: u32 = 8;
    let read = |i| {
        let r = cpuid(leaf, i);
        // CPUID's types are data, instructions and both; Windows's both,
        // instructions and data.
        let kind = match r.eax & 0x1F {
            1 => 2,
            2 => 1,
            3 => 0,
            _ => return None,
        };
        let line = (r.ebx & 0xFFF) + 1;
        let partitions = (r.ebx >> 12 & 0x3FF) + 1;
        let ways = (r.ebx >> 22) + 1;
        Some(Cache {
            level: (r.eax >> 5 & 7) as u8,
            kind,
            ways: if r.eax & (1 << 9) != 0 { 0xFF } else { ways.min(0xFE) as u8 },
            line: line as u16,
            size: line.wrapping_mul(partitions).wrapping_mul(ways).wrapping_mul(r.ecx.wrapping_add(1)),
            shared_by: ((r.eax >> 14 & 0xFFF) + 1).next_power_of_two(),
        })
    };
    (0..MAX_CACHES).map_while(read).collect()
}

/// The caches as AMD processors without those leaves tell them: two for each
/// core and the third for all.
fn old_amd_caches() -> Vec<Cache> {
    if cpuid(0x8000_0000, 0).eax < 0x8000_0006 {
        return Vec::new();
    }
    let (first, others) = (cpuid(0x8000_0005, 0), cpuid(0x8000_0006, 0));
    // The number of ways is a code in the leaf of the second and third.
    let ways = |r: u32| match r >> 12 & 0xF {
        code @ 0..=4 => code as u8,
        6 => 8,
        8 => 16,
        0xA => 32,
        0xB => 48,
        0xC => 64,
        0xD => 96,
        0xE => 128,
        _ => 0xFF,
    };
    let cache = |level, kind, ways, r: u32, size, shared_by: u32| Cache { level, kind, ways, line: (r & 0xFF) as u16, size, shared_by };
    let (core, all) = (threads_per_core().next_power_of_two(), processor_count().next_power_of_two());
    let mut found = alloc::vec![
        cache(1, 2, (first.ecx >> 16) as u8, first.ecx, (first.ecx >> 24) << 10, core),
        cache(1, 1, (first.edx >> 16) as u8, first.edx, (first.edx >> 24) << 10, core),
        cache(2, 0, ways(others.ecx), others.ecx, (others.ecx >> 16) << 10, core),
        cache(3, 0, ways(others.edx), others.edx, (others.edx >> 18) << 19, all),
    ];
    found.retain(|c| c.size != 0);
    found
}

// -------------------------------------------------- the two layouts ----

/// What one entry says: its relation, its processors, and for a cache which.
struct Entry<'a> {
    relation: u32,
    mask: u64,
    cache: Option<&'a Cache>,
}

/// Everything there is to say, in Windows's order: the package, each core with
/// its caches, the node and the group.
fn entries(caches: &[Cache]) -> Vec<Entry<'_>> {
    let (n, threads, all) = (processor_count(), threads_per_core(), all_processors());
    let whole = |relation| Entry { relation, mask: all, cache: None };
    let mut out = Vec::new();
    out.push(whole(relation::PACKAGE));
    out.push(whole(relation::DIE));
    for first in (0..n).step_by(threads as usize) {
        for relation in [relation::CORE, relation::MODULE] {
            out.push(Entry { relation, mask: mask(first, first + threads), cache: None });
        }
        for c in caches {
            // A cache is told with the first core it serves.
            for start in (first..n.min(first + threads)).filter(|i| i % c.shared_by == 0) {
                out.push(Entry { relation: relation::CACHE, mask: mask(start, n.min(start + c.shared_by)), cache: Some(c) });
            }
        }
    }
    out.push(whole(relation::NUMA_NODE));
    out.push(whole(relation::GROUP));
    out
}

/// SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX: Relationship and Size, then what
/// belongs to the relation.
fn extended(e: &Entry) -> Vec<u8> {
    let size = match e.relation {
        relation::GROUP => 80,
        relation::CACHE => 56,
        _ => 48,
    };
    let mut b = alloc::vec![0u8; size];
    b[0..4].copy_from_slice(&e.relation.to_le_bytes());
    b[4..8].copy_from_slice(&(size as u32).to_le_bytes());
    match (e.relation, e.cache) {
        // GROUP_RELATIONSHIP: MaximumGroupCount and ActiveGroupCount, then at
        // 32 PROCESSOR_GROUP_INFO: MaximumProcessorCount,
        // ActiveProcessorCount, and at 72 the mask.
        (relation::GROUP, _) => {
            b[8] = 1;
            b[10] = 1;
            b[32] = e.mask.count_ones() as u8;
            b[33] = b[32];
            b[72..80].copy_from_slice(&e.mask.to_le_bytes());
        }
        // CACHE_RELATIONSHIP: at 38 GroupCount and at 40 one GROUP_AFFINITY.
        (_, Some(c)) => {
            b[8] = c.level;
            b[9] = c.ways;
            b[10..12].copy_from_slice(&c.line.to_le_bytes());
            b[12..16].copy_from_slice(&c.size.to_le_bytes());
            b[16] = c.kind;
            b[38] = 1;
            b[40..48].copy_from_slice(&e.mask.to_le_bytes());
        }
        // PROCESSOR_RELATIONSHIP and NUMA_NODE_RELATIONSHIP: at 30 GroupCount
        // and at 32 one GROUP_AFFINITY. A core with several threads has the
        // flag LTP_PC_SMT.
        _ => {
            b[8] = u8::from(e.relation == relation::CORE && e.mask.count_ones() > 1);
            b[30] = 1;
            b[32..40].copy_from_slice(&e.mask.to_le_bytes());
        }
    }
    b
}

/// SYSTEM_LOGICAL_PROCESSOR_INFORMATION; None for a relation it does not know.
fn plain(e: &Entry) -> Option<Vec<u8>> {
    if !matches!(e.relation, relation::CORE | relation::NUMA_NODE | relation::CACHE | relation::PACKAGE) {
        return None;
    }
    let mut b = alloc::vec![0u8; 32];
    b[0..8].copy_from_slice(&e.mask.to_le_bytes());
    b[8..12].copy_from_slice(&e.relation.to_le_bytes());
    match e.cache {
        // CACHE_DESCRIPTOR.
        Some(c) => {
            b[16] = c.level;
            b[17] = c.ways;
            b[18..20].copy_from_slice(&c.line.to_le_bytes());
            b[20..24].copy_from_slice(&c.size.to_le_bytes());
            b[24] = c.kind;
        }
        None => b[16] = u8::from(e.relation == relation::CORE && e.mask.count_ones() > 1),
    }
    Some(b)
}

/// Gives `data` by Windows's rules for the length.
///
/// # Safety
/// `buffer` is null or has `*length` writable bytes; `length` is writable.
unsafe fn give(data: &[u8], buffer: *mut u8, length: *mut u32) -> i32 {
    // SAFETY: the caller's contract; the buffer is written only if it is long
    // enough.
    unsafe {
        let have = length.read() as usize;
        if have < data.len() || !buffer.is_null() {
            length.write(data.len() as u32);
        }
        if have < data.len() {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        if buffer.is_null() {
            SetLastError(ERROR_NOACCESS);
            return 0;
        }
        core::ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len());
    }
    1
}

/// # Safety
/// `buffer` is null or has `*length` writable bytes; `length` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalProcessorInformationEx(relation: u32, buffer: *mut u8, length: *mut u32) -> i32 {
    if length.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    // RelationNumaNodeEx answers with RelationNumaNode.
    let asked = if relation == relation::NUMA_NODE_EX { relation::NUMA_NODE } else { relation };
    if asked > relation::MODULE && asked != relation::ALL {
        // SAFETY: the caller's length.
        unsafe { length.write(0) };
        SetLastError(ERROR_GEN_FAILURE);
        return 0;
    }
    let caches = caches();
    let wanted = |e: &&Entry| asked == relation::ALL || e.relation == asked;
    let data: Vec<u8> = entries(&caches).iter().filter(wanted).flat_map(extended).collect();
    // SAFETY: the caller's contract.
    unsafe { give(&data, buffer, length) }
}

/// # Safety
/// As [`GetLogicalProcessorInformationEx`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLogicalProcessorInformation(buffer: *mut u8, length: *mut u32) -> i32 {
    if length.is_null() {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    let caches = caches();
    let data: Vec<u8> = entries(&caches).iter().filter_map(plain).flatten().collect();
    // SAFETY: the caller's contract.
    unsafe { give(&data, buffer, length) }
}

// ------------------------------------------------------------ groups ----

/// PROCESSOR_NUMBER.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ProcessorNumber {
    pub group: u16,
    pub number: u8,
    pub reserved: u8,
}

/// GROUP_AFFINITY.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GroupAffinity {
    pub mask: u64,
    pub group: u16,
    pub reserved: [u16; 3],
}

/// `value`, or a failure with ERROR_INVALID_PARAMETER.
fn checked(good: bool, value: u32) -> u32 {
    if !good {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    if good { value } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveProcessorCount(group: u16) -> u32 {
    checked(group == 0 || group == ALL_GROUPS, processor_count())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMaximumProcessorCount(group: u16) -> u32 {
    GetActiveProcessorCount(group)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetActiveProcessorGroupCount() -> u16 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMaximumProcessorGroupCount() -> u16 {
    1
}

/// The processors' only group, for any process.
///
/// # Safety
/// `count` is writable; `groups` has `*count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessGroupAffinity(process: usize, count: *mut u16, groups: *mut u16) -> i32 {
    if crate::child::basic(process).is_none() {
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let room = count.read();
        count.write(1);
        if room == 0 {
            SetLastError(ERROR_INSUFFICIENT_BUFFER);
            return 0;
        }
        groups.write(0);
    }
    1
}

// ------------------------------------------------------------- nodes ----

/// Writes `value` if `good`, else `bad`, and fails with
/// ERROR_INVALID_PARAMETER.
///
/// # Safety
/// `out` is writable.
unsafe fn answer<T>(good: bool, out: *mut T, value: T, bad: Option<T>) -> i32 {
    if let Some(v) = if good { Some(value) } else { bad } {
        // SAFETY: the caller's contract.
        unsafe { out.write_unaligned(v) };
    }
    checked(good, 1) as i32
}

/// # Safety
/// `node` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaHighestNodeNumber(node: *mut u32) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { answer(true, node, 0, None) }
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaNodeProcessorMask(node: u8, out: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { answer(node == 0, out, all_processors(), None) }
}

/// # Safety
/// `out` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaNodeProcessorMaskEx(node: u16, out: *mut GroupAffinity) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { answer(node == 0, out, GroupAffinity { mask: all_processors(), ..Default::default() }, None) }
}

/// # Safety
/// `node` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaProcessorNode(processor: u8, node: *mut u8) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { answer(u32::from(processor) < processor_count(), node, 0, Some(u8::MAX)) }
}

/// # Safety
/// `processor` is a PROCESSOR_NUMBER; `node` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaProcessorNodeEx(processor: *const ProcessorNumber, node: *mut u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let p = processor.read_unaligned();
        answer(p.group == 0 && u32::from(p.number) < processor_count(), node, 0, Some(u16::MAX))
    }
}

/// # Safety
/// `node` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaProximityNode(proximity: u32, node: *mut u8) -> i32 {
    if proximity != 0 {
        SetLastError(ERROR_NOT_FOUND);
        return 0;
    }
    // SAFETY: the caller's contract.
    unsafe { answer(true, node, 0, None) }
}

/// The only node's free memory is the machine's.
///
/// # Safety
/// `bytes` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaAvailableMemoryNodeEx(node: u16, bytes: *mut u64) -> i32 {
    let Some(free) = crate::procinfo::available_memory() else { return 0 };
    // SAFETY: the caller's contract.
    unsafe { answer(node == 0, bytes, free, None) }
}

/// # Safety
/// `bytes` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumaAvailableMemoryNode(node: u8, bytes: *mut u64) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { GetNumaAvailableMemoryNodeEx(u16::from(node), bytes) }
}

/// VirtualAllocEx, which the node can only fail: it is there or not.
#[unsafe(no_mangle)]
pub extern "system" fn VirtualAllocExNuma(process: usize, addr: usize, size: usize, kind: u32, protect: u32, node: u32) -> usize {
    if node != 0 && node != NO_NODE {
        SetLastError(ERROR_INVALID_PARAMETER);
        return 0;
    }
    crate::remote::VirtualAllocEx(process, addr, size, kind, protect)
}
