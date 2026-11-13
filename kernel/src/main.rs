//! The OpOS kernel.

#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod log;
mod acpi;
mod arch;
mod boot;
mod console;
mod drivers;
mod font;
mod fwcfg;
mod initrd;
mod input;
mod mm;
mod ntstatus;
mod panic;
mod percpu;
mod power;
mod probe;
mod proc;
mod sched;
mod serial;
mod shell;
mod smp;
mod sync;
mod syscall;
mod tests;
mod time;
mod timer;

use arch::{apic, cpu, ioapic, vectors};
use core::sync::atomic::Ordering;
use opos_bootinfo::BootInfo;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PHASE: &str = "Phase 2: user mode";

/// Entry point, jumped to by the OpOS UEFI loader (see `opos_bootinfo`).
#[unsafe(no_mangle)]
pub extern "C" fn kernel_entry(info: *const BootInfo) -> ! {
    let entry_tsc = cpu::rdtsc();
    serial::init();
    // SAFETY: called once with the loader's pointer.
    if let Err(msg) = unsafe { boot::capture(info, entry_tsc) } {
        kprintln!("OpOS: invalid boot information: {}", msg);
        cpu::halt_forever();
    }
    let bd = boot::data();
    if let Some(fb) = &bd.framebuffer {
        console::init(fb, mm::HHDM + fb.phys_base);
    }
    kcolor!(console::ACCENT, "OpOS {}", VERSION);
    kcolor!(console::DIM, "  ({})\n\n", PHASE);

    arch::init_bsp();
    kok!("CPU tables: GDT, TSS with IST stacks, IDT (256 vectors), legacy PIC masked");

    let reclaimed = mm::init();
    let pmm = mm::pmm::stats();
    kok!(
        "Memory: {} MiB managed, {} MiB free ({} KiB reclaimed from the loader)",
        pmm.managed >> 20,
        pmm.free >> 20,
        reclaimed >> 10
    );
    kok!(
        "Paging: kernel page tables active (NX {}, 1 GiB pages {}, framebuffer write-combining {})",
        on_off(cpu::features().nx),
        on_off(cpu::features().pages_1g),
        on_off(cpu::features().pat && bd.framebuffer.is_some())
    );

    let tsc_hz = time::init();
    kok!("Time: TSC calibrated at {}.{:02} MHz", tsc_hz / 1_000_000, (tsc_hz / 10_000) % 100);

    let acpi = match acpi::init(bd.rsdp) {
        Ok(info) => {
            kok!(
                "ACPI {}: {} tables, {} CPUs, {} IO-APICs (OEM {:?})",
                if info.revision >= 2 { "2.0+" } else { "1.0" },
                info.table_count,
                info.cpu_count,
                info.ioapic_count,
                info.oem_id()
            );
            Some(info)
        }
        Err(e) => {
            kwarn!("ACPI: {}", e);
            None
        }
    };
    fwcfg::init();
    match initrd::init(bd.initrd_phys, bd.initrd_size) {
        Ok(n) => kok!("Initrd: {} boot program(s), {} KiB", n, bd.initrd_size >> 10),
        Err(e) => kwarn!("Initrd: {}", e),
    }

    // Interrupt controllers, per-CPU data and the scheduler on CPU 0.
    let apic_mode = apic::init_bsp(acpi.map_or(0, |a| a.lapic_phys));
    let bsp = percpu::create(0, apic::id());
    // SAFETY: CPU 0 uses the static boot tables; set before any user thread.
    unsafe { *bsp.tables.get() = arch::gdt::bsp_tables() };
    percpu::install(bsp);
    arch::syscall::init_cpu();
    arch::fpu::init();
    let ioapics = ioapic::init();
    let timer_mode = timer::init_bsp();
    sched::init_bsp();
    bsp.stats.online_tsc.store(cpu::rdtsc(), Ordering::Relaxed);
    bsp.online.store(true, Ordering::Release);
    kok!("Interrupts: local APIC ({:?}), {} IO-APIC(s), timer {:?}", apic_mode, ioapics, timer_mode);

    let started = smp::start_aps();
    kok!(
        "SMP: {}/{} CPUs online, preemptive scheduler with {} us time slices",
        percpu::online_count(),
        acpi.map_or(1, |a| a.cpu_count as usize).max(1),
        sched::QUANTUM_US
    );
    if started + 1 < acpi.map_or(1, |a| a.cpu_count as usize) {
        kwarn!("SMP: some CPUs did not start");
    }

    // Input: serial always, PS/2 keyboard if present. Each IO-APIC pin is
    // routed before its device may raise interrupts (interrupts are still
    // disabled here); the enable calls drain anything already pending.
    input::init();
    ioapic::route_isa_irq(4, vectors::SERIAL, bsp.apic_id);
    serial::enable_rx_interrupt();
    let keyboard = drivers::ps2::init(acpi.and_then(|a| a.has_8042));
    if keyboard {
        ioapic::route_isa_irq(1, vectors::KEYBOARD, bsp.apic_id);
        drivers::ps2::enable_irq();
    }
    kok!("Input: serial COM1{}", if keyboard { ", PS/2 keyboard" } else { " (no PS/2 controller)" });

    cpu::enable_interrupts();
    print_summary();
    kprintln!("OPOS-READY");

    if fwcfg::has_flag("opos.test") {
        kprintln!();
        sched::spawn("tests", || {
            tests::run_all();
        });
    } else {
        shell::spawn();
    }
    // The boot thread's work is done; CPU 0 continues with other threads.
    sched::exit_current();
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn print_summary() {
    let bd = boot::data();
    let f = cpu::features();
    kprintln!();
    kprintln!("  CPU       {} ({}), {} online", f.brand(), f.vendor(), percpu::online_count());
    if let Some(fb) = &bd.framebuffer {
        let (cols, rows, scale) = console::geometry().unwrap_or((0, 0, 0));
        kprintln!("  Display   {}x{}, console {}x{} at {}x scale", fb.width, fb.height, cols, rows, scale);
    } else {
        kprintln!("  Display   none (serial console only)");
    }
    kprintln!(
        "  Firmware  {} {:#x}, UEFI {}.{}",
        bd.firmware_vendor(),
        bd.firmware_revision,
        bd.uefi_revision >> 16,
        (bd.uefi_revision & 0xFFFF) / 10
    );
    let pmm = mm::pmm::stats();
    kprintln!(
        "  Kernel    {} KiB image, {} KiB of RAM in use after boot",
        bd.kernel_size >> 10,
        (pmm.managed - pmm.free) >> 10
    );
    let loader_ms = time::ticks_to_ms(bd.loader_exit_tsc - bd.loader_entry_tsc);
    let kernel_ms = time::ticks_to_ms(cpu::rdtsc() - bd.kernel_entry_tsc);
    let firmware_ms = time::ticks_to_ms(bd.loader_entry_tsc);
    if firmware_ms < 120_000 {
        kprintln!("  Boot      firmware {firmware_ms} ms, loader {loader_ms} ms, kernel {kernel_ms} ms");
    } else {
        kprintln!("  Boot      loader {loader_ms} ms, kernel {kernel_ms} ms (firmware time unknown)");
    }
    kprintln!("OPOS-BOOT-MS firmware={firmware_ms} loader={loader_ms} kernel={kernel_ms}");
    kprintln!();
}
