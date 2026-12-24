//! Memory for devices (Phase 8 piece 3): large BARs, parts of them mapped and
//! given back, interrupts on a chosen processor, cache kinds in programs'
//! mappings (`devmem/kinds.rs`).
//!
//! The machine has QEMU's `pci-testdev` with a BAR of 8 GiB, which has memory
//! behind it only where the harness says so (`opos.membar`), and QEMU's
//! teaching device `edu`, which raises its interrupt when it is told to.

use super::{TestResult, Tests};
use crate::arch::cpu;
use crate::drivers::pci::{self, Bar, Function};
use crate::drivers::usb;
use crate::mm::device::{self, Mapping};
use crate::mm::vmm::{self, Cache, PageSize};
use crate::mm::{PAGE_SIZE, pmm};
use crate::sched::{self, Semaphore};
use crate::{fwcfg, irq, percpu, probe, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

mod kinds;

pub const TESTS: Tests = &[
    ("devmem_large_bar_is_mapped", large_bar_is_mapped),
    ("devmem_mapping_refuses_what_is_outside", mapping_refuses_what_is_outside),
    ("devmem_mappings_are_given_back", mappings_are_given_back),
    ("devmem_stale_access_faults_everywhere", stale_access_faults_everywhere),
    ("devmem_interrupt_reaches_chosen_cpu", interrupt_reaches_chosen_cpu),
    ("devmem_protections_name_a_kind", kinds::protections_name_a_kind),
    ("devmem_own_memory_keeps_its_kind", kinds::own_memory_keeps_its_kind),
    ("devmem_views_have_their_sections_kind", kinds::views_have_their_sections_kind),
    ("devmem_file_views_are_cached", kinds::file_views_are_cached),
];

const GIB: u64 = 1 << 30;
const KINDS: [Cache; 3] = [Cache::Uncached, Cache::WriteCombining, Cache::WriteBack];

fn find(vendor: u16, device: u16) -> Option<Function> {
    pci::functions().into_iter().find(|f| (f.vendor, f.device) == (vendor, device))
}

/// `pci-testdev` with its large BAR's number, address and size, decoding.
fn large_bar() -> Result<(Function, usize, u64, u64), String> {
    let f = find(0x1B36, 0x0005).ok_or("no pci-testdev in this machine")?;
    let large = f.bars.iter().enumerate().find_map(|(i, b)| match *b {
        Bar::Memory { base, size, .. } if size >= 4 * GIB => Some((i, base, size)),
        _ => None,
    });
    let (i, base, size) = large.ok_or_else(|| format!("no BAR of 4 GiB or more: {:?}", f.bars))?;
    f.enable_decode();
    Ok((f, i, base, size))
}

/// Checks that every page of `m` maps `phys` on with `cache`.
fn check_pages(m: &Mapping, phys: u64, cache: Cache) -> TestResult {
    let mut done = 0;
    while done < m.len() {
        let at = m.address() + done;
        let t = vmm::translate(at).ok_or_else(|| format!("{done:#x} bytes into a mapping: not mapped"))?;
        check!(t.phys == phys + done, "{done:#x} bytes in: {:#x} instead of {:#x}", t.phys, phys + done);
        check!(t.cache() == Some(cache), "{done:#x} bytes in: {:?} ({:#x}, {:?}) instead of {cache:?}", t.cache(), t.flags, t.size);
        check!(t.flags & vmm::flags::NO_EXECUTE == vmm::nx(), "device memory is executable");
        check!(t.flags & vmm::flags::USER == 0, "programs can reach device memory");
        done += t.size.bytes() - at % t.size.bytes();
    }
    Ok(())
}

fn large_bar_is_mapped() -> TestResult {
    let (f, i, base, size) = large_bar()?;
    kprintln!("  {}: BAR {i} is {} GiB at {base:#x}", f.addr, size / GIB);
    check!(size == 8 * GIB, "the BAR has {size:#x} bytes");
    check!(base % size == 0, "the BAR is at {base:#x}");
    // Parts at its start, across 4 GiB and at its end; then all of it.
    let parts = [(0, 0x3000), (4 * GIB - 0x1000, 0x2000), (size - 0x5000, 0x5000), (GIB, 3 << 20), (0x1234, 0x10), (0, size)];
    for (offset, len) in parts {
        for cache in KINDS {
            let m = f.map_bar_part(i, offset, len, cache).ok_or_else(|| format!("{len:#x} bytes at {offset:#x} not mapped"))?;
            check!(m.len() == len && m.address() % PAGE_SIZE == offset % PAGE_SIZE);
            check_pages(&m, base + offset, cache).map_err(|e| format!("{len:#x} bytes at {offset:#x}: {e}"))?;
        }
    }
    let whole = f.map_bar_part(i, 0, size, Cache::Uncached).ok_or("the whole BAR not mapped")?;
    let page = if cpu::features().pages_1g { PageSize::Size1G } else { PageSize::Size2M };
    let t = vmm::translate(whole.address()).ok_or("not mapped")?;
    check!(t.size == page, "8 GiB are mapped in pages of {:?}", t.size);

    // Every place answers; with memory behind the BAR it keeps what is
    // written, each place its own.
    let places: Vec<u64> = (0..64).map(|k| k * (size / 64)).chain([4 * GIB - 8, 4 * GIB + 8, size - 8]).collect();
    if !fwcfg::has_flag("opos.membar") {
        for &o in &places {
            check!(probe::read_u64(whole.address() + o).is_ok(), "a read {o:#x} bytes into the BAR faulted");
        }
        kprintln!("  not compared: no memory behind the BAR in this machine");
        return Ok(());
    }
    let value = |o: u64| o.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5A5A_0F0F_1234_8765;
    for &o in &places {
        // SAFETY: the BAR's memory, mapped above; nothing else uses it.
        unsafe { probe::write_u64(whole.address() + o, value(o)) }.map_err(|a| format!("write faulted at {a:#x}"))?;
    }
    for cache in KINDS {
        for &o in &places {
            let m = f.map_bar_part(i, o, 8, cache).ok_or("a place not mapped")?;
            let v = probe::read_u64(m.address());
            check!(v == Ok(value(o)), "{o:#x} bytes in, {cache:?}: {v:x?} instead of {:#x}", value(o));
        }
    }
    kprintln!("  OPOS-CHECKED-MEMBAR {} places of {} GiB written and read", places.len(), size / GIB);
    Ok(())
}

fn mapping_refuses_what_is_outside() -> TestResult {
    let (f, i, base, size) = large_bar()?;
    let before = device::window_stats().0;
    for (offset, len) in [(0, 0), (0, size + 1), (size, 1), (size - 1, 2), (u64::MAX, 2), (1, u64::MAX), (size + 0x1000, 0)] {
        check!(f.map_bar_part(i, offset, len, Cache::Uncached).is_none(), "{len:#x} bytes at {offset:#x} were mapped");
    }
    check!(f.map_bar_part(6, 0, 1, Cache::Uncached).is_none(), "BAR 6 was mapped");
    let none = f.bars.iter().position(|b| *b == Bar::None).ok_or("no empty BAR")?;
    check!(f.map_bar_part(none, 0, 1, Cache::Uncached).is_none(), "an empty BAR was mapped");
    // More than the window has, and addresses no page table can hold.
    for (phys, len) in [(0, 0), (base, 1 << 44), (vmm::ADDR_MASK + 1, 0x2000), (1 << 52, 1), (u64::MAX, 1), (0x1000, u64::MAX)] {
        check!(Mapping::new(phys, len, Cache::Uncached).is_none(), "{len:#x} bytes at {phys:#x} were mapped");
    }
    check!(device::window_stats().0 == before, "a refused mapping took addresses");
    Ok(())
}

fn mappings_are_given_back() -> TestResult {
    const COUNT: usize = 10_000;
    let (f, i, base, size) = large_bar()?;
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    // Up to 64 at a time, dropped in random order: single pages, runs of
    // pages, some that need large pages, all kinds.
    let mut run = |count: usize| -> TestResult {
        let mut alive: Vec<(Mapping, u64, Cache)> = Vec::new();
        for n in 0..count {
            let len = match random() % 16 {
                0 => 1 + random() % (64 << 20),
                1..4 => 1 + random() % (1 << 20),
                _ => 1 + random() % 0x4000,
            };
            let offset = random() % (size - len);
            let cache = KINDS[n % 3];
            let m = f.map_bar_part(i, offset, len, cache).ok_or_else(|| format!("mapping {n} failed"))?;
            let end = m.address() + len;
            check!(alive.iter().all(|(o, ..)| end <= o.address() || o.address() + o.len() <= m.address()), "mapping {n} is over another");
            for at in [0, len / 2, len - 1] {
                let t = vmm::translate(m.address() + at).ok_or("not mapped")?;
                check!(t.phys == base + offset + at && t.cache() == Some(cache), "mapping {n}: {t:?}");
            }
            check!(vmm::translate(end.next_multiple_of(PAGE_SIZE)).is_none(), "no unmapped page after mapping {n}");
            alive.push((m, base + offset, cache));
            if alive.len() == 64 || random() % 3 == 0 {
                let k = random() as usize % alive.len();
                let (m, ..) = alive.swap_remove(k);
                let at = m.address() + random() % m.len();
                drop(m);
                check!(vmm::translate(at).is_none(), "mapping {n} is still in the page tables");
                check!(probe::read_u64(at & !7).is_err(), "a stale access to {at:#x} went through");
            }
            // The others are as they were.
            if n % 64 == 0 {
                for (m, phys, cache) in &alive {
                    let last = m.len() - 1;
                    let t = vmm::translate(m.address() + last).ok_or("a neighbour was taken away")?;
                    check!(t.phys == phys + last && t.cache() == Some(*cache), "a neighbour changed: {t:?}");
                }
            }
        }
        Ok(())
    };
    // The devices found meanwhile must not count as a leak. The first
    // mappings make room for the list of free addresses.
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    run(200)?;
    let (window, frames) = (device::window_stats(), pmm::stats().free);
    let t0 = time::now_us();
    run(COUNT)?;
    let us = time::now_us() - t0;
    check!(device::window_stats() == window, "{:?} mappings and free ranges, before {window:?}", device::window_stats());
    // Other threads may hold a page or two; a leak would be thousands.
    let after = pmm::stats().free;
    check!(after + 16 * PAGE_SIZE >= frames, "{} pages lost", (frames - after) / PAGE_SIZE);
    kprintln!("OPOS-METRIC devmem_map_unmap_ns={}", us * 1000 / COUNT as u64);
    Ok(())
}

fn stale_access_faults_everywhere() -> TestResult {
    let (f, i, _, _) = large_bar()?;
    // One small page, and one that takes a large page.
    for len in [PAGE_SIZE, 2 << 20] {
        let m = f.map_bar_part(i, 4 * GIB, len, Cache::Uncached).ok_or("not mapped")?;
        let at = m.address();
        let shared = Arc::new((Semaphore::new(0), Semaphore::new(0), AtomicUsize::new(0), AtomicUsize::new(0)));
        let threads: Vec<_> = percpu::online()
            .map(|p| {
                let s = shared.clone();
                sched::spawn_with("stale", 9, Some(p.index), move || {
                    // The translation is in this processor's TLB, then not.
                    s.2.fetch_add(usize::from(probe::read_u64(at).is_ok()), Ordering::Relaxed);
                    s.0.release();
                    s.1.acquire();
                    s.3.fetch_add(usize::from(probe::read_u64(at).is_err()), Ordering::Relaxed);
                })
            })
            .collect();
        threads.iter().for_each(|_| shared.0.acquire());
        drop(m);
        threads.iter().for_each(|_| shared.1.release());
        threads.iter().for_each(|t| t.join());
        let (read, faulted) = (shared.2.load(Ordering::Relaxed), shared.3.load(Ordering::Relaxed));
        check!((read, faulted) == (threads.len(), threads.len()), "{len:#x} bytes: {read} processors read them, {faulted} faulted afterwards, of {}", threads.len());
    }
    Ok(())
}

fn interrupt_reaches_chosen_cpu() -> TestResult {
    /// Interrupts taken: which processor they came in on, by the processor
    /// they were sent to (the context).
    static TAKEN: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
    fn handler(sent_to: usize) {
        TAKEN[sent_to].fetch_or(1 << percpu::this().index, Ordering::Relaxed);
    }
    // The device's registers: what it is, raise an interrupt, take it back.
    const IDENTITY: u64 = 0x00;
    const RAISE: u64 = 0x60;
    const ACKNOWLEDGE: u64 = 0x64;

    let f = find(0x1234, 0x11E8).ok_or("no edu device in this machine")?;
    f.enable_decode();
    let regs = f.map_bar_part(0, 0, 0x100, Cache::Uncached).ok_or("no registers")?;
    let reg = |o: u64| (regs.address() + o) as *mut u32;
    // SAFETY: the device's registers, mapped above, here and below.
    let identity = unsafe { reg(IDENTITY).read_volatile() };
    check!(identity & 0xFFFF == 0x00ED, "the device says {identity:#x}");
    f.set_bus_master(true);
    let cpus: Vec<usize> = percpu::online().map(|p| p.index).collect();
    check!(cpus.len() >= 4, "{} processors", cpus.len());
    for &c in &cpus {
        let message = irq::allocate_on(c, handler, c).ok_or("no vector")?;
        check!(f.enable_msi(message), "the device has no MSI");
        for n in 1..=3 {
            // SAFETY: as above.
            unsafe { reg(RAISE).write_volatile(1) };
            let end = cpu::rdtsc() + time::us_to_ticks(2_000_000);
            while irq::count(message.vector) < n && cpu::rdtsc() < end {
                sched::sleep_ms(1);
            }
            // SAFETY: as above.
            unsafe { reg(ACKNOWLEDGE).write_volatile(1) };
            check!(irq::count(message.vector) == n, "{} interrupts of {n} sent to processor {c}", irq::count(message.vector));
        }
        let taken = TAKEN[c].load(Ordering::Relaxed);
        check!(taken == 1 << c, "interrupts for processor {c} came in on processors {taken:#b}");
    }
    f.set_bus_master(false);
    check!(irq::allocate_on(cpus.len(), handler, 0).is_none(), "an interrupt for a processor that is not there");
    check!(irq::allocate_on(usize::MAX, handler, 0).is_none());
    Ok(())
}
