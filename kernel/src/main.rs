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
mod font;
mod fwcfg;
mod mm;
mod panic;
mod probe;
mod serial;
mod sync;
mod tests;
mod time;

use arch::cpu;
use opos_bootinfo::BootInfo;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PHASE: &str = "Phase 0: boot foundation";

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

    match acpi::init(bd.rsdp) {
        Ok(info) => {
            kok!(
                "ACPI {}: {} tables, {} CPUs, {} IO-APICs (OEM {:?})",
                if info.revision >= 2 { "2.0+" } else { "1.0" },
                info.table_count,
                info.cpu_count,
                info.ioapic_count,
                info.oem_id()
            );
        }
        Err(e) => kwarn!("ACPI: {}", e),
    }
    fwcfg::init();

    print_summary();
    kprintln!("OPOS-READY");

    if fwcfg::has_flag("opos.test") {
        kprintln!();
        tests::run_all();
    }

    kcolor!(
        console::DIM,
        "\nPhase 0 ends here: there is no scheduler, input or userland yet.\nThe CPU now idles in `hlt` until the machine is switched off.\n"
    );
    loop {
        cpu::enable_interrupts_and_halt();
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn print_summary() {
    let bd = boot::data();
    let f = cpu::features();
    kprintln!();
    kprintln!("  CPU       {} ({})", f.brand(), f.vendor());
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
    let heap = mm::heap::stats();
    kprintln!(
        "  Kernel    {} KiB image, heap {} KiB small + {} KiB large",
        bd.kernel_size >> 10,
        heap.small_reserved >> 10,
        heap.large >> 10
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
