//! The kernel debug shell (keyboard and serial). A diagnostic tool, not the
//! user-facing terminal.

use crate::arch::cpu;
use crate::mm::{heap, kstack, pmm};
use crate::sched::{self, bench};
use crate::{console, input, percpu, power, time, timer};
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;

const PROMPT: &str = "opos> ";

pub fn spawn() {
    sched::spawn_with("shell", 10, None, run);
}

fn run() {
    kprintln!("OpOS kernel shell. Type `help` for the list of commands.");
    kprintln!("OPOS-SHELL-READY");
    let mut line = String::new();
    loop {
        kprint!("{PROMPT}");
        line.clear();
        loop {
            match input::read_byte() {
                b'\n' => {
                    kprintln!();
                    break;
                }
                0x08 => {
                    if line.pop().is_some() {
                        kprint!("\x08 \x08");
                    }
                }
                0x03 => {
                    kprintln!("^C");
                    line.clear();
                    break;
                }
                b @ 0x20..=0x7E if line.len() < 200 => {
                    line.push(char::from(b));
                    kprint!("{}", char::from(b));
                }
                _ => {}
            }
        }
        execute(line.trim());
    }
}

const HELP: &[(&str, &str)] = &[
    ("help", "this list"),
    ("echo TEXT", "print TEXT"),
    ("version", "kernel version and phase"),
    ("cpus", "per-CPU state and counters"),
    ("threads", "list kernel threads"),
    ("mem", "memory usage"),
    ("uptime", "time since power-on"),
    ("sleep MS", "sleep for MS milliseconds"),
    ("stat [MS]", "measure CPU idle time over MS milliseconds (default 1000)"),
    ("lat", "measure thread wake-up latency"),
    ("clear", "clear the screen"),
    ("reboot", "restart the machine"),
];

fn execute(cmd: &str) {
    let (name, args) = cmd.split_once(' ').map_or((cmd, ""), |(n, a)| (n, a.trim()));
    match name {
        "" => {}
        "help" => {
            for (c, d) in HELP {
                kprintln!("  {c:<12} {d}");
            }
        }
        "echo" => kprintln!("{args}"),
        "version" => kprintln!("OpOS {} ({})", crate::VERSION, crate::PHASE),
        "cpus" => cpus(),
        "threads" => threads(),
        "mem" => mem(),
        "uptime" => {
            let ms = time::now_us() / 1000;
            kprintln!("up {}.{:03} s", ms / 1000, ms % 1000);
        }
        "sleep" => match args.parse::<u64>() {
            Ok(ms) if ms <= 600_000 => sched::sleep_ms(ms),
            _ => kprintln!("usage: sleep MS (at most 600000)"),
        },
        "stat" => stat(args.parse().unwrap_or(1000)),
        "lat" => latency(),
        "clear" => console::clear(),
        "reboot" => {
            kprintln!("rebooting...");
            power::reboot();
        }
        other => kprintln!("unknown command `{other}` (try `help`)"),
    }
}

fn cpus() {
    let online = percpu::online_count();
    let total = percpu::all().count();
    kprintln!("CPUs online: {online}/{total}, timer: {:?}", timer::mode());
    for p in percpu::all() {
        let since = p.stats.online_tsc.load(Ordering::Relaxed);
        let up = cpu::rdtsc().saturating_sub(since).max(1);
        let idle = p.stats.idle_ticks();
        kprintln!(
            "  cpu{:<2} apic {:<3} {}  idle {:>5.1}%  switches {:<7} irqs {:<7} timer {:<6} ipis {}",
            p.index,
            p.apic_id,
            if p.online.load(Ordering::Relaxed) { "online " } else { "offline" },
            idle as f64 * 100.0 / up as f64,
            p.stats.context_switches.load(Ordering::Relaxed),
            p.stats.interrupts.load(Ordering::Relaxed),
            p.stats.timer_interrupts.load(Ordering::Relaxed),
            p.stats.ipis.load(Ordering::Relaxed),
        );
    }
}

fn threads() {
    let mut list = sched::threads();
    list.sort_by_key(|t| t.id);
    kprintln!("  {:<4} {:<14} {:<9} {:>4} {:>4} {:>10}", "id", "name", "state", "prio", "cpu", "run ms");
    for t in list {
        kprintln!(
            "  {:<4} {:<14} {:<9} {:>4} {:>4} {:>10}",
            t.id,
            t.name,
            t.state().name(),
            t.priority,
            t.last_cpu(),
            time::ticks_to_ms(t.run_tsc.load(Ordering::Relaxed))
        );
    }
}

fn mem() {
    let p = pmm::stats();
    let h = heap::stats();
    let k = kstack::stats();
    kprintln!("  physical  {} MiB managed, {} MiB free, {} KiB in use", p.managed >> 20, p.free >> 20, (p.managed - p.free) >> 10);
    kprintln!("  heap      {} KiB small ({} KiB in use), {} KiB large", h.small_reserved >> 10, h.small_in_use >> 10, h.large >> 10);
    kprintln!("  stacks    {} live, {} slots mapped ({} KiB each)", k.live, k.slots, kstack::STACK_SIZE >> 10);
}

/// Idle percentage and timer interrupts per CPU over `ms` milliseconds.
pub fn measure_idle(ms: u64) -> Vec<(usize, f64, u64)> {
    let snap = |p: &percpu::PerCpu| (p.stats.idle_ticks(), p.stats.timer_interrupts.load(Ordering::Relaxed));
    let before: Vec<_> = percpu::online().map(|p| (p.index, snap(p))).collect();
    let t0 = cpu::rdtsc();
    sched::sleep_ms(ms);
    let elapsed = cpu::rdtsc() - t0;
    before
        .into_iter()
        .filter_map(|(i, (idle0, irq0))| {
            let p = percpu::get(i)?;
            let (idle1, irq1) = snap(p);
            Some((i, (idle1 - idle0) as f64 * 100.0 / elapsed as f64, irq1 - irq0))
        })
        .collect()
}

fn stat(ms: u64) {
    let results = measure_idle(ms.clamp(10, 60_000));
    let mut total = 0.0;
    let mut irqs = 0;
    for (i, idle, timer_irqs) in &results {
        kprintln!("  cpu{i:<2} idle {idle:>5.1}%  timer interrupts {timer_irqs}");
        total += idle;
        irqs += timer_irqs;
    }
    let avg = total / results.len().max(1) as f64;
    kprintln!("OPOS-IDLE pct={avg:.1} timer_irqs={irqs} ms={ms}");
}

fn latency() {
    let cpus = percpu::online_count();
    let report = |label: &str, l: bench::Latency| {
        kprintln!(
            "  {label:<10} min {:>6.1} us  avg {:>6.1} us  max {:>7.1} us  ({} samples)",
            l.min_ns as f64 / 1000.0,
            l.avg_ns as f64 / 1000.0,
            l.max_ns as f64 / 1000.0,
            l.samples
        );
    };
    report("same CPU", bench::wake_latency(0, 0, 200));
    // Another online CPU (not necessarily index 1: an AP may have failed).
    if let Some(other) = percpu::online().map(|p| p.index).find(|&i| i != 0) {
        report("cross CPU", bench::wake_latency(0, other, 200));
    } else if cpus > 1 {
        kprintln!("  cross CPU  (no second CPU online)");
    }
}
