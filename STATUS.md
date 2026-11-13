# OpOS status

**Last updated:** 2026-11-13 · **Version:** 0.1.0 · **Phase:** 2 (user mode), complete

This file lists what works, what is partial and what is missing. "Works"
means an automated test covers it. Anything without a test is listed under
partial or missing.

## How it is verified

`.\build.ps1` (or `cargo xtask test`) runs:

1. **8 host unit tests** for the FAT16, ISO 9660/El Torito and initrd
   writers. They read the generated images back with an independent reader.
2. **62 kernel self-tests.** The shipped `build/opos.iso` boots in QEMU (q35,
   4 CPUs, 512 MiB, edk2 UEFI firmware, TCG). The test flag goes in through
   QEMU fw_cfg, so the tests run on the same image that ships. 15 of them
   run real user programs (PE32+ `.exe` files from the boot image):
   - `utest.exe` attacks the system-call boundary from user mode (19
     checks);
   - `crash.exe` breaks the rules in 16 different ways and must only kill
     itself, with the NTSTATUS Windows would report;
   - `spin.exe` hogs the CPU or blocks forever, and must still be killable.
3. **A normal boot** that measures the time to `OPOS-READY`.
4. **A scripted shell session.** The harness types on the serial port and on
   the emulated PS/2 keyboard, runs `run hello`, `cpus` and `stat`, measures
   idle CPU time and QEMU's host CPU use, and checks that `reboot` resets the
   machine.

Last run (2026-11-13, QEMU 11.1 on Windows 11): **62/62 kernel tests, 8/8
host tests and the shell session passed, 0 compiler warnings.**

### Independent security review of Phase 2

Five specialist reviewers attacked the Phase 2 code: the system-call
boundary, virtual memory, process lifecycle, CPU state and the image loader
with its tests. A separate agent then tried to disprove every finding. Of 29
findings, 28 were confirmed (about 15 distinct issues, as several were
reported more than once) and 1 was refuted. All are fixed, and each fix has a
regression test. The most serious:

- **Kernel entry from compatibility mode (critical).** The GDT had a 32-bit
  user code segment. A program could far-return into it and execute
  `syscall` in compatibility mode, which enters ring 0 through the never-set
  CSTAR MSR with the user's stack and GS base. The slot is now null, so user
  code can only ever run in 64-bit mode. CSTAR also points at a stub that
  fails the call, and SYSENTER is disabled. Tests: `syscall_entry_hardened`
  checks every CPU's GDT and MSRs; `crash.exe` 14 and 15 try the far return.
- **Kernel panics driven by user programs.** Reservations, threads and
  demand-paged memory had no limits, and running out of memory made the
  kernel panic, even inside its own clean-up code. Now:
  - a kernel reserve of RAM is never handed to user memory;
  - committed memory and user page tables are charged against a commit
    limit, as on Windows (`STATUS_COMMITMENT_LIMIT`);
  - reservations, threads and processes have limits;
  - every path that frees memory works without allocating.
  Test: `memory_exhaustion_kills_only_the_process` has a program commit and
  touch memory until it is stopped. Its next commit is refused with
  `STATUS_COMMITMENT_LIMIT` after about 0.5 s while the kernel keeps
  working, and every page and commit charge comes back. (A process that is
  out of frames when it touches a page ends with `STATUS_NO_MEMORY`; the
  test accepts either.)
- **Use-after-free write.** Setting up a new thread's TEB wrote through the
  direct map into a frame that another thread of the process could free
  first. The write now happens under the address-space lock. A related
  latent bug, where a kernel write could land in an image template shared by
  every process, is covered by `kernel_writes_to_image_pages_copy_first`.
- **Processes that could not be killed, or never went away.**
  - A kill was lost if it arrived before a thread first ran, in the window
    on the way out of a system call, or just as a thread went to sleep.
  - A thread created during termination escaped it.
  - A timed wait left a timer entry that kept the thread, and its whole
    process, alive until the deadline, which the program chooses and can set
    to "never".
  - Every self-termination leaked its process object and page-table root.

  Tests: `kill_before_first_run_is_not_lost`, `kill_reaches_waiting_threads`,
  `exited_processes_are_freed`, `timed_waits_leave_no_timer_entries`.
- **SMAP off in interrupt handlers.** User code could set RFLAGS.AC, which
  interrupt entry does not clear, so handlers ran without SMAP. Entry now
  clears it (`interrupt_entry_clears_ac`).
- **Smaller issues.**
  - New threads inherited the firmware's leftover vector registers.
  - A 16-bit frame reference count could overflow into a kernel panic.
  - Debug printing kept interrupts off for up to ~90 ms on a real UART.
  - A racing termination could report `STILL_ACTIVE` as an exit status.
  - Stray NMIs killed user programs.
  - Two tests could not fail on the 4-CPU harness: the FPU-isolation test
    now runs 16 threads that time-share the CPUs, and the CPU-hog test runs
    more hogs than CPUs.

**Second review of the fixes.** Four more reviewers checked every fix
against the new code and looked for problems the fixes introduced, and a
skeptic again tried to disprove each claim. They judged 25 of the 28
findings fully fixed and 3 only partly (out-of-memory protection, debug
printing). They found 11 new problems; 1 more claim was refuted. All are
fixed:

- **A double uncharge.** `MEM_RELEASE` racing with the process's own exit
  could uncharge memory twice and panic the kernel. The accounting now
  happens under the address-space lock.
- **Kernel memory used outside the reserve.** Events and handle tables
  took kernel memory without respecting the reserve. They now fail with
  `STATUS_INSUFFICIENT_RESOURCES` first, and freeing a handle never
  allocates.
- **A commit limit that was too generous.** The limit did not count memory
  the kernel itself holds, or user page tables. It now does, and page
  tables are charged like pages.
- **Shootdowns stuck behind printing.** A CPU waiting for the print lock
  with interrupts off did not answer TLB shootdowns. Now it does, and one
  debug print is capped at 32 lines.
- **Smaller issues.**
  - Every CPU now loads a null LDT instead of keeping whatever the firmware
    left.
  - On older AMD CPUs, one thread's x87 error pointers could be visible to
    the next thread; they are now overwritten before each restore.
  - A child process whose handle could not be stored kept running.
  - A kernel-stack allocation that ran out of memory part-way leaked
    frames.
- **Weak tests.** Four regression tests could pass even with their fix
  reverted. They are now deterministic: a thread is killed while suspended
  before its first run, a wait is interrupted between its check and
  blocking, `terminate` is paused at the critical point, and the initial
  FPU state is built while the registers hold garbage.

**Do the tests catch regressions?** Each fix was reverted in a copy of the
tree, one group at a time, and the suite was run again. Every reverted fix
made its regression test fail:

| Fix reverted | Tests that failed |
| --- | --- |
| 32-bit user code segment, AC clearing, kernel write into an image page, timer-entry removal | `syscall_entry_hardened`, `user_faults_kill_only_their_process`, `interrupt_entry_clears_ac`, `kernel_writes_to_image_pages_copy_first`, `timed_waits_leave_no_timer_entries`, `exited_processes_are_freed` |
| Self-termination keeping its references | `exited_processes_are_freed` |
| FPU template captured from the CPU | `fpu_initial_state_is_clean` |
| FPU state not switched between threads | `user_test_suite_passes` (16 threads time-sharing 4 CPUs) |
| Kill checks before the first entry and after blocking | `kill_before_first_run_is_not_lost`, `wait_rechecks_kill_after_blocking` |
| Exit status decided outside the threads lock | `exit_status_never_still_active` |
| No preemption of user mode | the CPU-hog test starves the test thread; the run hangs and the harness reports that the self-tests did not finish |

The kill check on the way out of a system call has no deterministic test:
its window is a few instructions wide. The fix keeps interrupts off from
the check to `sysretq`.

## Measurements (QEMU/TCG on the build PC, not real hardware)

| Metric | Value |
| --- | --- |
| Boot, QEMU launch to `OPOS-READY` | ~1.9 s (firmware ~1.7 s, loader ~0.13 s, kernel ~0.07 s including starting 3 APs) |
| RAM in use after boot | ~2.4 MiB |
| Idle CPU (shell waiting for input, 3 s) | 100.0 % on all 4 CPUs, 1 timer interrupt in total |
| QEMU host CPU while OpOS idles | 0-1 % of one host core |
| User-mode system call round trip (`NtGetCurrentProcessorNumber`) | ~0.65-0.7 µs |
| Thread wake-up latency (semaphore, IPI path) | ~5 µs same CPU, ~12-20 µs cross-CPU on average |
| Token ring, 8 threads, 16,000 hand-offs | ~2.3 µs per hand-off |
| Time-slice hand-overs, 2 CPU-bound threads on one CPU | ~25 per 100 ms (3 ms slices) |
| Memory hog stopped (commit limit ~480 MiB of 512 MiB) | ~0.5 s from start to `STATUS_COMMITMENT_LIMIT` |
| Timer-driven wake-ups (sleep, timed preemption) | up to ~2 ms late. The lateness does not grow with the sleep length, which points to QEMU's host-timer granularity on Windows rather than the kernel. Not yet measured on hardware. |

## Works (covered by tests)

| Area | What works | Tests |
| --- | --- | --- |
| UEFI boot loader | Own UEFI bindings. Loads the kernel ELF and the initrd, picks a GOP mode, collects the memory map and RSDP, builds page tables, exits boot services and hands over a versioned boot-info block. | every QEMU boot |
| Boot image | `build/opos.iso`: own ISO 9660 + El Torito writer around an own FAT16 EFI partition, plus an own initrd archive with the boot programs. Reproducible. | host tests, QEMU CD boot |
| CPU setup | Per-CPU GDT and TSS with IST stacks, IDT for all 256 vectors, NX, WP, global pages, PAT with write-combining, SMEP, SMAP, UMIP, XSAVE, on every CPU. No 32-bit user code segment. | `every_cpu_has_its_own_state`, `cpu_protection_features_enabled`, `cpu_hardening_enabled`, `syscall_entry_hardened` |
| Exceptions | Register dump, decoded page faults, backtrace, fault-recovering memory probes. On panic, the other CPUs are stopped with an NMI; other NMIs are counted and ignored. | `page_fault_reports_faulting_address`, `null_page_is_unmapped`, `stray_nmi_is_ignored` |
| Memory | Bitmap frame allocator with a kernel reserve, kernel page tables with exact permissions, direct map with 1 GiB/2 MiB pages, WC/UC MMIO, heap, kernel stacks with guard pages, TLB shootdowns. | 12 tests, incl. `tlb_shootdown_reaches_every_cpu`, `kernel_stack_has_guard_page`, `join_reclaims_thread_stacks` |
| Interrupt controllers | Local APIC in x2APIC mode (xAPIC MMIO fallback in the code), IO-APIC routing with MADT overrides, IPIs. | `legacy_irqs_routed_through_ioapic`, `no_stray_interrupts` |
| Timer | Tickless per-CPU LAPIC timer. TSC-deadline mode is used when present and working, with a one-shot fallback. | `sleep_is_accurate`, `idle_cpus_stay_asleep` |
| SMP | Every CPU in the MADT is started through a real-mode → long-mode trampoline. | `smp_all_cpus_online`, `threads_spread_across_cpus` |
| Scheduler | Preemptive, 32 priorities, per-CPU run queues, 3 ms time slices, priority preemption, work stealing, idle CPUs halt. Kernel and user threads share it. | `time_slices_share_a_cpu`, `higher_priority_wakeup_preempts`, `lower_priority_waiter_no_timer_storm`, `token_ring_across_cpus`, `sleepers_wake_in_deadline_order`, `wakeup_latency`, `user_cpu_hog_is_preempted_and_killed` |
| Synchronisation | Spinlocks (interrupt-safe), wait queues with timeouts, sleeping mutex, semaphore. | `mutex_counter_is_exact`, `semaphore_producer_consumer`, `spinlock_exclusion_and_irq_restore` |
| User programs | Windows-format PE32+ executables (x64, no imports), loaded at their preferred base from shared copy-on-write templates. Malformed images are rejected. | `user_hello_runs`, `image_pages_shared_between_processes`, `malformed_images_rejected` |
| Processes and threads | Isolated address spaces, ring 3 through `syscall`/`sysret`, TEB at `gs:[0x30]` and PEB as on Windows, per-thread FPU/SSE/AVX state starting clean, exit codes, termination of processes and threads from inside or outside. Everything a process owned is freed when it exits. | `address_spaces_are_isolated`, `user_memory_released_on_exit`, `exited_processes_are_freed`, `kill_before_first_run_is_not_lost`, `kill_reaches_waiting_threads`, `exit_status_never_still_active`, utest |
| Virtual memory (NT semantics) | Reserve (64 KiB granularity), commit, decommit, release and protect; demand paging; `PAGE_NOACCESS`; stacks that grow on demand with a guard page; a commit limit (`STATUS_COMMITMENT_LIMIT`). | utest (`allocate_and_free`, `reserve_then_commit`, `protect`, `demand_paging_64mib`, `stack_grows_on_demand`, `commit_limit_enforced`, `reservations_are_bounded`), `memory_exhaustion_kills_only_the_process` |
| System calls | 18 services with NT calling convention and NTSTATUS results: process/thread termination, handles, yield and delay, virtual memory, events and waits with timeouts, thread and process creation, performance counter, debug output. Every user pointer is checked and copied with SMAP enforced. | utest (`bad_pointers_rejected`, `bad_handles_rejected`, `bad_parameters_rejected`, `unknown_syscalls_rejected`, `syscall_round_trip`) |
| Handles and objects | NT-style handle tables (multiples of 4, pseudo-handles -1 and -2) for processes, threads and events (manual and auto reset). | utest (`events_and_waits`, `wait_timeout`, `threads_and_exit_codes`) |
| User faults | Access violations, NX and W^X violations, privileged and illegal instructions, divide by zero, breakpoints, stack overflow, compatibility-mode attempts and memory exhaustion end only the faulting process, with the NTSTATUS Windows uses. | `user_faults_kill_only_their_process` (15 kinds), `memory_exhaustion_kills_only_the_process` |
| Input | PS/2 keyboard (US layout, shift, caps, ctrl) and COM1 serial, merged into one input stream. | `keyboard_scancode_translation` and the shell session |
| Kernel shell | `help`, `echo`, `version`, `cpus`, `threads`, `mem`, `uptime`, `sleep`, `stat`, `lat`, `ls`, `run`, `ps`, `kill`, `clear`, `reboot`. | shell session |
| ACPI | RSDP/XSDT, MADT (CPUs, IO-APICs, overrides), FADT (reset register, 8042 flag). | `acpi_tables_valid`, `acpi_cpu_count_matches_harness` |
| Console | Framebuffer text console with the project's own 5x8 font, mirrored to serial. | `glyph_rendering_matches_font` |
| Build | One command, stable Rust, zero third-party crates. User programs are linked with Rust's bundled `rust-lld`. | every run |

## Partial

| Area | What is missing |
| --- | --- |
| Real hardware | OpOS has only booted in QEMU. The xAPIC path, TSC-deadline mode, a real i8042 and USB boot have never run. |
| Timer precision | Not measured on real hardware. In QEMU on Windows, timer-driven wake-ups land up to ~2 ms late. |
| TSC | Assumed invariant and synchronised across CPUs. Neither is checked yet. |
| Scheduler | No CPU affinity masks (only "pinned to one CPU"), no priority inheritance, no load balancing beyond stealing by idle CPUs, no per-thread CPU-time limits. User threads all run at one priority. |
| System calls | The services have NT semantics, but OpOS's own service numbers: real Windows programs call `ntdll`, which comes in Phase 4. Only the calling process can be the target of the memory calls. No handle duplication or inheritance, no alertable waits or APCs, no waits on several objects. |
| Executables | No imports, DLLs, relocations or TLS: programs must have none and are loaded at their preferred base. They come from the initrd, as there is no file system yet. |
| Exceptions | No structured exception handling (SEH) or vectored handlers: an exception always ends the process. |
| Virtual memory | No page file: the commit limit is the RAM not held by the kernel, minus the kernel reserve. Kernel memory used after a commit can still make a committed page fail on first touch (the process then ends with `STATUS_NO_MEMORY`; the kernel is protected by its reserve). No sections, shared memory or memory-mapped files. Per-page state takes one byte of kernel memory per reserved page, so a process can reserve at most 64 GiB (some Windows programs reserve far more). |
| Limits | 1,024 processes and 1,024 threads per process at a time. |
| Output | Programs can only print through a debug system call that goes to the kernel log (at most 32 lines of 240 characters per call); there is no console subsystem. The serial port is written by polling with interrupts off (about 20 ms per line on a real 115200-baud UART). |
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
| Storage | PCI enumeration, AHCI, NVMe, VFS, own filesystem (OpFS), FAT32 | 3 |
| Windows | PE loader with imports and relocations, DLLs, `ntdll` with Windows service numbers, kernel32, registry, console apps, SEH | 4 |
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
| Idle RAM < 200 MB | ~2.4 MiB after boot. Not meaningful until there is a desktop. |
| Idle CPU < 1 % | Guest CPUs 100 % idle with no timer ticks. QEMU itself uses ~1 % of a host core. |
| Disk < 2 GB | 16 MiB ISO |
| Boot < 5 s | ~1.9 s in QEMU/TCG including firmware. Real hardware not measured. |
