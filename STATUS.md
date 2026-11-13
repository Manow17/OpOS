# OpOS status

**Last updated:** 2026-11-13 · **Version:** 0.1.0 · **Phase:** 3 (storage), complete

This file lists what works, what is partial and what is missing. "Works"
means an automated test covers it. Anything without a test is listed under
partial or missing.

## How it is verified

`.\build.ps1` (or `cargo xtask test`) runs:

1. **70 host unit tests.**
   - 9 for the FAT16, ISO 9660/El Torito and initrd writers, which read the
     generated images back with an independent reader.
   - 61 for the storage crate (GPT, OpFS, FAT). Among them:
     - a model-based random test that checks OpFS against an in-memory
       model;
     - crash simulation at hundreds of points, where each pending write is
       kept, lost, cut to a prefix of its sectors or reduced to a random
       subset of them;
     - commit and read failures injected at every possible point;
     - crafted and damaged images, which must give errors and never a
       panic.
2. **73 kernel self-tests.** The shipped `build/opos.iso` boots in QEMU
   (q35, 4 CPUs, 512 MiB, edk2 UEFI firmware, TCG) with a blank disk on
   each kind of controller: SATA (AHCI), NVMe and virtio-blk. The test flag
   goes in through QEMU fw_cfg, so the tests run on the same image that
   ships. 17 of them run real user programs (PE32+ `.exe` files):
   - `utest.exe` attacks the system-call boundary from user mode;
   - `crash.exe` breaks the rules in 16 different ways and must only kill
     itself, with the NTSTATUS Windows would report;
   - `spin.exe` hogs the CPU or blocks forever, and must still be killable;
   - `ftest.exe` runs 12 groups of file-system-call checks on an OpFS
     volume and on a FAT volume, twice each;
   - a program written to an OpFS volume is started from there.
3. **A normal boot** that measures the time to `OPOS-READY`.
4. **A scripted shell session.** The harness types on the serial port and on
   the emulated PS/2 keyboard, runs `run hello`, `cpus` and `stat`, measures
   idle CPU time and QEMU's host CPU use, and checks that `reboot` resets the
   machine.
5. **Install, boot from disk, power cut.** The harness:
   - installs OpOS on a blank NVMe disk with the shell's `install` command;
   - boots that disk alone, with no ISO, and runs a program from `C:`;
   - cuts the power while the shell's `stress` command is writing and
     syncing files;
   - checks the disk on the host (journal replay, fsck, every file that
     was reported synced);
   - boots OpOS from the disk again and runs `verify`.

Last run (2026-11-13, QEMU 11.1 on Windows 11): **all steps passed: 70/70
host tests, 73/73 kernel tests, the shell session, and install / boot from
disk / power-cut recovery (host: 1 transaction replayed, fsck clean, 105
complete and 0 partial files; OpOS: fsck clean). 0 compiler warnings.**

### Independent reviews of Phase 3

**First review.** Three specialist reviewers attacked the Phase 3 code:
the disk drivers, the file system calls with the volume layer, and the disk
formats (GPT, OpFS, FAT). They raised 36 claims. A separate agent then
tried to disprove each one, and all 36 were confirmed. Every one is fixed
and has a regression test. The most serious:

- **Kernel panics from untrusted disks.** Any attached disk is read at
  boot. A crafted GPT (entry size up to 4 GiB), a FAT boot sector (a
  table smaller than its cluster count, sizes that wrap in 32 bits, zero
  clusters) or an OpFS image (a 32 GiB directory) made the kernel allocate
  memory sized by the disk, or index past a buffer, and halt. All on-disk
  structures are now bounded before they are used, with 64-bit
  arithmetic, and allocation failures become errors.
- **Kernel panics and hangs from user programs.**
  - Growing a FAT file to 4 GiB allocated 4 GiB of kernel memory at once.
  - The directory-pattern matcher was recursive: thousands of `*` overflowed
    the kernel stack, and some patterns ran for years.
  - Loading a 256 MiB program read the whole file into kernel memory.
  - A file could be released, with disk I/O, while a spinlock was held.

  Now:
  - growth checks for space first;
  - the matcher runs in O(pattern x name) steps without recursion;
  - programs are read section by section into their page templates;
  - objects are released only after locks are dropped.
- **DMA into freed memory.** A disk command that timed out returned its
  buffer to the caller while the device could still write to it. The
  device (AHCI port, NVMe or virtio controller) is now stopped before
  that, and the disk goes offline. Bus mastering is enabled only after a
  reset, MSI-X entries start masked, and devices limited to 32-bit DMA get
  bounce buffers.
- **Data loss and corruption.**
  - Renames on OpFS and FAT removed the old name before the new one was
    known to fit.
  - The OpFS journal superblock's fields and checksum were in different
    512-byte sectors, so a torn write made the volume unmountable.
  - Deleting one very large file needed a transaction bigger than the
    journal, after which every commit failed.
  - Retrying a failed commit could tear a committed transaction.
  - Each handle kept its own copy of the path, so delete-on-close could
    delete an unrelated file created after a rename.
  - Appends from two handles overwrote each other.
- **Windows semantics that were missing:**
  - share access (`STATUS_SHARING_VIOLATION`);
  - delete-pending shared by all handles (`STATUS_DELETE_PENDING`);
  - the DOS wildcards that `FindFirstFile` sends;
  - EFI system partitions without a drive letter, so programs cannot
    replace the boot files.

**How the fixes were made and checked.**
- **OpFS, journal and GPT.** An engineer agent fixed these in a separate
  worktree. A second agent reviewed that work adversarially and found three
  more real problems:
  - free counts that could pass their limits and lock the volume;
  - a write failing with NoSpace after it had changed data;
  - an unchecked orphan-list link reaching the superblock.

  The repair fixed those, plus two half-done-operation gaps and two related
  bugs it found itself (a looping orphan list deleting a live file, and a
  rename over a damaged entry deleting the root). Each new test was
  checked to fail against the previous code.
- **Volume layer, system calls, FAT and loader.** Three reviewers went over
  the fixes again and found 25 more problems (9 verified, 16 lower). Among
  them:
  - overwrite opens that ignored share access and the read-only attribute;
  - delete-on-close that skipped the root, read-only and non-empty checks;
  - FAT 8.3 aliases that got around the rule against renaming a directory
    with files open below it;
  - kernel buffers sized by user input taken from the kernel's reserve;
  - in-place FAT writes that walked the whole cluster chain each time.

  All 25 are fixed, with tests.
- **Final review.** Two more reviewers attacked the OpFS repair and the
  second-round fixes. A skeptic tried to refute each of their 12 findings
  and confirmed all 12. All are fixed, with tests:
  - a shrinking truncate zeroed live bytes before the new size committed,
    so a crash could leave zeros inside a file;
  - the allocator could hand out the backup superblock's block when its
    bitmap bit was damaged;
  - a read-only volume still wrote cached file data back on eviction;
  - a damaged entry whose kind byte lies let unlink delete a non-empty
    directory;
  - 8.3 aliases could make a FAT handle's stored path megabytes long;
  - FILE_DISPOSITION_ON_CLOSE with IGNORE_READONLY was lost at close;
  - listing a directory and reading attributes skipped their access checks;
  - an untrusted disk listing many FAT partitions could fill memory with
    allocation tables;
  - an OpFS rename could replace a directory;
  - the directory-rename check copied every open file's path with
    interrupts off;
  - relative opens found their RootDirectory handle by path, not by
    identity.

## Measurements (QEMU/TCG on the build PC, not real hardware)

| Metric | Value |
| --- | --- |
| Boot, QEMU launch to `OPOS-READY` | ~1.8-1.9 s (firmware ~1.6 s, loader ~0.14 s, kernel ~0.08 s including starting 3 APs and enumerating PCI) |
| Boot from the installed disk (no ISO) | ~1.4 s to the shell |
| Install to a blank disk | ~0.7 s (GPT, FAT32 ESP, OpFS, boot files, programs) |
| Disk reads, 128 KiB requests, one at a time | NVMe ~1.2-1.5 GB/s, virtio-blk ~2.1-3.1 GB/s, SATA ~1.6-2.8 GB/s |
| OpFS, 16 MiB sequential write + sync / read | ~59-78 / ~63-93 MiB/s (every block goes through the journaled block cache) |
| Idle CPU (shell waiting for input, 3 s) | 100.0 % on all 4 CPUs, 1 timer interrupt in total |
| QEMU host CPU while OpOS idles | 0.5-1 % of one host core |
| User-mode system call round trip (`NtGetCurrentProcessorNumber`) | ~0.33 µs |
| Thread wake-up latency (semaphore, IPI path) | ~9-11 µs same CPU, ~22-24 µs cross-CPU on average |
| Token ring, 8 threads, 16,000 hand-offs | ~2.2 µs per hand-off |
| Memory hog stopped (commit limit ~477 MiB of 512 MiB) | ~0.3 s from start to `STATUS_COMMITMENT_LIMIT` |
| Timer-driven wake-ups | up to ~1-2 ms late; this points to QEMU's host-timer granularity on Windows rather than the kernel. Not yet measured on hardware. |

TCG emulation dominates these numbers; real hardware has not been
measured.

## Works (covered by tests)

| Area | What works | Tests |
| --- | --- | --- |
| UEFI boot loader | Own UEFI bindings. Loads the kernel ELF and the initrd from the CD or from an installed disk, picks a GOP mode, collects the memory map and RSDP, builds page tables, exits boot services and hands over a versioned boot-info block (version 3) that names the GPT partition it was started from. | every QEMU boot, install test |
| Boot image | `build/opos.iso`: own ISO 9660 + El Torito writer around an own FAT16 EFI partition, plus an own initrd archive with the boot programs. Reproducible. | host tests, QEMU CD boot |
| CPU setup | Per-CPU GDT and TSS with IST stacks, IDT for all 256 vectors, NX, WP, global pages, PAT with write-combining, SMEP, SMAP, UMIP, XSAVE, on every CPU. No 32-bit user code segment. | `every_cpu_has_its_own_state`, `cpu_protection_features_enabled`, `cpu_hardening_enabled`, `syscall_entry_hardened` |
| Exceptions | Register dump, decoded page faults, backtrace, fault-recovering memory probes. On panic, the other CPUs are stopped with an NMI; other NMIs are counted and ignored. | `page_fault_reports_faulting_address`, `null_page_is_unmapped`, `stray_nmi_is_ignored` |
| Memory | Bitmap frame allocator with a kernel reserve and contiguous allocation below a limit (for 32-bit DMA), kernel page tables with exact permissions, direct map with 1 GiB/2 MiB pages, WC/UC MMIO, heap, kernel stacks with guard pages, TLB shootdowns. | 12 tests, incl. `tlb_shootdown_reaches_every_cpu`, `kernel_stack_has_guard_page`, `join_reclaims_thread_stacks` |
| Interrupt controllers | Local APIC in x2APIC mode (xAPIC MMIO fallback in the code), IO-APIC routing with MADT overrides, IPIs, device vectors for MSI/MSI-X. | `legacy_irqs_routed_through_ioapic`, `no_stray_interrupts`, `device_interrupt_vectors_dispatch` |
| Timer | Tickless per-CPU LAPIC timer. TSC-deadline mode is used when present and working, with a one-shot fallback. CMOS real-time clock for file times. | `sleep_is_accurate`, `idle_cpus_stay_asleep` |
| SMP | Every CPU in the MADT is started through a real-mode → long-mode trampoline. | `smp_all_cpus_online`, `threads_spread_across_cpus` |
| Scheduler | Preemptive, 32 priorities, per-CPU run queues, 3 ms time slices, priority preemption, work stealing, idle CPUs halt. Kernel and user threads share it. | `time_slices_share_a_cpu`, `higher_priority_wakeup_preempts`, `lower_priority_waiter_no_timer_storm`, `token_ring_across_cpus`, `sleepers_wake_in_deadline_order`, `wakeup_latency`, `user_cpu_hog_is_preempted_and_killed` |
| Synchronisation | Spinlocks (interrupt-safe), wait queues with timeouts, sleeping mutex, semaphore. | `mutex_counter_is_exact`, `semaphore_producer_consumer`, `spinlock_exclusion_and_irq_restore` |
| PCI | Enumeration through ECAM (ACPI MCFG) or ports 0xCF8/0xCFC, across bridges; BAR sizing; MSI and MSI-X with masked entries. | `pci_devices_enumerated`, `device_interrupt_vectors_dispatch` |
| Disk drivers | AHCI (SATA), NVMe and virtio-blk. Interrupt completion, a 30 s timeout that stops the device before the buffer is released, scatter lists from any kernel buffer (unaligned ones bounced), 32-bit DMA bounce buffers, FLUSH. | `disks_read_write_flush` on each controller type |
| Partitions | GPT read and write with CRC checks and a fallback to the backup when the primary is damaged or unreadable; protective MBR; bounds on everything a table claims. | storage host tests, `volumes_partition_format_mount` |
| OpFS | The project's own file system: extents, NT times and attributes, case-insensitive case-preserving names, CRC-32C on metadata, an ordered-mode metadata journal, orphan list, bounded transaction steps with undo, read-only after a failed commit, torn-write-safe superblocks, recount and repair of free counts on mount, `fsck`. | storage host tests (model test, crash and torn-write tests, fault injection, crafted images), `files_on_every_volume`, `parallel_file_stress_and_remount`, `file_throughput`, power-cut test |
| FAT | FAT12, FAT16 and FAT32 with long names, read and write, formatting. Incremental table writes, 8.3 aliases, rename that cannot lose a file, bounded against damaged volumes. | storage host tests, `files_on_every_volume`, ftest on FAT |
| Volumes | OpFS and FAT volumes mounted at boot; drive letters with the boot disk's OpFS as `C:`; EFI system partitions without a letter; remount. | `volumes_partition_format_mount`, `parallel_file_stress_and_remount`, install test |
| File system calls (NT semantics) | `NtCreateFile`, `NtReadFile`, `NtWriteFile`, `NtQueryInformationFile`, `NtSetInformationFile`, `NtQueryDirectoryFile`, `NtFlushBuffersFile`. NT paths and relative opens, the six dispositions, share access, delete-pending and delete-on-close, rename (with replace), append-only handles, read-only files, DOS wildcards, information classes 4-9, 14, 16-18, 34, 35 (query) and 4, 10, 13, 14, 19, 20, 64, 65 (set). | ftest (12 groups) on OpFS and FAT |
| Installing and booting from disk | `install diskN yes` writes a GPT, a FAT32 EFI system partition with the boot files and an OpFS volume with the programs; the firmware boots the disk; the kernel makes that disk's OpFS `C:`. | install test |
| User programs | Windows-format PE32+ executables (x64, no imports) from the initrd or from a disk, loaded at their preferred base from shared copy-on-write templates. Malformed images are rejected. | `user_hello_runs`, `image_pages_shared_between_processes`, `malformed_images_rejected`, `programs_run_from_disk` |
| Processes and threads | Isolated address spaces, ring 3 through `syscall`/`sysret`, TEB at `gs:[0x30]` and PEB as on Windows, per-thread FPU/SSE/AVX state starting clean, exit codes, termination of processes and threads from inside or outside. Everything a process owned is freed when it exits, including its open files. | `address_spaces_are_isolated`, `user_memory_released_on_exit`, `exited_processes_are_freed`, `kill_before_first_run_is_not_lost`, `kill_reaches_waiting_threads`, `exit_status_never_still_active`, utest |
| Virtual memory (NT semantics) | Reserve (64 KiB granularity), commit, decommit, release and protect; demand paging; `PAGE_NOACCESS`; stacks that grow on demand with a guard page; a commit limit (`STATUS_COMMITMENT_LIMIT`). | utest, `memory_exhaustion_kills_only_the_process` |
| System calls | 25 services with NT calling convention and NTSTATUS results: process/thread termination, handles, yield and delay, virtual memory, events and waits with timeouts, thread and process creation, performance counter, debug output, files. Every user pointer is checked and copied with SMAP enforced. | utest, ftest |
| Handles and objects | NT-style handle tables (multiples of 4, pseudo-handles -1 and -2) for processes, threads, events and files. | utest, ftest |
| User faults | Access violations, NX and W^X violations, privileged and illegal instructions, divide by zero, breakpoints, stack overflow, compatibility-mode attempts and memory exhaustion end only the faulting process, with the NTSTATUS Windows uses. | `user_faults_kill_only_their_process` (15 kinds), `memory_exhaustion_kills_only_the_process` |
| Input | PS/2 keyboard (US layout, shift, caps, ctrl) and COM1 serial, merged into one input stream. | `keyboard_scancode_translation` and the shell session |
| Kernel shell | `help`, `echo`, `version`, `cpus`, `threads`, `mem`, `uptime`, `sleep`, `stat`, `lat`, `ls`, `run` (also `run C:\path.exe`), `ps`, `kill`, `disks`, `vol`, `dir`, `type`, `fsck`, `sync`, `install`, `stress`, `verify`, `clear`, `reboot`. | shell session, install test |
| ACPI | RSDP/XSDT, MADT (CPUs, IO-APICs, overrides), FADT (reset register, 8042 flag), MCFG. | `acpi_tables_valid`, `acpi_cpu_count_matches_harness` |
| Console | Framebuffer text console with the project's own 5x8 font, mirrored to serial. | `glyph_rendering_matches_font` |
| Build | One command, stable Rust, zero third-party crates. User programs are linked with Rust's bundled `rust-lld`. | every run |

## Partial

| Area | What is missing |
| --- | --- |
| Real hardware | OpOS has only booted in QEMU. The xAPIC path, TSC-deadline mode, a real i8042, real SATA/NVMe controllers and USB boot have never run. |
| Timer precision | Not measured on real hardware. In QEMU on Windows, timer-driven wake-ups land up to ~2 ms late. |
| TSC | Assumed invariant and synchronised across CPUs. Neither is checked yet. |
| Scheduler | No CPU affinity masks (only "pinned to one CPU"), no priority inheritance, no load balancing beyond stealing by idle CPUs, no per-thread CPU-time limits. User threads all run at one priority. |
| Disk drivers | One command in flight per queue (no queue depth). Device interrupts all go to the boot CPU (no interrupt remapping). A timed-out device goes offline instead of being reset and retried. No ATAPI (the CD drive is not usable after boot), no TRIM, no hot-plug, no USB storage. |
| OpFS | No shared page cache: each volume has its own block cache, and every write goes through it. `fsck` checks but does not repair. Programs cannot create hard links; on a volume crafted to have them, deleting or renaming through one name can act on another name of the same file. A write longer than 1 MiB that fails with "too many extents" after its first step keeps the steps already written. File data overwritten in place is not journaled (ordered mode, as ext4 by default). No online resize, quotas, compression, alternate streams or security descriptors. |
| FAT | No journal: a crash can lose or leak clusters. Volumes that need more than 64 MiB of allocation table in memory (more than 16 million clusters) are not mounted, and all FAT volumes together keep at most an eighth of RAM for their tables. FileInternalInformation changes when a file is renamed (as with Windows' FAT driver). |
| File system calls | All I/O is synchronous: completion routines (APCs) are refused, and there are no I/O completion ports, oplocks, byte-range locks, change notifications, extended attributes or security descriptors. FileBothDirectoryInformation reports no 8.3 short names. Programs see `\??\X:` paths only (no `\Device\` or volume GUID paths). A rename whose target is given relative to a RootDirectory handle still finds that handle's directory by its path (opens find it by identity). |
| System calls | The services have NT semantics but OpOS's own service numbers: real Windows programs call `ntdll`, which comes in Phase 4. Only the calling process can be the target of the memory calls. No handle duplication or inheritance, no alertable waits or APCs, no waits on several objects. |
| Executables | No imports, DLLs, relocations or TLS: programs must have none and are loaded at their preferred base. |
| Exceptions | No structured exception handling (SEH) or vectored handlers: an exception always ends the process. |
| Virtual memory | No page file: the commit limit is the RAM not held by the kernel, minus the kernel reserve. Kernel memory used after a commit can still make a committed page fail on first touch (the process then ends with `STATUS_NO_MEMORY`; the kernel is protected by its reserve). No sections, shared memory or memory-mapped files. Per-page state takes one byte of kernel memory per reserved page, so a process can reserve at most 64 GiB. |
| Limits | 1,024 processes, 1,024 threads per process and 16,384 handles per process at a time. |
| Output | Programs can only print through a debug system call that goes to the kernel log (at most 32 lines of 240 characters per call); there is no console subsystem. The serial port is written by polling with interrupts off. |
| Kernel heap | Small-object pages are never returned to the frame allocator. Large allocations need contiguous memory. No per-CPU caches. |
| Console | ASCII only. Scrolling reads back from video memory, which is slow on real GPUs. |
| ACPI | Tables are only discovered. There is no AML interpreter, so no power-off, no ACPI device enumeration and no power management. |
| Shell | A diagnostic tool inside the kernel, not the user-facing Terminal app. |
| Volumes | Drive letters follow disk order and are not remembered. No mount manager, no removable media. At most 128 volumes are mounted from one disk, and partitions that overlap one already mounted are skipped. |

## Missing

Everything else in the specification is not started. Planned phases are in
[docs/ROADMAP.md](docs/ROADMAP.md).

| Area | Items | Planned phase |
| --- | --- | --- |
| Windows | PE loader with imports and relocations, DLLs, `ntdll` with Windows service numbers, kernel32, registry, console apps, SEH | 4 |
| Desktop | Compositor, window manager, dark glass theme, dock, launcher, snap tiling, notifications, USB (xHCI, HID, mass storage), user32/gdi32 | 5 |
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
| Idle RAM < 200 MB | Not re-measured with storage mounted (~2.4 MiB after boot in Phase 2). Not meaningful until there is a desktop. |
| Idle CPU < 1 % | Guest CPUs 100 % idle with no timer ticks. QEMU itself uses ~0.5-1 % of a host core. |
| Disk < 2 GB | 16 MiB ISO. |
| Boot < 5 s | ~1.8 s from the ISO and ~1.4 s from an installed disk, in QEMU/TCG including firmware. Real hardware not measured. |
