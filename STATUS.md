# OpOS status

**Last updated:** 2026-11-12 · **Version:** 0.1.0 · **Phase:** 0 (boot foundation), complete

This file lists what works, what is partial and what is missing. "Works"
means an automated test covers it. Anything without a test is listed under
partial or missing.

## How it is verified

`.\build.ps1` (or `cargo xtask test`) runs:

1. **6 host unit tests** for the FAT16 and ISO 9660/El Torito writers. They
   read the generated images back with an independent reader.
2. **23 kernel self-tests**: the shipped `build/opos.iso` boots in QEMU (q35,
   4 CPUs, 512 MiB, edk2 UEFI firmware, TCG). The test flag goes in through
   QEMU fw_cfg, so the tests run on the same image that ships. Results come
   back over the serial port and QEMU's exit code.
3. **A normal boot** that measures the time to `OPOS-READY`.

Last run (2026-11-12, QEMU 11.1 on Windows 11): **23/23 kernel tests and
6/6 host tests passed, 0 compiler warnings.**

## Works (covered by tests)

| Area | What works | Tests |
| --- | --- | --- |
| UEFI boot loader | Own UEFI bindings. Loads the kernel ELF from the boot volume. Picks a GOP framebuffer mode. Collects the memory map and ACPI RSDP, builds identity, direct-map and kernel page tables, exits boot services and jumps to the kernel with a versioned boot-info block. Pages it allocates are tagged with their own memory types so the kernel can reclaim them. | every QEMU boot |
| Boot image | `build/opos.iso`: own ISO 9660 + El Torito writer (UEFI no-emulation entry) wrapping an own FAT16 EFI system partition. Reproducible (fixed timestamps). | host tests, QEMU CD boot |
| CPU setup | GDT with user-mode and `syscall`-ready selectors. TSS with separate interrupt stacks for double fault, NMI and machine check. IDT covering all 256 vectors. The legacy PIC is remapped and masked. | `breakpoint_exception_returns`, `no_stray_interrupts` |
| Exceptions | Register dump, decoded page-fault reason, frame-pointer backtrace. Fault-recovering memory probes for safe reads and writes. | `page_fault_reports_faulting_address`, `null_page_is_unmapped` |
| CPU protection | NX, CR0.WP (kernel cannot write read-only pages), global pages, custom PAT with write-combining. | `cpu_protection_features_enabled`, `kernel_text_is_write_protected` |
| Paging | Kernel's own 4-level page tables. Kernel text is R-X, rodata R--, data RW- with NX. All RAM is direct-mapped with 1 GiB / 2 MiB pages. The loader's identity map is removed. MMIO window with guard pages and UC/WC cache types. | `kernel_sections_have_exact_permissions`, `direct_map_covers_all_usable_ram`, `vmm_map_translate_unmap`, `uncached_mapping_sets_cache_bits`, `mmio_mapping_is_write_combining` |
| Physical memory | Bitmap frame allocator with single and aligned contiguous allocation and double-free detection. The loader's memory is reclaimed after boot. | `pmm_frames_are_unique_and_reusable`, `pmm_contiguous_alignment`, `boot_memory_map_is_sorted_and_disjoint` |
| Kernel heap | `alloc` support: 8 size classes (16 B-2 KiB) plus page-granular large allocations. | `heap_box_vec_string`, `heap_mixed_size_stress`, `heap_large_aligned_allocations` |
| Locking | Fair ticket spinlock that saves and restores the interrupt flag. | `spinlock_exclusion_and_irq_restore` |
| Time | TSC calibrated against the PIT; microsecond timestamps and busy waits. | `tsc_calibration_plausible` |
| ACPI | RSDP/XSDT/RSDT discovery with checksums, MADT parsing (CPU count, local APIC and IO-APIC). | `acpi_tables_valid`, `acpi_cpu_count_matches_harness` |
| Console | Framebuffer text console with the project's own 5x8 bitmap font, colours and scrolling. Every message is mirrored to the COM1 serial port. | `glyph_rendering_matches_font` |
| Build | One command (`build.ps1` / `build.sh` → `cargo xtask`), stable Rust, zero third-party crates. | every run |

## Partial

| Area | What is missing |
| --- | --- |
| Real hardware | OpOS has only booted in QEMU. Booting from USB with the hybrid MBR, and on a physical PC, is untested. |
| Boot time | Measured only in QEMU with TCG emulation: about 1.9 s from launch to `OPOS-READY`. Firmware takes ~1.7 s, OpOS loader ~0.13 s, kernel ~0.04 s. Real hardware has not been measured. |
| Idle targets | After boot the kernel halts the CPU (`hlt`) with no timer running, using about 1 MiB of RAM. Nothing else runs yet, so the RAM and CPU idle targets cannot be measured meaningfully. |
| Kernel heap | Small-object pages are never returned to the frame allocator. Large allocations need physically contiguous memory. No per-CPU caches. |
| Console | ASCII only. Scrolling reads back from video memory, which is slow on real GPUs. |
| ACPI | Tables are only discovered. There is no AML interpreter, so no power management and no ACPI device enumeration. |
| Single CPU | ACPI sees every CPU, but only the boot CPU runs (SMP bring-up is Phase 1). |
| Image size | El Torito limits the EFI system partition to 32 MiB. It is 16 MiB today. |

## Missing

Everything else in the specification is not started. Planned phases are in
[docs/ROADMAP.md](docs/ROADMAP.md).

| Area | Items | Planned phase |
| --- | --- | --- |
| Kernel core | Local APIC / IO-APIC, timers, SMP bring-up, preemptive low-latency scheduler, kernel threads, wait queues | 1 |
| Kernel core | User mode, processes, system calls, demand paging, copy-on-write | 2 |
| Storage | PCI enumeration, AHCI, NVMe, VFS, own filesystem (OpFS), FAT32 | 3 |
| Windows | PE/EXE/DLL loader, NT-style syscalls, ntdll, kernel32, registry, console apps | 4 |
| Desktop | Compositor, window manager, dark glass theme, dock, launcher, snap tiling, notifications, USB HID, user32/gdi32 | 5 |
| Apps | Terminal, Notepad, File Manager, Settings, Task Manager, Calculator, Image Viewer, App Store/installer | 5-6 |
| Networking | Ethernet drivers, TCP/IP stack, DNS, DHCP, Winsock | 6 |
| Audio & input | HD Audio driver, mixer, Windows audio APIs, XInput | 7 |
| GPU | GPU drivers beyond the firmware framebuffer, own graphics layer | 8 |
| Gaming | Direct3D 9/10/11/12 translation, Game Mode | 9 |
| Drivers | NT-compatible kernel-mode driver model | 10 |
| Op Browser | HTML/CSS engine, JavaScript engine with JIT, DOM, Canvas, WebGL, WebAssembly, test262 and Web Platform Tests, browser UI | 11+ |

## Spec targets vs. measurements

| Target | Status |
| --- | --- |
| Idle RAM < 200 MB | ~1 MiB used after boot. Not meaningful until there is a userland. |
| Idle CPU < 1 % | The CPU halts with no timer ticks. Not meaningful until there is a scheduler. |
| Disk < 2 GB | 16 MiB ISO |
| Boot < 5 s | 1.9 s in QEMU/TCG including firmware. Real hardware not measured. |
