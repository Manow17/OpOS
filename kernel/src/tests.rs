//! In-kernel self-tests.
//!
//! Run when the command line contains `opos.test` (the QEMU harness passes it
//! through fw_cfg, so the tests boot the exact image that ships). Results go
//! to the serial port; QEMU's isa-debug-exit device reports the verdict as
//! the emulator's exit code.

use crate::arch::{cpu, idt, port};
use crate::console::{self, Surface};
use crate::mm::{HHDM, PAGE_SIZE, heap, pmm, vmm};
use crate::{acpi, boot, font, fwcfg, probe, sync::SpinLock, time};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_bootinfo::MemoryKind;

type TestResult = Result<(), String>;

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

static RUNNING: AtomicBool = AtomicBool::new(false);

pub fn is_running() -> bool {
    RUNNING.load(Ordering::Relaxed)
}

/// Reports the result through QEMU's isa-debug-exit device (iobase 0xf4).
/// QEMU exits with (value << 1) | 1: 33 = success, 35 = failure. On other
/// machines the write does nothing and the CPU halts.
pub fn exit_qemu(success: bool) -> ! {
    // SAFETY: port 0xf4 is the debug-exit device under the test harness.
    unsafe { port::outl(0xF4, if success { 0x10 } else { 0x11 }) };
    cpu::halt_forever();
}

const TESTS: &[(&str, fn() -> TestResult)] = &[
    ("boot_memory_map_is_sorted_and_disjoint", boot_memory_map_is_sorted_and_disjoint),
    ("cpu_protection_features_enabled", cpu_protection_features_enabled),
    ("kernel_sections_have_exact_permissions", kernel_sections_have_exact_permissions),
    ("direct_map_covers_all_usable_ram", direct_map_covers_all_usable_ram),
    ("kernel_text_is_write_protected", kernel_text_is_write_protected),
    ("null_page_is_unmapped", null_page_is_unmapped),
    ("page_fault_reports_faulting_address", page_fault_reports_faulting_address),
    ("breakpoint_exception_returns", breakpoint_exception_returns),
    ("no_stray_interrupts", no_stray_interrupts),
    ("pmm_frames_are_unique_and_reusable", pmm_frames_are_unique_and_reusable),
    ("pmm_contiguous_alignment", pmm_contiguous_alignment),
    ("vmm_map_translate_unmap", vmm_map_translate_unmap),
    ("uncached_mapping_sets_cache_bits", uncached_mapping_sets_cache_bits),
    ("mmio_mapping_is_write_combining", mmio_mapping_is_write_combining),
    ("heap_box_vec_string", heap_box_vec_string),
    ("heap_mixed_size_stress", heap_mixed_size_stress),
    ("heap_large_aligned_allocations", heap_large_aligned_allocations),
    ("spinlock_exclusion_and_irq_restore", spinlock_exclusion_and_irq_restore),
    ("tsc_calibration_plausible", tsc_calibration_plausible),
    ("glyph_rendering_matches_font", glyph_rendering_matches_font),
    ("acpi_tables_valid", acpi_tables_valid),
    ("acpi_cpu_count_matches_harness", acpi_cpu_count_matches_harness),
    ("fw_cfg_command_line", fw_cfg_command_line),
];

pub fn run_all() -> ! {
    RUNNING.store(true, Ordering::Relaxed);
    kprintln!("OPOS-TEST-BEGIN count={}", TESTS.len());
    let (mut pass, mut fail) = (0, 0);
    for (name, test) in TESTS {
        let start = time::now_us();
        let result = test();
        let us = time::now_us().saturating_sub(start);
        match result {
            Ok(()) => {
                pass += 1;
                kprint!("[TEST] {name} ... ");
                kcolor!(console::GREEN, "ok");
                kprintln!(" ({us} us)");
            }
            Err(msg) => {
                fail += 1;
                kprint!("[TEST] {name} ... ");
                kcolor!(console::RED, "FAILED");
                kprintln!(": {msg}");
            }
        }
    }
    kprintln!("OPOS-TEST-RESULT pass={pass} fail={fail}");
    exit_qemu(fail == 0);
}

// ---------------------------------------------------------------- boot ----

fn boot_memory_map_is_sorted_and_disjoint() -> TestResult {
    let regions = boot::data().regions();
    check!(!regions.is_empty(), "empty memory map");
    check!(!boot::data().regions_truncated, "memory map was truncated");
    for w in regions.windows(2) {
        check!(w[0].end() <= w[1].base, "regions overlap or are unsorted: {:#x}+{:#x} / {:#x}", w[0].base, w[0].len, w[1].base);
    }
    check!(regions.iter().any(|r| r.kind == MemoryKind::KERNEL_IMAGE), "kernel image region missing");
    check!(regions.iter().any(|r| r.kind == MemoryKind::KERNEL_STACK), "kernel stack region missing");
    let usable: u64 = regions.iter().filter(|r| r.kind == MemoryKind::USABLE).map(|r| r.len).sum();
    check!(usable >= 64 << 20, "only {} MiB usable", usable >> 20);
    Ok(())
}

// ----------------------------------------------------------------- cpu ----

fn cpu_protection_features_enabled() -> TestResult {
    let f = cpu::features();
    if f.nx {
        // SAFETY: EFER exists on every x86-64 CPU.
        check!(unsafe { cpu::rdmsr(cpu::MSR_EFER) } & cpu::EFER_NXE != 0, "EFER.NXE not set");
    }
    check!(cpu::read_cr0() & cpu::CR0_WP != 0, "CR0.WP not set");
    check!(cpu::read_cr4() & cpu::CR4_PGE != 0, "CR4.PGE not set");
    if f.pat {
        // SAFETY: PAT support was checked.
        let pat = unsafe { cpu::rdmsr(cpu::MSR_PAT) };
        check!(pat == cpu::PAT_VALUE, "PAT is {pat:#x}");
    }
    check!(cpu::read_cr3() & !0xFFF == vmm::kernel_pml4(), "not running on the kernel page tables");
    Ok(())
}

fn kernel_sections_have_exact_permissions() -> TestResult {
    use vmm::flags::*;
    let [text, rodata, data] = vmm::kernel_sections();
    let nx = vmm::nx();
    for (name, (start, end), want_w, want_nx) in
        [("text", text, false, false), ("rodata", rodata, false, nx != 0), ("data", data, true, nx != 0)]
    {
        let mut v = start;
        while v < end {
            let t = vmm::translate(v).ok_or_else(|| format!("{name} page {v:#x} not mapped"))?;
            check!((t.flags & WRITABLE != 0) == want_w, "{name} page {v:#x} has wrong W bit");
            check!((t.flags & NO_EXECUTE != 0) == want_nx, "{name} page {v:#x} has wrong NX bit");
            check!(t.flags & GLOBAL != 0, "{name} page {v:#x} is not global");
            check!(t.flags & USER == 0, "{name} page {v:#x} is user-accessible");
            v += PAGE_SIZE;
        }
    }
    Ok(())
}

fn direct_map_covers_all_usable_ram() -> TestResult {
    let mut large_pages = 0;
    for r in boot::data().regions().iter().filter(|r| r.kind == MemoryKind::USABLE) {
        for addr in [r.base, r.base + r.len / 2, r.end() - PAGE_SIZE] {
            let t = vmm::translate(HHDM + addr).ok_or_else(|| format!("RAM {addr:#x} missing from the direct map"))?;
            check!(t.phys == addr, "direct map of {addr:#x} points to {:#x}", t.phys);
            if t.size != vmm::PageSize::Size4K {
                large_pages += 1;
            }
        }
    }
    // Large RAM regions must use 2 MiB / 1 GiB pages (fewer TLB misses).
    check!(large_pages > 0, "the direct map uses only 4 KiB pages");
    Ok(())
}

fn kernel_text_is_write_protected() -> TestResult {
    let [text, _, _] = vmm::kernel_sections();
    // SAFETY: the write must fault; if it did not, the byte is restored.
    let original = probe::read_u64(text.0).map_err(|a| format!("cannot read kernel text at {a:#x}"))?;
    match unsafe { probe::write_u64(text.0, original) } {
        Err(addr) => {
            check!(addr == text.0, "fault reported at {addr:#x}");
            Ok(())
        }
        Ok(()) => Err(String::from("supervisor write to read-only kernel text succeeded (CR0.WP off?)")),
    }
}

fn null_page_is_unmapped() -> TestResult {
    check!(probe::read_u64(0).is_err(), "reading address 0 did not fault");
    check!(probe::read_u64(0x1000).is_err(), "the loader's identity map is still present");
    Ok(())
}

fn page_fault_reports_faulting_address() -> TestResult {
    // Inside the direct-map range but far beyond any RAM.
    let addr = HHDM + (30u64 << 40) + 0x123_4560;
    match probe::read_u64(addr) {
        Ok(v) => Err(format!("read of unmapped {addr:#x} returned {v:#x}")),
        Err(cr2) => {
            check!(cr2 == addr, "fault address {cr2:#x}, expected {addr:#x}");
            Ok(())
        }
    }
}

fn breakpoint_exception_returns() -> TestResult {
    let before = idt::breakpoint_count();
    // SAFETY: int3 is handled and returns.
    unsafe { core::arch::asm!("int3") };
    unsafe { core::arch::asm!("int3") };
    check!(idt::breakpoint_count() == before + 2, "breakpoint handler did not run twice");
    Ok(())
}

fn no_stray_interrupts() -> TestResult {
    cpu::enable_interrupts();
    time::busy_wait_us(20_000);
    cpu::disable_interrupts();
    let n = idt::unexpected_interrupt_count();
    check!(n == 0, "{n} unexpected interrupts while every source is masked");
    Ok(())
}

// ------------------------------------------------------------------ mm ----

fn pmm_frames_are_unique_and_reusable() -> TestResult {
    let before = pmm::stats().free;
    let mut frames = Vec::with_capacity(4096);
    for i in 0..4096u64 {
        let f = pmm::alloc_frame().ok_or("out of frames")?;
        check!(f % PAGE_SIZE == 0 && f >= 0x10_0000, "bad frame {f:#x}");
        // SAFETY: we own the frame; it is in the direct map.
        unsafe { ((HHDM + f) as *mut u64).write(i ^ 0xA5A5_5A5A) };
        frames.push(f);
    }
    for (i, &f) in frames.iter().enumerate() {
        // SAFETY: as above.
        let v = unsafe { ((HHDM + f) as *const u64).read() };
        check!(v == i as u64 ^ 0xA5A5_5A5A, "frame {f:#x} was handed out twice");
    }
    let mut sorted = frames.clone();
    sorted.sort_unstable();
    sorted.dedup();
    check!(sorted.len() == frames.len(), "duplicate frames");
    // The vectors themselves use heap frames; release them before comparing.
    drop(sorted);
    for f in frames {
        pmm::free_frame(f);
    }
    check!(pmm::stats().free == before, "free count changed: {} -> {}", before, pmm::stats().free);
    Ok(())
}

fn pmm_contiguous_alignment() -> TestResult {
    let before = pmm::stats().free;
    let base = pmm::alloc_contiguous(64, 16).ok_or("no 64-frame block")?;
    check!(base % (16 * PAGE_SIZE) == 0, "block {base:#x} not 64 KiB aligned");
    for _ in 0..256 {
        let f = pmm::alloc_frame().ok_or("out of frames")?;
        let inside = f >= base && f < base + 64 * PAGE_SIZE;
        pmm::free_frame(f);
        check!(!inside, "frame {f:#x} allocated inside a reserved block");
    }
    pmm::free_contiguous(base, 64);
    check!(pmm::stats().free == before, "free count changed");
    Ok(())
}

fn vmm_map_translate_unmap() -> TestResult {
    use vmm::flags::*;
    let frame = pmm::alloc_frame_zeroed().ok_or("out of frames")?;
    let virt = vmm::SCRATCH_BASE + 0x5000;
    vmm::map(virt, frame, vmm::PageSize::Size4K, WRITABLE | vmm::nx()).map_err(|e| format!("map: {e:?}"))?;
    let t = vmm::translate(virt + 0x123).ok_or("not mapped after map")?;
    check!(t.phys == frame + 0x123, "translate gave {:#x}", t.phys);
    // SAFETY: just mapped.
    unsafe { (virt as *mut u64).write(0xDEAD_BEEF_CAFE_F00D) };
    // SAFETY: same frame through the direct map.
    let through_hhdm = unsafe { ((HHDM + frame) as *const u64).read() };
    check!(through_hhdm == 0xDEAD_BEEF_CAFE_F00D, "aliases disagree");
    check!(vmm::map(virt, frame, vmm::PageSize::Size4K, WRITABLE) == Err(vmm::MapError::AlreadyMapped));
    check!(vmm::unmap(virt) == Ok(frame), "unmap returned the wrong frame");
    check!(probe::read_u64(virt).is_err(), "page still readable after unmap");
    pmm::free_frame(frame);
    Ok(())
}

fn uncached_mapping_sets_cache_bits() -> TestResult {
    use vmm::flags::*;
    let frame = pmm::alloc_frame_zeroed().ok_or("out of frames")?;
    let virt = vmm::map_mmio(frame, PAGE_SIZE, vmm::Cache::Uncached);
    let t = vmm::translate(virt).ok_or("uncached mapping missing")?;
    check!(t.phys == frame);
    check!(t.flags & (PAT_4K | PCD | PWT) == PCD | PWT, "uncached mapping has cache bits {:#x}", t.flags & 0x98);
    check!(t.flags & NO_EXECUTE == vmm::nx(), "MMIO mapping is executable");
    // SAFETY: freshly mapped, zeroed frame.
    unsafe { probe::write_u64(virt, 7) }.map_err(|a| format!("write faulted at {a:#x}"))?;
    check!(probe::read_u64(HHDM + frame) == Ok(7), "uncached write not visible through the direct map");
    check!(probe::read_u64(virt + PAGE_SIZE).is_err(), "no guard page after an MMIO mapping");
    check!(vmm::unmap(virt) == Ok(frame));
    pmm::free_frame(frame);
    Ok(())
}

fn mmio_mapping_is_write_combining() -> TestResult {
    use vmm::flags::*;
    let Some(fb) = boot::data().framebuffer else { return Ok(()) };
    let mut result = Ok(());
    console::with_surface(|s| {
        let (x, y) = (s.width - 1, s.height - 1);
        let old = s.pixel(x, y).unwrap_or(0);
        s.put(x, y, 0x12_34_56);
        if s.pixel(x, y) != Some(0x12_34_56) {
            result = Err(String::from("framebuffer write did not read back"));
        }
        s.put(x, y, old);
    });
    result?;
    // The framebuffer was the first MMIO mapping.
    let t = vmm::translate(vmm::MMIO_BASE + (fb.phys_base % PAGE_SIZE)).ok_or("framebuffer not mapped")?;
    check!(t.phys == fb.phys_base, "framebuffer mapping points to {:#x}", t.phys);
    if cpu::features().pat {
        check!(t.flags & (PAT_4K | PCD | PWT) == PAT_4K | PCD | PWT, "framebuffer is not write-combining");
    }
    Ok(())
}

fn heap_box_vec_string() -> TestResult {
    let b = Box::new(0x1234_5678u64);
    check!(*b == 0x1234_5678);
    let mut v: Vec<u32> = Vec::new();
    for i in 0..10_000 {
        v.push(i);
    }
    check!(v.iter().map(|&x| u64::from(x)).sum::<u64>() == 49_995_000, "vector sum wrong");
    let s = format!("{}-{}", "OpOS", 2026);
    check!(s == "OpOS-2026");
    Ok(())
}

fn heap_mixed_size_stress() -> TestResult {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut rand = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    for round in 0..4u8 {
        for _ in 0..500 {
            let len = (rand() % 3000) as usize + 1;
            let fill = (rand() as u8) ^ round;
            blocks.push(vec![fill; len]);
        }
        // Free every other block, then verify the survivors.
        let mut i = 0;
        blocks.retain(|_| {
            i += 1;
            i % 2 == 0
        });
        for b in &blocks {
            let first = b[0];
            check!(b.iter().all(|&x| x == first), "heap block corrupted");
        }
    }
    let before = heap::stats().small_in_use;
    drop(blocks);
    check!(heap::stats().small_in_use < before, "small-object accounting did not shrink");
    Ok(())
}

fn heap_large_aligned_allocations() -> TestResult {
    use core::alloc::{GlobalAlloc, Layout};
    let a = heap::KernelAllocator;
    for (size, align) in [(1 << 20, 4096), (3 << 20, 2 << 20), (8192 + 1, 8192)] {
        let layout = Layout::from_size_align(size, align).unwrap();
        // SAFETY: valid non-zero layout; freed below.
        let p = unsafe { a.alloc(layout) };
        check!(!p.is_null(), "allocation of {size} bytes failed");
        check!(p as usize % align == 0, "allocation not {align}-aligned");
        unsafe {
            p.write(0x5A);
            p.add(size - 1).write(0xA5);
            check!(p.read() == 0x5A && p.add(size - 1).read() == 0xA5);
            a.dealloc(p, layout);
        }
    }
    Ok(())
}

fn spinlock_exclusion_and_irq_restore() -> TestResult {
    let lock = SpinLock::new(5u32);
    cpu::enable_interrupts();
    {
        let mut g = lock.lock();
        check!(!cpu::interrupts_enabled(), "interrupts on while a lock is held");
        check!(lock.try_lock().is_none(), "try_lock succeeded on a held lock");
        *g += 1;
    }
    check!(cpu::interrupts_enabled(), "interrupt state not restored");
    cpu::disable_interrupts();
    check!(*lock.try_lock().ok_or("try_lock failed on a free lock")? == 6);
    check!(!lock.is_locked());
    Ok(())
}

// ---------------------------------------------------------------- time ----

fn tsc_calibration_plausible() -> TestResult {
    let hz = time::tsc_hz();
    check!((100_000_000..20_000_000_000).contains(&hz), "TSC frequency {hz} Hz is implausible");
    let t0 = time::now_us();
    time::busy_wait_us(5_000);
    let dt = time::now_us() - t0;
    check!((5_000..50_000).contains(&dt), "5 ms busy wait measured {dt} us");
    Ok(())
}

// ------------------------------------------------------------- console ----

fn glyph_rendering_matches_font() -> TestResult {
    const W: usize = 16;
    const H: usize = 20;
    let mut buf = vec![0u32; W * H];
    // SAFETY: `buf` holds W*H pixels.
    let mut s = unsafe { Surface::new(buf.as_mut_ptr(), W, H, W, [0xFF0000, 0x00FF00, 0x0000FF]) };
    for c in ['A', 'g', '#', '~', '0'] {
        s.fill_rect(0, 0, W, H, 0);
        s.draw_glyph(1, 2, c, 2, 0xFFFFFF, 0x000000);
        let g = font::glyph(c);
        for gy in 0..font::HEIGHT {
            for gx in 0..font::WIDTH {
                let want = (g[gy] >> (font::WIDTH - 1 - gx)) & 1 != 0;
                for (dx, dy) in [(0, 0), (1, 1)] {
                    let got = s.pixel(1 + gx * 2 + dx, 2 + gy * 2 + dy) == Some(0xFFFFFF);
                    check!(got == want, "glyph {c:?} pixel ({gx},{gy}) wrong");
                }
            }
        }
    }
    check!(s.pixel(0, 0) == Some(0), "drawing outside the cell");
    drop(buf);
    Ok(())
}

// ---------------------------------------------------------------- acpi ----

fn acpi_tables_valid() -> TestResult {
    let info = acpi::info().ok_or("ACPI not initialised")?;
    check!(info.table_count >= 3, "only {} ACPI tables", info.table_count);
    for t in info.tables() {
        let sig = core::str::from_utf8(&t.signature).unwrap_or("?");
        check!(t.checksum_ok, "bad checksum in {sig}");
        check!(t.phys != 0 && t.len >= 36, "{sig} has an invalid header ({:#x}, {} bytes)", t.phys, t.len);
    }
    check!(info.find(b"APIC").is_some(), "no MADT");
    check!(info.find(b"FACP").is_some(), "no FADT");
    check!(info.cpu_count >= 1, "MADT lists no CPUs");
    check!(info.lapic_phys != 0, "no local APIC address");
    Ok(())
}

fn acpi_cpu_count_matches_harness() -> TestResult {
    let Some(expected) = fwcfg::value("opos.expect_cpus") else { return Ok(()) };
    let expected: u32 = expected.parse().map_err(|_| "bad opos.expect_cpus")?;
    let found = acpi::info().ok_or("ACPI not initialised")?.cpu_count;
    check!(found == expected, "MADT lists {found} CPUs, harness started {expected}");
    Ok(())
}

fn fw_cfg_command_line() -> TestResult {
    check!(fwcfg::present(), "fw_cfg not detected");
    check!(fwcfg::has_flag("opos.test"), "command line {:?} lacks opos.test", fwcfg::cmdline());
    check!(fwcfg::value("opos.missing").is_none());
    Ok(())
}
