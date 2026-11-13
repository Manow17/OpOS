# OpOS architecture (Phase 3)

## Boot flow

```
UEFI firmware
  └─ \EFI\BOOT\BOOTX64.EFI  (boot/)
       1. pick a GOP framebuffer mode
       2. read \OPOS\KERNEL.ELF, validate it, copy its segments; load \OPOS\INITRD.IMG;
          keep copies of the boot files and note the GPT partition it was started from
       3. build page tables: identity + direct map (2 MiB pages) + kernel image
       4. allocate the boot stack and the BootInfo block
       5. ExitBootServices, convert the memory map, switch CR3, jump
  └─ kernel_entry(&BootInfo)  (kernel/src/main.rs)
       1. serial, copy BootInfo, framebuffer console
       2. GDT/TSS/IDT, mask the PIC, enable NX / WP / PGE / PAT
       3. frame allocator → kernel page tables → reclaim loader memory
       4. TSC calibration, ACPI tables, fw_cfg command line
       5. local APIC, per-CPU data (GS base), IO-APIC, LAPIC timer
       6. scheduler: the boot context becomes thread `kmain`
       7. start the other CPUs (SMP trampoline)
       8. serial + PS/2 input; PCI, disks and volumes (C: is the boot disk's OpFS)
       9. OPOS-READY, then the shell (or the self-tests)
       9. `kmain` exits; CPU 0 runs threads like every other CPU
```

The loader and kernel share the `bootinfo` crate. It defines `BootInfo`, the
memory region kinds and the direct-map offset. Pages the loader allocates are
tagged with OS-defined UEFI memory types (`0x80000001..3`), so the final memory
map tells the kernel what it can reclaim.

## Kernel virtual address space

| Range | Use |
| --- | --- |
| `0x0000_0000_0001_0000`–`0x0000_7FFF_FFFE_FFFF` | user space of the running process (below 64 KiB stays unmapped) |
| `0xFFFF_8000_0000_0000` | direct map of all RAM (1 GiB / 2 MiB pages, RW, NX) |
| `0xFFFF_C000_0000_0000` | MMIO window, bump-allocated with guard pages |
| `0xFFFF_E000_0000_0000` | kernel stacks: 128 KiB slots, top 64 KiB mapped, rest is a guard gap |
| `0xFFFF_F000_0000_0000` | scratch area for self-tests |
| `0xFFFF_FFFF_8000_0000` | kernel image: text R-X, rodata R--, data/bss RW- |

All 256 kernel-half PDPTs are created at boot. Later address spaces can share
the kernel half by copying PML4 entries 256-511, and kernel mappings never
need to be synchronised between address spaces.

PAT entry 7 is reprogrammed to write-combining. The framebuffer is mapped WC
and device registers UC. The direct map only covers RAM, so device memory is
never also mapped write-back.

`vmm::unmap` flushes the page on every CPU (TLB shootdown IPI) before it
returns. Kernel stacks are never unmapped; freed stacks are cached and reused.

## Interrupts

| Vectors | Source |
| --- | --- |
| 0x00-0x1F | CPU exceptions (double fault, NMI and machine check on their own IST stacks) |
| 0x20-0x2F | legacy PIC (masked; only spurious interrupts can arrive) |
| 0x30 | local APIC timer |
| 0x31 | reschedule IPI |
| 0x32 | TLB shootdown IPI |
| 0x40 / 0x41 | PS/2 keyboard (ISA IRQ 1) / COM1 (ISA IRQ 4) through the IO-APIC |
| 0x50-0xEF | devices (MSI and MSI-X), handed out by `irq::allocate` |
| 0xFE / 0xFF | APIC error / spurious |

Every vector has a 16-byte stub generated with `.rept`. The stub pushes a
dummy error code where the CPU does not push one, then the vector number, and
jumps to a common routine that saves all registers and calls
`opos_interrupt_dispatch`. Page faults and general-protection faults raised
by the probe routines (`probe.rs`) are turned into error returns.

The local APIC uses x2APIC (MSRs) when the CPU supports it, and xAPIC (MMIO)
otherwise. The timer uses TSC-deadline mode when it exists and works. Otherwise
it falls back to the APIC's one-shot counter, calibrated against the TSC.

## SMP start-up

The BSP copies a trampoline into a free page below 1 MiB, together with
temporary page tables that identity-map the low 2 MiB and share the kernel
half. It sends INIT to every AP, waits 10 ms, then starts the APs one at a
time with STARTUP IPIs. The start-up data (stack, per-CPU block) is
published for one APIC ID. An AP reads its own ID with CPUID and must claim
the data with `lock cmpxchg`. An AP that starts too late finds data meant
for another CPU, or data the BSP has withdrawn, and parks itself. Each AP
runs the trampoline in 16-bit real mode, loads
a temporary GDT and enables PAE, long mode, NX and paging in one step. It
far-jumps to 64-bit code and calls `opos_ap_entry`. That function switches to
the kernel page tables and loads the AP's own GDT, TSS and IST stacks. Only
then does it set the GS base, because loading the GDT clears it. It then
enables the local APIC and timer and becomes that CPU's idle thread.

## Scheduler

* Each CPU has a run queue with 32 priority levels (FIFO per level plus a
  bitmap). It always runs the highest-priority ready thread, round-robin
  within a level with 3 ms time slices.
* A thread that becomes ready goes to its last CPU if that is idle, then to
  any idle CPU, then to the CPU running the lowest-priority thread it can
  preempt, and only then to the least loaded CPU. A reschedule IPI tells the
  target. A woken thread with a higher priority than the running one
  preempts it right away. A thread that has to queue behind a running thread
  nudges an idle CPU to steal it.
* Time slices only count while a waiting thread of equal or higher priority
  exists. Lower-priority waiters never cause timer interrupts.
* Preemption happens on the way out of an interrupt when the interrupted code
  had interrupts enabled. Holding a spinlock disables interrupts, so it also
  disables preemption.
* The timer is tickless. It is only armed for the next sleeper deadline or
  when another thread waits for the CPU, so an idle CPU takes no timer
  interrupts at all.
* An idle CPU steals unpinned threads from busy CPUs before it halts. When a
  CPU requeues a preempted thread, it nudges an idle CPU to take it.
* Context switches happen with interrupts off. A per-thread `on_cpu` flag
  keeps a thread from being resumed before its registers are saved. A thread
  woken while its CPU is still switching away from it is queued on that same
  CPU, and busy CPUs never steal such a thread. So only an idle CPU ever
  waits for another CPU's switch, and two CPUs can never wait on each other.
  The previous thread's last reference is dropped on the next thread's stack,
  which is how dead threads' stacks are freed.

Blocking primitives (`sched/wait.rs`) are a wait queue, a sleeping mutex and
a counting semaphore. A wait queue checks its condition and enqueues the
waiter under one lock, so no wake-up can be lost.

## User mode

**Programs.** Boot programs are ordinary Windows-format PE32+ executables,
built for `x86_64-pc-windows-msvc` with no CRT and no imports, and linked by
`rust-lld`. They get the Windows x64 calling convention, SSE and real
atomics. xtask packs them into `\OPOS\INITRD.IMG`. The loader hands it to
the kernel, which keeps it as a read-only file store until Phase 3.

**Images.** The first time a program runs, `proc/image.rs` validates its
headers and lays it out at its preferred base into a *template*: one frame
per page. Processes map these frames read-only. A write to a writable page
(`.data`) copies it first, so all instances share code and read-only data.

**Address spaces** (`mm/aspace.rs`) follow NT. Memory is reserved in 64 KiB
units and committed per page; a committed page gets a zero frame on first
touch. `PAGE_NOACCESS` keeps a page's frame in a non-present entry. Stacks
grow on demand and their lowest page is a guard (`STATUS_STACK_OVERFLOW`).
Frames have reference counts. Before a frame is released, every CPU that may
cache the address space's translations (`active_cpus`) has flushed it.
Kernel threads keep whatever CR3 is loaded; each CPU holds a reference to
that address space, so it stays alive while in use.

**Running out of memory.** Committed pages and user page tables are charged
against a commit limit: the RAM the kernel does not hold itself, minus a
kernel reserve, as there is no page file yet. A program
learns that memory is short when it commits (`STATUS_COMMITMENT_LIMIT`), as
on Windows. Frames for user pages and user page tables never come out of the
kernel reserve, and every path that frees memory works without allocating
(TLB work is collected in fixed-size batches; teardown detaches the user half
of the page tables and frees it after one flush). A process that still runs
out is killed with `STATUS_NO_MEMORY`, and the kernel keeps running.
Reservations (64 GiB per process), threads and processes have limits too.

**Threads.** Each user thread has a kernel thread (kernel stack, scheduling)
plus a user stack, a TEB and an XSAVE area. On Windows x64, `gs:[0x30]` is the
TEB's self pointer, so the user GS base is the TEB. The kernel's GS base is
the per-CPU block, and `swapgs` exchanges the two on every user↔kernel
transition. A switch to a user thread restores its FPU state, user GS base,
page tables, and kernel entry stack (TSS RSP0 and `gs:[8]`).

**System calls** (`arch/syscall.rs`, `syscall.rs`) use the NT convention:
`mov r10, rcx; mov eax, N; syscall`. Arguments 5 and up are on the user
stack at `[rsp+0x28]`. The entry builds the same frame an interrupt would.
The return uses `sysretq` only when the return address is a canonical user
address, otherwise `iretq`. Every user pointer is range-checked and copied
by one `rep movsb` under `stac`/`clac`. A fault there either resolves
normally (demand paging, copy-on-write) or resumes at a fixup that returns
`STATUS_ACCESS_VIOLATION`. Handles are NT-style (multiples of 4; -1 and -2
are the current process and thread).

The GDT has no 32-bit user code segment (SYSRET does not need one), so user
code can never switch to compatibility mode, where `syscall` would enter the
kernel through CSTAR. CSTAR still points at a stub that fails the call, and
SYSENTER is disabled. Interrupt entry clears RFLAGS.AC, which user code can
set, so SMAP protects interrupt handlers too. Every CPU loads a null LDT. NMIs are only used to stop the
CPUs on a panic; any other NMI is counted and ignored without touching
per-CPU data, since it can arrive while GS still holds the user's base.

**Faults.** There is no structured exception handling yet (Phase 4). An
exception in user mode ends the process with the NTSTATUS Windows would
report:
- access violation, stack overflow, illegal instruction;
- privileged instruction (decoded from the faulting opcode);
- divide by zero, breakpoint.

**Killing.** A thread asked to exit (by `NtTerminate*`, by the shell's
`kill`, or because another thread of its process crashed) gets a flag. It
checks the flag with interrupts off right before every entry to ring 3: its
very first entry, every system-call return and every interrupt return. A
killer that finds the thread running on another CPU interrupts that CPU; one
that finds it blocked or sleeping wakes it. Fences on both sides make sure
that one of the two always sees the other, so a kill cannot be lost. A
thread created while its process is being terminated never starts. Timed
waits remove their timer entry when they end, so nothing keeps a dead thread
alive, and an exiting process is freed as soon as its last thread is gone.

## Storage

```
NtCreateFile ... (syscall/file.rs)      shell: dir, type, install, ...
        │
   fs/  volumes, drive letters, File objects, installer
        │
   opos-storage crate (storage/): OpFS, FAT, GPT   ← also used by the host tools
        │
   drivers/block.rs  BlockDevice: read, write, flush (the caller sleeps)
        │
   AHCI (SATA)   NVMe   virtio-blk          drivers/pci.rs: ECAM, BARs, MSI, MSI-X
```

**PCI.** Configuration space is reached through ECAM, using the window
from the ACPI MCFG table, or through ports 0xCF8/0xCFC when there is no
MCFG. Enumeration starts at bus 0 and follows PCI-to-PCI bridges. BARs
are sized with decoding turned off and keep the firmware's addresses.
Devices interrupt through MSI or MSI-X. `irq::allocate` hands out a
vector and a handler slot; the interrupt dispatcher calls the handler and
sends the EOI.

**Disk drivers.** Each driver keeps one command in flight per queue. The
caller's thread sleeps on a `Completion` until the device interrupts,
with a 30 s timeout. Buffers are turned into scatter lists page by page
(`dma::segments`), so any mapped kernel buffer works, including ones on a
kernel stack; the file systems' disk adapter bounces buffers that are not
8-byte aligned (NVMe needs 4, AHCI 2). Bus mastering is turned on only
after a device is reset. A command that times out stops the device (AHCI:
the port; NVMe and virtio-blk: a controller reset) before the caller gets
its buffer back, so a late DMA can never land in freed memory; the disk is
offline from then on. Devices limited to 32-bit DMA get bounce buffers
below 4 GiB.
- **AHCI:** ATA disks with 48-bit READ/WRITE DMA EXT and FLUSH CACHE EXT,
  one command slot per port, and one MSI for the controller. ATAPI drives
  are detected but not driven.
- **NVMe:** the admin queue (polled during set-up) and one I/O queue pair
  with MSI-X. Every active namespace becomes a disk. Transfers use PRP
  lists.
- **virtio-blk:** modern virtio-pci (1.x) with one split virtqueue and
  MSI-X.

**Partitions.** The `gpt` module reads GPTs, checking the CRC32 of both
copies and falling back to the backup when the primary is damaged or
cannot be read. Entry sizes, counts and ranges are bounded before
anything is allocated. It writes new GPTs with a
protective MBR and 1 MiB alignment. OpFS partitions have their own type
GUID.

**OpFS** is OpOS's own file system (`storage/src/opfs`), with 4 KiB
blocks:

```
superblock | journal | block bitmap | inode bitmap | inode table | data ... | backup superblock
```

- **Inodes** are 256 bytes and carry NT timestamps and file attributes.
  Each maps its file with ten extents of its own, or with up to ten extent
  blocks of 255 extents each.
- **Directories** hold variable-length entries. Names are UTF-8, compared
  case-insensitively (a 1:1 per-character upper-casing like NTFS's), and
  stored as given.
- **Checksums.** The superblock, every inode and every extent block carry
  a CRC-32C.
- **Journal.** Metadata is journaled as whole-block images; file data is
  written in place first ("ordered" mode). A commit writes file data, then
  the descriptor and block images, flushes, writes the checksummed commit
  block and flushes again. Only then do the blocks go to their home
  locations. Recovery replays committed transactions in sequence and stops
  at the first gap or checksum failure. Block images that start with a
  journal magic are stored scrambled, so file names inside directory blocks
  can never pass for journal blocks.
- **Freed blocks** are not reused until the transaction that freed them
  has committed. A crash can never leave one file pointing at another
  file's new data.
- **Orphan list.** A file deleted while still open, or a deletion that
  spans several transactions, sits on an orphan list until it is gone.
  Mounting finishes what a crash interrupted.
- **Bounded steps.** Every operation runs in steps that each dirty a
  bounded number of metadata blocks (at most 32 extents and 40 bitmap
  blocks freed or allocated per step, long extents cut at bitmap-block
  boundaries), so a transaction never outgrows the journal, even when a
  100 GiB single-extent file is deleted.
- **Failures.** A step that fails is undone in memory: the cache keeps an
  undo log of the blocks the step changed. If an earlier step of the same
  operation had already finished, or a commit fails, the volume becomes
  read-only until it is mounted again, so a half-done operation is never
  committed and a retry can never overwrite a committed transaction. A
  write checks for space (including extent blocks) before it changes
  anything, and copies data only after its allocations succeeded.
- **Superblocks.** The superblock and the journal superblock each carry a
  CRC of their first 512-byte sector, so a torn write leaves either the old
  or the new contents valid. The backup superblock is journaled together
  with the primary. On mount, free counts that are impossible are counted
  again from the bitmaps, and a damaged orphan list is cut short rather
  than followed.
- **Untrusted images.** Everything read from the disk is checked before it
  is used: GPT entry sizes and ranges, the superblock layout (again after
  journal replay, against the disk size), directory geometry, extent order
  and range, orphan links. A damaged or hostile volume gives errors, never
  a panic or an allocation sized by the disk.
- **Locking.** The `Opfs` object is single-threaded. The kernel puts each
  volume behind a sleeping lock, so operations on one volume run one at a
  time.

**FAT** (`storage/src/fat`) reads and writes FAT12, FAT16 and FAT32 with
long file names, and formats FAT32 (or FAT16 for small volumes). OpOS
uses it for EFI system partitions and FAT data volumes.
- The allocation table stays in memory while mounted, with a count of
  free clusters. A flush writes only the table sectors that changed, to
  every copy, keeping FAT32's reserved bits; it does nothing when nothing
  changed.
- Everything taken from the disk is checked first: boot-sector fields (in
  64-bit arithmetic), the table's size against the cluster count, cluster
  chains (range and loops), long-name pieces (at most 20, in sequence,
  with the right checksum). Directories end at 65,536 entries. A damaged
  volume gives errors, never a panic or an allocation sized by the disk.
- Lookups match long names and 8.3 aliases, case-insensitively, and new
  8.3 names never repeat one in the directory.
- Growing a file checks for space first and zeroes only the stale tail of
  its old last cluster (new clusters are zeroed when taken). A rename
  writes the new entries before it frees anything it replaces, and puts
  the old entries back if that fails.
- FAT has no journal: a crash can lose or leak clusters.

**Volumes and paths.** At boot every GPT is read, and OpFS, EFI system and
basic-data FAT partitions are mounted. The OpFS volume on the disk the
loader was started from gets `C:`; the others follow in disk order. EFI
system partitions, and partitions marked "no drive letter" or hidden, get
no letter, as on Windows: programs cannot reach the boot files. At most
128 volumes are mounted from one disk, partitions that overlap one already
mounted are skipped, and FAT volumes together keep at most an eighth of RAM
for their allocation tables. Inside the kernel a path is (volume,
`dir\file`).

**Open files.** All handles to one file share a node, kept per volume and
keyed by the file's identity (the inode on OpFS, the directory entry on
FAT). The node holds:
- the current path, so a rename through one handle is seen by all;
- the share access of every open, checked as `IoCheckShareAccess` does
  (`STATUS_SHARING_VIOLATION`);
- the delete-pending flag. A file marked for deletion (or opened with
  delete-on-close) goes when its last handle closes, after checking that
  its path still names the same file. Until then new opens fail with
  `STATUS_DELETE_PENDING`.

A rename never replaces an open file, a directory or a read-only file,
and never moves a directory that has files open below it
(`STATUS_ACCESS_DENIED`, as on Windows). A relative open
(OBJECT_ATTRIBUTES.RootDirectory) starts from the handle's own file, found
by its identity under the volume lock; an empty name opens that file again
(ReOpenFile). A handle's stored path is at most 32,767 UTF-16 units and
counts against the user memory budget.

**File system calls** follow NT: `NtCreateFile`, `NtReadFile`,
`NtWriteFile`, `NtQueryInformationFile`, `NtSetInformationFile`,
`NtQueryDirectoryFile` and `NtFlushBuffersFile`.
- Paths are NT paths (`\??\C:\dir\file`), or relative to a directory
  handle.
- Calls use OBJECT_ATTRIBUTES, UNICODE_STRING and IO_STATUS_BLOCK as
  Windows lays them out.
- Calls return Windows' status codes: OBJECT_NAME_NOT_FOUND versus
  OBJECT_PATH_NOT_FOUND, OBJECT_NAME_COLLISION, END_OF_FILE, NO_MORE_FILES,
  and so on.
- Names are separated by `\` only; empty names, `.` and `..` are invalid,
  and paths are limited to 32,767 UTF-16 units.
- Supported: the six create dispositions, share access, delete-on-close and
  delete disposition (also the Ex form), rename with and without replace
  (also the Ex form), append-only handles, generic access rights, and
  directory listings that include `.` and `..`.
- Directory patterns follow `FsRtlIsNameInExpression`, including the DOS
  wildcards `<`, `>` and `"` that `FindFirstFile` sends. The matcher runs
  in O(pattern x name) steps without recursion; a pattern is at most 1,024
  characters, and one call returns at most 64 KiB of entries.
- Appends find the end and write in one step, so appends through different
  handles never overwrite each other. Calls through one handle that use
  its file position run one at a time.
- Every IO_STATUS_BLOCK is checked for writing before a call does anything.
- All I/O is synchronous. An event handle is reset when a call starts and
  set when it ends; completion routines (APCs) are refused for now.

Programs can be started from a path (`C:\OpOS\Programs\hello.exe`). The
loader reads the headers (at most 64 KiB) and then each section straight
into the image's page templates, so kernel memory does not grow with the
file.

**Installing.** `install diskN yes` writes a GPT with a 100 MiB EFI system
partition (FAT32) and OpFS on the rest. The ESP gets the loader, the
kernel and the initrd, byte for byte as the loader found them; boot
protocol version 3 hands these over in reserved memory. `C:\OpOS\Programs`
gets the boot programs. UEFI firmware then boots the disk like any other:
the loader reports the partition it came from, and the kernel makes that
disk's OpFS volume `C:`.

## Testing

`cargo xtask test` first runs the host tests:
- the image writers' tests;
- the storage crate's tests. They include a model-based random test of
  OpFS, and a crash simulator: a disk that keeps any random subset of the
  writes since the last flush. OpOS has to recover from it at hundreds of
  crash points per run.

Then it runs QEMU sessions on the release ISO:

1. **Self-tests**, with a blank disk on each controller type (SATA, NVMe,
   virtio). `-fw_cfg name=opt/opos/cmdline,string=opos.test ...` makes the
   kernel run `tests.rs` in a thread. It prints `[TEST] name ... ok` and
   `OPOS-METRIC` lines over serial, then writes the verdict to QEMU's
   `isa-debug-exit` port (exit code 33 means success).
2. **Normal boot.** Measures the time from QEMU launch to `OPOS-READY`.
3. **Interactive shell.** The harness types commands on the serial port and
   presses keys on the emulated PS/2 keyboard through the QEMU monitor. It
   measures idle CPU time inside the guest and QEMU's host CPU use, and checks
   that `reboot` resets the machine.
4. **Install, boot from disk, power cut.** The shell installs OpOS onto a
   blank NVMe disk. QEMU then boots that disk alone and runs a program from
   `C:`. While the shell's `stress` command writes files, the harness kills
   QEMU: a power cut. The host mounts a copy of the image with the same
   OpFS code (replaying the journal), checks it and verifies the written
   files. OpOS then boots again and checks the same with `verify`.
