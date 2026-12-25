//! System-wide services: NtQuerySystemInformation (the classes below),
//! NtFlushInstructionCache and NtFlushProcessWriteBuffers.

use super::{SysResult, arg};
use crate::mm::uaccess::{copy_to_user, write};
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::sys::SYSTEM_IDLE_CYCLES;

const SYSTEM_BASIC_INFORMATION: u32 = 0;
const SYSTEM_PROCESSOR_INFORMATION: u32 = 1;
const SYSTEM_PERFORMANCE_INFORMATION: u32 = 2;
const SYSTEM_TIME_OF_DAY_INFORMATION: u32 = 3;
const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
const SYSTEM_KERNEL_DEBUGGER_INFORMATION: u32 = 35;

/// SYSTEM_PROCESS_INFORMATION, each SYSTEM_THREAD_INFORMATION after it,
/// and the extension Windows 10 and later put after the threads (before
/// the image name), as measured.
const PROCESS_ENTRY: usize = 0x100;
const THREAD_ENTRY: usize = 0x50;
const PROCESS_EXTENSION: usize = 0x170;
/// SYSTEM_PERFORMANCE_INFORMATION's size, and the least a caller may ask
/// for (the structure before Windows 8 grew it).
const PERFORMANCE_SIZE: usize = 0x178;
const PERFORMANCE_MIN: usize = 0x138;
/// SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION (per CPU).
const PROCESSOR_PERFORMANCE: usize = 48;

/// KTHREAD_STATE and KWAIT_REASON values the process list reports.
const STATE_READY: u32 = 1;
const STATE_RUNNING: u32 = 2;
const STATE_TERMINATED: u32 = 4;
const STATE_WAITING: u32 = 5;
const WAIT_USER_REQUEST: u32 = 6;

fn ticks_100ns(t: u64) -> u64 {
    super::process::ticks_100ns(t)
}

/// One thread's SYSTEM_THREAD_INFORMATION.
fn thread_entry(b: &mut [u8], t: &crate::sched::Thread, pid: u64, tid: u64, kernel: u64, user: u64) {
    use crate::sched::State;
    put64(b, 0x00, ticks_100ns(kernel));
    put64(b, 0x08, ticks_100ns(user));
    put64(b, 0x10, t.created);
    put64(b, 0x28, pid);
    put64(b, 0x30, tid);
    put32(b, 0x38, u32::from(t.priority()));
    put32(b, 0x3C, u32::from(super::threadinfo::reported_base(t)));
    put32(b, 0x40, t.switches.load(core::sync::atomic::Ordering::Relaxed) as u32);
    let (state, reason) = match t.state() {
        State::Ready => (STATE_READY, 0),
        State::Running => (STATE_RUNNING, 0),
        State::Blocked | State::Sleeping => (STATE_WAITING, WAIT_USER_REQUEST),
        State::Dead => (STATE_TERMINATED, 0),
    };
    put32(b, 0x44, state);
    put32(b, 0x48, reason);
}

/// What one entry of the process list says about a process.
struct Entry {
    pid: u64,
    parent: u64,
    name: Vec<u16>,
    created: u64,
    kernel: u64,
    user: u64,
    cycles: u64,
    switches: u64,
    priority: u32,
    session: u32,
    handles: u32,
    peak_threads: u32,
    memory: crate::mm::aspace::Counters,
    /// (thread, its id as reported, kernel, user TSC ticks).
    threads: Vec<(Arc<crate::sched::Thread>, u64, u64, u64)>,
}

/// Every process as SystemProcessInformation lists it: the idle process
/// (id 0, one thread per CPU), the System process (id 4, the kernel's
/// own threads), then every live process in the order they were made.
fn entries() -> Vec<Entry> {
    let boot = crate::time::boot_filetime();
    let all = crate::sched::threads();
    let mut out = Vec::new();
    // The idle process: each CPU's idle thread, its time the CPU's idle
    // time.
    let mut idle = Entry {
        pid: 0,
        parent: 0,
        name: Vec::new(),
        created: boot,
        kernel: 0,
        user: 0,
        cycles: 0,
        switches: 0,
        priority: 0,
        session: 0,
        handles: 0,
        peak_threads: 0,
        memory: Default::default(),
        threads: Vec::new(),
    };
    for c in crate::percpu::online() {
        let ticks = c.stats.idle_ticks();
        if let Some(t) = all.iter().find(|t| t.is_idle() && t.affinity == Some(c.index)) {
            idle.threads.push((t.clone(), 0, ticks, 0));
        }
        idle.kernel += ticks;
    }
    idle.cycles = idle.kernel;
    out.push(idle);
    // The System process: the kernel's threads.
    let mut system = Entry {
        pid: 4,
        parent: 0,
        name: "System".encode_utf16().collect(),
        created: boot,
        kernel: 0,
        user: 0,
        cycles: 0,
        switches: 0,
        priority: 8,
        session: 0,
        handles: 0,
        peak_threads: 0,
        memory: Default::default(),
        threads: Vec::new(),
    };
    for t in all.iter().filter(|t| !t.is_user() && !t.is_idle()) {
        let (k, u) = t.times();
        system.kernel += k;
        system.user += u;
        system.switches += t.switches.load(core::sync::atomic::Ordering::Relaxed);
        system.threads.push((t.clone(), t.id, k, u));
    }
    system.threads.sort_by_key(|x| x.1);
    system.cycles = system.kernel + system.user;
    system.peak_threads = system.threads.len() as u32;
    out.push(system);
    drop(all);
    for p in crate::proc::processes() {
        let times = p.times();
        let threads: Vec<_> = p
            .threads()
            .into_iter()
            .map(|t| {
                let (k, u) = t.times();
                let id = t.id;
                (t, id, k, u)
            })
            .collect();
        out.push(Entry {
            pid: p.pid,
            parent: p.parent,
            name: p.name.encode_utf16().collect(),
            created: p.created,
            kernel: times.kernel,
            user: times.user,
            cycles: times.kernel + times.user,
            switches: times.switches,
            priority: u32::from(p.base_priority()),
            session: 1,
            handles: p.handles.lock().len() as u32,
            peak_threads: p.peak_threads() as u32,
            memory: p.aspace.counters(),
            threads,
        });
    }
    out
}

/// The process list (SystemProcessInformation) for a buffer at `base`:
/// image names point into the buffer.
fn process_list(base: u64) -> Vec<u8> {
    let list = entries();
    let size = |e: &Entry| {
        let name = if e.name.is_empty() { 0 } else { (2 * (e.name.len() + 1)).next_multiple_of(8) };
        PROCESS_ENTRY + THREAD_ENTRY * e.threads.len() + PROCESS_EXTENSION + name
    };
    let total: usize = list.iter().map(size).sum();
    let mut b = alloc::vec![0u8; total];
    let mut at = 0;
    for (i, e) in list.iter().enumerate() {
        let n = size(e);
        let x = &mut b[at..at + n];
        if i + 1 < list.len() {
            put32(x, 0x00, n as u32);
        }
        put32(x, 0x04, e.threads.len() as u32);
        let m = &e.memory;
        put64(x, 0x08, m.private_working_set);
        put32(x, 0x14, e.peak_threads);
        put64(x, 0x18, e.cycles);
        put64(x, 0x20, e.created);
        put64(x, 0x28, ticks_100ns(e.user));
        put64(x, 0x30, ticks_100ns(e.kernel));
        let name_at = PROCESS_ENTRY + THREAD_ENTRY * e.threads.len() + PROCESS_EXTENSION;
        if !e.name.is_empty() {
            let len = (2 * e.name.len()) as u32;
            // MaximumLength: the name and its NUL, rounded up to eight
            // bytes (the room it has before the next entry), as measured.
            put32(x, 0x38, len | (len + 2).next_multiple_of(8) << 16);
            put64(x, 0x40, base + (at + name_at) as u64);
            for (k, u) in e.name.iter().enumerate() {
                x[name_at + 2 * k..name_at + 2 * k + 2].copy_from_slice(&u.to_le_bytes());
            }
        }
        put32(x, 0x48, e.priority);
        put64(x, 0x50, e.pid);
        put64(x, 0x58, e.parent);
        put32(x, 0x60, e.handles);
        put32(x, 0x64, e.session);
        put64(x, 0x70, m.peak_virtual_size);
        put64(x, 0x78, m.virtual_size);
        put32(x, 0x80, m.faults.min(u64::from(u32::MAX)) as u32);
        put64(x, 0x88, m.peak_working_set);
        put64(x, 0x90, m.working_set);
        put64(x, 0xB8, m.commit);
        put64(x, 0xC0, m.peak_commit);
        put64(x, 0xC8, m.commit);
        for (k, (t, tid, kernel, user)) in e.threads.iter().enumerate() {
            let o = PROCESS_ENTRY + THREAD_ENTRY * k;
            thread_entry(&mut x[o..o + THREAD_ENTRY], t, e.pid, *tid, *kernel, *user);
        }
        // The extension: only its context switch count.
        put64(x, PROCESS_ENTRY + THREAD_ENTRY * e.threads.len() + 0x28, e.switches);
        at += n;
    }
    b
}

/// SYSTEM_PERFORMANCE_INFORMATION with what OpOS counts: idle time,
/// available and committed pages, the commit limit and peak, page faults,
/// context switches and system calls (the cache, pool and I/O counters
/// stay 0).
fn performance() -> Vec<u8> {
    let mut b = alloc::vec![0u8; PERFORMANCE_SIZE];
    let idle: u64 = crate::percpu::online().map(|c| c.stats.idle_ticks()).sum();
    let switches: u64 = crate::percpu::online().map(|c| c.stats.context_switches.load(core::sync::atomic::Ordering::Relaxed)).sum();
    let free = crate::mm::pmm::stats().free / crate::mm::PAGE_SIZE;
    let (committed, limit) = crate::mm::aspace::commit_stats();
    let u32_of = |v: u64| v.min(u64::from(u32::MAX)) as u32;
    put64(&mut b, 0x00, ticks_100ns(idle));
    put32(&mut b, 0x2C, u32_of(free));
    put32(&mut b, 0x30, u32_of(committed));
    put32(&mut b, 0x34, u32_of(limit));
    put32(&mut b, 0x38, u32_of(crate::mm::aspace::peak_commit().max(committed)));
    put32(&mut b, 0x3C, u32_of(crate::mm::aspace::total_faults()));
    put32(&mut b, 0x128, u32_of(switches));
    put32(&mut b, 0x134, u32_of(super::count()));
    put64(&mut b, 0x148, free);
    b
}

/// SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION for each CPU: idle, kernel
/// (the idle time included, as on Windows) and user time, and the
/// interrupts it took (no DPC or interrupt time is counted).
fn processor_performance() -> Vec<u8> {
    let now = crate::arch::cpu::rdtsc();
    let mut b = Vec::new();
    for c in crate::percpu::online() {
        let mut e = [0u8; PROCESSOR_PERFORMANCE];
        let up = now.saturating_sub(c.stats.online_tsc.load(core::sync::atomic::Ordering::Relaxed));
        let user = c.stats.user_ticks().min(up);
        let idle = c.stats.idle_ticks().min(up - user);
        put64(&mut e, 0, ticks_100ns(idle));
        put64(&mut e, 8, ticks_100ns(up - user));
        put64(&mut e, 16, ticks_100ns(user));
        put32(&mut e, 40, c.stats.interrupts.load(core::sync::atomic::Ordering::Relaxed) as u32);
        b.extend_from_slice(&e);
    }
    b
}

/// How a class takes the caller's length (as measured on Windows).
enum Fit {
    /// Exactly the size.
    Exact,
    /// Up to the size: that many bytes are returned.
    UpTo,
    /// At least the size.
    AtLeast,
    /// At least this many bytes: up to the size is returned.
    Min(usize),
    /// A non-zero multiple of this many bytes: up to the size is returned.
    Multiple(usize),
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
/// SystemPerformanceInformation, SystemTimeOfDayInformation,
/// SystemProcessInformation, SystemProcessorPerformanceInformation and
/// SystemKernelDebuggerInformation, with Windows's sizes and length rules
/// (measured); any other class is STATUS_INVALID_INFO_CLASS (the out
/// length untouched, as on Windows).
pub fn query_system_information(f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    let (class, buf, len, out_len) = (arg(f, 0)? as u32, arg(f, 1)?, arg(f, 2)? as u32 as usize, arg(f, 3)?);
    if matches!(class, SYSTEM_PERFORMANCE_INFORMATION | SYSTEM_PROCESS_INFORMATION | SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION) && buf % 4 != 0 {
        return Err(DATATYPE_MISALIGNMENT);
    }
    let (data, fit): (Vec<u8>, Fit) = match class {
        SYSTEM_PERFORMANCE_INFORMATION => (performance(), Fit::Min(PERFORMANCE_MIN)),
        SYSTEM_PROCESS_INFORMATION => (process_list(buf), Fit::AtLeast),
        SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION => (processor_performance(), Fit::Multiple(PROCESSOR_PERFORMANCE)),
        SYSTEM_IDLE_CYCLES => (crate::percpu::online().flat_map(|c| c.stats.idle_ticks().to_le_bytes()).collect(), Fit::AtLeast),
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
        Fit::Min(min) if len >= min => len.min(size),
        Fit::Multiple(unit) if len != 0 && len % unit == 0 => len.min(size),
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
/// OpGenRandom(buffer, length).
pub fn gen_random(f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    let (buffer, length) = (arg(f, 0)?, arg(f, 1)? as u32 as u64);
    let mut chunk = [0u8; 256];
    let mut done = 0u64;
    while done < length {
        let n = (length - done).min(chunk.len() as u64) as usize;
        crate::random::fill(&mut chunk[..n]);
        let to = buffer.checked_add(done).ok_or(ACCESS_VIOLATION)?;
        copy_to_user(to, &chunk[..n])?;
        done += n as u64;
    }
    chunk.fill(0);
    Ok(SUCCESS)
}

pub fn flush_process_write_buffers(_f: &crate::arch::idt::InterruptFrame, _p: &Arc<Process>) -> SysResult {
    crate::smp::serialize_all_cpus();
    Ok(SUCCESS)
}
