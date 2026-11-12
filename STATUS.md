# OpOS status

**Last updated:** 2026-11-12 · **Version:** 0.1.0 · **Phase:** 1 (kernel core), complete

This file lists what works, what is partial and what is missing. "Works"
means an automated test covers it. Anything without a test is listed under
partial or missing.

## How it is verified

`.\build.ps1` (or `cargo xtask test`) runs:

1. **6 host unit tests** for the FAT16 and ISO 9660/El Torito writers. They
   read the generated images back with an independent reader.
2. **41 kernel self-tests.** The shipped `build/opos.iso` boots in QEMU (q35,
   4 CPUs, 512 MiB, edk2 UEFI firmware, TCG). The test flag goes in through
   QEMU fw_cfg, so the tests run on the same image that ships.
3. **A normal boot** that measures the time to `OPOS-READY`.
4. **A scripted shell session.** The harness types on the serial port and on
   the emulated PS/2 keyboard, runs `cpus` and `stat`, measures idle CPU time
   and QEMU's host CPU use, and checks that `reboot` resets the machine.

Last run (2026-11-12, QEMU 11.1 on Windows 11): **41/41 kernel tests, 6/6
host tests and the shell session passed, 0 compiler warnings.**

### Independent review of Phase 1

Five specialist reviewers read all Phase 1 code: scheduler, interrupts, the
start-up and context-switch assembly, memory safety, and drivers plus the
test harness. A separate agent then tried to disprove every finding. Of 25
findings, 24 were confirmed (16 distinct issues, as some were reported
twice) and 1 was refuted. All 16 are fixed. The most serious:

- **Timer-interrupt storm.** A CPU whose running thread outranked every
  waiting thread kept re-arming an expired time slice. On real hardware with
  TSC-deadline timers this hangs the CPU. The new regression test
  `lower_priority_waiter_no_timer_storm` measured 3,078 timer interrupts in
  30 ms with the old code; with the fix it records almost none.
- **Scheduler deadlock.** Two CPUs could each wait forever on a thread the
  other was still switching away from. Now only an idle CPU ever waits for
  another CPU's switch. The new stress test `token_ring_across_cpus` runs
  16,000 cross-CPU hand-offs.
- **Starvation.** A woken thread could wait behind a higher-priority thread
  while other CPUs ran lower-priority work or idled. Placement now prefers a
  CPU the thread can preempt, and queued threads nudge idle CPUs to steal.
- **Real-hardware issues.**
  - Missing `mfence; lfence` before x2APIC IPIs.
  - Serial and keyboard interrupts enabled before their IO-APIC pins were
    routed, which can kill input for good.
  - A racy i8042 start-up sequence.
  - A late-starting CPU could run on another CPU's stack.
  - The panic NMI went to CPUs that were still starting up.
- **Smaller issues.** Nested printing deadlocks, panic reports cut short by
  a second panicking CPU, a TLB-shootdown gap when a thread migrates
  mid-unmap, overflow in long sleeps, the AP error interrupt being silently
  masked, lock guards that were `Sync` when they should not be, a hard-coded
  CPU index in the shell's `lat`, and missing QEMU diagnostics in the harness.

## Measurements (QEMU/TCG on the build PC, not real hardware)

| Metric | Value |
| --- | --- |
| Boot, QEMU launch to `OPOS-READY` | ~2.0 s (firmware ~1.7 s, loader ~0.13 s, kernel ~0.07 s including starting 3 APs) |
| RAM in use after boot | ~2 MiB |
| Idle CPU (shell waiting for input, 3 s) | 100.0 % on all 4 CPUs, 1 timer interrupt in total |
| QEMU host CPU while OpOS idles | 0-1 % of one host core |
| Thread wake-up latency (semaphore, IPI path) | ~6 µs same CPU, ~16-20 µs cross-CPU |
| Token ring, 8 threads, 16,000 hand-offs | ~2.5 µs per hand-off |
| Time-slice hand-overs, 2 CPU-bound threads on one CPU | ~24 per 100 ms (3 ms slices) |
| Timer-driven wake-ups (sleep, timed preemption) | up to ~1.6 ms late for sleeps, ~1.2-2.2 ms for timed preemption. The lateness does not grow with the sleep length, which points to QEMU's host-timer granularity on Windows rather than the kernel. Not yet measured on hardware. |

## Works (covered by tests)

| Area | What works | Tests |
| --- | --- | --- |
| UEFI boot loader | Own UEFI bindings. Loads the kernel ELF, picks a GOP mode, collects the memory map and RSDP, builds page tables, exits boot services and hands over a versioned boot-info block. | every QEMU boot |
| Boot image | `build/opos.iso`: own ISO 9660 + El Torito writer around an own FAT16 EFI partition. Reproducible. | host tests, QEMU CD boot |
| CPU setup | Per-CPU GDT and TSS with IST stacks, IDT for all 256 vectors, NX, WP, global pages, PAT with write-combining, on every CPU. | `every_cpu_has_its_own_state`, `cpu_protection_features_enabled` |
| Exceptions | Register dump, decoded page faults, backtrace, fault-recovering memory probes. On panic, the other CPUs are stopped with an NMI. | `page_fault_reports_faulting_address`, `null_page_is_unmapped` |
| Memory | Bitmap frame allocator, kernel page tables with exact permissions, direct map with 1 GiB/2 MiB pages, WC/UC MMIO, heap, kernel stacks with guard pages, TLB shootdowns on unmap. | 12 tests, incl. `tlb_shootdown_reaches_every_cpu`, `kernel_stack_has_guard_page`, `join_reclaims_thread_stacks` |
| Interrupt controllers | Local APIC in x2APIC mode (xAPIC MMIO fallback in the code), IO-APIC routing with MADT overrides, IPIs. | `legacy_irqs_routed_through_ioapic`, `no_stray_interrupts` |
| Timer | Tickless per-CPU LAPIC timer. TSC-deadline mode is used when present and working, with a one-shot fallback. | `sleep_is_accurate`, `idle_cpus_stay_asleep` |
| SMP | Every CPU in the MADT is started through a real-mode → long-mode trampoline. | `smp_all_cpus_online`, `threads_spread_across_cpus` |
| Scheduler | Preemptive, 32 priorities, per-CPU run queues, 3 ms time slices, priority preemption, work stealing, idle CPUs halt. | `time_slices_share_a_cpu`, `higher_priority_wakeup_preempts`, `lower_priority_waiter_no_timer_storm`, `token_ring_across_cpus`, `sleepers_wake_in_deadline_order`, `wakeup_latency` |
| Synchronisation | Spinlocks (interrupt-safe), wait queues, sleeping mutex, semaphore. | `mutex_counter_is_exact`, `semaphore_producer_consumer`, `spinlock_exclusion_and_irq_restore` |
| Input | PS/2 keyboard (US layout, shift, caps, ctrl) and COM1 serial, merged into one input stream. | `keyboard_scancode_translation` and the shell session |
| Kernel shell | `help`, `echo`, `cpus`, `threads`, `mem`, `uptime`, `sleep`, `stat`, `lat`, `clear`, `reboot`. | shell session |
| ACPI | RSDP/XSDT, MADT (CPUs, IO-APICs, overrides), FADT (reset register, 8042 flag). | `acpi_tables_valid`, `acpi_cpu_count_matches_harness` |
| Console | Framebuffer text console with the project's own 5x8 font, mirrored to serial. | `glyph_rendering_matches_font` |
| Build | One command, stable Rust, zero third-party crates. | every run |

## Partial

| Area | What is missing |
| --- | --- |
| Real hardware | OpOS has only booted in QEMU. The xAPIC path, TSC-deadline mode, a real i8042 and USB boot have never run. |
| Timer precision | Not measured on real hardware. In QEMU on Windows, timer-driven wake-ups land about 1-1.5 ms late. |
| TSC | Assumed invariant and synchronised across CPUs. Neither is checked yet. |
| Scheduler | No CPU affinity masks (only "pinned to one CPU"), no priority inheritance, no load balancing beyond stealing by idle CPUs, no per-thread CPU-time limits. |
| Kernel heap | Small-object pages are never returned to the frame allocator. Large allocations need contiguous memory. No per-CPU caches. |
| Console | ASCII only. Scrolling reads back from video memory, which is slow on real GPUs. |
| ACPI | Tables are only discovered. There is no AML interpreter, so no power-off, no ACPI device enumeration and no power management. |
| Shell | A diagnostic tool inside the kernel, not the user-facing Terminal app. |
| Image size | El Torito limits the EFI system partition to 32 MiB. It is 16 MiB today. |

## Missing

Everything else in the specification is not started. Planned phases are in
[docs/ROADMAP.md](docs/ROADMAP.md).

| Area | Items | Planned phase |
| --- | --- | --- |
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
| Idle RAM < 200 MB | ~2 MiB after boot. Not meaningful until there is a userland. |
| Idle CPU < 1 % | Guest CPUs 100 % idle with no timer ticks. QEMU itself uses ~1 % of a host core. |
| Disk < 2 GB | 16 MiB ISO |
| Boot < 5 s | ~1.95 s in QEMU/TCG including firmware. Real hardware not measured. |
