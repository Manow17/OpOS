//! The processes and how busy the processors are, as the kernel reports
//! them (NtQuerySystemInformation: SystemProcessInformation for the
//! processes, SystemProcessorPerformanceInformation for the processors)
//! and GlobalMemoryStatusEx for memory. Each sample is compared with the
//! one before: a process's CPU is the share of all the processors' time
//! since then that its threads ran.

use crate::gpu::{Gpus, Use};
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winapp::sys::*;

const SYSTEM_PROCESS_INFORMATION: u32 = 5;
const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: u32 = 8;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;

/// A process as one sample saw it.
#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u64,
    pub name: String,
    pub threads: u32,
    /// Its working set, bytes.
    pub memory: u64,
    /// Percent of all the processors' time since the sample before.
    pub cpu: u32,
    pub gpu: Use,
    /// Processor time used so far (kernel and user, 100 ns), and when the
    /// process was made (to tell a new process with a reused id).
    time: u64,
    created: u64,
}

/// What one sample saw.
pub struct Sample {
    pub procs: Vec<Proc>,
    /// Percent of all the processors' time since the sample before that
    /// they were busy.
    pub cpu: u32,
    /// Physical memory: total and in use, bytes.
    pub memory_total: u64,
    pub memory_used: u64,
}

/// Takes samples, each compared with the one before.
pub struct Sampler {
    buf: Vec<u8>,
    cpus: u32,
    before: Vec<(u64, u64, u64)>,
    /// The processors' busy and total time at the sample before (100 ns).
    busy: u64,
    total: u64,
}

impl Sampler {
    pub fn new() -> Sampler {
        Sampler { buf: vec![0; 64 * 1024], cpus: processors(), before: Vec::new(), busy: 0, total: 0 }
    }

    /// NtQuerySystemInformation of `class` into the buffer, made larger
    /// until it fits; the bytes written.
    fn query(&mut self, class: u32) -> Option<usize> {
        loop {
            let mut need = 0u32;
            // SAFETY: a buffer of its length, 8-byte aligned (a Vec<u8>
            // from the heap, whose blocks are 16-byte aligned).
            let s = unsafe { NtQuerySystemInformation(class, self.buf.as_mut_ptr(), self.buf.len() as u32, &mut need) };
            if s == STATUS_INFO_LENGTH_MISMATCH && (need as usize) > self.buf.len() && need < 64 << 20 {
                self.buf.resize(need as usize + 16 * 1024, 0);
                continue;
            }
            return (s >= 0).then_some(need as usize);
        }
    }

    /// The processors' (busy, total) time so far: total is kernel (which
    /// includes idle) and user time, busy that less the idle time.
    fn processors(&mut self) -> (u64, u64) {
        let len = (self.cpus as usize * 48).max(48);
        if self.buf.len() < len {
            self.buf.resize(len, 0);
        }
        let mut need = 0u32;
        // SAFETY: a buffer of at least `len` bytes.
        let s = unsafe { NtQuerySystemInformation(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, self.buf.as_mut_ptr(), len as u32, &mut need) };
        if s < 0 {
            return (self.busy, self.total);
        }
        let (mut idle, mut total) = (0u64, 0u64);
        for c in self.buf[..need as usize].chunks_exact(48) {
            let q = |o: usize| u64::from_le_bytes(c[o..o + 8].try_into().unwrap());
            idle += q(0);
            total += q(8) + q(16);
        }
        (total.saturating_sub(idle), total)
    }

    /// A new sample, of `gpus` too.
    pub fn sample(&mut self, gpus: &mut Gpus) -> Sample {
        let (busy, total) = self.processors();
        let (d_busy, d_total) = (busy.saturating_sub(self.busy), total.saturating_sub(self.total));
        let first = self.total == 0;
        self.busy = busy;
        self.total = total;
        let cpu = if first || d_total == 0 { 0 } else { ((d_busy * 100 + d_total / 2) / d_total).min(100) as u32 };
        let mut procs = Vec::new();
        if let Some(n) = self.query(SYSTEM_PROCESS_INFORMATION) {
            let b = &self.buf[..n];
            let mut at = 0usize;
            while at + 0x100 <= b.len() {
                let e = &b[at..];
                let d = |o: usize| u32::from_le_bytes(e[o..o + 4].try_into().unwrap());
                let q = |o: usize| u64::from_le_bytes(e[o..o + 8].try_into().unwrap());
                let pid = q(0x50);
                let len = usize::from(u16::from_le_bytes([e[0x38], e[0x39]])) / 2;
                let ptr = q(0x40) as usize;
                // The name is in the buffer, after the entry's threads.
                let base = self.buf.as_ptr() as usize;
                let name = if ptr >= base && ptr + 2 * len <= base + n {
                    let off = ptr - base;
                    let units: Vec<u16> = self.buf[off..off + 2 * len].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                    String::from_utf16_lossy(&units)
                } else if pid == 0 {
                    String::from("System Idle Process")
                } else {
                    String::new()
                };
                procs.push(Proc { pid, name, threads: d(4), memory: q(0x90), cpu: 0, gpu: Use::default(), time: q(0x28) + q(0x30), created: q(0x20) });
                let next = d(0) as usize;
                if next == 0 {
                    break;
                }
                at += next;
            }
        }
        // CPU: the time each process ran since the sample before, of all
        // the processors' time since then.
        for p in &mut procs {
            let was = self.before.iter().find(|b| b.0 == p.pid && b.1 == p.created);
            p.cpu = match was {
                Some(&(_, _, t)) if d_total > 0 => ((p.time.saturating_sub(t) * 100 + d_total / 2) / d_total).min(100) as u32,
                _ => 0,
            };
        }
        self.before = procs.iter().map(|p| (p.pid, p.created, p.time)).collect();
        let (memory_total, avail) = memory();
        let uses = gpus.sample(procs.iter().map(|p| p.pid), memory_total);
        procs.iter_mut().zip(uses).for_each(|(p, u)| p.gpu = u);
        Sample { procs, cpu, memory_total, memory_used: memory_total.saturating_sub(avail) }
    }
}
