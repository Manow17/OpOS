//! How busy the GPUs are, and what each process has them do: the kernel's
//! figures, each sample compared with the one before.
//!
//! The kernel counts the time of a GPU's engines. The software GPU has none:
//! it draws on the program's own threads, so its work is in the CPU's column
//! and only its memory is told here.

use crate::figures;
use crate::graph::History;
use alloc::string::String;
use alloc::vec::Vec;
use opos_winabi::gpu::{Adapter, Figures, KIND_SOFTWARE};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn QueryPerformanceCounter(t: *mut u64) -> i32;
    fn QueryPerformanceFrequency(f: *mut u64) -> i32;
}

/// 100 ns since some moment.
fn now() -> u64 {
    let (mut t, mut f) = (0, 0);
    // SAFETY: valid out pointers.
    unsafe {
        QueryPerformanceCounter(&mut t);
        QueryPerformanceFrequency(&mut f);
    }
    (u128::from(t) * 10_000_000 / u128::from(f.max(1))) as u64
}

pub struct Gpu {
    pub adapter: Adapter,
    pub name: String,
    /// Of all processes, now.
    pub figures: Figures,
    /// Percent of its engines' time, by QUEUE_*.
    pub busy: [History; 3],
    /// Percent of the PC's memory.
    pub memory: History,
}

impl Gpu {
    /// Whether the kernel can tell what its engines do.
    pub fn has_engines(&self) -> bool {
        self.adapter.kind != KIND_SOFTWARE
    }

    /// Percent of each kind's engines that was used between two figures.
    fn shares(&self, before: &Figures, after: &Figures, time: u64) -> [u32; 3] {
        core::array::from_fn(|i| {
            let all = (time * u64::from(self.adapter.queues[i])).max(1);
            ((after.busy[i].saturating_sub(before.busy[i]) * 100 + all / 2) / all).min(100) as u32
        })
    }
}

/// What a process has the GPUs do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Use {
    /// Percent of the engine it uses most.
    pub busy: u32,
    pub memory: u64,
}

pub struct Gpus {
    kernel: Option<figures::Gpus>,
    pub all: Vec<Gpu>,
    /// Each process's figures at the sample before, a GPU after the other.
    before: Vec<(u64, Vec<Figures>)>,
    /// When the last sample was, and the one before it (100 ns).
    pub at: u64,
    pub since: u64,
}

impl Gpus {
    pub fn new() -> Gpus {
        let kernel = figures::Gpus::open();
        let all = kernel.iter().flat_map(figures::Gpus::adapters).map(|adapter| {
            let len = adapter.name.iter().position(|c| *c == 0).unwrap_or(adapter.name.len());
            let figures = kernel.as_ref().map(|k| k.figures(adapter.id, 0)).unwrap_or(figures::NONE);
            Gpu { adapter, name: String::from_utf16_lossy(&adapter.name[..len]), figures, busy: Default::default(), memory: History::default() }
        });
        Gpus { all: all.collect(), kernel, before: Vec::new(), at: now(), since: 0 }
    }

    /// The process in Game Mode, if there is one.
    pub fn game(&self) -> Option<u64> {
        self.kernel.as_ref().map(figures::Gpus::game).filter(|&pid| pid != 0)
    }

    /// A new sample; what each of `processes` does, in their order.
    pub fn sample(&mut self, processes: impl Iterator<Item = u64>, memory_total: u64) -> Vec<Use> {
        let Some(kernel) = &self.kernel else { return processes.map(|_| Use::default()).collect() };
        (self.since, self.at) = (self.at, now());
        let time = self.at.saturating_sub(self.since);
        for gpu in &mut self.all {
            let now = kernel.figures(gpu.adapter.id, 0);
            let shares = gpu.shares(&gpu.figures, &now, time);
            for (history, share) in gpu.busy.iter_mut().zip(shares) {
                history.push(share);
            }
            gpu.memory.push((now.memory * 100 / memory_total.max(1)) as u32);
            gpu.figures = now;
        }
        let after: Vec<(u64, Vec<Figures>)> = processes.map(|pid| (pid, self.all.iter().map(|g| kernel.figures(g.adapter.id, pid)).collect())).collect();
        let uses = after.iter().map(|(pid, now)| {
            // (The kernel takes process 0 for all of them.)
            if *pid == 0 {
                return Use::default();
            }
            // Of a process that is new, all it did is new.
            let before = self.before.iter().find(|b| b.0 == *pid);
            let shares = self.all.iter().enumerate().map(|(i, g)| g.shares(before.map_or(&figures::NONE, |b| &b.1[i]), &now[i], time));
            Use { busy: shares.flatten().max().unwrap_or(0), memory: now.iter().map(|f| f.memory).sum() }
        });
        let uses = uses.collect();
        self.before = after;
        uses
    }
}
