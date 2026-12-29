# OpOS architecture (through Phase 7)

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
       6. scheduler: the boot context becomes thread `kmain`; kernel threads
          `reaper` (frees dead threads) and `timers` (fires NT timers)
       7. start the other CPUs (SMP trampoline)
       8. serial + PS/2 input; PCI, disks and volumes (C: is the boot disk's OpFS)
       9. registry: hives from C:\OpOS\Config on an installed system, else empty
      10. OPOS-READY, then the shell (or the self-tests)
      11. `kmain` exits; CPU 0 runs threads like every other CPU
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
| `0xFFFF_C800_0000_0000` | devices' memory that can be given back (`mm/device.rs`), an unmapped page after each mapping |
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
| 0x40 / 0x41 / 0x42 | PS/2 keyboard (ISA IRQ 1) / COM1 (ISA IRQ 4) / PS/2 mouse (ISA IRQ 12) through the IO-APIC |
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
* Processor time is measured, not sampled (there is no tick to sample
  at): each run of a thread is timed with the TSC at the context
  switches, and its user-mode part at the user/kernel transitions
  (see "Process information, Task Manager and Settings").
* An idle CPU steals unpinned threads from busy CPUs before it halts. When a
  CPU requeues a preempted thread, it nudges an idle CPU to take it.
* Context switches happen with interrupts off. A per-thread `on_cpu` flag
  keeps a thread from being resumed before its registers are saved. A thread
  woken while its CPU is still switching away from it is queued on that same
  CPU, and busy CPUs never steal such a thread. So only an idle CPU ever
  waits for another CPU's switch, and two CPUs can never wait on each other.
  The next thread releases its predecessor. A dead thread goes to the
  `reaper` kernel thread instead of being dropped there: its last reference
  can release its process, the image the process ran and that image's file,
  and closing a file may sleep on its volume's lock, which the switch path
  (interrupts off, perhaps the idle thread) must never do. The reaper's drop
  frees the dead thread's stack.

Blocking primitives (`sched/wait.rs`) are a wait queue, a sleeping mutex and
a counting semaphore. A wait queue checks its condition and enqueues the
waiter under one lock, so no wake-up can be lost. The mutex's `try_lock`
gives a guard only when it took the lock (until Phase 6 piece 5 a failed
`try_lock` made a guard and dropped it, unlocking the holder's lock; the
sockets' service, the first heavy user, showed it).

## User mode

**Programs.** Two kinds of program run. *Boot programs* (`user/`: `hello`,
`utest`, `crash`, `spin`, `ftest`) are PE32+ executables built for
`x86_64-pc-windows-msvc` with no CRT and no imports, linked by `rust-lld`;
they start directly at their entry point and make OpOS system calls
themselves. *Windows programs* are any PE32+ executable with an import
directory, such as the output of MSVC or MinGW: they get `ntdll.dll` and
the rest of the Windows layer (see [The Windows layer](#the-windows-layer)).
xtask packs the boot programs, the system DLLs and a few samples into
`\OPOS\INITRD.IMG`; the kernel keeps it as a read-only file store.

**Images.** `proc/image.rs` validates a PE image's headers and lays it out
into a *template*: one frame per page with the headers and sections copied
in, and base relocations applied when the image is placed somewhere other
than its preferred base (an image without a relocation table can still be
moved unless it is marked RELOCS_STRIPPED). Processes map the template's
frames read-only. A write to a writable page (`.data`) copies it first, so
all instances share code and read-only data. Templates of initrd images
(boot programs and system DLLs) are cached by name and base for the
kernel's lifetime. Templates of images read from a disk are cached by
file (the node), base and whether the image went to its preferred base,
and held weakly: every process, view and image section that uses one
shares its frames, and it goes when the last of them does. A template
opens its file again for itself, without write sharing, so a running
program's files cannot be overwritten, as on Windows, whatever handle the
caller used; once the template is gone, a replaced file gets a new one. A
file is never
read whole: the headers (at most 64 KiB) go into a small buffer and each
section straight into its template frames.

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

**Sections** (`syscall/section.rs`, `mm/section.rs`). A section handle
names a section object, either an image (its template) or a data section
of memory or of a file, and carries the access it was opened with
(SECTION_MAP_READ, _WRITE, _EXECUTE), which limits the views it can map.
A data section's pages are a *segment*: one frame per page, whatever maps
it. Memory sections get a segment of their own; a file has at most one,
linked from its node and shared by all its sections, which is how two
mappings of one file (in one process or several) see the same bytes. A
view is a region of an address space pointing at a run of segment pages
with the protection it was mapped with; the fault handler takes the frame
from the segment (a memory page is zeroed on first use). A file page is
read on the first fault that needs it: the fault drops the regions lock,
reads the page under the file node's data lock and retries. Faults in
system calls that copy user memory with interrupts enabled may sleep for
that; the kernel's own writes into user memory (TEB, PEB) never meet file
pages. File reads overlay the pages in memory on what they read from the
disk, and file writes update those pages, both under the data lock, so
`ReadFile`, `WriteFile` and views agree at once, as Windows guarantees
through its cache. A file page is mapped read-only until written, so the
segment knows which pages views wrote; those go to the file (only up to
its size) on `FlushViewOfFile` (`NtFlushVirtualMemory`), when a view is
unmapped, and when the file's last section goes, whose segment is then
unlinked and freed. A file mapping larger than the file extends it
(read-write sections) and a mapped file may not shrink
(STATUS_USER_MAPPED_FILE). The section keeps the caller's file object
open, with its share access, as Windows does; the segment does its I/O
through a handle of its own that takes no part in share access.
Copy-on-write views (FILE_MAP_COPY, or PAGE_WRITECOPY set later) copy a
page on its first write and keep it private. Commit charge: a memory
section's pages when it is made (SEC_COMMIT) or committed through a view
(SEC_RESERVE), a file's pages as they are read, and a copy-on-write
view's pages to the process when it is mapped. Section names live in
`\BaseNamedObjects` with the other named objects and, as on Windows, go
with the section's last handle even while views remain.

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
are the current process and thread; the two low tag bits are ignored, as on
Windows), and each handle slot carries the inherit and protect-from-close
flags.

There are 89 services (`opos_winabi::sys`). Their numbers are OpOS's own;
Windows programs reach them only through `ntdll`, just as Windows's own
service numbers are private to its `ntdll` and change between builds.
ntdll passes arguments as a block: bit 31 of `eax` (`ARGS_IN_BLOCK`) set,
`rdx` pointing at an array of 64-bit values and `r8` holding their count;
the boot programs use the register-and-stack convention above. Rare
services go through `#[cold] #[inline(never)]` helpers, so the common paths
keep a small dispatcher (`opos_syscall_dispatch` has a 32-byte stack
frame; when LTO inlined the exception services into it, the round trip got
about 15% slower).

The GDT has no 32-bit user code segment (SYSRET does not need one), so user
code can never switch to compatibility mode, where `syscall` would enter the
kernel through CSTAR. CSTAR still points at a stub that fails the call, and
SYSENTER is disabled. Interrupt entry clears RFLAGS.AC, which user code can
set, so SMAP protects interrupt handlers too. Every CPU loads a null LDT. NMIs are only used to stop the
CPUs on a panic; any other NMI is counted and ignored without touching
per-CPU data, since it can arrive while GS still holds the user's base.

**Faults.** An exception in user mode ends the process with the NTSTATUS
Windows would report when no handler takes it:
- access violation, stack overflow, illegal instruction;
- privileged instruction (decoded from the faulting opcode);
- divide by zero, breakpoint;
- `int 0x29` (`__fastfail`) ends the process at once with
  STATUS_STACK_BUFFER_OVERRUN, and `int 0x2c` is STATUS_ASSERTION_FAILURE.

In a Windows process the exception goes to the program's handlers first
(`proc/except.rs`): the kernel writes the EXCEPTION_RECORD and CONTEXT onto
the user stack and continues the thread at ntdll's
`KiUserExceptionDispatcher`; the process ends with the status only when no
handler takes it, or when the stack cannot take the frame (a stack
overflow). Boot programs have no ntdll and always end (see
[Exceptions](#exceptions)).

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
   USB mass storage (drivers/usb/storage.rs, over xHCI; see USB)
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
  MSI-X. The transport (`drivers/virtio.rs`: capabilities, status,
  features, split queues) is shared with virtio-gpu (see "Display device
  and frame clock").
- **USB mass storage** (Phase 5, piece 10): SCSI over the bulk-only
  transport, described under USB. Its disks appear when the USB thread
  enumerates the device, after boot, and their volumes are mounted then;
  an unplugged disk fails its requests and its volumes leave the list.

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
`NtQueryDirectoryFile`, `NtFlushBuffersFile`,
`NtQueryVolumeInformationFile`, `NtQueryAttributesFile`,
`NtQueryFullAttributesFile`, `NtDeviceIoControlFile` (consoles and
devices) and `NtFsControlFile` (pipe peeking; access checks of other codes).
`\??\NUL`, `\??\CON`, `CONIN$` and `CONOUT$` open devices; kernel32
recognises DOS device names in paths.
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
- Disk I/O is done in the call that starts it; reads, writes and their
  completion (status block, events, completion routines, ports) are
  described under "File objects, overlapped I/O and completion ports".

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

## USB (Phase 5, piece 9)

```
 hid.rs   keyboards (boot protocol), mice and tablets (report       raw input
          descriptors)  ── events from the interrupt handler ──▶   queue
 hub.rs   USB 2 hubs: power, status change pipe, port reset          (gui::input)
 storage.rs  mass storage: the bulk-only transport ── disks ──▶     block devices
 scsi.rs     SCSI commands and their data                           and volumes
 mod.rs   the USB thread: port changes, enumeration, detach,
          failed pipes; descriptors; the list of devices
 xhci.rs  the controller: rings, slots and contexts, commands,
          control and bulk transfers, interrupt pipes, events, root ports
```

Written from the xHCI 1.2, USB 2.0, USB 3.2, HID 1.11 and USB Mass
Storage Class Bulk-Only Transport 1.0 specifications and SCSI's SPC-4
and SBC-3 (`kernel/src/drivers/usb/`); mass storage is piece 10.

* **The controller** (PCI class 0C/03/30). Boot takes it from the
  firmware (the USB Legacy Support capability), halts and resets it, and
  reads the Supported Protocol capabilities: which root ports are USB 2
  and which USB 3, their slot types and speed IDs. It has a device
  context base address array (with the scratchpad pages the controller
  asks for), a command ring, and one interrupter whose event ring is a
  one-entry segment table. Every ring is one page of 256 TRBs: the last
  links back to the first and toggles the cycle bit, and software writes
  a TRB's cycle bit last. Interrupter 0 raises MSI-X entry 0 (MSI when
  there is no table), without moderation. Boot does not wait for any
  device.
* **The interrupt handler** acknowledges the interrupter, then drains the
  event ring and moves the dequeue pointer (every 64 events, and at the
  end with the busy bit cleared). A command completion wakes the thread
  waiting for it (one command runs at a time); a transfer completion goes
  to its device's endpoint, found in the slot table under that table's
  lock (so a device taken out of the table is never used by the handler
  again); a port status change marks the port for the USB thread.
* **Transfers.** A control transfer is a setup TRB with its 8 bytes
  inline, a data TRB (interrupt on short packet: the residue gives the
  length) and a status TRB that interrupts; one runs at a time per device,
  through a page-sized bounce buffer, and the thread waits for it (5 s at
  most). An endpoint that stalls is reset (Reset Endpoint) and one that
  times out is stopped (Stop Endpoint); either way Set TR Dequeue Pointer
  then moves it past the failed transfer. A device marked gone (unplugged)
  sends no command and rings no doorbell: the check is made under the
  command lock that the Disable Slot freeing its slot also takes, so a
  handle kept past an unplug cannot reach the slot's next device. If the
  controller may still use a device's memory (a command for its slot
  timed out, an endpoint could not be stopped after a transfer timed
  out, or Disable Slot failed), the device is given up: gone at once,
  and its contexts, rings and buffers (the mass storage driver's bounce
  buffers too) are never freed. An *interrupt pipe* keeps one
  buffer queued on an IN endpoint: each completion hands the report to
  the class driver in the interrupt handler and queues the buffer again,
  so a key reaches the raw input queue without a thread switch. A *bulk
  transfer* is one TD of normal TRBs from the caller's physically
  contiguous buffer, cut where it crosses a 64 KiB boundary (no TRB may),
  each TRB with the packets left after it in its TD Size field; its
  thread waits as for a control transfer, and a short packet on any of
  its TRBs ends it (the bytes moved are counted up to that TRB). Events
  count only when they point into the TD being waited for. Clearing a
  halt resets the controller's side (Reset Endpoint when it is halted,
  otherwise Configure Endpoint dropping and adding the endpoint, which
  starts its data toggle or sequence number again) and then the
  device's, with CLEAR_FEATURE(ENDPOINT_HALT). A pipe
  whose transfer fails is reset by the USB thread (and, after a stall,
  the device's endpoint with CLEAR_FEATURE ENDPOINT_HALT), three times in
  a row at most.
* **The USB thread** does all that waits on the bus. For a root port
  whose status changed it clears the change bits, detaches what left
  (and what is behind it), and resets a port with a new connection: a USB
  2 port with a port reset, a USB 3 port by waiting for link training (a
  warm reset if the port does not enable). Then **enumeration**: Enable
  Slot, Address Device (the slot context's route string, speed, root
  port and transaction translator; EP0's ring), the first 8 bytes of the
  device descriptor for EP0's packet size (Evaluate Context when it
  differs), the device and configuration descriptors, the strings (US
  English), SET_CONFIGURATION, then the class driver of each interface
  (alternate setting 0). Tests wait for the thread with
  `usb::wait_idle`.
* **Hubs** (USB 2): the hub descriptor, Configure Endpoint with the slot
  context's hub fields (ports, TT think time), power on every port, then
  the status change pipe, whose bitmap marks ports for the thread. A new
  connection is debounced (100 ms), reset, and enumerated with a route
  string one tier longer; a low- or full-speed device behind a
  high-speed hub gets the hub's transaction translator (its slot and
  port) in its slot context. SuperSpeed hubs are not handled yet.
* **HID.** Keyboards use the boot protocol: each 8-byte report is
  compared with the one before, and every key that went down or up
  becomes a set 1 scan code event (releases, then modifiers, then
  presses; E0 for the keys that have it; Pause as E1 1D 45 E1 9D C5 on
  the press; Print Screen with its E0 2A), the translation Windows
  documents for USB keyboards, so PS/2 and USB keys look the same in the
  queue. They also feed the shell's characters, as PS/2 keys do. Mice
  and tablets are read in the report protocol: the report descriptor's
  parser (main, global and local items, push and pop, report IDs,
  usage ranges, extended usages) finds the first report of a Mouse or
  Pointer application collection with X and Y, and where its buttons
  (1-5), axes (with their logical ranges and signs) and wheel are, at any
  bit offset. Relative axes become relative motion; absolute ones are
  scaled from their logical range to 0-65535 (Windows's
  MOUSE_MOVE_ABSOLUTE). A mouse whose descriptor cannot be used falls
  back to the boot protocol (three bytes, no wheel). SET_IDLE 0 means
  reports come only when something changes.
* **Mass storage** (piece 10): interfaces of class 8, subclass 6 (SCSI)
  and protocol 50h (bulk-only). Each command is a 31-byte CBW on the bulk
  OUT pipe, the data on the pipe of its direction, and a 13-byte CSW on
  the bulk IN pipe, one command at a time per device, the data through a
  128 KiB bounce buffer below the controller's DMA limit. A data stage the
  device stalls is cleared and the CSW read anyway (the bytes counted as
  moved are what the CSW's residue says, but never more than went over
  the bus before the stall, so a device that claims all of it cannot
  hand back the bounce buffer's old contents), a stalled CSW cleared
  and read once more; a CBW not taken, a CSW that is not valid (13 bytes,
  signature, tag) or not meaningful (status, residue), a phase error or
  a timeout gets the reset recovery (Bulk-Only Mass Storage Reset, both
  pipes cleared). A failed command is followed by REQUEST SENSE: UNIT
  ATTENTION is retried, NOT READY while becoming ready waited for, an
  address past the end is `OutOfRange`, the rest a device error. After
  GET MAX LUN each unit gets INQUIRY (direct-access and RBC units are
  taken), TEST UNIT READY until ready (10 s at most) and READ CAPACITY
  (10), or (16) when the unit is too large for it; READ and WRITE (10),
  or (16) past 2^32 blocks, and SYNCHRONIZE CACHE (refused as not
  supported: nothing to flush). Each unit is a block device (`USB
  <vendor> <product>`) registered from the USB thread, which then mounts
  its volumes. When the device goes, its disks fail every request at once
  and their volumes leave the list; a unit that comes back (same vendor,
  product, serial number, unit and size) gets a new disk object under its
  old number, and its volumes are mounted again. The old object stays
  dead, so a handle from before can never write through a file system's
  stale state (it can still read what that file system has cached).
* **Not there yet:** USB Attached SCSI (it needs streams on SuperSpeed),
  isochronous transfers, streams, more than one interrupter, USB 3 hubs,
  link power management,
  keyboard LEDs, software key repeat for USB keyboards (PS/2 keyboards
  repeat in hardware; Windows's keyboard class driver repeats USB keys
  itself), device reset after a failure.

## The Windows layer

The goal of Phase 4 was that unmodified console `.exe` files built with
MSVC and MinGW run on OpOS and print exactly what they print on Windows.

**What real programs import.** Measured with `dumpbin /imports` and
`objdump -p` on small C and C++ programs built with MSVC 14.44 (`/MT` and
`/MD`) and MinGW-w64 GCC 16.2 (MSVCRT and UCRT runtimes):

| Build | Imports |
|---|---|
| MSVC `/MT` (static CRT) | about 90 `kernel32` functions only |
| MSVC `/MD` C | 13 `kernel32`, 35 `api-ms-win-crt-*` (UCRT), 5 `vcruntime140` |
| MSVC `/MD` C++ | as above plus `msvcp140` (Microsoft's C++ library, shipped with the program) and `vcruntime140_1` |
| MinGW, MSVCRT runtime | 17-57 `kernel32`, 35-83 `msvcrt` |
| MinGW, UCRT runtime | 14-52 `kernel32`, 33-92 `api-ms-win-crt-*` |

So the system DLLs OpOS provides are `ntdll`, `kernel32`, `advapi32`
(registry), `msvcrt`, `ucrtbase` (reached through the `api-ms-win-crt-*`
API set names) and `vcruntime140`/`vcruntime140_1`, with `user32` (window
classes, windows and messages, and `LoadString`) and `version` (version resources) for programs that
read their resources. `msvcp140.dll` is
Microsoft's redistributable C++ library: programs bring it along, and it
runs on top of these like any other DLL (the C++ test programs' disk has
the host's copy next to them; it is not in the OS image).

**Layout.**

```
win/abi        opos-winabi   no_std: system call numbers and conventions,
                             TEB/PEB/parameter/CONTEXT/exception layouts,
                             console IOCTLs, system DLL bases. Shared by the
                             kernel and the DLLs.
win/rtl        opos-rtl      no_std + alloc, tested on the host: printf
                             and scanf engines, string to number and exact
                             float to decimal, math library, qsort/bsearch,
                             heap allocator, code pages, case tables and
                             Windows's sort keys, the C runtimes' locales,
                             NTSTATUS->Win32 errors, DOS path rules, PE
                             parsing (also resource directories and version
                             resources), x64 unwinding, argv splitting, API
                             sets.
hive           opos-hive     no_std + alloc, tested on the host: registry
                             hive files (Windows "regf" format).
win/dllrt      what every system DLL needs from the compiler's side
                             (__chkstk, _fltused, panic handler, logging).
win/dllmem     private memcpy/memset/... for DLLs that do not export them.
win/ntdll      ntdll.dll     system call stubs, process and thread start,
                             loader, heaps, user-mode locks, Rtl* helpers.
win/kernel32   kernel32.dll  the Win32 base API on top of ntdll.
win/advapi32   advapi32.dll  registry API (Reg*, A and W).
win/crt        opos-crt      both C runtimes in one crate.
win/msvcrt     msvcrt.dll    classic Microsoft C runtime (MinGW default).
win/ucrtbase   ucrtbase.dll  Universal CRT (MSVC /MD, MinGW UCRT).
win/vcruntime  vcruntime140.dll: the C++ runtime of /MD programs (throw,
                             both frame handlers, RTTI, the exception
                             classes); string functions forwarded to
                             ucrtbase.
win/vcruntime1 vcruntime140_1.dll: forwarders to vcruntime140's handler
                             (`__CxxFrameHandler4`).
win/user32     user32.dll    Window classes, windows and messages (over
                             win32u); LoadString.
win/version    version.dll   GetFileVersionInfo(Size), VerQueryValue.
win/runner     runtests.exe  starts the C test programs (same on Windows
                             and OpOS).
win/samples    w32hello.exe, w32conin.exe: first Windows programs, and the
                             shell test's console-input program.
win/tests/c    the C test programs and their helper DLLs.
```

All system DLLs are `#![no_std]` Rust `cdylib`s for `x86_64-pc-windows-msvc`,
linked with Rust's bundled `rust-lld` (no Microsoft libraries, no CRT). They
import each other with `#[link(name = "...", kind = "raw-dylib")]`. Each has
a fixed preferred base (`opos_winabi::dll`: ntdll at `0x7FFA00000000`,
then one every 256 MiB) so normally no relocation is needed; the kernel
relocates when a base is taken. They come from the initrd and appear to
programs as `C:\Windows\System32\<name>`.

Everything is written from public documentation and from behaviour
measured on Windows: no code from Wine, ReactOS, glibc, musl, BSD libcs or
any other project. Where behaviour is unclear, a test finds out on the
Windows host, which can call the real `msvcrt.dll`, `ucrtbase.dll`,
`kernel32.dll` and `ntdll.dll` (host differential tests) or run a C test
program built by MSVC or MinGW.

### Process start

1. `CreateProcessW` (kernel32) finds the program (the application name, or
   the first word of the command line with `.exe` added, searched in the
   caller's program directory, the current directory and `PATH`), builds a
   normalised RTL_USER_PROCESS_PARAMETERS block and environment, and calls
   `OpCreateUserProcess`. With `STARTF_USESTDHANDLES` the child's standard
   handles are the given ones; otherwise it gets the parent's (copied in by
   the kernel), or the console with CREATE_NEW_CONSOLE or DETACHED_PROCESS.
   Inheritable handles are copied when `bInheritHandles` is set. What
   Windows refuses is refused with its error: strings over 32,766
   characters (206), a missing current directory (267), environment
   entries without `=` (87).
2. The kernel opens the `.exe`, builds its image, creates the address space
   and maps the program, `ntdll.dll` (always from the initrd), the PEB, the
   parameters (absolute pointers) and the environment block.
3. Every thread of a Windows process starts at `ntdll!LdrInitializeThunk`:
   the first with (entry point, PEB), later ones with (start routine,
   parameter). Programs with no import directory (the boot programs) start
   directly at their entry point and get no ntdll.
4. The first thread initialises the process: heap, loader lock,
   PEB_LDR_DATA, the imports of the program and of every DLL it pulls in,
   static TLS, TLS callbacks and `DllMain(DLL_PROCESS_ATTACH)` in
   dependency order, then the program's entry point. A later thread gets
   its TLS blocks and `DLL_THREAD_ATTACH` first. `RtlUserThreadStart` runs
   the routine and exits the thread with its result.
5. `ExitProcess` first ends the other threads (`NtTerminateProcess(NULL)`:
   they are signaled with the process's exit code), then runs
   `DLL_PROCESS_DETACH` and ends the process.

The TEB is two pages (0x1838 bytes on Windows x64), the PEB one page.
Layouts follow Windows x64 exactly where programs or CRTs read fields
(`opos_winabi::teb`, `peb`, `params`).

### DLL loading

The loader (`win/ntdll/src/ldr.rs`) keeps one record per module whose
first part is laid out like Windows's LDR_DATA_TABLE_ENTRY and linked into
the PEB's three module lists, so programs that walk them find what they
expect. All loader state is under the loader lock.

* **Where a DLL comes from.** API set names (`api-ms-win-crt-*`,
  `api-ms-win-core-*`, ...) become the DLL that implements them
  (`opos_rtl::apiset`). The core system DLLs always come from the system
  ("known DLLs": `NtOpenSection(\KnownDlls\<name>)` gives the kernel's
  cached image section). Any other DLL is looked for next to the program,
  then among the system DLLs, then in the current directory, then along
  `PATH`, opened with `NtCreateFile` and mapped with
  `NtCreateSection(SEC_IMAGE)` + `NtMapViewOfSection`. `AddDllDirectory`,
  `SetDefaultDllDirectories`, `SetDllDirectory` and the
  `LOAD_LIBRARY_SEARCH_*` and `LOAD_WITH_ALTERED_SEARCH_PATH` flags change
  that order as on Windows. `dir\x.dll` is searched in every search
  directory, `.\x.dll` and `..\x.dll` only in the current directory; `/`
  works as a separator; a DLL already loaded is found by its full path.
* **Linking.** Imports by name and ordinal, export forwarders (the target
  gets its `DllMain` before `GetProcAddress` returns, or at start-up after
  the forwarding DLL, as on Windows), names of any length, delay-load
  (done inside the program by `__delayLoadHelper2`). The import address
  table is made read-only again after binding.
* **TLS.** Static TLS (`IMAGE_TLS_DIRECTORY`) works in every thread: a DLL
  loaded later, even from another DLL's `DllMain` at start-up, gets a block
  in each existing thread (the kernel's
  `NtSetInformationProcess(ProcessTlsInformation)` writes the other
  threads' TEBs); the program gets TLS index 0; an unloaded DLL's index is
  reused. TLS callbacks run before `DllMain` for every reason, as on
  Windows.
* **Reference counts.** `LoadLibrary` and `FreeLibrary` count references;
  `GetModuleHandle` adds none. At the last reference a DLL gets
  `DLL_PROCESS_DETACH` and is unmapped (the program, ntdll and the system
  DLLs stay). A `LoadLibrary` that fails (a missing DLL or import, or a
  `DllMain` that returns FALSE) is undone entirely: the refusing DLL gets
  `DLL_PROCESS_DETACH`, and everything the call loaded is unloaded.
* **LoadLibraryEx flags.** `LOAD_LIBRARY_AS_DATAFILE(_EXCLUSIVE)` reads the
  file into read-only memory (handle with bit 0 set),
  `LOAD_LIBRARY_AS_IMAGE_RESOURCE` maps an image view (bit 1 set),
  `DONT_RESOLVE_DLL_REFERENCES` maps without imports or `DllMain`;
  unknown flags fail with 87.

### Exceptions

The kernel half is `kernel/src/proc/except.rs`: for a CPU exception in a
process whose ntdll exports `KiUserExceptionDispatcher` (looked up when the
process is created) it writes the CONTEXT (at the new `rsp`, 0x4D0 bytes,
CONTEXT_FULL | CONTEXT_SEGMENTS), the EXCEPTION_RECORD (at +0x4F0) and a
machine frame (rip, cs, rflags, rsp, ss at +0x590) onto the user stack and
continues there, with all other registers as they were; if the stack
cannot take the frame the process ends with the exception code. The record
is Windows': flags 0; an access violation has two parameters (0 read, 1
write, 8 execute, then the address; a #GP one 0 and -1); a breakpoint has
one (BREAKPOINT_BREAK, 0) and its address and rip are the `int3` itself.
`NtContinue` loads a CONTEXT back, and `NtRaiseException` starts dispatch
of a software exception or, as the second chance, ends the process.

ntdll's `KiUserExceptionDispatcher` (assembly in `win/ntdll/src/except.rs`,
exported by name from build.rs) passes the record and the context to the
same dispatch as `RtlRaiseException` (vectored handlers, frame search,
top-level filter, then `NtContinue` or `NtRaiseException` without first
chance). Its unwind information is Windows' (compared with `dumpbin
/unwindinfo` on the host's ntdll): an empty prologue, the nonvolatile
integer registers and XMM6-15 saved at their CONTEXT offsets, a 0x590-byte
allocation and a machine frame. `RtlUnwindEx` therefore walks from the
handler through the dispatcher straight into the faulting function, with
the registers of the fault. The faulting pc is exact, not a return
address, so it may be 0 (a call through a null pointer): the frame search
and the unwinder end the walk at a pc of 0 only when it is a return
address. Exact are the pc the frame search starts from, the one the unwind
of an unhandled exception starts from, and the one reached by undoing the
dispatcher's frame. `opos_rtl::unwind` implements
`RtlVirtualUnwind` and agrees with Windows on 200,000 real code
addresses (host test).

Stack walking works: ntdll's `RtlCaptureContext`,
`RtlLookupFunctionEntry` (over the loader's lock-free image table),
`RtlVirtualUnwind` (`opos_rtl::unwind` on a CONTEXT record) and
`RtlPcToFileHeader`, which kernel32 forwards to; stackwalk.c walks its own
stack with them as on Windows.

Software exceptions are dispatched in `win/ntdll/src/except.rs`.
kernel32's `RaiseException` builds the record as Windows does (of the
flags only EXCEPTION_NONCONTINUABLE, at most 15 arguments) and calls
`RtlRaiseException`, which captures its caller's context
(`RtlCaptureContext` and one `RtlVirtualUnwind` step), so the exception
address and the registers are the caller's, and adds
EXCEPTION_SOFTWARE_ORIGINATE. The exception goes to

1. the vectored exception handlers in order;
2. the frame search (`RtlDispatchException`): a walk from the raiser
   outwards with `RtlLookupFunctionEntry` and `RtlVirtualUnwind`
   (UNW_FLAG_EHANDLER) on a copy of the context. Each frame with a
   language handler gets it called with the record, its establisher frame,
   the exception's context (which it may change) and a DISPATCHER_CONTEXT
   (control pc, image base, function entry, establisher frame, the
   unwound context, handler and data, a zeroed history table, scope index
   0), as Microsoft's x64 exception-handling documentation describes.
   ExceptionContinueExecution ends the search; for a noncontinuable
   exception it raises STATUS_NONCONTINUABLE_EXCEPTION instead (with no
   nested record, as Windows does) and, if a vectored handler continues
   that, the search goes on. ExceptionContinueSearch goes on to the next
   frame. The walk stops at the end of the stack (a return address of 0,
   or the TEB's StackBase), or at an establisher frame outside the stack
   (StackLimit to StackBase, 8-byte aligned), which marks the record
   EXCEPTION_STACK_INVALID. Leaf functions (no entry) are stepped over by
   their return address;
3. the top-level filter: kernel32's `UnhandledExceptionFilter`, which
   `SetUnhandledExceptionFilter` registers with
   `RtlSetUnhandledExceptionFilter` and which asks the program's filter.
   On Windows this filter is the `__except` filter of `RtlUserThreadStart`,
   the outermost frame, so it comes after every frame's handler here too.

When a handler, a frame or the filter lets execution continue, the
vectored continue handlers run and `NtContinue` resumes the raiser;
otherwise `NtRaiseException` without first chance ends the process with the
exception code. The handler lists take a lock only between calls, so
handlers may add or remove handlers, themselves included, and raise
exceptions of their own.

ntdll's `__C_specific_handler` (`win/ntdll/src/scope.rs`) is the language
handler of MSVC's `__try` blocks; msvcrt, ucrtbase and vcruntime140 export
it as a forwarder, as on Windows. Its data is a scope table (begin, end,
filter or termination handler, target RVAs per `__try`, innermost first).
Dispatching, it calls the filters of the `__except` blocks around the
frame's pc in table order as `filter(EXCEPTION_POINTERS*,
establisher_frame)` and skips `__finally` entries (target 0). A negative
answer continues execution, 0 goes on, a positive one (or the constant
EXCEPTION_EXECUTE_HANDLER filter) unwinds to the `__except` block with
`RtlUnwindEx`, the exception code as the return value. Unwinding (the
record has EXCEPTION_UNWINDING), it calls the termination handlers
(`__finally`, `handler(TRUE, establisher_frame)`) of the blocks around the
frame's pc in table order, setting the dispatcher context's ScopeIndex past
each before it runs; in the target frame it stops at the block being
unwound to (the `__except` block, or a `__try` block the target address is
inside, which is not left).

Unwinding is `win/ntdll/src/unwinding.rs`. `RtlUnwindEx(target_frame,
target_ip, record, return_value, context, history)` captures its own
context and walks frames outwards from there like the frame search, with
UNW_FLAG_UHANDLER. A frame with a language handler gets it called with the
record (EXCEPTION_UNWINDING set, plus EXCEPTION_TARGET_UNWIND for the
target frame's call and EXCEPTION_EXIT_UNWIND when the target frame is
null), the establisher frame, the frame's context and a DISPATCHER_CONTEXT
whose TargetIp is the target and whose ScopeIndex starts at 0; only
ExceptionContinueSearch is a valid answer. At the target frame the thread
resumes at `target_ip` with RAX = `return_value` through
`RtlRestoreContext` (`NtContinue`), the frames in between gone. A frame
beyond the target raises STATUS_INVALID_UNWIND_TARGET, one outside the
stack STATUS_BAD_STACK; a null target ends at the end of the stack with
STATUS_BAD_FUNCTION_TABLE, as on Windows. Measured on Windows and matched:
the caller's record keeps its own code while the frames' handlers run
(libgcc's handlers act only on their own codes, so rewriting it at the
start would skip every cleanup) and becomes STATUS_UNWIND when the target
is reached (unless it is `longjmp`'s or a consolidation record),
EXCEPTION_TARGET_UNWIND stays set in it afterwards, and a null record gets
a STATUS_UNWIND one. `RtlUnwind` is `RtlUnwindEx` with a
context of its own; `_local_unwind(frame, ip)` (which MSVC calls to leave a
`__try` with a `__finally` by `return`, `goto`, `break` or `continue`) is
`RtlUnwind` without a record. kernel32 forwards all of these to ntdll, and
msvcrt, ucrtbase and vcruntime140 forward `_local_unwind`, `setjmp` and
`longjmp`.

An exception nothing takes goes to the top-level filter; whatever it
answers (kernel32's `UnhandledExceptionFilter` turns "continue search"
into "execute handler", as Windows does), the frames are then unwound
before the process ends with the exception code, so their `__finally`
blocks run, as they do on Windows (where the thread's first frame takes the
exception and unwinds to itself).

`win/ntdll/src/jump.rs` has `_setjmp`, `_setjmpex` and `longjmp` over the
SDK's `_JUMP_BUFFER` (the establisher frame the compiler passes, rbx, rsp,
rbp, rsi, rdi, r12-r15, rip, MXCSR, the x87 control word, XMM6-15). A
`longjmp` with a frame unwinds to it with a STATUS_LONGJUMP record whose
argument is the buffer, so `__finally` blocks in between run;
`RtlRestoreContext` then takes the registers from the buffer. Without a
frame it jumps directly. A value of 0 comes back as 1.

raise.c, seh.c, unwind.c, longjmp.c, faults.c and faultvec.c compare all
of this with Windows; the `/MT` builds of seh.c, unwind.c and faults.c run
Microsoft's own `__C_specific_handler` and `longjmp` (linked into the
program) on top of OpOS's frame search and `RtlUnwindEx`, the `/MD` builds
run OpOS's.

C++ `catch` blocks run through `RtlRestoreContext` with a
STATUS_UNWIND_CONSOLIDATE record, which the C++ runtime's frame handler
passes to `RtlUnwindEx` when a handler matches: the record's
ExceptionInformation[0] is the callback that runs the `catch` block and
returns where to go on. `opos_restore_consolidate` (assembly in
unwinding.rs) calls it as `callback(record)` on the stack as it is, below
the frames that were unwound, which stay intact: the exception object is in
one of them, and `throw;` needs it. Behind the callback is a frame with a
machine frame (as in `KiUserExceptionDispatcher`) holding the resumed
context's rip and rsp, with the context's non-volatile registers loaded, so
that unwinding from inside the `catch` block (a new `throw`) goes callback,
that frame, then straight into the function being resumed. The callback's
result becomes the context's rip and the thread resumes there with
`NtContinue`. This is all the runtimes need from ntdll: the two that carry
their own C++ code (MSVC `/MT`, MinGW `-static`) have their frame handlers,
`_CxxThrowException`, libgcc's `_Unwind_RaiseException` and libstdc++
linked into the program, and `/MD` programs use OpOS's own vcruntime140.dll
(cxxthrow.cpp and the other `cxx*` programs compare all of them with
Windows).

**The C++ runtime of `/MD` programs (`win/vcruntime`).**
`_CxxThrowException` raises 0xE06D7363 with the four arguments (the table
version, the object, its ThrowInfo, and the image base of the ThrowInfo found
with `RtlPcToFileHeader`). `__CxxFrameHandler3` (older compilers, and
`/d2FH4-`) and `__CxxFrameHandler4` (current ones) are the same code over
the two layouts of the compilers' tables; `opos_rtl::cxxeh` reads the
tables, engine.rs does what Microsoft's handlers do (it follows the
disassembly of the `/MT` runtime, function by function). Windows has the
second handler in vcruntime140_1.dll; OpOS's is `__opos_CxxFrameHandler4` in
vcruntime140.dll with vcruntime140_1.dll forwarding to it, so that both
layouts share one copy of the per-thread state (ptd.rs: what
`__current_exception`, `__processing_throw` and the unwind state the
handlers hand each other are). Searching, a handler finds the `catch` that
takes the exception (types match by name; qualifiers, base classes and
their displacements as the ThrowInfo says), copies the exception into the
`catch` parameter, and calls `RtlUnwindEx` with a STATUS_UNWIND_CONSOLIDATE
record whose callback runs the block. The callback makes the exception the
current one, puts the block on the list of active ones, and when the block
ends takes it off again and destroys the exception object unless another
active block holds it. Unwinding, a handler runs the unwind map's actions
(the destructors) of the frame; at the function the `try` is in, it stops
at the `try`'s state, the objects before it being the function's own.

Each call into the program's code that Microsoft's runtime puts in a `__try`
goes through an assembly function with a language handler of its own
(guard.rs): a destructor that throws a C++ exception while unwinding ends the
program (`terminate`), a copy constructor that throws while a `catch`
parameter is built is `abort`, and a `catch` block that rethrows (`throw;`)
unwinds to the call's landing code, which raises the exception being handled
again from the function the `try` was in. A call that returns into the first
instruction of its function's epilogue is not in the function as far as the
unwinder is concerned (no handler is offered), so each such function has a
`nop` after the call. RTTI (`__RTDynamicCast`, `__RTtypeid`, `type_info`) is
in rtti.rs together with the exception classes the runtime itself throws
(`bad_cast`, `bad_typeid`, `__non_rtti_object`): their virtual tables, RTTI
and ThrowInfos are assembly data, tables of image-relative offsets.

Not done: SEH exceptions taken by `catch (...)` in code compiled with
`/EHa`, `_set_se_translator` (recorded, never called), exception
specifications other than `noexcept` and `throw()` (checked against the
list, but `bad_exception` is not thrown and `unexpected` handlers are not
called), an SEH exception leaving a destructor while unwinding (only C++
ones end the program), the C++/CLI and WinRT paths, the type names
`type_info::name()` makes for templates (the decorated name comes back
then), and iostreams over the C streams (the C++ library is given cells of
no meaning for the C streams' buffer pointers; `cout` was not tried).

The dispatcher and the unwinder have no frame
of their own around handler calls yet, so a handler's own exception that
leaves it is not marked EXCEPTION_NESTED_CALL as on Windows, and an
exception that leaves a `__finally` block while an unwind runs it is not
handled as a collided unwind (on Windows the new unwind takes the first one
over where it was, at its ScopeIndex; here it starts afresh from the new
raise point, so frames the first unwind had begun may be unwound again; the
C++ runtime's destructor guard ends the program first when a C++ exception
leaves a destructor); ExceptionNestedException and ExceptionCollidedUnwind
are treated as invalid dispositions. A stack overflow ends the process without
reaching a handler: the overflow is the stack's lowest page, so the frame
for the dispatcher cannot be written (Windows raises STATUS_STACK_OVERFLOW
once with a guard page's worth of room left). The plan: the dispatcher's
and unwinder's own handler frames.

### Synchronisation

Kernel objects: events, mutants, semaphores, processes, threads, waitable
timers and console input; `NtWaitForSingleObject`,
`NtWaitForMultipleObjects` (any/all, at most 64) and
`NtSignalAndWaitForSingleObject`. All signal state lives under one
dispatcher lock (`kernel/src/proc/dispatcher.rs`), so wait-all is atomic.
As on NT, the thread that signals an object satisfies the waits it can: it
takes the object for the waiter (an auto-reset event is consumed, a
semaphore count taken, a mutant owned), stores the result in the waiter's
wait block and wakes it. So SetEvent on an auto-reset event releases exactly
one waiter. Mutants are owned by threads and recursive; a thread that ends
owning one abandons it (the next taker gets STATUS_ABANDONED_WAIT_0 +
index; a wait-all reports 0x80 whatever the index, as Windows does).
Timers are fired by the kernel thread `timers`, which sleeps until the
earliest due time; positive NT timeouts are absolute system time.

Named objects live in `\BaseNamedObjects` (`Local\x` is `x`; `Global\x`
is a separate name, as in a Windows session), share one namespace across
kinds and last as long as the object. Measured on Windows and matched:
names are case-sensitive; Create* sets the last error to 0, or to
ERROR_ALREADY_EXISTS (183) when it opened an existing object of the kind,
and fails with ERROR_INVALID_HANDLE (6) for another kind; Open* of a
missing name gives 2, with no name 87; a name with a backslash 3; the same
handle twice in a wait-all 87; ReleaseMutex by a non-owner 288;
ReleaseSemaphore past the maximum 298; closing a handle protected from
close 6.

User-mode locks (critical sections, SRW locks, condition variables,
`WaitOnAddress`, run-once) are built in ntdll on
`NtWaitForAlertByThreadId` / `NtAlertThreadByThreadId`, like Windows 8+:
no kernel object until a thread really has to sleep.

Threads: `NtCreateThreadEx` (also suspended; see
[APCs, suspension and the thread pool](#apcs-suspension-and-the-thread-pool)),
ThreadBasicInformation, `NtDuplicateObject` (also between processes, which
needs PROCESS_DUP_HANDLE on both process handles, with
DUPLICATE_CLOSE_SOURCE closing the source first, and always; a copy of a
process handle gets the access asked for unless DUPLICATE_SAME_ACCESS;
the result is NULL when the call fails) and the
handle flags (inherit, protect from close). A thread killed before it ever
ran is started so that it can end. TLS and fiber-local slots are cleared in
every thread when freed (`TlsFree` through the kernel's
`NtSetInformationThread(ThreadZeroTlsCell)`, so it is safe after
`TerminateThread`).

### APCs, suspension and the thread pool

**User APCs.** `NtQueueApcThread` (kernel32's `QueueUserAPC`) queues a
routine and three arguments to a thread of the caller's own process
(`kernel/src/proc/apc.rs`). An alertable wait (`NtWaitForSingleObject`,
`NtWaitForMultipleObjects`, `NtSignalAndWaitForSingleObject`,
`NtDelayExecution`) returns STATUS_USER_APC (kernel32: WAIT_IO_COMPLETION)
when APCs are queued, or once one is, before it looks at its objects, as
Windows 10 and later do. On the way back to user mode the kernel writes
the thread's CONTEXT and a machine frame on its stack and continues it at
ntdll's `KiUserApcDispatcher` (`win/ntdll/src/apc.rs`), with the APC in the
CONTEXT's home area. The dispatcher calls `routine(argument 1, argument 2,
argument 3, context)` and then `NtContinue(context, TRUE)`, which runs the
next APC the same way, or returns to the interrupted system call when none
is left. Its unwind information is Windows's, so a stack walk from an APC
routine goes on into the code that was waiting. `NtTestAlert` delivers the
queued APCs outside a wait, and a thread that starts runs the APCs queued
to it before its start routine (it may have been created suspended). A
waitable timer set with a completion routine queues it to the thread that
set the timer on every expiry, at most one at a time.

**Suspension.** `NtSuspendThread` raises a thread's suspend count (127 at
most) for threads of the caller's own process. A suspended thread stops at
its next entry to user mode (the CPU of one that is running user code
is interrupted) and sleeps there until `NtResumeThread` brings the
count back to 0, or it is killed; one in a wait takes no object until it
is resumed. `OpCreateUserProcess` takes CREATE_SUSPENDED: the child's first
thread does not start until the parent calls `NtResumeThread` on it
(through the thread handle `CreateProcess` returns), the only case of a
thread of another process that this service accepts.
`GetThreadContext` and `SetThreadContext` stay unsupported.

**The thread pool** is user mode only (`win/ntdll/src/tp.rs`; kernel32's
`pool.rs` turns the `Tp*` statuses into last errors). One lock guards all
pools, objects, timers and waits, and no user callback or loader call runs
with it held.
- A *pool* has worker threads that take callbacks from three queues (high,
  normal, low). A work object sits in the queue once however often it is
  submitted; when one of its callbacks starts and more are pending it goes
  back to the tail, so objects take turns (A submitted twice, then B and C:
  A B C A), which is the order Windows produces. Workers are started when
  something is queued and no worker is asleep: one per processor at once;
  after that one more whenever the queue has made no progress for 40 ms
  (a timer thread watches), so callbacks that wait for each other still
  finish; `CallbackMayRunLong` and the long-function flag add one at once.
  The default maximum is 500, an idle worker above the minimum leaves after
  ten seconds, and the default pool is made at its first use. A pool is
  freed with its last worker once the application closed it and no object
  uses it.
- A *timer* is linked into a list that one thread sleeps on, until the
  next due time (relative due times are measured on the system clock when
  the timer is set; a periodic timer keeps its rhythm and skips beats it
  missed). A one-shot timer that fired still counts as set
  (`IsThreadpoolTimerSet`), as on Windows.
- A *wait* is registered with a wait thread that waits on up to 63 handles
  and an event it is woken with when the set changes (a new thread for
  every further 63). When the handle is signaled or the time passes the
  callback is queued with WAIT_OBJECT_0 (or WAIT_ABANDONED_0 + 0 or
  WAIT_TIMEOUT) and the wait is not waiting any more.
- A *cleanup group* lists its objects. Closing its members stops the timers
  and waits, cancels the callbacks not started when asked to, waits for
  those running, and then calls the cancel callback of the environment for
  each work, timer and wait object the application had not closed itself
  (also when callbacks were not cancelled), as Windows does; callbacks made
  with `TrySubmitThreadpoolCallback` are waited for but get no cancel
  callback. These and the other details (a closed object's queued callbacks
  still run, `WaitForThreadpoolWorkCallbacks` with cancel takes the queued
  ones back, `SetThreadpoolWaitEx` reports whether the wait was waiting,
  `CallbackMayRunLong` fails with ERROR_TOO_MANY_THREADS when the pool has
  no thread to spare) were measured on Windows.
- A callback can leave work to the pool for when it returns (leave a
  critical section, release a mutex or a semaphore, set an event, in that
  order; then the bookkeeping; then free a library), or let go of its
  object with `DisassociateCurrentThreadFromCallback`. MSVC's STL runs
  `std::async` on `CreateThreadpoolWork`, and its callback frees
  `msvcp140.dll` this way.

### Console

Consoles are kernel objects (`kernel/src/wincon/`): each has an input
queue, the input mode and code pages, a title, its screen buffers and the
ids of the processes attached to it. A handle refers to one side of a
console: its input, one of its screen buffers, or the host side a
Terminal uses. `NtWriteFile` and `NtReadFile` work on console handles;
everything else goes through `NtDeviceIoControlFile` with OpOS's own
console IOCTLs (`opos_winabi::console`). Handles come from
`NtCreateFile` on device names: `\??\CONIN$`, `\??\CONOUT$` and
`\??\CON` (the caller's console), `\Device\Console\Alloc` (AllocConsole),
`\Device\Console\Attach\<pid>` or `...\parent` (AttachConsole),
`\Device\Console\ScreenBuffer` (CreateConsoleScreenBuffer) and
`\Device\Console\Host\<id>` (a Terminal). No new system calls.

* **Which console.** Programs the kernel starts get the system console,
  whose first screen buffer is also drawn on the framebuffer console and
  mirrored to the serial port (colours from the console's table, VT
  sequences stripped), as before Phase 5. A console program gets its
  parent's console, or one of its own with CREATE_NEW_CONSOLE or
  CREATE_NO_WINDOW or when the parent has none; a GUI program gets none
  (AllocConsole makes one). Processes are attached at creation (before
  they run), by AllocConsole and AttachConsole, and detached by
  FreeConsole and at exit. As on Windows, AllocConsole and AttachConsole
  fail with ERROR_ACCESS_DENIED while attached, AttachConsole to a process
  without a console with ERROR_INVALID_HANDLE and to no process with
  ERROR_INVALID_PARAMETER, and FreeConsole without a console succeeds
  (`conattach`). A console of its own is 120 columns by 1000
  rows with a 120x30 window until a Terminal sizes it.
* **Hosting.** kernel32 starts `terminal.exe --console <id>` (detached)
  for a new console that is to be seen (not CREATE_NO_WINDOW), as Windows
  starts its console host; the console id comes back from the kernel
  with the new process (`CREATE_CONSOLE_ID`). The Terminal opens the host
  side, which is signaled whenever something it shows changes, and asks
  for a snapshot (`HOST_SNAPSHOT`: the active buffer's size, cursor,
  window, colour table, title serial and the cells of the rows and
  columns it draws, counted from the window's top left or, with
  HOST_ABSOLUTE, in buffer coordinates: only the columns asked for come,
  so the rows of a buffer 32766 columns wide still all fit, and a
  selection's text is read the same way);
  it feeds typed keys in as INPUT_RECORDs (`HOST_WRITE_INPUT`), sets the
  window's size (`HOST_RESIZE`), and on closing sends CTRL_CLOSE_EVENT and
  later ends what is left (`HOST_CLOSE`).
* **Screen buffers** are `opos_console::Screen`s (`win/console`, no_std,
  integer only, tested on the host): cells (character and attribute), the
  cursor and its size, the window, modes, the colour table, and the VT
  state. The rules are Windows 11's, measured with probe programs and kept
  as C tests (`conout`, `conscroll`, `convt`, `conbufs`): legacy writes
  (CR, LF, BS, TAB, BEL with processed output, other control characters
  shown as code page 437's pictures, wrapping or not), fills, characters
  and attributes written and read back, ScrollConsoleScreenBuffer with
  clipping and fill, Read/WriteConsoleOutput with their rectangle rules
  (`cut_region`, `plan_read` and `plan_write`, from 1082 measured cases:
  the region is cut to the caller's array with 16-bit widths and a right
  edge kept in 16 bits; then empty, negative, outside and wrapping
  regions and places outside the array are refused in Windows's order,
  with its errors 1, 87, 534 and 574 and the rectangle it hands back;
  a write right of or below the buffer succeeds and writes nothing;
  kernel32 reads or fills only the cut block of the caller's array),
  sizes and windows (fewer rows drop rows from the top so that the text
  and the cursor stay, as Windows's copy does), and with
  ENABLE_VIRTUAL_TERMINAL_PROCESSING the VT subset programs use: SGR
  (reported as legacy attributes; 256 and direct colours matched against
  the PC's sixteen text-mode colours, as Windows does), cursor movement,
  erasing, inserting and deleting, scroll margins, saved cursors, the
  alternate screen (as large as the window: the Terminal's resizing
  resizes it and the main screen kept aside alike), titles and the
  deferred wrap. CreateConsoleScreenBuffer
  makes more buffers; SetConsoleActiveScreenBuffer picks the one shown;
  when the last handle to the shown one (other than the first) closes,
  the first is shown again.
* **Control events.** Ctrl+C (with processed input) and Ctrl+Break, from
  a Terminal or GenerateConsoleCtrlEvent, go to the processes attached,
  filtered by process group (CREATE_NEW_PROCESS_GROUP). CTRL_C_EVENT
  cannot be limited to a group: as Windows's documentation says,
  GenerateConsoleCtrlEvent for a group then succeeds and reaches nobody
  (not compared by a test). Each process runs kernel32's `CtrlRoutine` in a
  new thread: unless Ctrl+C is ignored (SetConsoleCtrlHandler(NULL, TRUE),
  inherited by children), the handlers run newest first until one returns
  TRUE; if none does the process ends with STATUS_CONTROL_C_EXIT (`conctrl`
  checks all of this against Windows, on a console of its own).

Input is a queue of INPUT_RECORDs. On the system console, while the
kernel shell runs a program, a helper thread passes what is typed (PS/2
keyboard and serial port) as key presses and releases; Enter is CR.
(While a compositor owns the display, the PS/2 keyboard's keys go to the
raw input queue instead; see "Input" under the desktop.) In a Terminal,
the keys typed in its window. Records stay queued until read, as on
Windows: ReadConsoleInput takes them, PeekConsoleInput copies them, and
ReadConsole/ReadFile turn key presses into characters. In line mode they
collect a line (backspace edits; ENABLE_ECHO_INPUT echoes, as the line is
read, so what is typed ahead is echoed when a program reads it) and
return it as "...\r\n" once Enter ends it; what does not fit the
caller's buffer stays for the next read, and the release of Enter stays
queued (as on Windows). Without line mode a read returns what has been
typed, waiting for at least one character. With ENABLE_PROCESSED_INPUT,
Ctrl+C is not queued: pending line reads end with ERROR_OPERATION_ABORTED
and CTRL_C_EVENT goes out. The input handle is signaled while records are
queued.

Where consoles deliberately differ from Windows: one Terminal process and
window per console (no tabs, no shared host); SetConsoleScreenBufferSize
does not re-wrap lines when the width changes (Windows joins wrapped
lines again); the maximum window follows the Terminal's window, not a
screen and font; no console aliases, command history, ReadConsole
control-key masks, fonts (SetCurrentConsoleFontEx), mouse input records
or GetConsoleSelectionInfo yet (the Terminal selects text itself, not
through the console). Two measured corners (8 of the 1082 cases) are
not reproduced: with a place at row -32768, Windows's ReadConsoleOutput
succeeds for some array heights and writes outside the caller's array,
where OpOS refuses it as any negative place (87); with an array -32768
rows high and a place 5 or more rows down, Windows refuses both calls
(87), where OpOS cuts the region as for a place nearer the top. A third,
measured after the 1082: when the array has exactly 32767 cells of room
to the right of the place or below it, Windows's ReadConsoleOutput
succeeds and hands back the right rectangle but copies no cells (32766
and less copy as usual); OpOS copies them.

### File objects, overlapped I/O and completion ports

Every file object (an open disk file, a pipe end, a console handle, NUL)
has an `io::FileIo` (`kernel/src/io.rs`): an event that an I/O clears as it
starts and sets as it completes (so file handles are waitable; they start
signaled), whether it was opened for synchronous I/O
(FILE_SYNCHRONOUS_IO_*: kernel32 asks for it unless FILE_FLAG_OVERLAPPED),
the completion port and key it is bound to, and its notification modes. An
I/O call describes how it ends in an `io::Completion`: the caller's
IO_STATUS_BLOCK, event, APC routine (ReadFileEx/WriteFileEx) or the file's
port. Completing writes the status block, sets the caller's event (or,
without one, the file's; a synchronous file's always), then queues the APC
to the thread that started the I/O (`routine(context, iosb, 0)`, which
kernel32's `io_completion` turns into `routine(error, bytes,
OVERLAPPED*)`) or a packet to the port. A call that fails at once writes
nothing and sets no event; the file event stays cleared, as on Windows.

Requests that wait (pipe reads waiting for data, writes beyond a pipe's
quota, `ConnectNamedPipe`) are `io::Irp`s, listed in their process and held
by an `io::Owner` (a pipe instance) that completes or withdraws them.
Whoever completes one copies the data and the status block into the
issuing process's memory (`AddressSpace::write_bytes`), from any thread of
any process, so `HasOverlappedIoCompleted` polling works. On a synchronous
handle the issuing thread waits for its request. `NtCancelIoFile` cancels
the calling thread's requests on a file, `NtCancelIoFileEx` any thread's
(STATUS_NOT_FOUND when there are none); a thread's requests are cancelled
when it ends, unless the file is bound to a port (that I/O belongs to no
thread, as on Windows since Vista), and a process's when it ends.

Disk I/O is done inside the call. On a file opened for overlapped I/O the
call still returns STATUS_PENDING, with the completion already reported:
Windows (11, measured) reports every overlapped disk read and write as
pending, also cached ones, zero-length ones and those at the end of the
file (whose ERROR_HANDLE_EOF comes through GetOverlappedResult). Without an
OVERLAPPED such a handle has no file position: ReadFile fails with
ERROR_INVALID_PARAMETER.

A completion port (`io::Port`) is a packet queue and a dispatcher object,
signaled while packets wait (a wait takes none). `NtRemoveIoCompletion(Ex)`
take packets, waiting with a timeout, alertably for the Ex form;
`NtSetIoCompletion` posts one. When the last handle closes, waiting threads
get STATUS_ABANDONED_WAIT_0 (files bound to it keep it alive). Measured on
Windows and matched: an I/O on a bound file that completes later and has no
event of the caller's is finished by the thread that takes its packet (only
then is its status block written and the file signaled; with an event,
everything happens at completion); a warning completed at once (a message
longer than the buffer) is returned as STATUS_PENDING on a bound file
(ReadFile then says ERROR_IO_PENDING; elsewhere it says ERROR_MORE_DATA);
an event with its low bit set gets no packet; FILE_SKIP_COMPLETION_PORT_ON_SUCCESS
drops the packet only for STATUS_SUCCESS returned by the call itself.
kernel32's `GetOverlappedResultEx` waits whenever it may wait alertably,
even for an I/O that is done (an APC then ends it with WAIT_IO_COMPLETION),
and does not look at the status again after its wait, as Windows does.

### Pipes

Pipes are in `kernel/src/npfs.rs`, a small named-pipe file system. A pipe
is a name (case-insensitive) with up to its maximum number of instances;
an instance joins a server end and at most one client end and moves data
through two queues (inbound and outbound). Anonymous pipes (`CreatePipe`,
kernel `OpCreatePipe`) are unnamed instances, as on Windows: the read end
is the server end, the write end the client, both for synchronous I/O, with
4 KiB quotas by default. An instance is listening from its creation (a
client may connect before `ConnectNamedPipe`, which then reports
ERROR_PIPE_CONNECTED), connected, closing once an end is closed (the other
end reads what is left, then ERROR_BROKEN_PIPE; writes fail with
ERROR_NO_DATA) or disconnected after `DisconnectNamedPipe` (queued data
dropped, the client cut off with ERROR_PIPE_NOT_CONNECTED until the server
listens again; a closing client of an earlier connection does not disturb
the next one). Every handle to an end shares it; the end closes with its
last handle, which also ends the I/O waiting on it (ERROR_BROKEN_PIPE).

A queue holds what was written and not read, and reads waiting for data
(only while it is empty). A write first feeds waiting reads; the rest is
queued. It completes at once if all that is queued then fits in the quota
(the buffer size given, 0 allowed), else it waits, its data readable at
once, until reads have taken enough that everything up to its end fits. In
a message pipe each write is a message: a read in message mode takes at
most one (STATUS_BUFFER_OVERFLOW, ERROR_MORE_DATA, and the start of it when
the buffer is too small); a read in byte mode, and any read of a byte pipe,
takes what is there across messages. A read of 0 bytes waits for data and
takes none (an empty message in message mode; any other message gives
ERROR_MORE_DATA). PeekNamedPipe (`FSCTL_PIPE_PEEK`) shows one message of a
message pipe, all the data of a byte pipe, and "bytes left this message"
as the message length minus the bytes read (0 minus them for byte pipes).
`FSCTL_PIPE_LISTEN`, `_DISCONNECT`, `_TRANSCEIVE` (TransactNamedPipe: the
handle must read messages and have nothing to read; on an overlapped
handle those errors come as completions) and `_WAIT` (WaitNamedPipe, on the
file system's root `\??\pipe\`, with the pipe's default timeout of 50 ms)
are the other control codes. A read's buffer is checked for writing before
any data is taken (a bad buffer gives ERROR_NOACCESS and the data stays).

### Registry

The kernel's configuration manager (`kernel/src/registry.rs`) keeps hives
in memory and saves them in the Windows "regf" format (`opos-hive`) under
`C:\OpOS\Config` on an installed system. Booted from the ISO, the registry
is volatile. The Nt*Key services are in `kernel/src/syscall/key.rs`; the
shell has `reg list|get|set|flush`.

```text
\REGISTRY                 the master hive: in memory, read-only to programs
  MACHINE
    SOFTWARE  -> hive file \OpOS\Config\SOFTWARE
    SYSTEM    -> hive file \OpOS\Config\SYSTEM
  USER
    .DEFAULT  -> hive file \OpOS\Config\DEFAULT (also HKEY_CURRENT_USER)
```

* **Namespace.** Paths compare without case; runs of `\` count as one; a
  relative path must not start with `\` (STATUS_OBJECT_PATH_SYNTAX_BAD);
  key names take up to 256 characters (Windows's real limit, one more than
  documented). There is no access control yet; handles still carry the
  rights they were opened with, and the services check them.
* **Handles.** A key handle names a hive and a key in it (an arena index
  with a generation). Once the key is deleted every handle to it gets
  STATUS_KEY_DELETED, even if a key of the same name is created again.
* **Saving.** NtFlushKey saves at once; otherwise the lazy writer (kernel
  thread `registry`, only on an installed system) saves a changed hive 5 s
  after the first change, and the shell saves every hive before `reboot`.
  A save writes `NAME.new`, commits the volume, renames it over `NAME` and
  commits again, so there is always a whole file, old or new. A hive file
  that does not load is renamed `NAME.bad` and the hive starts empty. Each
  hive may use 16 MiB of kernel memory.
* **Hive files** (`opos-hive`). Version 1.5 is written: `lh` lists, `ri`
  roots above 512 subkeys, big-data cells above 16,344 bytes (every segment
  cell full size: Windows drops big values with a short last segment).
  Versions 1.3 to 1.6 are read; every offset is checked, and every cell but
  a security cell may be reached once, so a hostile file cannot loop or
  make reading cost more than its size; allocations are sized by what the
  file really holds. New Windows app hives are 1.3.
* **advapi32.dll** implements the Reg* functions (A and W) and the
  predefined handles, also zero-extended ones (HKEY_CLASSES_ROOT is
  `SOFTWARE\Classes`, HKEY_CURRENT_CONFIG
  `SYSTEM\CurrentControlSet\Hardware Profiles\Current`). Measured on Windows
  and matched: the wide query adds a NUL to a string that lacks one (except
  an empty one) and counts it; the ANSI functions read the wide data into
  the caller's buffer when it fits and convert in place, so the wide tail
  stays there; an odd-length string reads back as on Windows; RegGetValue
  reports one character more than a string has for a size query or a short
  buffer, adds the terminator (two for REG_MULTI_SZ), and for REG_EXPAND_SZ
  reports the larger of the raw and expanded sizes (ANSI: the expansion
  counts one byte more, as ExpandEnvironmentStringsA does); RegEnumValueA
  cuts a name that fits only in wide form and still copies the data,
  RegEnumValueW copies the name when only the data is too big;
  RegEnumKeyExA cuts names the same way.

### kernel32

**Copies and file times** (`win/kernel32/src/copy.rs`, Phase 6 piece
10e, measured with `copyfile.c` and `filetime.c`). `CopyFileEx` opens the
source for reading (others may read too) and makes the copy with the
source's attributes and FILE_ATTRIBUTE_ARCHIVE (CREATE_NEW with
COPY_FILE_FAIL_IF_EXISTS, else CREATE_ALWAYS, whose rules then apply: a
hidden or system file is not overwritten), sets its size first, and
copies 1 MiB at a time. The progress routine is called as on Windows:
once with CALLBACK_STREAM_SWITCH before any data (also for an empty
file), then with CALLBACK_CHUNK_FINISHED after each MiB; PROGRESS_CANCEL
deletes the copy, PROGRESS_STOP deletes it too except at the stream
switch, PROGRESS_QUIET stops the calls, and the cancel flag is read after
each call; any of those ends with ERROR_REQUEST_ABORTED. The copy gets
the source's last-write time (creation and access times are its own, as
on Windows) and the call clears the last error. `MoveFileEx` renames;
across volumes with MOVEFILE_COPY_ALLOWED a file is copied and the
source deleted (a directory gives ERROR_NOT_SAME_DEVICE; not compared
with Windows, whose build PC has one volume).
`SetFileTime` passes the times to `NtSetInformationFile`
(FileBasicInformation): 0 leaves a time, -1 holds the times the
handle's own writes would change until -2 lets them change again, an
explicit last-write time also holds against later writes, and other
negative values are refused. The kernel keeps the held write time on the
open file (`kernel/src/fs`), restored after each write or size change
through that handle. CREATE_ALWAYS over a file keeps its attributes
and adds the new ones and FILE_ATTRIBUTE_ARCHIVE, and refuses a hidden
or system file the call does not name; a rename sets
FILE_ATTRIBUTE_ARCHIVE on a file (OpFS); a name ending in `\` gives
Windows's errors (ERROR_DIRECTORY for a file, ERROR_PATH_NOT_FOUND for
a directory). The File Manager copies with `CopyFile` and moves with
`MoveFileEx`, so it keeps times as Explorer does.

kernel32 covers what the test programs, the C runtimes and MSVC's static
CRT import: files and directories
(`CreateFile`, `FindFirstFile` with DOS wildcards translated as Windows
does, attributes, `MoveFileEx`, `ReadFile`/`WriteFile` also
with an OVERLAPPED on a synchronous handle; see below for copies and
file times), paths (`GetFullPathName`, DOS
device names), processes and threads, synchronisation objects and waits,
TLS and fiber-local storage, environment, console, heaps and virtual
memory, file mappings (`CreateFileMapping`, `OpenFileMapping`,
`MapViewOfFile(Ex)`, `UnmapViewOfFile`, `FlushViewOfFile`: the handle
gets the access the protection allows, and a view's FILE_MAP_* access
picks its page protection), code pages and the NLS functions, time
(also the calendar conversions, `FileTimeToSystemTime` and
`SystemTimeToFileTime`; there are no time zones), `GetVersionEx` and system information. ANSI functions convert with code page 1252; NULL and empty
names fail as on Windows. The STD_*_HANDLE numbers work where Windows
accepts them as handles (CloseHandle, DuplicateHandle, ReadFile, the waits,
...). The NTSTATUS-to-Win32 error table (`opos_rtl::error`) is checked
against the host's `RtlNtStatusToDosError`.

The user's and system's locale is English (United States), with code page
1252 as ANSI and 437 as OEM (also supported: 850, 20127, 28591 and 65001);
the locale queries (`GetLocaleInfo`...) answer for it. Character classes
and case come from the Unicode tables in Rust's `core`, corrected where
Windows differs (Latin-1, the 1252 characters; `ı` and `ſ` keep their
case). String comparison and sort keys are Windows's
(`opos_rtl::nls::collate`): primary weights per sort element (`æ` is `ae`,
`ß` is `ss`), diacritic and case weights, and the light "special" weights
of hyphens, apostrophes, dashes and controls in word sort, which
SORT_STRINGSORT makes symbols. The weights of U+0001-U+017F and of code
page 1252 were measured on Windows (`tools/sortkeys`); French weighs
diacritics from the end, Spanish has `ñ` after `n`, Swedish `å ä ö` after
`z`, chosen by the LCID or locale name. Other characters sort after the
Latin letters in code-unit order. `GetVersionEx` reports 6.2, build 9200,
what Windows 10 and 11 report to programs without a compatibility
manifest.

**Resources.** `opos_rtl::pe::res` reads the type/name/language tree of a
resource directory from a mapped image or from a file read as data (RVAs
through the section table). ntdll has `LdrFindResource_U`,
`LdrFindResourceDirectory_U` and `LdrAccessResource` on module handles
(the base, base|1 for a data file, base|2 for an image resource), checking
the headers and directory are readable first; kernel32's `FindResource(Ex)`,
`LoadResource`, `SizeofResource`, `LockResource` and the
`EnumResource{Types,Names,Languages}` functions sit on them, upper-casing
names and reading `"#123"` as Windows does (`RtlCharToInteger`). A neutral
language query takes the exact language, then US English and English, then
the directory's first language (Windows uses the user's UI language list).
user32's `LoadString` reads string tables (16 strings per block,
id/16+1); version.dll's functions copy the `VS_VERSIONINFO` block
(`opos_rtl::verinfo`) and answer `VerQueryValue` as Windows does,
including the ANSI copies `VerQueryValueA` makes in the buffer.

### C runtimes

`msvcrt.dll` and `ucrtbase.dll` are thin DLLs over one crate, `win/crt`
(`opos-crt`), whose functions ask `state::ucrt()` where the two runtimes
differ in ways programs see (argv quoting, `atoi` overflow, `strtod`
syntax, `fmod` NaN signs, `_snprintf_s` errno, printf output, `abort`).
Programs built for msvcrt see its data structures, so FILE is msvcrt's
48-byte `_iob` entry (20 of them, stdin/stdout/stderr first), streams
beyond them are a FILE followed by a CRITICAL_SECTION (MinGW locks through
it), and `_lock(n)` has msvcrt's 36 locks. Text-mode CR-LF translation
happens at the file descriptor level, with a one-byte lookahead for a CR
that ends a read, so stream buffers hold what the program sees. stdout is
unbuffered on a console and buffered (4 KiB) otherwise; stderr is never
buffered.

**Locales.** `setlocale` resolves names with `opos_rtl::locale`, whose
rules both runtimes share: `Language[_Country][.CodePage]` with English
names, Windows's three-letter abbreviations and the runtimes' aliases
(`american`, `uk`, `swiss`, `britain`...), `.ACP`/`.OCP`, `""` and a bare
code page for the user's locale, composite `LC_COLLATE=...;LC_CTYPE=...`
strings, and in the UCRT locale names (`en-US`, returned as given). The
locales are en-US, en-GB, fr-FR, de-DE, de-CH, es-ES, it-IT, nl-NL,
pt-BR, sv-SE and en-NL, with single-byte code pages. Every change builds a
locale object: the LC_CTYPE code page's class table (what GetStringTypeW
says of each byte's character, with the 0x200 "defined" bit Windows has
there) and case maps (each character's other case, with Windows's best
fit: `ÿ` uppercases to `Y` in code page 850), the LC_COLLATE sort table,
`lconv` from LC_NUMERIC and LC_MONETARY (narrow strings in the category's
code page, and the wide fields both runtimes have), the LCIDs and the
UCRT's locale names. `_pctype` is repointed; old objects are kept, as
programs may still hold their strings. `_create_locale` objects carry the
fields headers read directly: the UCRT's public part and msvcrt's
`threadlocinfo` layout, which MinGW's macros read. `strcoll` and kin
compare with SORT_STRINGSORT and `strxfrm` gives word-sort keys, both
through `opos_rtl::nls::collate`; printf, scanf and strtod use the decimal
point. The locale is the same for every thread; there are no UTF-8 or
double-byte locales and no LC_TIME names.

**scanf.** `opos_rtl::scan` reads one unit at a time with one unit of
look-ahead given back at the end, as both runtimes do (`"-x"` with `%d`
loses the `-`), and reproduces each runtime's rules, found by comparing
about 300 cases with the real DLLs under every option set: when a failure
returns EOF, UCRT clamping and msvcrt wrapping of integers that do not
fit, size prefixes (UCRT takes one that fits the conversion and stops
quietly otherwise; msvcrt adds them up), UCRT's inf/nan/hexadecimal floats
and msvcrt's float rounding (ties toward zero), the `_s` buffer sizes,
`%[` sets and `%n`. msvcrt's variadic `scanf` family are trampolines like
printf's; UCRT programs call `__stdio_common_v*scanf`.

Stable Rust has no C variadic functions: msvcrt's `printf`, `fprintf`,
`sprintf`, `_snprintf` ... are assembly trampolines that store the register
arguments in their home slots and call the `v` function with a pointer to
them. UCRT programs call `__stdio_common_v*` with option bits instead
(legacy, C99 or neither for overflow; 0x20 for standard rounding, which
current MSVC and MinGW-UCRT headers pass). `vcruntime140.dll` forwards its
string functions to ucrtbase and `__C_specific_handler` to ntdll; its C++
exception handling is described with the exception dispatch above.

Measured on Windows and matched include: msvcrt's argv rule (inside quotes
`""` gives `"` and ends the quoted part; UCRT keeps it open); msvcrt `atoi`
wraps on overflow while UCRT saturates with ERANGE; in the C locale
`_pctype` gives letters no 0x100 bit while `iswalpha` does; `qsort` and
`bsearch` use the same algorithm in both runtimes (including the order of
comparator calls). Numbers:

* `printf` rounds the exact decimal value of a double. msvcrt first cuts it
  to 17 significant digits; where the exact value has 18 digits ending in
  5, msvcrt's own extended-precision arithmetic rounds inconsistently
  (mostly down, about one in twenty up) and OpOS always rounds down. The
  host tests skip those cases.
* `strtod` and `strtof` are correctly rounded (round to nearest, ties to
  even) in both DLLs, as UCRT is; msvcrt on Windows is not always (for
  example the smallest subnormal's halfway point), so OpOS's msvcrt can
  differ there.
* The math library carries about 70 bits through each function; `sqrt`,
  `fmod` and the rounding functions are exact. Results agree with
  ucrtbase's within one unit in the last place; nearly every disagreement
  is a case where OpOS's result is the correctly rounded one and Windows's
  is one unit off (from 0.1% of `pow` results to 10% of `asin` results).
* Both DLLs export every real-valued function of ucrtbase's math set in
  double, float and long double (= double) forms: the C99 functions
  (`cbrt`, `exp2`, `log2`, `expm1`, `log1p`, `hypot`, `remainder`/`remquo`,
  exact `fma`, `nextafter`, the rounding and integer conversions, `erf`/
  `erfc` and `lgamma`/`tgamma` in double-double arithmetic, ...) and the
  classification helpers the headers call (`_dclass`, `_dsign`, `_dpcomp`,
  `_dtest`). Float forms compute in double and round once. Each runtime's
  rules were measured and kept: which functions report through `_matherr`
  and which set errno directly, underflow reported only for a zero result
  in the C89 functions, msvcrt's EDOM for NaN arguments, which of two NaNs a
  two-argument function returns, signalling NaNs passed through unchanged
  by the C99 functions. The exact functions match ucrtbase bit for bit;
  the others are nearly correctly rounded, where the UCRT is off by up to
  its own measured error (`tools/gen_math_tables.py` makes the constants).

## Desktop (Phase 5)

This section is the design the pieces of Phase 5 follow (their order is in
[ROADMAP.md](ROADMAP.md)). Parts not built yet are marked *planned*.

### Where the window manager and the compositor run

The work is split three ways, the way Windows splits it between win32k
and DWM:

```
 program ── user32.dll ─┐          gdi32.dll draws into the window's
            gdi32.dll ──┤          surface (a section mapped into the
                        │          program), no system call per drawing
                 win32u.dll        call; dirty rectangles go to the
                        │          kernel in batches
   ─────────────── system calls (0x1000 and up) ───────────────────────
 kernel/src/gui: display device and frame clock, raw input queue,
   windows (global HWNDs), message queues, z-order, focus, capture,
   window surfaces, the scene published to the compositor
   ────────────────────────────────────────────────────────────────────
 opcomp.exe (user mode): composes surfaces, frames, shadows, blur and the
   cursor into its back buffer with SSE2/AVX2, presents damaged
   rectangles to the display
 opshell.exe (user mode): wallpaper, dock, launcher, toasts and the
   notifications panel, as its own windows that the compositor shows
   its own way (glass, rounded, sliding in)
```

* **The window manager is in the kernel** (pieces 3-5 built: windows
  and messages, surfaces, painting and activation, input routing).
  Win32's
  window semantics are global and synchronous: an HWND is valid in every
  process, `SendMessage` to another thread blocks until that thread
  handles the message (and it handles it only inside its own
  `GetMessage`, `PeekMessage` or `SendMessage`), input is attached to
  thread queues, and `MsgWaitForMultipleObjects` waits for messages and
  kernel objects at once. The kernel already has the wait machinery,
  handles and objects for all of this. A user-mode server would need a
  fast IPC system OpOS does not have, and would put a round trip in every
  cross-thread call.
* **Pixels are drawn in user mode.** The kernel is built without SSE (its
  target is soft-float and kernel threads keep no vector state), and
  composition needs SIMD. A fault in the compositor ends a process, not
  the system: the kernel gives the screen back to its console, and a
  compositor started again rebuilds the scene from the kernel's windows,
  whose contents survive in their sections. The GPU renderer (Phase 8)
  will also run in user mode on OpOS's graphics layer, as DWM runs on
  Direct3D. gdi32 rasterizes in the program's own process for the same
  reasons and because a system call costs about 0.33 us under QEMU/TCG.
* **The display is reached by presenting, not by mapping it.** The
  compositor composes into a back buffer in its own (cached) memory and
  calls `OpPresentDisplay` with the rectangles that changed; the kernel
  copies them to the framebuffer (write-combining). The copy is needed
  anyway (reading the write-combining framebuffer back would be slow),
  no process maps device memory, the kernel keeps the device (console
  fallback, panic screen), and the present call is where virtio-gpu's
  transfers and flushes go (piece 15) and a GPU's flip will.
* **System calls of the GUI** are numbered from 0x1000, in their own
  table, and only `win32u.dll` knows the numbers (on Windows, win32u.dll
  holds the `NtUser*` and `NtGdi*` stubs the same way). user32 and gdi32
  call win32u; so does the compositor for the display services.

### Windows and messages (piece 3 built)

The kernel keeps the objects; user32 sends the messages.

* `kernel/src/gui/wm.rs` holds every window class and window in one
  table under one lock (as win32k does): an HWND is a 16-bit slot index
  and a generation (`gen << 16 | index`), valid in every process; the
  desktop window (0x00010001) and the parent of message-only windows
  (0x00010002, 100x100 pixels as on Windows) are fixed. A window has its
  class, thread and process, styles, parent, owner, children in z-order,
  window procedure and its character set, extra bytes, text, properties
  and its window and client rectangles relative to the parent's client
  area. Classes belong to a process and are found by name or atom, a
  module's local classes before the process's global ones.
* `kernel/src/gui/atom.rs`: the two atom tables. Class names and
  `RegisterWindowMessage` share the user atom table (so a class and a
  registered message of the same name have the same number, as on
  Windows); property names are global atoms.
* `kernel/src/gui/queue.rs`: one queue per thread, made the first time a
  thread asks for it, kept under the dispatcher lock (it is a waitable
  object, so `MsgWaitForMultipleObjects` waits for it and handles with
  the ordinary wait). A queue has posted messages, sent messages waiting
  for it, the sends it is handling (nested), the replies and callbacks
  owed to it, WM_QUIT, timers (newest first), and the "new" bits that
  `GetQueueStatus` and the waits see. `PeekMessage`'s order is Windows's:
  replies of callbacks, sent messages, posted messages that match the
  filter, WM_QUIT once no posted message is left (whatever the filter),
  then a due timer. A posted WM_HOTKEY sets QS_HOTKEY as well as
  QS_POSTMESSAGE (PM_QS_HOTKEY alone finds it), whoever posted it. A
  thread activated by another wakes from `WaitMessage` and
  `MsgWaitForMultipleObjects` whatever their masks, as on Windows (an
  internal bit, never seen by `GetQueueStatus`). A queue holds at most
  10,000 posted messages, and 100,000 sent messages that nobody waits for
  (`SendNotifyMessage`, `SendMessageCallback`) or 64 MiB of their data;
  past those the call fails with ERROR_NOT_ENOUGH_QUOTA (Windows was not
  seen to stop such sends: 300,000 went in). Hot keys, clipboard calls
  (CB_DISOWN, CB_RENDER) and the user atom table's ATOM_DELETE act only
  on what is the calling thread's, as on Windows.
* **No call from the kernel into user mode.** A message sent to a window
  of the calling thread comes back from `NtUserSendMessage` as "call this
  procedure yourself"; one sent to another thread is queued there and the
  sender waits in the kernel, which hands it the messages other threads
  send to it meanwhile (Windows handles them in the same place); the
  receiver gets a sent message from its `GetMessage`/`PeekMessage` (any
  filter) or from its own `SendMessage` wait, calls the procedure and
  answers with `NtUserReplyMessage`. `CreateWindowEx` and `DestroyWindow`
  are a kernel call to make or mark the window, the messages sent by
  user32 in Windows's order, and a kernel call to free it.
* **Data crosses processes by copy.** Between processes the kernel copies
  what lParam points at for the messages that carry data (WM_SETTEXT and
  WM_GETTEXT, WM_COPYDATA, WINDOWPOS, MINMAXINFO, STYLESTRUCT,
  NCCALCSIZE_PARAMS, RECTs of sizing): into the receiver's buffer before
  the call, and what the receiver wrote back into the sender's memory
  after it. Such messages cannot be posted (ERROR_MESSAGE_SYNC_ONLY).
  Within a process lParam is passed as it is. A send whose data cannot
  cross fails as on Windows (0, last error 0) before the receiver sees
  it: WM_CREATE and WM_NCCREATE (their CREATESTRUCT is not copied) and a
  WM_GETTEXT whose buffer is larger than a reply carries (16 MiB). A
  dialog's DWLP_DLGPROC is neither read nor set from another process,
  and only a window's own thread frees it.
* **ANSI and Unicode.** Every procedure takes one kind; user32 converts
  text messages, CREATESTRUCT names and characters on the way, and shows
  a procedure of the other kind as a handle (0xFFFFxxxx) that
  `CallWindowProc` recognises.
* **Frames** follow Windows 11 at 96 DPI (the sizes were measured, not
  taken from code): a sizing frame is 7 pixels (8 with a border), and a
  window with a caption has one (the invisible sizing area outside its
  border); programs whose header says a subsystem version below 6.0 (as
  MinGW writes) get the older frames without it, as on Windows.
* Each thread keeps, in user32, the last window it sent to and that
  window's procedure, so a run of sends within a thread makes no system
  call; the entry is dropped whenever a thread of the process changes a
  window procedure or a window is freed.
* **Limits, as Windows's:** windows nest 50 deep (a top-level window and
  49 children; more is ERROR_INVALID_PARAMETER), so the walks over a
  window's children stay shallow; an owner chain may not come back to
  the window (error 87); a thread has at most 10000 timers
  (ERROR_NO_MORE_USER_HANDLES, Windows's quota of USER objects).
* Lock order: the window manager's lock, then the dispatcher lock.
  Nothing is copied to user memory while either is held, and no view is
  unmapped: unmapping sends a TLB shootdown, which a processor spinning
  for the lock (interrupts off) would never answer. A surface's views
  that go under the lock wait in a list that `paint::unmap_retired`
  empties after each GUI system call and as a thread's windows go.

### Display device and frame clock

`kernel/src/gui/display.rs` describes the screen (size, stride, pixel
masks) and where presented pixels go. It has two back ends, and nothing
above it can tell which one is in use, except by one capability, the
cursor plane:

* **The firmware's framebuffer**: the UEFI GOP linear framebuffer the
  loader found, mapped write-combining.
* **virtio-gpu in 2D mode** (piece 15): `kernel/src/drivers/virtio_gpu.rs`,
  on the virtio 1.x PCI transport of `drivers/virtio.rs` (shared with
  virtio-blk), written from the OASIS virtio specification. The screen is
  a 2D resource (B8G8R8X8, the framebuffer's BGRX layout) backed by one
  physically contiguous buffer of kernel memory and set as the scan-out;
  the kernel writes that buffer as it would a framebuffer (but it is
  cached memory) and has the device transfer and flush what changed.
  Commands go on the control queue in batches (a chain of the request and
  a response buffer each, up to 64 per batch, the last one fenced), and
  the caller sleeps until the device has given the whole batch back
  (MSI-X); each response is then checked, and the first error response
  fails the call with its command, its place in the batch and the code,
  while the queue stays usable. Cursor commands go on the cursor queue,
  one at a time.

**Which back end.** The loader's framebuffer is the screen from early
boot. After PCI enumeration (and before the raw input thread starts, so
that the cursor starts at the centre of the right screen) the kernel sets
up every virtio-gpu and moves the screen to the first one if there is no
firmware framebuffer (QEMU's `virtio-gpu-pci`: the firmware drives it
through a GOP without a linear framebuffer) or if the framebuffer lies in
the virtio-gpu's own BARs (`virtio-vga`, the same adapter; the console's
picture is carried over). A virtio-gpu next to another adapter is set up
but does not take the screen: the boot display stays (the self-tests drive
that one). When the virtio-gpu cannot be set up (no MSI-X, features or
vectors refused, an error response, no contiguous memory for the scan-out)
the framebuffer stays the screen, or there is no display, as without
either. A virtio-gpu that stops answering later (a batch not given back
within 30 s) is reset, which makes it let go of every buffer, and stays
dead: presents fail with STATUS_IO_DEVICE_ERROR (there is no switch back
to a framebuffer while the system runs). A command's caller sleeps until
the queue's interrupt, but looks at the used ring itself after 20 ms
without one, so a lost interrupt or wake-up costs a command 20 ms rather
than the 30 s timeout; such waits are counted (`gpu_polled` in the
`display_present` figures, a warning the first time).

**Mode.** The screen keeps one size from boot: the firmware's mode, or the
virtio-gpu's preferred mode for its first enabled scan-out (1280x800 in
QEMU), kept within 640x480 and 3840x2160. The host's display events
(VIRTIO_GPU_EVENT_DISPLAY, a configuration-change interrupt) are
acknowledged, the new preferred mode is read and logged, and the screen
stays as it is: a mode change needs the owner told and its buffers made
again, which comes with the display settings (piece 14).

**Owner and present.** A process opens the display with `OpOpenDisplay`;
with the acquire flag it becomes the owner, and only one process can be
(a second one gets STATUS_SHARING_VIOLATION). While a process owns the
display the kernel console does not draw (the log still goes to the
serial port); when the owner's handle closes, also when it crashes, the
console clears the screen and continues. `OpPresentDisplay` copies up to
256 rectangles from the owner's buffer (in the display's pixel format),
clipped to the screen, into the framebuffer or the scan-out's backing; on
virtio-gpu it then sends a TRANSFER_TO_HOST_2D for each rectangle and a
RESOURCE_FLUSH for each, in one batch, and returns when the device has
done them, so on both back ends a present has reached the screen when the
call returns. When an ownership ends the kernel prints its figures
(OPOS-METRIC `display_present`: presents, average area, time copying and
time waiting for the device, full-screen presents, cursor plane moves).

The frame clock is a virtual vblank: frame `n` begins at `epoch + n *
period` (60 Hz, measured on the TSC). `OpWaitForFrame(after)` returns at
once if frame `after + 1` has begun, else sleeps until it begins, with
the scheduler's deadline timer; it returns the frame number, its start
time and how many frames were skipped. Nothing ticks while nobody waits,
so an idle desktop keeps the CPUs asleep. virtio-gpu in 2D mode has no
vblank, so the same clock paces it; a GPU's vblank interrupt will drive
the same counter later.

**Cursor plane** (virtio-gpu: `CURSOR_PLANE` in the display's flags). The
owner gives the pointer's image with `OpSetCursorPlane` (premultiplied
BGRA up to 64x64, and its hot spot); the kernel turns it into the straight
alpha of a 64x64 B8G8R8A8 cursor resource and transfers it. From then on
the kernel moves the hardware cursor itself, as win32k moves a hardware
pointer without DWM: when the raw input thread publishes a new position
(or the shape changes between hidden and shown) it wakes the kernel's
display thread, which sends MOVE_CURSOR on the cursor queue (UPDATE_CURSOR
to show the image again, or with resource 0 to hide it while the cursor's
shape is 0). The compositor keeps its cursor layer hidden, so a pointer
move costs no composing and no present. `OpQueryDisplay(PLANE)` says what
the device was last told (position, hot spot, the image's hash, commands
sent, the time from the raw input event to the device having a move),
after applying the cursor's latest position. The owner's handle going
hides the plane. On the framebuffer the pointer stays a layer.

**Console and panic screen on virtio-gpu.** The console draws into the
scan-out's backing as into a framebuffer and records the rows it touched.
After a print made with interrupts on (not in an interrupt handler or
under a spin lock) it wakes the display thread, which transfers and
flushes those rows; while the console shows, the thread also looks every
quarter of a second for rows printed with interrupts off (once a second
while a compositor owns the screen, so a missed wake-up cannot leave the
console unflushed). The rows stay marked while the display is owned:
`release` marks the whole screen as it gives it back to the console, and
the thread takes the mark only once ownership has ended. A panic flushes
the whole screen by polling the control queue (if no other CPU held it).

### Composition

`opos-gfx` (`desktop/gfx`, no_std, tested on the host) holds the
compositor's algorithms, so that the host tests and the compositor run
the same code:

* Pixels are 32-bit premultiplied BGRA (byte 0 blue ... byte 3 alpha),
  the layout of the GOP framebuffer's usual BGRX mode and of Windows's
  32-bit DIBs. "Source over" is `d = s + d * (255 - sa) / 255` per channel
  with exact rounding (`(x + 128 + ((x + 128) >> 8)) >> 8`), done two
  channels at a time in 32-bit integers, and with SSE2 eight channels at a
  time; the host tests require both to agree bit for bit with a plain
  reference.
* A *region* is a set of disjoint rectangles (union, intersection,
  subtraction); damage is a region of the screen. When a region grows
  past a limit it is replaced by fewer, larger rectangles, which only
  costs redrawing a little more.
* A *layer* has a position, a size, a z-order, an opacity, a corner
  radius and content (pixels, a solid colour or a soft shadow), and may
  be hidden; it may also have a glass area (its backdrop is blurred), a
  destination rectangle it is drawn scaled into, and a rectangle it
  declares opaque (see "Theme, decorations and animations").
  Moving, resizing, restacking, showing, hiding or changing a layer
  damages the screen area it covered and covers; content updates damage
  their rectangles. Rounded corners use a coverage mask computed once per
  radius (area of the quarter circle within each pixel, from 16x16
  samples).
* Composing a frame redraws only the damage: for each damaged rectangle
  it finds the topmost layer that covers it opaquely (an opaque layer at
  full opacity, away from its rounded corners) and draws from there
  upwards, so what opaque windows hide is not drawn. The result goes to
  the display with one present per frame.
* A glass layer's blurred backdrop is kept from one frame to the next
  (piece 15) while nothing below it changes: every change to a layer
  (geometry, opacity, content, its image handed out for drawing) bumps
  its version, and a kept backdrop carries a stamp of the background,
  the blur and the ids and versions of the layers below. A frame whose
  damage in the glass is the layer's own (its content changes, or it
  grows in an animation) takes its pixels from there. On a miss over an
  unchanged backdrop, and for a scaled layer with nothing kept, the whole
  glass area at full size is blurred, so the frames after it find theirs
  inside; when something below changed, only the damage is (the
  launcher's pop gains nothing: its own shadow, under its glass, grows
  with it every frame). The
  blur of a pixel depends only on the screen around it, so the kept
  pixels equal fresh ones (host tests compose every frame of a pop
  against the reference).

Window surfaces (piece 4) are described under "Surfaces, painting and
gdi32" below. Still planned: surfaces that present whole frames (games,
later Direct3D swap chains) get two or three sections and a present call
that flips at the next frame, so the compositor never reads a buffer
being drawn.

### Surfaces, painting and gdi32 (piece 4 built)

```
 program: gdi32 draws ──► surface (section, mapped read-write)
            │ damage rectangles, batched (ReleaseDC, EndPaint,
            │ GdiFlush, GetMessage/PeekMessage)
            ▼
 kernel: NtUserSurfaceDamage ──► scene (visible top-level windows with
            surfaces, bottom first, damage per window, a serial number)
            ▼
 opcomp: OpReadScene (waits for the serial) ──► OpMapSurface (read-only
            view) ──► one layer per window, damaged rectangles copied
```

* **Surfaces** (`kernel/src/gui/paint.rs`). A top-level window gets a
  memory section of 32-bit pixels the size of its window rectangle when
  it first becomes visible, mapped read-write into its process. A new
  size gets a new section and generation; user32 copies the pixels that
  stay, as Windows keeps them; the old view stays mapped in the program
  for two more generations (a DC made before may still point at it).
  Child windows draw into their top-level window's surface, clipped.
  Only the window's own process gets a DC with pixels; the compositor,
  as the display's owner, maps surfaces read-only by asking for them.
* **The compositor** (`desktop/compositor/src/windows.rs`) keeps one
  image layer per window. It shows a window once its surface has been
  drawn into, copies only damaged rectangles (the pixels' alpha forced
  opaque: GDI leaves it undefined), moves layers when windows move,
  restacks them when the order changes, and keeps showing the old
  surface of a resized window until the program has drawn the new one.
  Composing from its own copy means a frame never reads pixels that
  change under it; a rectangle the program was still drawing is copied
  again when its damage arrives.
* **Update regions** live in the kernel per window, in client
  coordinates, as `opos_gdi` regions (the same banded form gdi32 uses),
  with flags for a pending WM_ERASEBKGND, WM_NCPAINT and internal paint.
  `GetMessage` gives a thread WM_PAINT for its windows that need it
  after its posted messages and before its timers. user32 sends
  WM_NCPAINT and WM_ERASEBKGND from BeginPaint or at once, as Windows
  does after `SetWindowPos`, `RedrawWindow` with RDW_ERASENOW and
  `GetUpdateRect` with erasing; invalidating a parent reaches its
  children with their frames and erasing, unless WS_CLIPCHILDREN or
  RDW_NOCHILDREN.
* **DCs.** `GetDC`, `GetDCEx`, `GetWindowDC` and `BeginPaint` ask the
  kernel (`NtUserGetDCInfo`) where the window draws: its top-level
  window's surface, the DC's origin in it, and the visible part as
  rectangles (clipped by siblings and children as the styles and flags
  say, by the parent with DCX_PARENTCLIP, by a region or the update
  region); gdi32 makes a DC on those pixels. Cached DCs are released
  with `ReleaseDC`; class and own DCs (CS_OWNDC, CS_CLASSDC) stay. A
  child whose class has CS_PARENTDC (every standard control's) and
  that has neither WS_CLIPSIBLINGS nor WS_CLIPCHILDREN gets its
  parent's visible client area, the children left in even when the
  parent has WS_CLIPCHILDREN (`DCX_KEEP_CHILDREN`, OpOS's own flag to
  the kernel), as measured (`wndparentdc.c`). BeginPaint in such a child
  clips to the parent's whole client area only while one invalidation
  covered the child's whole client area (the kernel's `UPDATE_WHOLE`:
  InvalidateRect with NULL or a rectangle as large, the whole region, the
  parent's invalidation over the child, showing it; partial rectangles
  that add up to the whole do not count, and validating any part ends
  it), else to the update region. GetDCEx without DCX_USESTYLE takes
  nothing from the window's styles (`DCX_NO_STYLE`); user32's own frame
  and menu DCs keep the styles (`DCX_SYSTEM`, user32's own flag).
* **Activation and focus.** The kernel keeps each thread's active and
  focus window and the foreground window; user32 sends WM_NCACTIVATE,
  WM_ACTIVATE, WM_ACTIVATEAPP, WM_SETFOCUS and WM_KILLFOCUS in the
  order measured on Windows 11, from `ShowWindow`, `SetWindowPos`,
  `SetActiveWindow`, `SetForegroundWindow`, `SetFocus`,
  `BringWindowToTop` and when the active window hides or goes.
* **gdi32** (`win/gdi32`) runs in the program's process: one handle
  table under one lock with Windows's handle layout (type codes in the
  handle), memory DCs, DIB sections and device-dependent bitmaps of 1,
  4, 8, 16, 24 and 32 bits, pens, brushes (solid, hatched, pattern),
  regions, the raster operations, lines, rectangles, polygons, ellipses,
  round rectangles, Bézier curves (`PolyBezier`, `PolyBezierTo`),
  `BitBlt`, `StretchBlt`, `PatBlt`, `StretchDIBits`,
  `SetDIBitsToDevice`, `GetDIBits`/`SetDIBits`, clipping and the MM_TEXT
  origins. Its algorithms are in
  `opos-gdi` (`win/gdi`, no_std, host-tested): regions as bands of spans
  (`GetRegionData` lists the same rectangles in the same order as
  Windows), which pixels lines, polygons and rectangles cover (Windows's
  rules, measured), pixel formats and colour conversion, and the binary
  and ternary raster operations. The kernel uses the same region code for
  update regions. Blits go a pixel at a time through the general raster
  operation, except two fast ways (piece 15): a plain copy (SRCCOPY, no
  stretch or mirror) between bitmaps of one byte-sized format copies
  rows, and a solid PATCOPY (or BLACKNESS, WHITENESS) fills rows of a
  32-bit bitmap, both with SSE2 loops (`opos_gdi::rows`), because the
  DLL's `memmove` and `memset` (`rep movsb`, `rep stosb`) are run a
  byte at a time under QEMU's TCG. A copy within one bitmap goes bottom
  first when it moves down, and through a clip of one rectangle only
  (else the general way, which copies the source first); "down" is
  counted in the bitmap, where two DCs on one surface (a window's and
  its child's) have origins of their own (`gdisurface.c`).
* **Curves, as Windows draws them** (Phase 6 piece 10a, `opos_gdi::curve`,
  all measured with GetPath in sixteenths of a pixel). An ellipse is
  four Bézier curves around a box in 28.4 fixed point (with a pen: the
  corners times 16, the right and bottom one pixel in; without one: 4/16
  out at the top left, 12/16 in at the bottom right), the control points
  `ceil(rx * k)` across and `floor(ry * k)` down with k = 4(√2 - 1)/3 as
  the 32-bit fraction 2372044938/2^32; a round rectangle the same
  corners scaled to the box, joined by lines. Curves become polygons by
  Windows's adaptive forward differencing (split while a second
  difference exceeds 1023/16, the points rounded half up). The fill is
  the polygon rule on that polygon; the outline is drawn per segment
  with GIQ lines in sixteenths: a pixel is lit when the segment meets
  the diamond |u| + |v| < 8 around its centre (its bottom and right
  corners in, 45° lines on a diamond's edge counting its south-west or
  south-east edges) and the end's diamond is not. Whole-pixel lines are
  this rule's special case, so lines too go through it, walking only
  the rows the clip shows (a line of 2^27 pixels costs what is visible;
  longer ones Windows refuses, and so does OpOS). Elliptic and
  round-rectangle regions are the fills without a pen.
* **Frames.** The compositor draws top-level windows' frames and
  captions; see "Theme, decorations and animations" below.

### Theme, decorations and animations (piece 7 built)

The compositor draws the frames of top-level windows in OpOS's dark
glass theme; user32 keeps Windows's frame sizes, hit testing and
non-client metrics, so programs see the frames Windows 11 gives them at
96 DPI while the screen shows OpOS's look.

```
 user32: WM_NCACTIVATE, caption-button tracking ──► NtUserFrameState
            (FRAME_ACTIVE, FRAME_BUTTON, FRAME_PRESSED, kept per window)
            ▼
 kernel: scene entry = window and client rectangles, style, ex style,
            frame state, text serial, legacy-frame flag, surface damage
            ▼
 opcomp: theme.rs draws frame + caption into the window's body layer,
            copies the surface inside the frame, adds a shadow layer;
            hover is the compositor's own (cursor position)
```

* **One set of frame sizes** (`opos_winabi::frame`), used by user32's
  `GetSystemMetrics`, `AdjustWindowRect(Ex)`, `WM_NCCALCSIZE` and hit
  test and by the compositor: a sizing frame of 8 (4 + the padded border
  of 4) of which 7 pixels on the left, right and bottom are the invisible
  sizing area, a caption of 23 under the top frame row, Windows's caption
  button places (close 35 wide, maximize and minimize 33, rows of 22 at
  the frame's inner edge), and the older frames of programs made before
  Vista (`LEGACY_FRAME`, passed at creation). A window's visible part is
  its rectangle less the invisible area; a maximized window's is its
  rectangle less the whole frame (the screen).
* **The body layer** is an image of the visible part. Inside the frame
  (from the frame's inner edge and the client area, whichever reaches
  further out: client edges and scroll bars are the program's) it holds
  the window's surface, copied rectangle by rectangle as before; the
  rest is drawn by `desktop/compositor/src/theme.rs`: the frame in the
  theme's frame colour (94 % opaque), a one-pixel rim (white at 25 %
  active, 14 % inactive) following the rounded corners (radius 8; where
  a corner's curve crosses the client area the rim is blended over the
  program's pixels exactly once: after each copy of them, and, when the
  frame is drawn again in place for a new look or caption, over the
  corners' pixels copied again, so the corners do not depend on whether
  the program painted before or after the change), and
  the caption: a dark tint (66 % active, 56 % inactive) over the blurred
  backdrop (the caption is the layer's glass area), the window's icon in
  the system-menu button's place, the title in Op Sans at 12 pixels
  (Segoe UI 9 pt's size; coverage made a little heavier for light text on
  dark, cut with an ellipsis before the buttons) and the caption buttons:
  a 10-pixel glyph (minimize, maximize or restore, close) centred where
  DefWindowProc hit-tests the button, on a rounded fill when the cursor is
  over it (white at 14 %, the close button red) or it is held down (8 %,
  darker red), dimmed when the style has no such box. Maximized windows
  have square corners and no rim. Windows without a caption or sizing
  frame (a popup with a border) get the border only, square; the rim's
  straight parts are never drawn over the program's pixels, so a popup
  whose WM_NCCALCSIZE gives it the whole window (a menu) shows only the
  border it draws itself.
* **What the frame shows.** Active or inactive is what the last
  WM_NCACTIVATE gave (DefWindowProc tells the kernel; a program that
  handles WM_NCACTIVATE itself keeps the old look, as on Windows). The
  caption button held down is user32's caption-button tracking (drawn
  pushed only while the cursor is over it). The button under the cursor
  is lit by the compositor alone, in the topmost window under the cursor
  when no mouse button is held: no message tells the program, as on
  Windows, whose DWM lights the buttons. The title is read again when
  the window's text serial changes.
* **Shadows** are a layer below each body (rounded windows only): the
  window's rounded rectangle moved down (6 pixels active, 3 inactive),
  blurred by three box filters of the same size (radius 7 active, 5
  inactive; exactly, as the product of the three-box kernel's profiles
  for the straight parts and blurred corner tiles for the corners), at
  47 % (28 % inactive), cut out under the window itself so translucent
  frames do not darken. Its reach is three times the box size. A shadow
  is never an image: a row is drawn only outside the hole, its straight
  parts filled, and the rows beside the window's straight sides, which
  are alike, are made once per frame and copied; the alpha's division is
  a multiplication by a reciprocal that a test shows exact.
* **Backdrop blur.** A layer may have a glass rectangle: what lies under
  it is blurred before the layer is drawn over it. The blur is defined
  for the whole screen, so any rectangle of it can be computed alone and
  agrees with its neighbours: the backdrop is averaged 2x2 to half
  resolution, blurred by three horizontal box sums of radius 5 (edges
  clamp to the screen) divided by `11^3` with rounding, then three
  vertical ones divided the same way (about a Gaussian of 11 pixels),
  and brought back by bilinear interpolation (weights 1/4 and 3/4). A
  glass pixel depends on backdrop pixels up to `6r + 4` away, so damage
  under glass is grown by that much (inside the glass area). Each frame,
  each glass layer's blurred backdrop is computed once for the damage it
  overlaps, from what the layers below it draw, and reused by every
  damaged rectangle. The three channels are summed together in 21-bit
  lanes of a 64-bit word (so the radius is at most 9), the columns four
  at a time in registers, the bilinear step two pixels per half pixel;
  the planes and the backdrop are buffers the scene keeps from frame to
  frame (fresh megabytes each frame would cost their page faults).
* **Scaled layers** (a destination rectangle other than the layer's
  own, sampled bilinearly) and opacity carry the animations. Sampling is
  separable: each image row a frame needs is scaled across once (about
  two screen rows use it), and a screen row blends two of them with one
  weight, in SSE2. Copies of rows are SSE2 loops rather than `memcpy`,
  whose `rep movs` QEMU's emulation runs a few bytes at a time.
* **Animations** are counted in frames of the frame clock, with easing
  curves in 16.16 fixed point (`opos_gfx::anim`): a window opens growing
  from 94 % and fading in (10 frames, ease-out cubic); closes or hides
  shrinking back and fading out from its last pixels, which the
  compositor keeps (8 frames, ease-in); minimizes flying to the dock's
  place (bottom centre, 96 by 60) and fading (14 frames, ease-in-out),
  above the other windows on the way; is restored from there (14 frames,
  ease-out). The shadow follows its window. Frame `n` of an animation
  always looks the same.
* **user32's part.** DefWindowProc's WM_NCPAINT draws nothing of a
  top-level window's frame: only what lies between the frame and the
  client area (the room WM_NCCALCSIZE left, in the button-face colour,
  and a client edge as a sunken 3-D edge). A child window's frame is still
  user32's: a control's one-pixel border in the window-frame colour, a
  child with a caption in the theme's colours with its title (no button
  glyphs). Minimizing, maximizing and restoring are `win/user32/src/
  minmax.rs`, in Windows's message order (WM_GETMINMAXINFO,
  WM_QUERYOPEN, SWP_STATECHANGED, the activation handed on, WM_SIZE's
  kind), with `IsIconic`, `IsZoomed` and the window placement; the
  caption buttons send SC_MINIMIZE, SC_MAXIMIZE or SC_RESTORE, a double
  click on the caption maximizes or restores, and a maximized window is
  not moved or sized by its frame.
* **Metrics.** `GetSystemMetrics` (frame, border, edge, caption, caption
  button, menu-bar button, minimized and minimized-spacing sizes,
  SM_ARRANGE, focus border, check mark), `SystemParametersInfo`'s
  SPI_GETNONCLIENTMETRICS (W and A, with and without iPaddedBorderWidth;
  Segoe UI 9 pt fonts, which gdi32 maps to Op Sans), SPI_GETMINIMIZEDMETRICS,
  SPI_GETBORDER and SPI_GETICONTITLELOGFONT give Windows 11's values,
  compared by `win/tests/c/ncmetrics.c`; minimizing and maximizing by
  `wndminmax.c` (sizes printed against the screen or the work area, so
  that the taskbar's height on the host does not matter).

Where OpOS deliberately differs from Windows (not compared byte for
byte; the GUI screenshots show it):

* The look: dark translucent captions with a blurred backdrop, rounded
  corners on all frames with a caption or sizing frame, and OpOS's own
  shadows, colours and glyphs, where Windows 11 draws Mica or a solid
  caption, its own glyphs and a shadow of its own. Caption buttons are
  drawn where DefWindowProc hit-tests them (36 by 22 places), not as
  DWM's wider ones, so what is drawn is what a click finds.
* The system colours (`GetSysColor`) stay Windows's light defaults:
  programs paint their client areas with them.
* Lighting the caption button under the cursor is the compositor's
  alone: the program gets the WM_NCMOUSEMOVEs it always gets and nothing
  more (DefWindowProc asks for no WM_NCMOUSELEAVE to unlight a button;
  whether Windows's does was not measured).
* The work area is the screen when no shell runs: maximized windows
  cover it; the shell's dock (piece 8) takes its room off the bottom.
  Minimized windows are hidden at (-32000, -32000) as on Windows with a
  taskbar (ARW_HIDE); the dock restores them.
* Frames are not drawn by programs: a program that paints its own frame
  in WM_NCPAINT on a top-level window is not shown doing so, except where
  WM_NCCALCSIZE gave it the frame's room (a program that makes its client
  area the whole window draws everything itself, and gets no caption).

For the shell (piece 8) and the controls (piece 11) the theme's colours,
sizes and timings are constants in `opos_winabi::theme` (usable by any
crate: user32, the shell, the compositor); the frame's geometry is
`opos_winabi::frame`; the drawing helpers (coverage masks, rounded
rectangles, rims, glyphs, tinting, text) are `opos_gfx::paint` and the
compositor's `theme.rs`; animations are `opos_gfx::anim`; glass and
shadows are layer properties of `opos_gfx::Scene` (`set_glass`,
`Content::Shadow`).

### The light and dark modes (Phase 6 piece 10b built)

OpOS has two modes, dark (its default) and light, and keeps the choice
where Windows does: `AppsUseLightTheme` and `SystemUsesLightTheme`
(REG_DWORD, 1 light, 0 dark; measured on the host, which keeps both as
REG_DWORD) under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`.
As on Windows the first is programs' windows and the second the shell.

```
 Settings (Light / Dark) or `opshell mode light|dark`
   ├─► registry: AppsUseLightTheme, SystemUsesLightTheme
   ├─► kernel: SH_DESKTOP, DS_LIGHT_APPS (1 << 25), DS_LIGHT_SYSTEM (1 << 26)
   │      └─► scene header ─► opcomp: every frame and shadow drawn again
   └─► WM_SETTINGCHANGE "ImmersiveColorSet" to every top-level window
          ├─► opshell: reads the registry, draws its windows again
          ├─► user32 (DefWindowProc): child captions drawn again
          └─► OpOS's apps (the Image Viewer): their own surfaces
```

* **Palettes.** `opos_winabi::theme::Palette` holds every colour that
  differs between the modes: the frame's (caption tint, frame, rim, text,
  glyphs, button fills, the icon's face, the shadows' strength), the
  shell's (dock and panel tints, rims, separators, hover, pressed and
  selected items, buttons, the search field, text) and the Image Viewer's
  surfaces. `DARK` is the theme's constants as they were, so the dark
  mode looks exactly as before (its reference images did not change);
  `LIGHT` is light frosted glass (the caption `#F3F5F8` at 89 % over the
  blurred backdrop, 80 % inactive), dark text and glyphs (`#1B1F26`),
  rims and hover fills of black at low alpha (22 % active, 14 %
  inactive; hover 8 %), softer shadows (35 % active, 20 % inactive, the
  same blur and offset). The close button's red, the accent and the
  geometry are the same in both. `user::apps_palette(ds)` and
  `user::system_palette(ds)` pick one from the desktop settings.
* **Who follows which.** The compositor draws frames, captions and
  shadows in the apps' mode, and the shadows of the shell's floating
  windows (composed with `CA_SHADOW`, which have no frame) in the
  system's: the mode is part of the frame's look (`Look::light`), so a
  change of the desktop settings is a change of every window's look and
  takes the path a new active state takes (the frame drawn again in
  place, the corners' rim over freshly copied pixels, the shadow layer
  given its new strength). The shell reads both values when it starts and
  on every WM_SETTINGCHANGE, draws the dock, the launcher, toasts and the
  panel in the system's mode, and gives the kernel both bits with the
  accent and the animations. When the values are missing the shell
  writes them as 0, so programs that read them (as Windows programs do to
  follow the system) find the dark mode shown; on Windows a missing
  value means light.
* **Programs' client areas do not change.** The system colours
  (`GetSysColor`) stay Windows's light ones in both modes, as on Windows
  (the host, in dark mode, answers `COLOR_WINDOW` FFFFFF and
  `COLOR_BTNFACE` F0F0F0), so user32's controls, menus and dialogs, which
  were already light in OpOS's dark theme, look the same in both; only
  their theme-coloured parts follow the apps' mode (a child window's
  frame and caption, drawn by DefWindowProc's WM_NCPAINT, again when
  WM_SETTINGCHANGE changes the mode). The Image Viewer, OpOS's one app
  with dark surfaces of its own, takes light ones in the light mode. The
  Terminal keeps its console colours (the console's palette is the
  program's, as Windows Terminal's scheme is its own).
* **Switching.** Settings' Mode (two radio buttons, Light and Dark;
  neither is checked when the registry gives the two values different
  modes, Windows's "Custom") writes both values, sets the kernel's bits
  and broadcasts WM_SETTINGCHANGE with lParam "ImmersiveColorSet", the
  string Windows sends when the mode changes (other choices still send
  0). `opshell mode light|dark` does the same from a command line (the
  GUI tests switch the mode with it while programs run). Restore defaults
  is dark.

### Desktop shell (piece 8 built)

The desktop shell is `opshell.exe` (`desktop/shell`, no_std Rust over
user32, gdi32, kernel32, advapi32 and win32u). `opcomp desktop` starts it
and shows the desktop until it ends (Ctrl+Alt+End, or `opshell exit`);
the GUI test's shell scenes start it the same way. What it needs from
the rest of the system is split by where it has to work:

| Part | Where | Why there |
| --- | --- | --- |
| Wallpaper, dock, launcher, toasts, notifications panel | `opshell.exe`: ordinary Win32 windows of its own (WS_POPUP, WS_EX_TOOLWINDOW; the dock and toasts WS_EX_NOACTIVATE; the dock, launcher, panel and toasts WS_EX_TOPMOST), drawn by the shell into images with `opos_gfx::paint` and Op Sans and copied with SetDIBitsToDevice (32-bit pixels keep their alpha) | They are programs' business: as Explorer's taskbar and Start are windows on Windows, they get messages, focus and painting like any window, and a crash ends the shell, not the desktop |
| How a shell window is shown: its pixels' own alpha, glass behind it, its corner radius, a shadow of that radius, how it appears and goes (rise from the bottom edge, slide in from the right, pop) | the compositor (`windows.rs`), from a per-window *compose* value the shell sets with `NtUserShell(SH_SET_COMPOSE)` and the kernel publishes in the scene (`SceneWindow::compose`) | the compositor owns every pixel on the screen and every animation (frame clock); the shell only describes, as a layered window with DWM attributes does on Windows |
| Where a window minimizes to and is restored from | the dock sets it per window (`SH_SET_MIN_RECT`, any process's top-level window); the compositor flies the window there (`SceneWindow::min_rect`) | as Windows's taskbar answers HSHELL_GETMINRECT; the default without a dock is the middle of the bottom edge |
| Snap tiling: dragging a caption to an edge or corner, the preview, dragging a maximized or snapped window back out, Win+arrow | user32 (`movesize.rs`, `minmax.rs`) in the window's own thread, with the geometry in `opos_winabi::snap`; the preview is drawn by the compositor (`SH_SET_PREVIEW` from the move loop, `SceneWindow::preview`); Win+arrow keys are hot keys of the shell, which posts WM_SYSCOMMAND `SC_SNAP` (0xF1E0, OpOS's own code) with the arrow to the foreground window | it must work for every program, with or without a shell, and DefWindowProc is the one place every top-level window goes through; the window's placement (its normal rectangle, where it was before a snap) is per process in user32, so the window itself must do the moving (the dock restores windows the same way: SC_RESTORE posted, not ShowWindow from another process) |
| The work area | the kernel (`SH_WORK_AREA`; user32's SPI_SETWORKAREA and SPI_GETWORKAREA): the shell sets the screen less the dock's room (`DOCK_RESERVE`, 76 px) and gives it back when it ends | one value for every process; user32 maximizes into it (a sizing-frame window maximized over the whole screen is fitted after WM_WINDOWPOSCHANGING, as Windows does with a taskbar), snaps into it, and `GetSystemMetrics` SM_CXFULLSCREEN, SM_CYFULLSCREEN, SM_CXMAXIMIZED and SM_CYMAXIMIZED follow it |
| Hot keys (RegisterHotKey) and the shell hook (RegisterShellHookWindow) | the kernel: the input router checks hot keys before a key goes to the foreground thread and posts WM_HOTKEY to the registering thread; the Win key pressed and released alone fires a hot key registered for `VK_LWIN` with no modifiers. The window manager posts the "SHELLHOOK" message (HSHELL_WINDOWCREATED when an unowned top-level window that is not a tool window first shows, HSHELL_WINDOWDESTROYED when it hides or goes, HSHELL_WINDOWACTIVATED when the foreground changes, HSHELL_REDRAW when its text or minimized state changes) | they are global, between processes, and must not depend on any program's message loop |
| The z-order's topmost band | the kernel (`place_top_level`): topmost windows stay above the others; HWND_TOP is the top of a window's own band, HWND_TOPMOST and HWND_NOTOPMOST move it between bands, HWND_BOTTOM takes it to the bottom (not topmost), a window placed after another joins that one's band | the dock, launcher and toasts stay above programs' windows |

**Foreground.** A thread that got the last input event (a key, a mouse
button, a hot key) may take the foreground with SetForegroundWindow or
SetActiveWindow on its own window, as Windows lets the process that
received the last input event: the shell's launcher takes the keyboard
after the Win key, and the dock's click restores and activates another
program's window. Since piece 13 a process started by the foreground
process may take it too (another of Windows's documented conditions):
the Image Viewer the File Manager starts comes to the front with the
keyboard, as on Windows. The foreground's process is that of the
foreground window, the starter the process's parent. Since piece 10c a
process started by a console program whose Terminal window is the
foreground window may take it too: `notepad` typed in the Terminal comes
to the front, as on Windows, where conhost hands the foreground to the
processes of the console in front.

**Snapping.** The rectangles are what is seen of the window (its frame's
border included, its invisible sizing area added back by
`snap::window_rect`): the halves and quarters of the work area. While the
caption of a top-level window with a sizing frame is dragged, the cursor
within 2 pixels of the left or right edge snaps to that half, or to a
quarter within 80 pixels of the work area's top or bottom; the top edge
maximizes (if the window has a maximize box) or, within 80 pixels of a
side, snaps to a top quarter. The compositor shows the target as a glass
preview under the window that grows from it; Esc ends the drag without
it. A maximized or snapped window dragged by its caption comes out of
that state once the cursor has moved 4 pixels (SM_CXDRAG): back to its
normal size, under the cursor at the same fraction of its width. Win and
the arrows (`snap::key`): from a normal window Left and Right snap to
the halves, Up maximizes, Down minimizes; from a maximized one Left and
Right snap, Down restores; a half goes up and down to its quarters and
back to where it was before with the opposite arrow; a quarter goes
across its row, up or down to its half, and on to maximized (Up from a
top quarter) or minimized (Down from a bottom one). GetWindowPlacement
reports a snapped window's place before the snap as its normal
rectangle, as Windows does.

**Programs.** The launcher and the dock show the programs registered
under `HKLM\SOFTWARE\OpOS\Shell\Programs`: each subkey is a program
named after it, with `Command` (the command line, REG_SZ) and `Pinned`
(anything but 0 pins it to the dock), plus a built-in table for OpOS's
own desktop programs (the Terminal since piece 12, Task Manager and
Settings since piece 14, the File Manager, the Image Viewer and the
Calculator since piece 13, all pinned). A built-in
program also names the class of its windows: those windows are the
program's whoever made them (the Terminal's window belongs to the
`terminal.exe` that kernel32 starts for the console, not to the one the
launcher started). The list is read again
each time the launcher opens. Typing filters it (names that start with
the text, then names with a word that starts with it, then names that
contain it); Enter starts the chosen one with CreateProcess. A window
belongs to a program when its process is one the shell started for that
program; other windows get a dock item of their own. Programs started
by bare name (`opshell`) come from the initrd: CreateProcess searches
the initrd's programs last, as Windows searches the system directory.
The dock's active item is the one of the foreground window's last
owner (since piece 14): a program's message box or dialog, which has no
dock item of its own, keeps the program's bar.

**Settings.** The shell draws the wallpaper and its accents as the
desktop's settings say (see "Process information, Task Manager and
Settings"): it reads them from the registry when it starts, gives the
accent and the animations to the kernel, and reads them again on
WM_SETTINGCHANGE. A dock tile shows a program's first letter, or the
first letters of its first two words (TM for Task Manager, beside the
Terminal's T).

**Toasts.** A program raises one by sending WM_COPYDATA to the shell's
main window (class `OpShell`, `FindWindow`), dwData 1, the title and the
body in UTF-16 separated by a NUL; `opshell notify TITLE BODY` does
this. A toast slides in at the top right for four seconds (a click
dismisses it); every notification stays in the panel (the dock's bell,
Win+N) until it is cleared.

Where the shell deliberately differs from Windows:

* There is no taskbar: a dock in the middle of the bottom edge, icons
  only, no window titles; the launcher is a search box, not a Start menu.
* `SC_SNAP` is OpOS's own WM_SYSCOMMAND code: a program that handles
  WM_SYSCOMMAND itself and does not pass unknown codes to DefWindowProc
  is not snapped by the keys (Windows's Explorer moves such windows
  itself).
* A drag snaps on the edges of the whole screen and maximizes at its
  top, without Windows 11's snap layouts flyout or snap groups; a snapped
  window resized by its frame stops being snapped.
* Hot keys with MOD_WIN can be registered by any program (Windows
  reserves many for Explorer); the shell takes Win+arrows, Win+N, the
  Win key alone and Ctrl+Alt+End.

### Standard controls (piece 11, part 1 built)

user32's standard control classes live in `win/user32/src/controls/`:
`Button`, `Static`, `Edit`, `ListBox`, `ComboBox` with its `ComboLBox`
list, and `ScrollBar`. Everything about them is user32's, in the thread
that owns the control, as on Windows; the kernel only learned what they
need from the window manager.

| Part | Where | Notes |
| --- | --- | --- |
| The classes | registered by every process as user32 attaches, as *system* classes (`abi::SYSTEM_CLASS`): an instance of 0 finds them, a module's own class of the same name comes first; class styles, extra bytes and cursors as `GetClassInfoEx` gives them on Windows 11 | each class has two procedures, ANSI and Unicode (`CreateWindowExA` gives the ANSI one, so `IsWindowUnicode` is FALSE), both entries to one worker that takes the message's kind; `procs::call` hands a message of the other kind straight to the worker, so the controls read and write the caller's kind of text (LB_ADDSTRING, EM_REPLACESEL, CB_GETLBTEXT...) without a conversion layer |
| A control's state | a `Box` its extra bytes point to (offset 0), made on WM_NCCREATE and freed on WM_NCDESTROY, and kept in user32's table of controls with its type | a subclassed control keeps working: the state goes with the window, not the procedure; a superclass (another class name, the control's procedure) is that control to GetComboBoxInfo and the SB_CTL functions; what a program writes into the extra bytes is never taken for a state |
| Drawing | into a canvas (a 32-bit DIB section in a memory DC), the theme's shapes (`controls/draw.rs`: rounded rectangles, rims, rings, discs, check marks, chevrons) and gdi32 text, then one copy to the window | the colours a program chooses through WM_CTLCOLOR* (brush, text colour, background mode) are used as on Windows; the shapes are OpOS's (below) |
| The caret | `caret.rs`: one per thread, drawn by inverting its rectangle; hidden while BeginPaint/EndPaint paint under it and put back after; blinking by the system timer at the desktop's blink time (the kernel's, `NtUserShell(SH_CARET_BLINK)`, since piece 12 part 2) | `SetCaretBlinkTime(INFINITE)` keeps every caret steady (the GUI test does) |
| System timers | WM_SYSTIMER (0x118), as Windows: the caret's blink (id 0xFFFF) and a scroll bar's or list's repeat while the mouse holds an arrow (id 0xFFFE) | programs do not see them as WM_TIMER |
| Windows' own scroll bars (WS_HSCROLL, WS_VSCROLL) | `controls/scrollbar.rs`: the bars' ranges per window in user32, drawn in the non-client area by DefWindowProc's WM_NCPAINT, shown and hidden by changing the style quietly and SetWindowPos with SWP_FRAMECHANGED; a press on one is WM_SYSCOMMAND SC_HSCROLL/SC_VSCROLL and a modal loop, as Windows does | `SetScrollInfo`, `GetScrollInfo`, `SetScrollPos`, `SetScrollRange`, `ShowScrollBar`, `EnableScrollBar`, `GetScrollBarInfo`, `ScrollWindow(Ex)`, `ScrollDC`; the edit control and the list box keep theirs through the same code |
| A combo box's drop-down list | a `ComboLBox` window that is a *child of the desktop* (WS_CHILD with the desktop as its parent, as on Windows: `GetParent` gives the desktop), hidden until it drops, then topmost and no longer than its items; the kernel gives it a surface as any window whose parent is the desktop, and it never takes activation | it has the capture while dropped, so a press anywhere comes to it first; a press outside closes it |

**How the behaviour was found.** Six C programs (`win/tests/c/ctl*.c`)
run on Windows and in OpOS and are compared byte for byte. They print
what each control sends its parent (`helpers/ctllog.h`: WM_COMMAND
notifications, WM_CTLCOLOR*, the owner-draw messages, WM_PARENTNOTIFY,
the scroll messages) and, by subclassing the controls, what each control
sends itself, with the return value of every call. Input goes in as
messages (WM_LBUTTONDOWN, WM_KEYDOWN, WM_CHAR...), not through the
system's input, so the order is the control's own. What the programs
found is written at the top of each control's file; a few things worth
knowing:

* Buttons: BM_GETSTATE holds two undocumented bits Windows shows (0x20
  while held, 0x40 while the mouse holds it); a press sends the button
  BM_SETSTATE, the release BM_SETSTATE, BM_SETCHECK for automatic
  buttons, releases the capture and only then tells BN_CLICKED.
* Edit controls: the format rectangle, margins from the font (a third
  and a half of the average width), EN_UPDATE before the scroll
  notifications before EN_CHANGE, a single level of undo, the caret
  hidden at (-20000, -20000) when it is out of sight, EM_FMTLINES' soft
  breaks (CR CR LF).
* List boxes: WM_COMPAREITEM in a binary search for sorted owner-drawn
  items, WM_DELETEITEM for each item that goes (on LB_RESETCONTENT and
  destruction only for owner-drawn ones), LBN_SETFOCUS and
  LBN_KILLFOCUS even without LBS_NOTIFY, the scroll bar taken off and on
  while the frame is worked out.
* Combo boxes: the list's and the edit field's notifications come to
  the combo box as WM_COMMAND (and the list's owner-draw messages, passed
  on as the combo box's own); the edit field tells its losing the focus
  with message 0x167 and asks CB_GETEXTENDEDUI and CB_GETDROPPEDSTATE
  before handing Up and Down to the combo box; losing the focus sends
  CBN_SELENDCANCEL even when the list is closed; closing the list sets
  the combo box's own size again (a SetWindowPos that changes nothing,
  so the parent sees only WM_WINDOWPOSCHANGING).
* A child whose frame changes (SWP_FRAMECHANGED), and a child that
  appears in a parent that clips its children, get WM_NCPAINT and
  WM_ERASEBKGND at once (piece 3's window code painted them later). A
  client edge goes around the client area and its scroll bars.

**Fonts for dialogs.** `GetDialogBaseUnits` answers Windows's 8 by 16
rather than the units of OpOS's system font (whose letters average a
little narrower, 7): programs size windows by these units, and with
Windows's they get the sizes they were designed for, which OpOS's text
fits. `EnumFontFamilies(Ex)` (gdi32's `enumfont.rs`) enumerates the faces
gdi32 has, by family and character set (from the OS/2 code page bits),
with the metrics Windows gives them (each face realized at the cell
height of a 32-pixel em; `fontenum.c`).

**Deliberate differences in how the controls look.** Sizes, positions
and every rectangle a program can ask for (GetComboBoxInfo, the format
rectangle, item rectangles, GetScrollBarInfo, the window sizes controls
choose) are Windows's; the drawing is the theme's (light controls with
the accent colour for what is on, chosen or focused):

* Push buttons are rounded rectangles (the theme's button radius) with
  a one-pixel rim; the default button is filled with the accent; the
  focus is a ring inside the button, not a dotted rectangle; pushed
  buttons darken.
* Check boxes are rounded squares and radio buttons circles, filled with
  the accent when checked, with a drawn check mark or dot; an
  indeterminate check box shows a bar. Group boxes are a rounded rim with
  the caption over it.
* Edit controls and combo boxes have a one-pixel frame and, when they
  have the focus, an accent line along their bottom edge (Windows 11's
  look) instead of the classic sunken 3D border; selections are the
  accent (a lighter grey-blue without the focus).
* A combo box's button is a chevron without a button face; a drop-down
  list's field is a light face like a button's and shows the selection
  in the accent while it has the focus.
* List boxes draw their selection in the accent and the caret item with
  an accent rim.
* Scroll bars are thin: a rounded thumb on a light track, chevrons for
  arrows, no 3D buttons.
* Static frames and etched lines use the system colours as Windows does;
  SS_SUNKEN and the etched styles' client edge are drawn flat.
* The dotted focus rectangle that `DrawFocusRect` draws for programs is
  Windows's (every other pixel inverted).

### Menus, dialogs, MessageBox and the clipboard (piece 11, part 2 built)

The same rule as for the controls: everything in user32, in the thread
that owns the window, measured on Windows with C programs that log what
is sent and returned, drawn with the theme. The kernel keeps only what
must be shared between processes: the clipboard.

| Part | Where | Notes |
| --- | --- | --- |
| Menus as data (`CreateMenu`, `CreatePopupMenu`, `AppendMenu`, `InsertMenu(Item)`, `ModifyMenu`, `Get/SetMenuItemInfo`, `GetMenuState`, `GetMenuString`, `CheckMenuItem`, `EnableMenuItem`, `CheckMenuRadioItem`, the default item, `Get/SetMenuInfo`, `DeleteMenu`, `RemoveMenu`, `DestroyMenu`, `LoadMenu(Indirect)`) | `user32/src/menu/mod.rs`: a per-process table (the kernel knows nothing of menus); a handle is `0x0100_0000 | generation << 16 | slot + 1` | Items keep Windows's type and state bits as `GetMenuItemInfo` shows them (a separator's state is MFS_GRAYED, MF_DISABLED alone reads back as it was set, MF_DEFAULT is dropped by AppendMenu); a popup item's id is its submenu's handle; lookups by command search popups depth first before the item's own id; MENU and MENUEX templates (a MENU item's 0x80 is MF_END, not MF_HILITE; a MENUEX popup's help id; the header's is ignored). `GetMenuItemInfo` always writes hSubMenu (NULL unless MIIM_SUBMENU asks), `GetMenuString` of a missing item still empties the buffer. |
| The menu bar | `menu/bar.rs`: part of the non-client area, between the caption and the client area (a top-level window's menu is kept where a child keeps its id: `GWLP_ID` reads it, OpOS's own `GWLP_MENU` index sets it, since `SetWindowLongPtr(GWLP_ID)` on a top-level window fails on Windows too) | Rows 19 pixels high, one line under them, items as wide as their text and 14 more (owner-drawn: the width WM_MEASUREITEM gives, 14 more; its height is ignored), wrapped when an item would end past the bar's width less 7, MF_RIGHTJUSTIFY/MFT_RIGHTJUSTIFY flush right; WM_NCCALCSIZE takes the rows off the client area (DefWindowProc), WM_NCHITTEST answers HTMENU, `AdjustWindowRect(Ex)` and `GetSystemMetrics(SM_CYMENU)` agree with one row. Drawn by DefWindowProc's WM_NCPAINT with the theme (owner-drawn items get WM_DRAWITEM with window coordinates, ODS_INACTIVE when the window is not active); `GetMenuBarInfo`, `GetMenuItemRect`, `MenuItemFromPoint`, `DrawMenuBar`; `SetMenu` and `DrawMenuBar` change the frame with SWP_FRAMECHANGED, which, as on Windows, erases the client area at once. A class's `lpszMenuName` is loaded for a top-level window made without a menu. |
| Open menus (`TrackPopupMenu(Ex)`, `EndMenu`, the bar from the keyboard and the mouse) | `menu/track.rs`: popup windows of class `#32768` (registered by every process like the controls: CS_DBLCLKS, CS_SAVEBITS, CS_DROPSHADOW, 24 extra bytes; WS_POPUP, WS_EX_TOPMOST, WS_EX_TOOLWINDOW, no owner, no activation) and a modal loop with the capture on the owner | The loop takes keys and the mouse itself and dispatches everything else (timers, paints, sent messages), sends WM_ENTERIDLE when the queue is empty, and follows the orders measured on Windows 11: WM_ENTERMENULOOP, WM_INITMENU, WM_INITMENUPOPUP per popup as it opens, WM_MEASUREITEM once per owner-drawn item, WM_DRAWITEM (ODA_SELECT) then WM_MENUSELECT per selection (MF_MOUSESELECT until a key moves it), WM_MENUCHAR for an unknown letter, WM_NEXTMENU past either end of the bar; at the end WM_UNINITMENUPOPUP, WM_CAPTURECHANGED, WM_MENUSELECT (0, 0xFFFF, NULL), WM_EXITMENULOOP, then the command posted (WM_COMMAND, WM_MENUCOMMAND for MNS_NOTIFYBYPOS, WM_SYSCOMMAND for the system menu) or returned (TPM_RETURNCMD). DefWindowProc's SC_KEYMENU (Alt, F10, Alt+letter, Alt+Space) and SC_MOUSEMENU (a press on the bar or the window's icon) open the bar; a window without a bar uses a hidden one-item menu holding the system menu, as Windows does (its WM_INITMENU names it). Popups are laid out as Windows 11's themed ones (items 22 high, separators 9, the text column, the accelerators after a tab) or, with owner-drawn items, columns or MNS_NOCHECK, the older way (text 19 high, owner-drawn items their measured size and 14 wider, columns 4 apart); placed by TPM_*ALIGN, kept on the screen and moved above the point when they do not fit below. Their client area is the whole window (OpOS draws the frame: a light panel with a 1-pixel border, items highlighted with rounded rectangles, check marks, radio dots and the HBMMENU glyphs drawn as shapes); owner-drawn items' rectangles are inside the 3-pixel frame, as on Windows. |
| The system menu (`GetSystemMenu`) | `menu/bar.rs` | Restore, Move, Size, Minimize, Maximize, a separator and "Close Alt+F4" with the HBMMENU_POPUP_* bitmaps and Close as the default, its states set from the window's style and state each time it opens; CS_NOCLOSE leaves Close out; a copy per window when a program asks for it (`GetSystemMenu(h, TRUE)` reverts). Opened by Alt+Space, by a press on the icon and by a right click on the caption (WM_CONTEXTMENU from DefWindowProc); a double click on the icon closes the window. |
| Accelerators (`LoadAccelerators`, `CreateAcceleratorTable`, `CopyAcceleratorTable`, `DestroyAcceleratorTable`, `TranslateAccelerator`) | `menu/accel.rs`: tables per process like menus | A resource's table is made once (loading it again by any spelling of its name gives the same handle); only the defined flags are kept (0xFF reads back as 0x7F). `TranslateAccelerator` matches key entries on WM_KEYDOWN/WM_SYSKEYDOWN with shift, control and alt exactly as the entry says and character entries on WM_CHAR/WM_SYSCHAR (alt as the entry says, control ignored), alt read from the key state, not lParam; a command on the window's bar sends WM_INITMENU and WM_INITMENUPOPUP for the bar's popup holding it (WM_UNINITMENUPOPUP after), a system menu command WM_SYSCOMMAND with lParam 0x10000, others WM_COMMAND with HIWORD 1; a grayed or disabled item, a disabled window or a captured mouse leave the command out but the key is still translated. |
| Dialogs (`DialogBox(Param)`, `CreateDialog(Param)`, the `Indirect` forms, `EndDialog`, `DefDlgProc`) | `user32/src/dialog.rs`: the `#32770` system class (registered at attach; 30 extra bytes, all the program's: DWLP_MSGRESULT, DWLP_DLGPROC, DWLP_USER); the dialog manager's own state (font, base units, default id, saved focus, EndDialog's result, the owner it disabled) is a user32 table by handle, dropped with the window | DLGTEMPLATE and DLGTEMPLATEEX from resources or memory (menu, class, title, DS_SETFONT and DS_SHELLFONT, 0x7FFF for the message font, ordinal classes 0x80-0x85, ordinal titles, creation data). Creation in Windows's order: the window hidden, DWLP_DLGPROC set after CreateWindowEx, WM_SETFONT to the dialog and each item, WM_INITDIALOG (wParam the first tab stop), the focus, WM_CHANGEUISTATE (UIS_INITIALIZE), then shown; DS_3DLOOK always, WS_EX_CONTROLPARENT for top-level and DS_CONTROL dialogs, WS_BORDER items get WS_EX_CLIENTEDGE. Dialog units from the template's font measured through gdi32 (the average width of the 52 letters, the height) and MulDiv for all geometry, so `MapDialogRect` and every item's rectangle are Windows's; a face gdi32 does not know gives the system font's 8x16. DefDlgProc: DWLP_MSGRESULT, the procedure's own value for the messages that return one, WM_CLOSE as IDCANCEL, focus saved and restored, DM_GETDEFID/DM_SETDEFID/DM_REPOSITION, WM_NEXTDLGCTL. The modal loop shows the dialog when the queue first empties, sends WM_ENTERIDLE (MSGF_DIALOGBOX) unless DS_NOIDLEMSG, passes keys through IsDialogMessage, and ends on EndDialog (or WM_QUIT, which it posts again). |
| The dialog manager's keyboard (`IsDialogMessage`, `GetNextDlgTabItem`, `GetNextDlgGroupItem`, `Get/SetDlgItemText`, `Get/SetDlgItemInt`, `CheckDlgButton`, `IsDlgButtonChecked`, `CheckRadioButton`, `SendDlgItemMessage`) | `dialog.rs` | Tab and Shift+Tab, the arrows within a group, Return (the default button, or the focused push button), Escape (IDCANCEL) and mnemonics (Alt or alone, a static's or group box's going to the next tab stop; hidden controls answer, disabled ones do not), by the controls' WM_GETDLGCODE answers; the default button's look follows the focus with Windows's WM_GETDLGCODE and BM_SETSTYLE sequence. Nested DS_CONTROL dialogs join the outer one's tab order, groups and mnemonics (how piece 12's file dialog templates will plug in). The UI state (WM_CHANGEUISTATE, WM_UPDATEUISTATE, WM_QUERYUISTATE) for every window, from DefWindowProc. |
| `MessageBox(Ex)`, `MessageBoxIndirect` | `user32/src/msgbox.rs` | An in-memory DLGTEMPLATE with Windows's controls (the buttons, the icon static id 20, the text static id 0xFFFF), button sets, ids and return values (MB_OK's button is IDCANCEL answering IDOK; Escape and the close button only with a Cancel button), MB_DEFBUTTONn, MB_HELP (WM_HELP), MB_TASKMODAL; run by `DialogBoxIndirectParamW` with a procedure that lays it out in pixels from the text (DrawText) with Windows 11's margins; the system menu's Close grayed when there is no Cancel. The icons are drawn by OpOS. |
| The clipboard (`OpenClipboard`, `EmptyClipboard`, `SetClipboardData`, `GetClipboardData`, `EnumClipboardFormats`, `RegisterClipboardFormat`, the listeners and the viewer chain) | the kernel's window manager keeps it (`kernel/src/gui/clipboard.rs`, one per desktop, under the window manager's lock, service `NtUserClipboard`); `user32/src/clipboard.rs` converts and sends | The kernel keeps the opener (thread and window), the owner, the formats in order with their data copied into kernel memory (delayed and synthesized formats name no data), the sequence number and whether the open session changed anything, and at most 20,000 formats and 256 MiB of data (more is ERROR_NOT_ENOUGH_MEMORY). Only the thread that has it open renders a delayed format (WM_RENDERFORMAT's answer keeps the sequence number); a thread that ends while rendering ends its rendering. CloseClipboard of a changed session adds CF_LOCALE (from the closing thread's input language) and then whichever of CF_TEXT, CF_OEMTEXT and CF_UNICODETEXT are missing, as synthesized formats, and posts WM_CLIPBOARDUPDATE; whatever must be *sent* (WM_DESTROYCLIPBOARD, WM_RENDERFORMAT, WM_RENDERALLFORMATS when the owner is destroyed, WM_DRAWCLIPBOARD, WM_CHANGECBCHAIN) is sent by user32, the kernel telling it to whom. user32 converts text by CF_LOCALE's code pages, gives a program its own handle back only while one of its windows owns the clipboard (else a fixed copy), and frees the handles it gave when their item leaves the clipboard. kernel32's moveable memory (`win/kernel32/src/global.rs`): a moveable handle points into a handle table and ends in 8, the pointer it locks to is 16-aligned, flags and lock counts as `GlobalFlags` shows them on Windows. The edit control's WM_CUT, WM_COPY and WM_PASTE use CF_TEXT or CF_UNICODETEXT by the control's kind, with EN_UPDATE and EN_CHANGE as for typing. |

**How the behaviour was found.** C programs run on Windows and in OpOS
and are compared byte for byte: `menudata` (every data call, item
masks, templates, the bar's geometry with owner-drawn items as they
wrap), `menutrack` (TrackPopupMenu and the bar driven by keys posted
before the menu starts, every message in order, the commands and return
values; on Windows it runs only when the host's keyboard and mouse have
been idle, holding the foreground, and otherwise says NOT COMPARED),
`accel`, `dlgcreate` (templates, units, creation order), `dlgkeys` (the dialog manager's keys, nested dialogs), `dlgmodal` (the modal loop, EndDialog, WM_QUIT), `msgbox` (every button set, its controls and answers), `globalmem`, `clipbrd` (two processes) and
`ctlclip`. What they found is at the top of each file.

### Input (pieces 2, 5 and 9 built)

Drivers put events into the kernel's raw input queue
(`kernel/src/gui/input.rs`), each with a TSC time stamp: keys as set 1
scan codes with make and break and their E0/E1 prefixes (USB HID usages
are translated to the same codes, as Windows does), relative pointer
motion (PS/2 and USB mice), absolute positions (the USB tablet, scaled
to 0-65535), button transitions and the wheel (120 per notch, positive
away from the user). The event's `device` says where it came from (PS/2
or USB). An event is 32 bytes
(`opos_winabi::gui::InputEvent`); its flag and button values are those of
Windows's raw input.

* **The queue** is a ring of 1,024 events. Drivers push into it from
  their interrupt handlers under a spinlock, never allocating or
  waiting. Each reader keeps its own position (a sequence number), so
  readers do not take events from each other; a reader that falls a whole
  ring behind loses the oldest events and sees the gap in the sequence
  numbers.
* **PS/2** (`kernel/src/drivers/ps2.rs`): both ports of the i8042, the
  keyboard (IRQ 1) and the mouse on the auxiliary port (IRQ 12). The
  mouse is reset and switched into the IntelliMouse mode (sample rates
  200, 100, 80 make a wheel mouse answer device ID 3 and send four-byte
  packets). Both IRQs drain the controller's one output buffer, whose
  status says which device each byte came from. A mouse packet becomes
  one event (motion, button transitions, wheel); a packet whose bytes
  are more than 50 ms apart is dropped, and the driver waits for a byte
  with bit 3 set to find the start of the next one. A four-byte packet
  whose wheel byte is not a count from -8 to 7 shows a lost byte: the
  driver then reports nothing until a whole packet lines up with the
  first byte (bit 3 set) of the next, so a lost byte costs a packet or
  two, never phantom buttons. Keys also feed the
  kernel shell's input stream (US layout), except while a compositor
  owns the display: then they reach only the raw input queue, and the
  shell gets them back with the screen.
* **USB** (piece 9; see [USB](#usb-phase-5-piece-9)): keyboards, mice and
  tablets push their events from the xHCI interrupt handler, as the PS/2
  driver does from its IRQs.
* **The raw input thread** (`kernel/src/gui/router.rs`, piece 5), like
  Windows's RIT: a kernel thread started at boot, the one reader of the
  queue that routes. It takes the drivers' events and those programs make
  with `SendInput` in the order they were queued, and keeps the cursor,
  the asynchronous key state and mouse tracking in the window manager's
  table, under its lock, so that routing sees windows, capture and focus
  as one consistent picture.
  * **Keys**: set 1 scan codes become virtual keys of the US layout
    (`opos_winabi::kbd`, the same tables user32 uses), update the
    asynchronous key state and go to the foreground thread: to its focus
    window as WM_KEYDOWN/WM_KEYUP, as WM_SYSKEYDOWN/WM_SYSKEYUP while Alt
    is held without Ctrl and for F10, and to its active window as WM_SYS*
    messages when it has no focus window. lParam carries the repeat
    count, scan code, extended bit, context bit, previous state and
    transition as on Windows; a key going down again while its key-down
    message still waits at the end of the queue adds to that message's
    repeat count instead, as Windows does.
  * **The pointer** moves one pixel per count for relative devices
    (Windows's default speed without "enhance pointer precision"; no
    acceleration curve), absolute positions scale to the screen as
    Windows scales them (`v * size >> 16`), and the hot spot stays on the
    screen. A move, each button transition and each wheel turn become a
    mouse message, posted in its client form to the thread of the window
    that captured the mouse, else of the window under the cursor (the
    highest visible top-level window that contains it, then down through
    its visible, enabled children). A move replaces a move still waiting
    in the same queue for the same window, as on Windows.
  * **Tracking** (`TrackMouseEvent`): a window that asked gets
    WM_MOUSELEAVE or WM_NCMOUSELEAVE when the cursor leaves it, and
    WM_MOUSEHOVER when it rests on it for the hover time. When the
    cursor goes to another window of the same thread, the leave rides on
    the move posted to that window and is posted when the thread takes
    the move, so that it comes after it, as on Windows (which posts it as
    it reads the move).
  * **The cursor** is published as `CursorInfo` (88 bytes: a serial, the
    position, buttons, the shape, the time stamp of the event that moved
    it and the time it was routed, sums of motion and wheel turns, and
    counts of events and keys). The compositor waits for its serial to
    move with `OpReadCursor` (only the display's owner may) and draws the
    cursor there at once, without waiting for the next frame tick
    (`gui_input_latency`); its cursor layer stays in the same scene as
    the windows and is raised again after they are restacked. The
    compositor no longer reads the raw queue (`OpReadInput` is gone).
* **user32 finishes a mouse message when its thread takes it**, because
  the kernel never calls into user mode (`win/user32/src/input.rs`), in
  the order measured on Windows 11 (`inhit`, `insend`): WM_NCHITTEST
  (none for a captured mouse; HTTRANSPARENT passes the message to the window below, a disabled
  window gets none), for a button going down WM_PARENTNOTIFY up the
  parents and WM_MOUSEACTIVATE (which may activate the top-level window
  and may eat the message), WM_SETCURSOR, then the client message in
  client coordinates or the WM_NC* message with the hit test; a second
  click within the double-click time and rectangle becomes a
  WM_*BUTTONDBLCLK (for the client area only with CS_DBLCLKS).
  DefWindowProc's hit test follows Windows's frame metrics, including
  the islands of fixed-frame windows' borders that answer HTCLIENT and
  the size box. `WindowFromPoint` and the `ChildWindowFromPoint` family,
  `SetCapture`/`ReleaseCapture` (WM_CAPTURECHANGED), `GetCursorPos`,
  `SetCursorPos`, `GetLastInputInfo` and `SystemParametersInfo`'s input
  values are system calls or answered in user32.
* **Keys in user32** (`win/user32/src/keyboard.rs`): taking a key message
  updates the thread's key state in the kernel (`GetKeyState`,
  `GetKeyboardState`; `GetAsyncKeyState` reads the raw input thread's);
  `TranslateMessage` makes WM_CHAR and WM_SYSCHAR with the US layout's
  characters as Windows makes them (`ToUnicode`, `ToAscii`,
  `MapVirtualKey`, `VkKeyScan`, `GetKeyNameText`).
  DefWindowProc's keys follow Windows's rules: Alt+F4 sends SC_CLOSE only
  for real input (a sent or posted WM_SYSKEYDOWN does not close), Alt or
  F10 pressed and released alone sends SC_KEYMENU (which opens the menu
  bar, piece 11), and WM_SYSCHAR sends SC_KEYMENU with the character (for
  a space, to the top-level window: its system menu).
* **`SendInput`**, `keybd_event` and `mouse_event` copy their records into
  the raw queue as injected events, so they take the same path as a
  device: the raw input thread routes them in order with the drivers'
  events.
* **Moving and sizing** (`win/user32/src/movesize.rs`): DefWindowProc
  turns WM_NCLBUTTONDOWN on the caption or a sizing border into
  WM_SYSCOMMAND SC_MOVE or SC_SIZE, whose default handling runs a loop of
  its own with the mouse captured: WM_ENTERSIZEMOVE, WM_MOVING or
  WM_SIZING with the proposed rectangle at each motion (sizes held to the
  window's WM_GETMINMAXINFO track limits), the window moved with its
  contents ("show window contents while dragging"), Esc putting it back,
  WM_EXITSIZEMOVE when the button goes up. Caption buttons are tracked
  until the button goes up over them.
* **Not built**: an acceleration curve, other keyboard layouts and dead keys,
  hooks (`SetWindowsHookEx`), `AttachThreadInput`, cursor shapes other than
  the arrow and programs' own cursors (`SetCursor` records the shape; the
  compositor draws the arrow, or nothing for no cursor), DefWindowProc's own
  tracking of the mouse leaving the frame (Windows posts WM_NCMOUSELEAVE after
  a click on the caption), a synthetic WM_MOUSEMOVE when windows move under a
  still cursor, outline dragging, and the system menu. (Minimizing and
  maximizing came with piece 7.)

### Testing the desktop headless

* **QMP.** The harness talks to QEMU's machine interface (JSON over TCP on
  localhost) rather than the text monitor: each command's reply says
  when it has finished, so a screendump is complete when its reply
  arrives. Input is injected with `input-send-event` (keys, relative and
  absolute moves, buttons, wheel). A spec with `dev:<id>` goes to a USB
  device: QEMU's USB keyboard and tablet are bound to the VGA (their
  `display` property; the VGA is added with an id for that), so events
  sent naming that display reach them and events sent without reach the
  PS/2 devices; a USB mouse cannot be bound, so before each pointer step
  the harness makes the mouse it means QEMU's current one (`mouse_set`)
  and checks that with `query-mice`. `plug:<id>` and `unplug:<id>` are
  `device_add` and `device_del`. The guest asks for each step with an
  `OPOS-INJECT <spec>` line on the serial port, and the harness turns
  the spec into the QMP command (`xtask/src/qemu.rs`, `input_events`):
  the kernel's input self-test and the compositor's cursor scenes say
  when they are ready, so nothing depends on timing, and the order of the
  steps is certain even across the keyboard and the mouse (the i8042
  delivers keyboard bytes first when both have some waiting).
* **Screenshots.** `screendump` writes a PPM file of what the guest shows.
  The harness compares it with a reference image in
  `desktop/tests/golden/` (PNG, read and written by the harness's own
  code, standard library only). The software compositor is exact integer
  arithmetic, so the comparison is exact; on a mismatch the harness writes
  the actual image and a difference image to `build/gui/`.
  `OPOS_GUI_BLESS=1` writes new references, which are reviewed by eye
  before they are committed: they guard against regressions, while the
  host tests check the arithmetic against independent computations.
* **Damage against a full redraw.** The scene reached by damage-limited
  updates (`damage`: ten changes of every kind a layer has) is followed
  by the same final state drawn whole (`damage-full`), and the two
  screenshots must be identical: stale pixels anywhere on the real
  framebuffer fail the test. The compositor also compares the two frames
  in memory, and the host tests do the same for random edits.
* **Frame times.** The compositor measures each frame: compose time,
  present time, how late after its tick the frame started, ticks missed.
  Animations are scripted per frame number (not per time), so their last
  frame is deterministic and can be compared with a reference image too.
  The figures are OPOS-METRIC lines (they never fail the suite); the
  60 fps exit criterion is read from them on a quiet host, like the other
  performance targets.
* **Masks** (piece 14). Some windows show what changes from run to run:
  Task Manager's graphs and its list's numbers, Settings' up time and
  version. The compositor names those screen rectangles in the shot line
  (`mask=x0,y0,x1,y1,...`, from the programs' own layout files, which it
  includes with `#[path]`), and the harness paints them one grey before
  it compares the screenshot or writes the reference, so the rest of the
  window is still compared exactly. The File Manager's dates (piece 13)
  are masked the same way, and so is all of a window over them but its
  client area's inside: glass captions blur what is under them.
* **The disk afterwards** (piece 13). After the File Manager's scene
  OpOS shuts down (`reboot`, which writes its volumes out) and the
  harness reads the test disk's OpFS volume (fsck first): the folders the
  scene made, renamed and deleted and the files it copied and moved must
  be there, or gone, with the right contents.
* **Both display back ends** (piece 15). The screenshot scenes run twice:
  on QEMU's standard VGA (the firmware's framebuffer) and on
  `virtio-gpu-pci` alone (OpOS's virtio-gpu driver, with the USB devices
  bound to it), against the same reference images. On virtio-gpu the
  compositor puts the pointer on the hardware cursor plane, and QEMU's
  `screendump` leaves the hardware cursor out (its displays draw it
  themselves), so those screenshots differ from the reference by exactly
  the cursor. The compositor's shot lines then carry the plane as the
  kernel last told the device (`plane=x,y,hot x,hot y,image hash`, from
  `OpQueryDisplay(PLANE)`); the harness checks that the image is the
  compositor's arrow (the hash of `opos_gfx::cursor::arrow()`) and draws
  that arrow there with the compositor's own blending (`opos-gfx` is a
  dependency of the harness), and the result must equal the reference
  pixel for pixel. The cursor scenes must have a plane on virtio-gpu and
  none on the VGA. What screenshots cannot show is checked by the kernel's
  self-tests: QEMU's screendump reads the resource a scan-out shows, so it
  sees transfers whether or not they were flushed; the self-tests count
  one transfer and one flush per rectangle. The kernel's self-tests run
  with a second virtio-gpu next to the VGA (the screen stays on the VGA)
  and drive its command paths, its error responses and the objects the
  display is made of (`kernel/src/tests/virtio_gpu.rs`).
* **user32 and gdi32 against Windows** (windows and messages since
  piece 3; painting, activation and gdi32 since piece 4). Small C
  programs in `win/tests/c` (`wnd*.c`, `msg*.c`, `gdi*.c`) create
  windows, send and post messages (also between threads and processes),
  show, move and activate windows, paint them, draw into DIB sections
  and print what they see: the order of messages and their parameters,
  return values, error codes, and pixels read back (as characters or hex
  values per pixel, or a checksum). They run on the Windows host and in
  OpOS and must print the same bytes, like the Phase 4 programs. Nothing
  they print depends on the host's screen size, theme, fonts or monitors
  (sizes that follow the screen are printed relative to it); frame sizes
  are printed as they are, which holds at 96 DPI (100 % scaling), the
  host's setting and OpOS's only one. Window pixels are sampled inside
  client areas, which hold only what the program drew (frames are
  OpOS's own look; their sizes and metrics are compared). The foreground window is printed only as "ours or
  not": Windows hands it to other programs' windows at its own pace, and
  steps that would depend on when it does are arranged so they do not
  (see `wndshow.c`). `win/tests/c/helpers/wndlog.h` leaves out the
  messages that depend on the host (IME windows, accessibility, DWM) and
  keyboard and mouse messages unless the test sets `wl_input` (the input
  tests do, and also print what DefWindowProc returned for WM_NCHITTEST,
  WM_SETCURSOR and WM_MOUSEACTIVATE). Windows's foreground lock can keep
  or take the foreground from a test while someone uses the host;
  `wndshow` then writes an `OPOS-CTEST-NOT-COMPARED: why` line to its
  standard error and the harness reports that build as not compared.
  The input tests (`win/tests/c/in*.c`) do the same when the host is not
  idle, when its keyboard layout is not US, or when it drags windows as
  outlines; they send themselves input with `SendInput` into topmost
  windows and check the foreground at each step
  (`win/tests/c/helpers/insend.h`).
* **A Windows program's windows on the screen.** The GUI test's last
  scene runs `desktop/tests/programs/winpaint.c` (built with the first C
  toolchain found and put on an OpFS disk the guest mounts): the
  compositor starts it, waits for a named event it sets when its windows
  are drawn, takes the screenshot, then lets it animate (a window moving,
  a progress bar filling) while it measures composing
  (OPOS-METRIC `gui_windows`). The input scene then runs
  `desktop/tests/programs/wininput.c`, and the harness drives it over QMP
  with the PS/2 mouse and keyboard: a drag by the caption, a size by the
  bottom-right corner, a click, typing "Hello1" with Shift and Alt+F4;
  the compositor checks the window's rectangle after each step and
  measures how long a drag's move takes to reach the screen
  (`gui_drag_latency`), and the harness checks the program's log of the
  messages it got. Before the keys, the compositor waits until the
  click's repaint shows on its frame (a busy host can take longer than
  the quiet spell it waits for after other steps); the program and the
  compositor write each line of output in one write, so the harness
  never reads two lines cut into each other on the shared console. The
  `text` scene runs
  `desktop/tests/programs/wintext.c`, a window of text at several sizes
  and weights, italic, underlined, in Op Mono, in mapped Windows fonts,
  opaque and transparent, and laid out by DrawText; before it draws, the
  program times rasterization and TextOut into a memory DC
  (OPOS-METRIC `text_glyphs`, `text_textout`).
* **The standard controls** (piece 11). The `controls` scene runs
  `desktop/tests/programs/winctl.c`, a dialog-like window of user32's
  controls in their main states (push buttons default, normal, pushed
  and disabled; check boxes, a three-state one and radio buttons; group
  boxes; static text, frames and an etched line; edit controls with
  text, a focused selection and its steady caret, a password, read-only,
  disabled and several lines with a scroll bar; list boxes with a
  selection, an extended selection, owner-drawn items and disabled;
  simple, drop-down, drop-down list and disabled combo boxes; scroll
  bars), and `controls-dropped` the same after the program gave a
  drop-down list combo box the focus and dropped its list (a window of
  its own, a child of the desktop, over the others). The program sets a
  named event when it has drawn each, drops the list when the compositor
  sets another and closes at a third.
* **Menus, dialogs and message boxes** (piece 11, part 2). Six scenes
  run `desktop/tests/programs/windlg.c` (with a resource script): its
  window gets its menu bar from its class, and a thread timer, which runs
  inside the menu, dialog and message box loops, says when each state is
  drawn and closes it when the compositor says so: `menus` (Alt+F, down
  to Recent, right: the File menu with the Recent submenu open from it,
  a grayed item, a check mark, accelerators), `menus-system` (Alt+Space),
  `dialog` (a DIALOGEX template with the focus in its first edit
  control), and three message boxes, `msgbox-info` (OK), `msgbox-question`
  (Yes, No, Cancel with the warning icon) and `msgbox-error` (Retry,
  Cancel).
* **The theme** (piece 7). The last scenes run
  `desktop/tests/programs/wintheme.c`, two overlapping windows over a
  busy wallpaper (diagonal bands and rings, an image layer of the
  compositor's), and drive them through the PS/2 mouse: `theme` (one
  active window, one inactive, their shadows and blurred captions),
  `theme-hover` (the cursor on the close button), `theme-pressed` (the
  left button held on the maximize button) and `theme-maximized` (after
  the release). Then the compositor clicks restore and minimize, sets an
  event on which the program restores its window, and clicks close,
  timing each animation frame by frame (OPOS-METRIC `gui_anim`: frames,
  missed ticks, compose time), and the harness checks the program's log
  (WM_SYSCOMMAND and WM_SIZE in order) and its exit code. Last, a glass
  panel of 560x360 moves over the wallpaper for 120 frames
  (OPOS-METRIC `gui_blur`). The compositor reads each button's place from
  the frame geometry it draws, so the clicks land where a user's would.
* **The desktop shell** (piece 8). The last scenes
  (`desktop/compositor/src/shellscene.rs`) start `opshell` and drive it
  with the PS/2 keyboard and mouse, with a fifth program,
  `desktop/tests/programs/winsnap.c`, registered under the shell's
  programs key and pinned (the harness types `reg set` lines in the
  kernel shell first): `shell` (wallpaper and dock), the Win key opening
  the launcher and Esc closing it (both timed), `shell-launcher` ("snap"
  typed; the scene waits for the launcher's title to say so),
  `shell-launched` (Enter started the program), its caption dragged to
  the left edge (`shell-snap-preview` with the button held, then
  `shell-snap-left`) and to the top-right corner (`shell-snap-corner`),
  then Win+arrows through every zone (`shell-key-down`, `shell-key-left`,
  `shell-key-right`, `shell-key-up` maximized into the work area), each
  window rectangle and preview checked against `opos_winabi::snap`; a
  toast raised by `opshell notify` (`shell-toast`, `shell-toast-gone`,
  both animations timed), the window minimized into its dock icon
  (`shell-minimized`) and restored by a click on it (`shell-restored`),
  both timed; last Alt+F4 and `opshell exit`, which must end the shell
  with exit code 0 and leave no window. Before each screenshot the scene
  waits until the program has painted its window at its new size (it
  puts the size it painted in its caption after GdiFlush): gdi32 reports
  what was drawn only when painting ends, so a quiet scene alone is not
  enough. The harness checks the program's log: each WM_SYSCOMMAND in
  order (two SC_MOVE drags, nine SC_SNAP keys, SC_MINIMIZE, SC_RESTORE,
  SC_CLOSE) and that it closed. Snapping's geometry and the keys' state
  machine have host tests (`opos-winabi`); `win/tests/c/wndtopmost.c`
  compares the z-order's topmost band and RegisterHotKey's errors with
  Windows.
* **The Terminal and opsh** (piece 12). The scene after the shell's
  (`desktop/compositor/src/termscene.rs`) starts `opshell` again, opens
  the launcher, types "terminal" and Enter: `terminal-start` is the
  Terminal's window with opsh's greeting and prompt. Commands are then
  typed into it (QMP key events, at most 16 at a time: QEMU's PS/2
  keyboard keeps only so many scan codes waiting): a directory made on
  the test disk, a file written by a redirection, piped through a seventh
  program (`desktop/tests/programs/termtest.c`, put on the disk as
  `termtest.exe` whatever toolchain built it, so the typed name is the
  same) into another file, `type` and `dir` (`terminal-files`; the scene
  reads the file itself and checks its text); since Phase 6 piece 10c a
  drag over "title pasted" (`terminal-select`), Enter to copy it,
  `notepad` typed in, Ctrl+V and Ctrl+S there, the file saved and read
  back by the scene, the text pasted into the Terminal and run, a line
  marked with the keyboard (`terminal-mark`), copied with Ctrl+C and
  pasted with the right button, and a double-clicked word copied with
  Ctrl+Shift+C (each step waits for the caption: "Select - ", "Mark - "
  or the title the pasted command set); `cls` and termtest drawing
  colours, VT renditions, a box placed with cursor moves and text moved by
  ScrollConsoleScreenBuffer (`terminal-colors`); 300 lines scrolled
  through the window (`terminal-scrolled`, OPOS-METRIC `terminal_scroll`);
  `exit` ends opsh and the Terminal closes. Each step's commands are
  typed at once and end with `title NAME`: opsh writes its prompt and
  then sets the console's title, the Terminal puts the title in its
  caption once it has painted what goes with it, and the scene waits for
  that caption. The Terminal logs OPOS-METRIC `terminal_redraw` when it
  ends (each redraw's time from snapshot to painted, those that scrolled
  the picture apart).
* **Text against Windows** (piece 6). `textmetrics.c`, `textout.c` and
  `drawtext.c` load OpOS's own font files privately on both systems
  (`AddFontResourceEx` with FR_PRIVATE; the harness puts the files next
  to the programs), so both draw with the same fonts, and print what
  does not depend on how the glyphs are shaped: metrics, widths and ABC
  widths, the face chosen for each name, weight and size, return values,
  where text goes for each alignment and option, which rows the
  underline, strikeout and opaque rectangles fill, clipping, the current
  position, and DrawText's lines (each line's rectangle of ink, its
  breaks, ellipses, the modified string). The glyphs' own pixels are not
  compared (Windows's rasterizer and hinting differ); the `text` scene
  shows them.
* **Ordinary GUI programs** (piece 15). Three programs in
  `desktop/tests/apps` are written the way any Win32 program is, with
  nothing of OpOS or of the tests in them: Orbits (`orbits.c`, a GDI
  animation on a 16 ms timer, each frame drawn whole into a DIB section
  and copied to the window: fills, pixels, lines, ellipses, a polygon
  with a hatched brush, a polyline, masked and stretched blits, text),
  Swatches (`swatches.c`, a window with a menu, accelerators, a status
  line, an About box from the resource script and a question when it
  closes with changes) and Order (`order.c`, a dialog from a template
  with edit, radio, list box, combo box and check box controls,
  mnemonics, and a message box when what was entered is wrong). Each has
  its own icon (`tools/gen_app_icons.py`). They say what they do on
  their standard output when they have one ("swatches: added Teal (7
  swatches)"). They are tested twice:
  - in the C comparisons (`win/tests/c/app*.c`): a driver program, built
    with each toolchain, starts the program built with the same one,
    reads its output from a pipe and works it from outside with
    messages (`win/tests/c/helpers/appdrive.h`: WM_COMMAND for menu
    commands and buttons, WM_SETTEXT, list and combo box messages,
    message boxes answered by their buttons' ids), waiting for each
    action's line before the next, and prints what it can read back:
    the lines, window and control texts, menu states, the saved file,
    and Orbits' frames saved as BMP files, as hashes of bands of rows.
    Every pixel must match (since Phase 6 piece 10a also Orbits'
    ellipses, drawn as Windows draws them). Text is left out (OpOS draws
    its own fonts).
  - in the GUI test (the real programs' scene, `realscene.rs`): the
    harness builds Orbits with MSVC `/MT`, Swatches with MinGW UCRT and
    Order with MSVC `/MD`, registers the first two for the launcher, and
    the scene starts them as a person would (the launcher, and opsh's
    `/c`), drives them by keys and the mouse, and compares six
    screenshots with reference images; the harness checks their lines.
* **Frame-time tests** (piece 15, Phase 5's exit). Each is an
  OPOS-METRIC `frame_time` line from the compositor (`Timing` in
  `themescene.rs`): `frames` composed, `missed` ticks of the frame clock
  between the first and the last (a frame that took two ticks misses
  one), `fps` = frames over the ticks they spanned times 60,
  `compose_us_avg`, `_p99` and `_max`; where the test is about a
  program's picture or a window's place, `updates` (frames that showed a
  new picture from the program, counted where the compositor copies a
  window's damage in or maps its new surface) and `update_fps`. The
  timed animations of the theme and the shell (`open`, `close`,
  `minimize`, `restore`, `dock`, `toast-in`, `toast-out`,
  `launcher-open`, `launcher-close`, `minimize-dock`, `restore-dock`)
  report the frames of the animation. The real programs' scene adds a
  GDI animation shown by the compositor (`gdi-animation`, four seconds
  of Orbits), a drag (`drag`: 60 moves of the caption, 16 ms apart) and
  a size (`resize`: 60 moves of the bottom-right corner) of Swatches,
  opening, minimizing, restoring and closing real programs, and 40
  wheel notches in Notepad (`scroll`). Input that must come at a pace
  is asked for with `OPOS-INJECT-PACED count gap_ms spec`: the harness
  sends `count` injections `gap_ms` apart from when the line arrives,
  without waiting for the guest between them. Orbits measures itself
  as well (how often its timer came, how long drawing a frame and
  copying it to the window took) and logs it; the harness reports it as
  `gdi_program`. Like every figure they never fail the suite; the 60 fps
  criterion is read from them (STATUS's measurements say which reach
  60 fps; its last run, how the slow spots were measured: three builds
  alternated A B C C B A under one host load).

### Fonts and text (piece 6 built)

```
 program: CreateFont (a LOGFONT) ──► TextOut / ExtTextOut / DrawText
            ▼
 gdi32: realize: LOGFONT ──► face (name, substitutes, weight, italic)
            at a size, with Windows's metrics ──► advances, alignment
            ▼
 glyph cache (per process) ──miss──► opos-font: TrueType reader ──►
            grid fitting ──► exact-area rasterizer ──► coverage
            ▼
 coverage blended in the text colour into the DC's pixels (clipped)
```

OpOS draws text with fonts of its own and code of its own; no Microsoft
font and no other third-party font or code is used.

* **Op Sans** (regular and bold) and **Op Mono** (`desktop/fonts`, about
  18 KB each): 231 glyphs for 220 characters, ASCII, Latin-1 and the
  rest of Windows-1252 (curly quotes, dashes, the ellipsis, €, ™, Œ, Š,
  Ž, ...). Their glyphs are designed for this project in
  `desktop/fontgen/src/glyphs.rs`: each glyph is strokes (stems, bars,
  slanted strokes, elliptical arcs) on a skeleton with the font's stroke
  weights; regular and bold share their skeletons, Op Mono fits the same
  designs into one advance width with slab serifs on the narrow letters,
  and accented letters are composites of their base and an accent. The
  generator turns the strokes into quadratic contours and writes standard
  TrueType files (head, hhea, maxp, OS/2, hmtx, cmap, loca, glyf, name,
  post, gasp); the files are committed, and a host test checks that the
  generator still writes the same bytes. Strokes overlap; the non-zero
  fill makes the overlaps ink. The kernel console keeps its 5x8 bitmap
  font.
* **opos-font** (`desktop/font`, no_std, tested on the host), written
  from the OpenType specification:
  * `ttf.rs` reads the tables (cmap formats 0, 4, 6 and 12, simple and
    composite glyphs). Every read is bounds-checked: a damaged or hostile
    file (fonts come from programs too) gives an error or an empty glyph,
    never a panic. CFF outlines and collections are refused.
  * `raster.rs` computes the exact area of each pixel that an outline
    covers (curves flattened to lines first), not samples: each pixel row
    is cut into bands where no edges cross, the non-zero winding picks
    the edges that bound the filled region, and each edge's piece adds a
    closed-form integral to the columns it crosses. Overlapping contours
    fill as their union with exact edges at the joins. The host tests
    compare it with areas computed independently (polygons clipped to
    each pixel) for random polygons, rectangles, holes, overlaps and
    self-crossing contours.
  * `hint.rs` fits outlines to the pixel grid with what it measures in
    the outlines, with no bytecode: the font's zones (baseline, x-height,
    cap height, ascender, descender and their overshoots) go to whole
    pixels, stems get a whole number of pixels with their edges on pixel
    boundaries, and the rest follows by interpolation. Advances are not
    changed.
  * `glyph.rs`: a face at a size, with synthetic bold (the outline's
    union with itself one pixel to the right) and italic (a shear) and
    bi-level rendering.
* **Font mapping** (`win/gdi32/src/font.rs`). gdi32 knows OpOS's three
  fonts (built into the DLL) and the fonts programs add
  (`AddFontResource`, `AddFontResourceEx`, `AddFontMemResourceEx`, all for
  the calling process only; removed again with the Remove calls). A
  LOGFONT names a face; names of Windows fonts map to Op Sans (Segoe UI,
  Tahoma, MS Shell Dlg, MS Sans Serif, Arial, Verdana, Times New Roman,
  ...) or Op Mono (Courier New, Consolas, Lucida Console, Cascadia,
  Fixedsys, ...), as Windows's `FontSubstitutes` key does; an unknown name
  or none goes by the pitch and family asked for. Within a family the face
  is the closest one no more than 88 heavier than the weight asked for,
  else the lightest; a face of weight 500 or less that is more than 150
  lighter than asked for is emboldened (weight 551 to 611 on Op Sans: the
  regular face, emboldened; 612 and over: the bold one). Italic without an
  italic face is a shear of 0.338.
* **Metrics** follow what Windows reports for the same font files, loaded
  privately on Windows and measured: sizes are 16.16 fixed-point scales
  (the character height over the em for negative heights, the cell over
  winAscent + winDescent for positive ones, |lfWidth| over the average
  width), every metric is its font-unit value scaled and rounded, and
  outlines are drawn at the whole number of pixels per em. ABC widths come
  from the outline's control box at that size; synthetic bold adds a pixel
  to each advance. `GetTextMetrics`, `GetTextExtentPoint32`,
  `GetTextExtentExPoint`, `GetCharWidth32`, `GetCharABCWidths`,
  `GetGlyphIndices`, `GetTextFace` and `GetFontData` answer as Windows
  does, in their W, A and glyph-index forms.
* **Drawing** (`win/gdi32/src/text.rs`). `ExtTextOut` places the text by
  the DC's alignment (left, right, centre; top, baseline, bottom; the
  current position), adds the character extra and `SetTextJustification`'s
  extra to the break characters, takes caller advances (and vertical ones
  with ETO_PDY), fills the opaque rectangle and the text's cell, clips to
  a rectangle, draws underline and strikeout, and blends each glyph's
  coverage in the text colour into the DC's pixels (32-bit DIBs directly,
  other formats through their colour conversion; bi-level for
  NONANTIALIASED_QUALITY and on palette formats). `TextOut` is ExtTextOut
  with no rectangle; the A forms convert from the ANSI code page.
* **The glyph cache** holds each process's rasterized glyphs by
  (realized font, glyph), up to 4 MiB (then it starts again); the last 48
  realized fonts stay ready.
* **DrawText** (`win/user32/src/text.rs`, over gdi32's exports, as on
  Windows) measures with GetTextExtentExPoint and draws with ExtTextOut:
  lines at CR, LF and their pairs, word breaks at spaces and tabs (a word
  too long stays whole, or is cut with DT_EDITCONTROL), tabs (DT_TABSTOP,
  DRAWTEXTPARAMS's iTabLength), the alignments (DT_CENTER and DT_RIGHT
  drop a line's trailing spaces), DT_VCENTER and DT_BOTTOM on a single
  line, the `&` prefix (underlined, DT_NOPREFIX, DT_HIDEPREFIX,
  DT_PREFIXONLY), the three ellipses (end, word, path) and
  DT_MODIFYSTRING, DT_CALCRECT, clipping (DT_NOCLIP), margins, and the
  return value (the height drawn, which ends with the first line that
  reaches past a clipped rectangle's bottom).

Left out: kerning and other OpenType layout (GPOS, GSUB), font fallback
for characters a font lacks (they get its missing glyph),
`GetOutlineTextMetrics`, `GetGlyphOutline`, vertical fonts and escapement
(lfEscapement and lfOrientation are kept but text is drawn level),
ClearType's coloured sub-pixel coverage, DrawText's handling of other
control characters (drawn as the font's glyphs), DT_EDITCONTROL's hiding
of a partly visible last line, and right-to-left reading.

### Image decoders (piece 13, first part, built)

`opos-image` (`desktop/image`, no_std with `alloc`, tested on the host) is
the decoding the Image Viewer and the File Manager (the rest of piece 13)
will use. It depends on `opos-gfx` only for its pixel type.

```
 bytes ──► format(): "BM", the PNG signature, FF D8 FF
   bmp::decode ── headers, colour table, rows or RLE ───────────────┐
   png::decode ── chunks (CRC) ─► inflate::zlib ─► unfilter ─► rows ─┼─► Image
   jpeg::decode ─ markers ─► Huffman ─► IDCT ─► planes ─► upsample, ─┘   straight BGRA
                                                  YCbCr to RGB         │ into_gfx()
                                                                       ▼
                                                     opos_gfx::Image (premultiplied)
```

* **One output format.** `Image` holds straight (not premultiplied)
  `0xAARRGGBB` pixels, rows top-down, the layout of a 32-bit DIB, and
  says whether any pixel is not opaque; `into_gfx` premultiplies with
  `opos-gfx`'s exact rounding (and only when there is alpha). `info`
  reads a file's format and size from its header alone (also for
  progressive JPEGs, which do not decode).
* **Written from the specifications**, not from another decoder:
  Microsoft's bitmap structures, PNG (ISO/IEC 15948, W3C), RFC 1950 and
  1951, ITU T.81 and JFIF 1.02. The inflater decodes Huffman codes
  through a 10-bit table and walks the canonical code for longer ones;
  the JPEG decoder through a 9-bit table and T.81's MAXCODE walk. The
  inverse DCT is OpOS's own: the 8-point transform split into an even
  part (three multiplications for the 2/6 rotation) and an odd part,
  constants in 13 bits, columns then rows with one extra bit between
  them, within 1 of the exact transform (4 % of samples differ).
* **Where a format leaves a choice, Windows's** (measured with WIC
  through `desktop/image/tools/wicimg.c`): 5- and 6-bit bit fields are
  widened by repeating their bits, 32-bit BI_RGB pixels are opaque,
  pixels RLE skips and colour indices past the table are opaque black,
  top-down RLE is accepted, 16-bit PNG samples keep their high byte, and
  JPEG chroma is upsampled by linear interpolation at JFIF's centred
  positions (3/4 and 1/4), as WIC does: its decoding and OpOS's differ by
  at most 3 per channel on the test files, from the IDCT's and the colour
  conversion's rounding.
* **Untrusted input.** Every read is bounds-checked; truncated data is
  `Error::Truncated`, broken rules `Error::Corrupt(why)`, valid files
  with features left out `Error::Unsupported(what)`. `Limits` (16384
  pixels each way and 2^25 pixels in all by default, enough for 8K) are
  checked against the header before anything the image's size is
  allocated, and so is what the data could hold: a bitmap's rows must
  all be there, a PNG's compressed data cannot expand more than 1032
  times, a JPEG needs at least two bits a block. Inflate writes into a
  buffer of exactly the rows' size and fails past it. Large buffers are
  allocated with `try_reserve` (`Error::OutOfMemory`). Peak memory while
  decoding: the image (4 bytes a pixel) plus, for PNG, its inflated rows
  (up to 8 bytes a pixel for 16-bit RGBA) and a copy of the compressed
  data, for JPEG its component planes (up to 3 bytes a pixel, padded to
  whole MCUs). JPEG coefficients are clamped to the range 8-bit samples
  can produce, so no sum in the IDCT can overflow.
* **Tests** (`desktop/image/src/tests`): the tests' own encoders (BMP of
  every kind, DEFLATE with stored, fixed and dynamic blocks, PNG with
  every filter and Adam7, baseline JPEG with any sampling, restart
  intervals and separate scans) make files from known pixels; files
  Windows encoded from known pixels, and Windows's decoding of the JPEG
  files, are committed in `desktop/image/testdata` and made again by an
  ignored test (`make_testdata`) that drives the probe. JPEG's tolerance
  against Windows (4 per channel, mean 0.5) and its reasons are written
  at `JPEG_TOLERANCE`. A fuzz loop mutates 24 files of all kinds (making
  PNG CRCs right again half the time) under a counting allocator.

Left out: progressive, arithmetic-coded, lossless, hierarchical, 12-bit
and CMYK JPEGs (refused), OS/2 2.x bitmaps and BI_JPEG/BI_PNG, colour
management (gamma, chromaticities, ICC profiles; samples are taken as
sRGB), Exif orientation, 16-bit output, other formats (GIF, ICO, TIFF,
WebP), and decoding part of an image or a smaller version of it. gdi32's
`LoadImage` from files is the apps' work: Windows keeps a bitmap file's
own depth for LR_CREATEDIBSECTION, so it will take the DIB as it is
rather than this decoder's 32-bit pixels.

### Terminal and command shell (piece 12, first part, built)

**The Terminal** is `terminal.exe` (`desktop/terminal`, no_std Rust over
ntdll, kernel32, user32 and gdi32), a GUI program. `terminal --console
ID` hosts console ID (see "Console" under the Windows layer) in an
ordinary themed window until the last process has left the console;
`terminal [COMMAND]` starts COMMAND (opsh by default) with
CREATE_NEW_CONSOLE and ends, which is what the launcher and the dock run.
Each console has a Terminal process and window of its own: no tabs, and
one console's trouble cannot stop another's window.

* **Drawing.** The cells of the console's window are drawn into an image
  of the client area in Op Mono at 16 pixels per em (cells of 9x19, the
  baseline 15 down; the box-drawing and block characters U+2500-U+259F
  fill their cells so neighbours join), with 8 pixels of room around them,
  in the console's colour table; the reverse, underscore and grid-line
  attribute bits are drawn. Glyphs are rasterized once each. Only cells
  that changed are drawn again; when the text moved up (output
  scrolled), the image's rows move first and only the rows that came in
  are drawn. The cursor is a bar at the bottom of its cell, its height the
  console's cursor size, not blinking (screenshots must not depend on
  time). The image goes to the window with SetDIBitsToDevice, only the
  rectangle that changed: gdi32 copies pixel by pixel, so a whole window
  (after a scroll or new colours) takes ~55 ms under TCG, a typed
  character's cell ~1.4 ms in all.
* **Updating.** The Terminal waits (MsgWaitForMultipleObjects) on its host
  handle and its messages; when the handle is signaled it takes a
  snapshot of the cells it shows, at most one every 16 ms. The window's
  caption is the console's title, set when the picture that goes with it
  has been painted.
* **Selecting** (piece 10c; `select.rs`), as Windows's console and
  Windows Terminal do, in buffer coordinates (so the selection stays on
  its text when the wheel scrolls): dragging with the left button
  selects along the lines (Alt: a block of columns), Shift+click extends
  the selection, a double click takes a word (characters between spaces
  and Windows Terminal's delimiters). Ctrl+Shift+M (Windows Terminal's
  key, so Ctrl+M stays a CR for programs) starts mark mode at the
  cursor: the arrows, Home, End, Page Up and Page Down move the mark,
  with Shift they extend the selection, and the view scrolls to keep it
  shown. Selected cells are drawn in reverse video; the caption is
  "Select - " or "Mark - " and the title meanwhile, as Windows's console
  shows it (the GUI test waits for those captions). Enter, Ctrl+C with
  something selected, Ctrl+Shift+C and the right button copy: each
  row's part, its trailing spaces dropped, rows joined by CR LF, as
  CF_UNICODETEXT; Escape ends the selection, other keys end it and are
  typed; in mark mode every key is the Terminal's. A key the Terminal
  keeps takes its WM_CHAR and its release with it. Resizing the window
  ends a selection.
* **Pasting**: Ctrl+V, Ctrl+Shift+V, Shift+Insert and the right button
  with nothing selected type the clipboard's text (at most 64K
  characters) as KEY_EVENT records, a press and a release per
  character with the key and shift state VkKeyScan gives (none for
  characters it has no key for), CR LF, CR and LF each one Enter.
* **Keys** become KEY_EVENT records: each WM_KEYDOWN with the character
  TranslateMessage made of it and each WM_KEYUP, with the virtual key,
  the scan code and the state of Shift, Ctrl, Alt and the locks, as
  Windows's console makes them; the console turns Ctrl+C and Ctrl+Break
  into control events. Alt+F4 closes the window.
* **The wheel** shows the rows above the console's window, three a notch;
  a key goes back to the window.
* **Size.** Resizing the window resizes the console's window and buffer
  width to the cells that fit; the rows kept stay. A minimized window
  leaves the console as it was.
* **Closing** the window sends CTRL_CLOSE_EVENT to the processes
  attached; those still there three seconds later are ended.
* Not done: find, a selection colour of its own (reverse video), the
  view following a mouse drag past the window's edge, fonts and font
  sizes, colour schemes of its own, blinking,
  bold faces, wide (East Asian) characters and characters outside the
  Basic Multilingual Plane.

**opsh** is `opsh.exe` (`desktop/opsh`, no_std Rust over kernel32), OpOS's
own command shell, a console program. It reads lines from its console
(the console's line editing and echo) or, when its input is a file or a
pipe, from that; `opsh /c LINE` runs one line. A line has `%NAME%`
replaced by the variable's value first (`%ERRORLEVEL%` and `%CD%` when
not set, unknown names left as typed, `%%` for a `%`), then is cut into
words (double quotes group them) and commands joined by `|`, each with
`< file`, `> file`, `>> file`, `2> file`, `2>> file` and `2>&1`. Its own
commands are cd, dir, type, echo, set, cls, copy, del, md, rd, title,
help and exit; anything else is a program, started with CreateProcess
(found in the program's directory, the current directory, `PATH`, then
the boot programs) with its handles; opsh waits for every program of a
pipeline and `%ERRORLEVEL%` is the last one's exit code, except a
Windows GUI program alone on its line (`notepad file.txt`), which runs on
by itself as at cmd.exe's prompt (`%ERRORLEVEL%` 0). While a command
runs the console's title is "opsh - COMMAND", as cmd's is; `title` sets
the first part. Ctrl+C and Ctrl+Break end the program running, not opsh.

Where opsh deliberately differs from cmd.exe:

* No batch files, `if`, `for`, `goto`, `call`, `setlocal`, delayed
  expansion, `&`, `&&`, `||`, parentheses or `^` escapes.
* One current directory: `cd` changes the drive too (`cd X:` goes to
  `X:\`), there are no per-drive directories and no `pushd`/`popd`.
* `dir` lists directories first, then files, by name, with sizes only
  (no dates, attributes, short names or free space) and a summary line.
* `copy` copies one file or a pattern of them byte for byte (no `+`, `/a`
  or `/b`), overwriting without asking; `del` takes files only (no
  directories, no prompt); `rd /s` removes a tree without asking.
* `echo` alone writes an empty line (not "ECHO is on."; there is no echo
  off), and spaces before a redirection are not kept.
* `set NAME` lists the variables whose names start with NAME; `set NAME=`
  removes one; no `/a` or `/p`.
* `exit` without a code ends opsh with the last command's code.
* Text it writes to files and pipes, and files `type` writes to the
  console, are UTF-8 (cmd uses the OEM code page).
* A pipeline starts all its programs at once; its own commands run after
  them, writing into the pipe, and read no input.
* Its own commands give 0 or 1; a program that cannot be found gives 9009
  ("opsh: NAME: no such program").

### Notepad and the common dialogs (piece 12, part 2, built)

**comdlg32.dll** (`win/comdlg32`, no_std Rust over kernel32, user32 and
gdi32, base 0x7FFA_C000_0000) has GetOpenFileName, GetSaveFileName,
GetFileTitle, FindText and ReplaceText, and since Phase 6's piece 10d
ChooseFont, ChooseColor, PrintDlg and PageSetupDlg (ANSI and Unicode) and
CommDlgExtendedError. Every dialog is an in-memory DLGTEMPLATE run by
user32's dialog manager (`DialogBoxIndirectParam` for the modal ones,
`CreateDialogIndirectParam` for the modeless Find and Replace), in "MS
Shell Dlg" at 8 points, with the control ids of Windows's `dlgs.h`, so
that hooks and programs that drive the dialogs by id work.

* **The file dialog** is OpOS's own design: a "Look in" box (an
  owner-drawn drop-down list of the drives, from GetLogicalDrives, and
  the current folder's path, indented by level), an Up button, the
  folder's list (owner-drawn: folders first, then the files the type
  filter lets through, with their sizes; hidden files only with
  OFN_FORCESHOWHIDDEN), the file name box, the type filter, "Open as
  read-only", Open or Save, Cancel and Help. Selecting a file puts its
  name in the box; a double click or Enter goes into a folder or chooses
  the file. What is typed is taken as Windows takes it: a pattern
  (`*.log`) filters the list, a folder (also a whole path, `..`, `/` for
  `\`) is gone into, anything else is the file, relative to the folder
  shown.
* **What was compared with Windows.** Windows's dialog can be driven on
  the host without changing its settings only in the old style (a hook
  without OFN_EXPLORER): the Explorer and Vista styles show a shell view
  that writes shell bags and recent-file lists to the registry. Checked
  with read-only `reg query` before and after: the old style with
  OFN_DONTADDTORECENT changes nothing. So `cdlgfile.c` (43 cases, driven
  by a hook and a thread timer typing into the name box and pressing
  OK, answering the message boxes by their buttons) compares the old
  style byte for byte: the errors before the dialog, the default
  extension, OFN_EXTENSIONDIFFERENT, nFileOffset and nFileExtension,
  lpstrFileTitle and its cutting, nFilterIndex and lpstrCustomFilter,
  the prompts (path or file not there, create, read-only, overwrite:
  their captions and buttons; Windows 11 shows them as task dialogs whose
  text cannot be read from outside), FILEOKSTRING's timing, a buffer too
  small, the current directory afterwards, the ANSI calls. The old
  style's quirks (`a.` becomes `a..txt`; a cut title leaves
  nFileExtension 0; lpstrInitialDir wins over lpstrFile's folder) are
  kept only in that style; for the Explorer style OpOS follows the
  documentation: CDN_* notifications (INITDONE, FOLDERCHANGE, SELCHANGE,
  TYPECHANGE, HELP, FILEOK) to the hook's child dialog, which is the
  program's template (OFN_ENABLETEMPLATE or OFN_ENABLETEMPLATEHANDLE) or
  an empty one, placed under the dialog's own controls, and CDM_*
  messages (GETSPEC, GETFILEPATH, GETFOLDERPATH, SETCONTROLTEXT,
  HIDECONTROL, SETDEFEXT).
* **Find and Replace** match Windows's dialogs control for control:
  `cdlgfind.c` lists every control's class, id, style, extended style,
  visibility, state, text and rectangle for several flag combinations
  and checks the flags and texts the owner gets with FINDMSGSTRING, and
  the errors.
* **Several files at once** (piece 10d): with OFN_ALLOWMULTISELECT the
  list takes an extended selection and the name box shows the names
  chosen (separated by spaces in the old style, each in quotes in the
  Explorer style); names typed are split the same way. The result is
  the old style's (the folder, a space and the names separated by
  spaces, one NUL; nFileOffset the first name) or the Explorer style's
  (the folder, NUL, each name, NUL, and a second NUL), each name checked
  with OFN_FILEMUSTEXIST; a buffer too small gets the size needed in
  its first two bytes. One name gives the single-file result (with a
  second NUL in the Explorer style). The old style is compared with
  Windows in `cdlgfile.c`; its hook also gets LBSELCHSTRING
  (CD_LBSELADD, CD_LBSELSUB) as the documentation says (not compared).
* **The Font dialog** (`font.rs`) is Windows's control for control
  (`cdlgfont.c` compares its controls' classes, ids, styles and
  rectangles, every list after each step, and the results, with OpOS's
  three fonts loaded privately on Windows): the faces from
  EnumFontFamiliesEx, each face's own styles and then those Windows
  simulates ("Oblique", "Bold", "Bold Oblique"), the sizes (with
  CF_LIMITSIZE's range), the effects and the sixteen colours, the
  scripts, the sample (painted over the Sample group in the chosen
  font). OK checks the size ("Size must be a number.", "Size must be
  between 8 and 12 points.") and returns the LOGFONT (lfItalic 255,
  OUT_STROKE_PRECIS, CLIP_STROKE_PRECIS, DRAFT_QUALITY, the face's pitch
  and family), iPointSize, nFontType (SIMULATED_FONTTYPE for a simulated
  style) and CF_NOFACESEL, CF_NOSTYLESEL or CF_NOSIZESEL for what is
  not chosen. The quirks are Windows's: a face of one style starts with
  that style alone; a face chosen in the list takes the style asked
  for; without CF_INITTOLOGFONTSTRUCT the starting LOGFONT is written
  to the caller at once.
* **The Color dialog** (`color.rs`): the 48 basic colours (Windows's,
  measured cell by cell), 16 custom ones (Add to Custom Colors fills
  them column by column and writes lpCustColors at once), and fully
  open the spectrum (hue across, saturation down, drawn once into a DIB)
  with its cross, the luminosity bar with its arrow, and the Hue, Sat,
  Lum, Red, Green and Blue boxes. HLS and RGB convert by Microsoft's
  published method (HLSMAX 240), which `cdlgcolor.c` shows Windows
  uses: every number typed, clicked or out of range gives the same
  boxes on both. COLOROKSTRING lets the hook refuse OK; SETRGBSTRING
  sets the colour.
* **PrintDlg and PageSetupDlg** (`print.rs`): OpOS has no printers yet,
  so they answer as Windows does with none installed (measured with the
  host's print spooler stopped, `cdlgprint.c`): the structure's checks
  (PDERR_INITFAILURE for pages or margins that do not fit,
  PDERR_RETDEFFAILURE), then a message box offering to install a
  printer (its caption the owner's text or "Printing Error"; No is the
  only answer OpOS can act on), then the hook and template checks, and
  PDERR_NODEFAULTPRN. Nothing in the structure changes.
* **kernel32** gained GetLogicalDrives, GetLogicalDriveStrings and
  GetDriveType (a drive is there when its root can be opened).
  `lstrcpyn` reads as far as Windows does (up to n units, the last made
  the NUL) and, like Windows, answers NULL when the source cannot be
  read, leaving what was copied unterminated (`lstrcpyn.c` puts the
  source against a guard page).
* Not built: the old style's own templates (OFN_ENABLETEMPLATE without
  OFN_EXPLORER uses OpOS's dialog), the places bar, sizing the dialog,
  shortcuts, network paths, Windows 11's "Show more fonts" link,
  printers.

**Notepad** (`notepad.exe`, `desktop/notepad`, no_std Rust on
`desktop/winapp`, whose new `dlg` module writes dialog templates in
memory) is a window of class `Notepad` with a menu bar (CreateMenu and
AppendMenu), an accelerator table, user32's multi-line EDIT control (id
15, as Windows's) and a status bar it paints itself: the caret's line and
column, the zoom, the line endings and the encoding. The title is the
file's name, after a `*` while there are unsaved changes (EM_GETMODIFY,
looked at after every message), and " - Notepad".

* **Menus.** File: New, New Window, Open, Save, Save As, Page Setup and
  Print (PageSetupDlg and PrintDlg, which say there is no printer),
  Exit. Edit:
  Undo, Cut, Copy, Paste, Delete (the control's own messages), Find,
  Find Next, Find Previous, Replace (FindText and ReplaceText, modeless:
  the message loop gives the open one its keys with IsDialogMessage
  before the accelerators), Go To (its own dialog; a line past the last
  is refused with a message box), Select All, Time/Date (F5). Format:
  Word Wrap (the control is made again without ES_AUTOHSCROLL and
  WS_HSCROLL, keeping the text, selection and modified flag), Font
  (ChooseFont with CF_INITTOLOGFONTSTRUCT: face, style and size; Op
  Mono, Consolas's stand-in, at 11 points to begin with). View: Zoom (10 %
  to 500 %), Status Bar. WM_INITMENUPOPUP grays what cannot be done now;
  an accelerator of a grayed item does nothing, as on Windows.
* **Unsaved changes.** New, Open, Exit and closing the window ask first
  ("Do you want to save changes to PATH?", Save, Don't Save, Cancel), a
  dialog of Notepad's own like Windows's Notepad's task dialog.
* **Files.** Open and Save As are comdlg32's dialogs in the Explorer
  style ("Text Documents (*.txt)" and "All Files", default extension
  `txt`, starting in the folder of the last file). Save As adds an
  Encoding box under the dialog's own controls, a hook template given
  with OFN_ENABLETEMPLATEHANDLE, as Windows's Notepad adds it. Reading:
  a byte order mark says UTF-8, UTF-16 LE or UTF-16 BE; without one,
  valid UTF-8 is UTF-8 and anything else is the ANSI code page
  (MultiByteToWideChar). The first line break found (CR LF, LF or CR) is
  the file's line ending; every line break becomes CR LF for the control,
  and NUL characters spaces. Saving writes the file's own encoding and
  line endings back unless Save As chose another encoding (characters the
  ANSI code page lacks: a warning first). **New files are UTF-8 without a
  byte order mark with CR LF line endings**: UTF-8 is what Windows's
  Notepad has saved by default since 2019, and CR LF is what every
  Windows program reads.
* **The command line.** `notepad PATH` opens PATH (`.txt` added when the
  name has no extension and the file is not there as given); for a file
  that is not there it asks whether to make it (Yes makes it empty, No
  leaves an untitled window, Cancel ends Notepad).
* The settings (word wrap, status bar, font, zoom) last as long as the
  window; they are not kept in the registry. Not built: printing and
  Page Setup, ChooseFont's full dialog, drag and drop, right-to-left
  reading order, opening files over the size the EDIT control handles
  comfortably (it lays out every line again after each change).

**The rest of piece 12, part 2:**

* The dock pins Notepad (a fourth tile) and the launcher lists it.
* opsh no longer waits for a Windows GUI program alone on its line
  (`notepad file.txt`): as at cmd.exe's prompt the shell comes back at
  once with 0. It asks the kernel for the program's subsystem:
  NtQueryInformationProcess's ProcessImageInformation (37), new, gives
  Windows's SECTION_IMAGE_INFORMATION (0x40 bytes, the layout measured
  with a probe; exactly that length, 4-aligned) from the image's own
  headers, also for the boot programs, which are not files; `procimage`
  compares every field with Windows.
* The caret blink time is the desktop's, as on Windows: the kernel keeps
  it (`NtUserShell(SH_CARET_BLINK)`, 530 ms until set), user32 reads it
  when a caret's timer starts and at each blink, so SetCaretBlinkTime in
  one process (the GUI scenes make carets steady) reaches every caret.
* The Notepad scenes (after Settings') start Notepad from the launcher,
  type two lines, save them through Save As (the compositor reads the
  file back and checks its bytes), open the file through Open, find a
  word with Find, cut and paste, see the question before unsaved changes
  are lost, save again (bytes checked), start Notepad through `opsh /c
  notepad PATH` (opsh must end at once with 0 while Notepad shows the
  file), and for a missing file (Notepad offers to make it; it must be
  made empty).

### Process information, Task Manager and Settings (piece 14 built)

**What the kernel counts.** Every thread's processor time is exact, not
sampled: the scheduler adds each run (TSC at switch-in to switch-out) to
the thread's run time, and the user-mode part is timed at the mode
changes. The system call entry no longer enables interrupts in assembly:
the Rust dispatcher first calls `sched::enter_from_user` (one `rdtsc`; the
stretch since the last return to user mode goes to the thread's and the
CPU's user time) and then enables them; interrupts and exceptions from
user mode do the same, and `on_return_to_user` takes the second
timestamp (`leave_to_user`) as the last thing before `sysret`/`iretq`.
Only the owning CPU writes these counters, with interrupts off, so they
are plain loads and stores (no locked instructions); other CPUs read
them. Kernel time is run time less user time; the idle threads' run time
is the CPU's idle time. A thread's times go to its process when it
exits, so a process's times keep its dead threads'. Windows samples at
its 15.625 ms clock tick instead (its times come in multiples of
156,250); OpOS's are exact, and the C tests print only relations that
hold for both.

| Path | What it costs |
| --- | --- |
| A system call round trip (`user_syscall_round_trip_ns`, QEMU/TCG) | Two TSC reads and about ten plain loads and stores more than before. Measured back to back against 289c34e, the builds run one after the other (A B C C B A, twice) on a quiet host: 282-295 ns before, 330-343 ns with the accounting (+50 ns, +17 %), 295-309 ns with the accounting but its two TSC reads replaced by loads. On a busy host: 511-520, 589-608 and 538-548 ns (+80 ns, +15 %). About two thirds of the cost are the two TSC reads (under TCG each is a call into the emulator); the rest is less than a third read. Keeping one stamp (the CPU's, not also the thread's) saved nothing measurable. |

**Ids and access.** Process and thread ids come from one counter in steps
of 4 from 8 (Windows's CIDs: 0 is the idle process, 4 the System
process). Handles now keep the access they were granted (`Slot::Used`
carries it; `DuplicateHandle` and inheritance copy it): `OpenProcess`
(NtOpenProcess, service 89) maps the generic rights, grants what was
asked (PROCESS_QUERY_INFORMATION brings PROCESS_QUERY_LIMITED_INFORMATION),
and the process services check it: TerminateProcess needs
PROCESS_TERMINATE, the query services one of the two query rights,
waiting SYNCHRONIZE. Handles made by the system itself (CreateProcess's,
GetCurrentProcess) have every right. A process that has exited can still
be opened while a handle to it remains; ids 0 and 4 are refused as
Windows refuses them (87 and 5).

**The information classes.** NtQuerySystemInformation's
SystemProcessInformation (5) writes Windows's 0x100-byte entries (with
the 0x50-byte thread entries and the 0x170-byte extension after them),
the names after each entry with their MaximumLength rounded up to 8, in
Windows's order: the idle process (no name; one thread per CPU), System
(the kernel's own threads), then the processes in the order they were
made. Exited processes are not listed. SystemPerformanceInformation (2)
and SystemProcessorPerformanceInformation (8, kernel time including
idle, as on Windows) follow the lengths Windows accepts, measured with
probes: 2 takes 312 to 376 bytes, 8 any non-zero multiple of 48; a buffer
not 4-aligned is STATUS_DATATYPE_MISALIGNMENT. NtQueryInformationProcess
adds times (4), VM counters (3: 88, 96 or 112 bytes from a walk of the
address space's page tables: the working set is the present pages, the
private ones those with one reference), the image's native and Win32
paths (27, 43), and since piece 12 part 2 the image's information (37); NtQueryInformationThread its times (1). kernel32 builds
OpenProcess, GetProcessTimes, GetThreadTimes, GetSystemTimes,
K32EnumProcesses, K32GetProcessMemoryInfo, K32GetPerformanceInfo,
GlobalMemoryStatusEx, QueryFullProcessImageName and
K32GetProcessImageFileName / K32GetModuleFileNameEx on them; `psapi.dll`
(`win/psapi`, base 0x7FFA_B000_0000) forwards its names to kernel32's
K32 functions, as Windows's does. `procinfo.c` and `cputimes.c` compare
all of it with Windows.

**Desktop settings.** Settings writes three REG_DWORD values under
`HKEY_CURRENT_USER\Software\OpOS\Desktop` (`theme::SETTINGS_KEY`):
`Wallpaper` (an index into `opos_gfx::wallpaper::ALL`: Dusk, Lagoon,
Ember, Graphite), `AccentColor` (0xRRGGBB; 0 is the theme's) and
`Animations`. The accent and the animations are also one kernel word,
`NtUserShell(SH_DESKTOP)` (`DS_ACCENT`, `DS_NO_ANIMATIONS`; any process
may set it), which the kernel hands the compositor in every scene header
(`SceneHeader::desktop`); setting it bumps the scene's serial. The shell
sets it from the registry when it starts, so the choices outlast the
desktop; Settings sets it too and then broadcasts WM_SETTINGCHANGE
(PostMessage to HWND_BROADCAST). Who uses what:

| Setting | Used by | How it changes live |
| --- | --- | --- |
| Wallpaper | the shell, which draws it (`opos_gfx::wallpaper::draw`, integers only, the same pixels everywhere) | WM_SETTINGCHANGE: the shell reads the registry again and repaints its wallpaper window |
| Accent | the shell (the dock's active bar and dots, the launcher's selection and caret, toasts), user32's controls (checked boxes, default and pushed buttons, focus rings, selections), Task Manager's selected row | the shell on WM_SETTINGCHANGE; user32 reads the word when a control first draws and again in DefWindowProc's WM_SETTINGCHANGE, and then invalidates every window of its process (the first top-level window to get the broadcast does it for all) |
| Animations | the compositor: off, every opening, closing, minimizing, restoring and snap-preview animation takes one frame | the next scene header |

The theme has no light variant, so Settings offers none. The display's
size is shown read-only: the display keeps the firmware's mode.

**Task Manager** (`taskmgr.exe`, `desktop/taskmgr`, no_std Rust on the
shared `desktop/winapp` crate) is built from standard controls: an
owner-drawn list box (LBS_OWNERDRAWFIXED | LBS_WANTKEYBOARDINPUT) under
headings it draws itself, a push button, a static control, and two
graphs drawn with gdi32 (Polygon for the area, Polyline for the line,
off the screen and copied with BitBlt). It samples once a second:
SystemProcessInformation for the processes, SystemProcessorPerformance-
Information for the processors' busy share, GlobalMemoryStatusEx for
memory; a process's CPU is its threads' time since the last sample over
all the processors' time since then (the idle process shows the idle
share, as Windows's does). A heading sorts (again: the other way);
letters typed in the list find a process by name (WM_CHARTOITEM, letters
within a second add up); End task or Delete asks first (MessageBox,
Yes and No, No the default; asked outside the window's state, so the
window keeps sampling and painting under the modal box), then opens the
process with PROCESS_TERMINATE | SYNCHRONIZE, ends it with exit code 1 and waits up to
a second for it before sampling again, so the list does not show it
going. **Settings** (`settings.exe`, `desktop/settings`) draws the
wallpapers' pictures and the accents' swatches as owner-drawn buttons
and shows the processors, memory, version and up time.

Since Phase 8 piece 25 the list has two more columns, "GPU" (percent of
the engine a process uses most) and "GPU memory", and each GPU a page of
its own behind a tab (or Ctrl+Tab): graphics, compute, copies and memory
over the last minute, jobs and resets. The figures are the kernel's
(`\Device\Gpu`, FIGURES). The software adapter has no engines to count: its
work is done by the program's own threads and stands in the CPU column, so
its page has the memory alone and says so.

Where they deliberately differ from Windows: Settings has one page, Task
Manager the list and the GPUs' pages (Windows's has Processes,
Performance, Details and more);
no per-process disk or network columns, no "more details" tree of apps
and background processes; End task asks before every process
(Windows 11's asks only in some cases, such as a system process or a
process tree).

### File Manager, Image Viewer and Calculator (piece 13, second part, built)

Three more desktop programs, no_std Rust on `desktop/winapp` like Task
Manager and Settings: `files.exe` (`desktop/files`), `viewer.exe`
(`desktop/viewer`) and `calc.exe` (`desktop/calc`), pinned in the dock
and listed in the launcher. What they decide is in `opos-applib`
(`desktop/applib`, no_std, no dependencies), which the host tests check
(`cargo test -p opos-applib`, a step of `cargo xtask test`): the
Calculator's arithmetic and keys, the File Manager's order, sizes, dates,
names and paths, the association table and the viewer's shrinking. The
programs themselves are windows, messages and drawing around it.

**Shared pieces in `opos-winapp`.** `listview` is the small part of a
list view the two list programs need (there is no comctl32): an
owner-drawn LISTBOX holding only a count of items, headings the parent
draws above it (the sorted one darker with a triangle; a click on one is
the program's to sort by), columns of fixed widths but one that takes
the rest, with a scroll bar's room kept so rows and headings line up.
Task Manager's list now uses it, pixel for pixel as before. `canvas` is a
32-bit DIB section in a memory DC that `opos_gfx` paints into (the
Calculator's and the viewer's windows are drawn there and copied with
BitBlt); `clip` puts text and files on the clipboard; `fs` lists folders
(FindFirstFileW), reads files, makes, renames, copies and deletes them;
`comdlg` declares OPENFILENAMEW (Notepad's dialogs use it too) and runs
a plain Open dialog. WIN32_FIND_DATAW is declared once, in
`opos_winabi::find`, for kernel32 (which fills it), comdlg32, `fs` and
opsh: its FILETIMEs are pairs of DWORDs, 4-byte aligned, so the name
starts at byte 44 (with `u64` FILETIMEs it would start at 48 and a
reader would lose two characters of every name, as comdlg32's own copy
once did); the declaration checks its offsets and size when it is
compiled.

**The Calculator** (standard mode, OpOS's own layout: a 4 × 6 grid of
keys under an expression line and the number) is drawn whole into a
canvas: rounded keys with anti-aliased edges, √ and ⌫ drawn as strokes,
text through gdi32; hover and pressed keys with TrackMouseEvent and
capture. Keys: the digits, `.` or `,`, `+ - * /` (and `x`), `=` or Enter,
`%`, `@` (√), `r` (1/x), `q` (x²), F9 (±), Backspace, Delete (CE),
Escape (C), Ctrl+C and Ctrl+V; a right click offers Copy and Paste. Its
rules (`opos_applib::calc`):

* Left to right, as a pocket calculator: 2 + 3 × 4 = 20; operators
  pressed in a row keep the last; = repeats the last operation (2 + 3 = =
  gives 8); 5 + = gives 10.
* Functions (1/x, x², √x, ±) work on the number shown at once and are
  written out in the expression line, nested: `5 + sqrt(9)`, `sqr(3)`,
  `1/(4)`, `negate(2)`. % after + or − is that percentage of the first
  operand (200 + 10 % is 200 + 20), otherwise ÷ 100.
* Typing takes 16 digits and one point; C clears everything, CE the
  number shown, ⌫ the last typed character.
* Errors ("Cannot divide by zero", "Result is undefined" for 0 ÷ 0,
  "Invalid input" for the root of a negative number, "Overflow" past
  10^10000) show until a digit, the point, C, CE or ⌫ starts again.
* Copy gives the number shown without separators; paste takes a number
  (spaces, thousands commas and an exponent allowed) as the next operand
  and refuses anything else.

The arithmetic (`opos_applib::decimal`) is decimal throughout: a sign, an
integer coefficient of at most 32 digits and a power of ten, computed on
256-bit integers. Sums, differences and products are exact whenever the
result has at most 32 significant digits (always, for numbers typed into
the Calculator); otherwise (quotients, roots, long products) the exact
result is rounded once to 32 significant digits, halves away from zero,
the digits beyond computed first. So 0.1 + 0.2 is 0.3 exactly, and 0.1 +
0.2 × 3 shows 0.9 (a binary double gives 0.9000000000000001). The display
shows 16 significant digits, rounded the same way, with an exponent
(`1.234e+20`) when the number does not fit plainly; numbers range to
10^±9999 (smaller ones become 0). The host tests check it against exact
references: random sums and products against 128-bit integers, quotients
against long division, roots against known digits of √2, √3 and √10.

**The Image Viewer** opens a file given on its command line (`viewer
PATH`, as the File Manager starts it) with `opos-image`, fit to the window
(F, Ctrl+0) or at 100 % (1, Ctrl+1) with scroll bars, the wheel and
dragging to move around; Right, Page Down or Space shows the next image
of its folder, Left, Page Up or Backspace the one before, in the File
Manager's order, round from the last to the first. A bar under the image
gives its size, format, file size, zoom and place in the folder. A file
it cannot open (unreadable, not BMP, PNG or JPEG, damaged, cut short, too
large: more than 256 MB or the decoder's limits) gets a message box that
says why ("Image Viewer cannot open torn.png. The file is cut short.").
**Scaling quality**: Fit never enlarges, so an image that fits is shown
pixel for pixel; a larger one is shrunk by exact area averaging (a box
filter as wide as the shrink: each pixel of the result is the mean of the
part of the image it covers, every source pixel weighted by how much of
it falls inside, in premultiplied alpha, rounded once). Every source
pixel counts, so thin lines and fine detail do not shimmer or drop out
as with bilinear sampling, and nothing rings as with wider filters; a
flat colour stays exactly that colour. The shrunk image is kept until
the window's size changes. Transparent images are drawn over an 8-pixel
checkerboard. File > Open (Ctrl+O) is comdlg32's Open dialog (Explorer
style) in the shown image's folder, offering all the pictures it can
show (`*.bmp;*.dib;*.png;*.jpg;*.jpeg;*.jpe;*.jfif`, the default), BMP,
PNG, JPEG or all files; the dialog runs outside the window's state, as
the message boxes do, so the viewer keeps painting under it, and it
leaves the current directory alone (OFN_NOCHANGEDIR).

**The File Manager** shows a folder in an owner-drawn list (Name, Size,
Type, Date modified; a heading or the View menu sorts by it, again the
other way; size and date start descending), folders before files, names
in natural order (`file2` before `file10`, case ignored), sizes in bytes
below 1 KB and else in KB, MB, GB or TB of 1024 with three significant
digits (cut, not rounded), dates in UTC (OpOS has no time zones). Without a folder on its command line it starts
at the drives (GetLogicalDrives).
Back (Alt+Left, Backspace), Up (Alt+Up; a drive's root goes up to the
drives) and an address box (Ctrl+L, Alt+D, F4; a relative path, `..` and
a file's path work) move around; typed letters find a name. Enter or a
double click opens: drives and folders in the window, files with their
program by a small table (`opos_applib::assoc`; OpOS keeps no
associations in the registry yet):

| Extensions | Type shown | Opened by |
| --- | --- | --- |
| exe | Application | itself, started in its folder |
| bmp, dib, png, jpg, jpeg, jpe, jfif | Bitmap / PNG / JPEG image | `viewer.exe "PATH"` |
| txt, log, ini, inf, csv, md, c, h, rs, json, xml, toml, rc | Text document, ... | `notepad.exe "PATH"` |
| dll, ttf, anything else | Application extension, Font file, "XYZ file" | nothing (a message says so) |

New folder (Ctrl+Shift+N) makes "New folder" ("New folder (2)" if taken)
and opens its name for typing at once; Rename (F2) edits a name in place,
the part before the extension selected: Enter or clicking elsewhere
keeps it, Escape does not. Spaces around a name and dots and spaces at
its end are dropped (Windows drops them too); an empty name, one with
`\ / : * ? " < > |` or a control character, one over 255 characters or
one already there gets a message, and the old name stays. Delete asks first
(MessageBox, Yes and No) and then deletes, folders with everything in
them: OpOS has no Recycle Bin, and the question says so. Copy, Cut and
Paste use the clipboard as Windows's Explorer does, so other programs
can paste what it copies: CF_HDROP (a 20-byte DROPFILES header, then
the full paths in UTF-16, each ended by a NUL and the list by another)
and the registered format "Preferred DropEffect" (a DWORD: 1 copied, 2
cut). A copy into the folder it came from is named "NAME - Copy.ext",
then "NAME - Copy (2).ext"; folders copy with everything in them, and a
folder cannot go into itself; cut files move when pasted (renamed within
a drive, copied then deleted across drives) and the clipboard is emptied
after. Several rows can be selected (Shift and Ctrl with the arrows or
the mouse; Ctrl+A) for these. Questions and errors are asked outside the
window's state, as Task Manager's are.

Where they deliberately differ from Windows: the File Manager has one
view (details), no tree of folders, no icons from the files themselves
(its own small drawings of a drive, a folder, a program, an image, a
text and other files), no drag and drop, search, properties or Recycle
Bin; the Image Viewer zooms only to fit and 100 % and does not rotate
or print; the Calculator has only the standard mode, without memory keys
or history.

## Networking (Phase 6)

This section is the design the pieces of Phase 6 follow (their order is in
[ROADMAP.md](ROADMAP.md#phase-6-networking-done)). It was written as a plan;
each piece marks what it built, as Phase 5's did. Piece 1 built the
network devices' interface, virtio-net, the `net` thread, the kernel's
random numbers and the harness's frame-level peer; piece 2 the stack's
crate `opos-net` with IPv4, ARP, ICMP, UDP, the DHCP client and loopback,
its kernel side, the interfaces' identities and configuration in the
registry, and the network step with slirp; piece 9 the e1000e, checksum
offload and the receive filter in the interface, and a peer for each
device model (marked below).

### Where the stack runs

The split is Windows's own: the protocols and the socket objects in the
kernel (Windows's `tcpip.sys` and `afd.sys`), Winsock in user mode.

```
 program ── ws2_32.dll (Berkeley and WSA* calls, select, WSAPoll)
            mswsock.dll (AcceptEx, ConnectEx, TransmitFile, ...)
            wsock32.dll (forwarders)    iphlpapi.dll (adapters, routes, ICMP)
            dnsapi.dll: the stub resolver (opos-dns), a cache per process
                        │
   NtCreateFile(\Device\Afd\Endpoint), NtDeviceIoControlFile, NtReadFile,
   NtWriteFile, waits, APCs, completion ports: existing system calls only
 ───────────────────────────────────────────────────────────────────────────
 kernel/src/net: AFD endpoints (file objects, io::Irp), interfaces and their
   configuration (registry), the `net` thread, the in-kernel test sockets
 opos-net (net/stack, no_std): Ethernet, ARP, IPv4, IPv6, ICMP, ICMPv6, NDP,
   SLAAC, MLD, UDP, TCP, DHCP; no I/O of its own: frames, time and calls in,
   frames, deadlines and socket events out
 kernel/src/drivers: net.rs (the device interface), virtio_net.rs, e1000e.rs
```

Why the kernel:

* **A SOCKET is an NT file handle.** Programs wait on sockets, duplicate
  them into other processes (WSADuplicateSocket, DuplicateHandle), pass
  them to children by inheritance (a socket as a child's standard input),
  call ReadFile and WriteFile on them, bind them to completion ports and
  cancel their I/O with CancelIoEx. All of that is already the kernel's
  (`io::FileIo`, `io::Irp`, `io::Port`; see
  [File objects, overlapped I/O and completion ports](#file-objects-overlapped-io-and-completion-ports)):
  a socket that is a file object gets it for nothing. A stack in user mode
  would need a handle namespace of its own and would have to forward each
  of these.
* **One stack serves every process.** Ports, routes, the neighbour cache
  and every connection's state are shared. In user mode that is a server
  process and an IPC round trip on every call, which is the reason the
  window manager is in the kernel too: OpOS has no fast IPC.
* **The protocols run when nobody calls.** Retransmissions, ACKs,
  keep-alives and leases must run while programs are blocked or not
  running; the kernel's threads and deadline timers do that.
* **One address space from interrupt to socket.** A received frame is
  copied once into its socket's buffer; nothing crosses a process.

The cost is that hostile input is parsed in the kernel. The protocols are
therefore a crate apart (`opos-net`, `#![forbid(unsafe_code)]`, no_std
with alloc) that knows nothing of the kernel and is tested on the host the
way OpFS is: scripted exchanges, two stacks over a simulated link, and
millions of mutated packets (see "Hostile packets"). It uses no floating
point (the kernel is soft-float): CUBIC's cube root and its window curve
are computed in fixed point.

Two services that are user mode on Windows live in the kernel's stack:
the **DHCP client** (Windows's is the DHCP Client service) and IPv6
**autoconfiguration** (in the kernel on Windows too). OpOS has no
services yet, and an interface needs its address before any program runs.
The **DNS resolver** stays in user mode, in `dnsapi.dll`, as Windows's
DNS client is; without a service there is no cache shared between
processes (each process keeps its own).

### Network devices (piece 1 built the interface and virtio-net, piece 9 the e1000e)

`kernel/src/drivers/net.rs` is the interface the stack sees:

* a device has a MAC address, an MTU (1500; no jumbo frames), a link state
  (up or down, with a speed), a receive filter (its own address,
  broadcast, the multicast groups the stack joins; all multicast when the
  device cannot list them), and the offloads it offers (IPv4, TCP and UDP
  checksums on transmit and their check on receive);
* **receive:** the driver keeps its ring full of 2 KiB DMA buffers (two
  per page frame, so each is physically contiguous). When the `net` thread
  drains it, each frame is handed to the stack as a borrowed slice with
  what the device reported (length, checksum verdict) and the buffer goes
  back on the ring at once; the stack copies what it keeps;
* **transmit:** the stack asks for a free slot (a DMA buffer of 2 KiB),
  writes the frame into it (headers and payload, the payload copied from
  the socket's send buffer) and submits it with the offloads it wants;
  completed slots are reclaimed when the thread next runs. A full ring
  makes the stack hold the packet (bounded) or drop it, as a busy wire
  would;
* **interrupts** do no protocol work: the handler masks the device's
  interrupts and wakes the `net` thread, which drains receive and transmit
  rings up to a budget per device (so one busy device cannot starve the
  others) and unmasks when they are empty; after unmasking it looks at the
  rings once more, so a frame that arrived in between is not left
  waiting for the next one.

Everything a device reports is checked as input is: a used length larger
than the buffer, a descriptor index out of range or a status the driver
did not ask for is counted and dropped, never followed. Memory a device
may still write (rings, receive buffers) is freed only after the device is
reset, never because a command timed out (the Phase 5 review found that
mistake in the storage drivers).

**A device that stops working** is given up on, by both drivers in the
same way (`TxWatch` in `net.rs`). While there are frames to send the `net`
thread looks at the device once a second (`Device::watch`; the first frame
after a quiet second wakes it, the others pay one branch), and 30 looks in
a row that find frames waiting, none finished and the link up mark it dead.
Looks are counted, not time: a machine that was paused, or whose host
slept, has made one look however long it stood still, and on a busy
emulator a look needs the thread to have run. virtio's DEVICE_NEEDS_RESET
(looked at on every configuration interrupt and at every look) and an
e1000e whose registers read as ones do the same at once. Dead means: one
warning in the log, the device's interrupts masked, link down reported to
the stack, `TxError::Dead` for every frame and for senders asleep until a
buffer is free, nothing received. The rings are left as they are (they are
never freed, so what the device still writes harms nobody). **There is no
recovery:** the drivers do not reset the device, and it stays out of use
until the next boot, even if it would have come back by itself; hence the
generous 30 seconds.

Two devices are driven:

* **virtio-net** (`virtio-net-pci` with `disable-legacy=on`), on the virtio
  1.x transport virtio-blk and virtio-gpu share: one receive and one
  transmit split queue, MSI-X, VIRTIO_NET_F_MAC and F_STATUS (link
  changes come as a configuration interrupt), the 12-byte header every
  buffer starts with; since piece 4 VIRTIO_NET_F_CSUM and F_GUEST_CSUM
  (checksum offload, when the device offers them: QEMU does only over a
  backend that carries the header, such as tap, so the harness's `user`
  and `stream` links never see it) and F_MRG_RXBUF (a frame spread over
  several buffers, gathered by the driver; tested by posting 256-byte
  buffers); later the control queue for the receive filter.
* **e1000e**: Intel's 82574L, from Intel's 82574 GbE Controller Family
  datasheet. Why this model: it is what QEMU's q35 machine (the one OpOS
  runs on) adds when nothing else is asked for; it is PCI Express with
  MSI-X and MSI; its datasheet is public; and its descriptor formats are
  the 8254x family's, so the classic `e1000` could share most of the
  driver later. The classic 82540EM (QEMU's `e1000`, VirtualBox's and
  VMware's usual NIC) has no MSI: it interrupts through a PCI interrupt
  pin, whose routing to the IO-APIC is in ACPI's `_PRT` objects, which
  need the AML interpreter OpOS does not have. It is left until that
  exists (or a polled mode is worth it). `igb` (82576) is a server part
  with many queues and virtual functions: more than Phase 6 needs. One
  receive and one transmit queue, MSI-X vectors for receive, transmit and
  "other" (link changes), interrupt throttling (ITR), checksum offload
  through context descriptors, the MAC address from the receive address
  registers the device loads from its NVM, the link from the STATUS
  register and the PHY.

Not planned in Phase 6: several queues per device with receive-side
scaling, segmentation offload (TSO) and receive coalescing, VLANs,
Wi-Fi, USB network adapters.

**What piece 1 built.** The interface is the `net::Device` trait:
`describe`, `mac`, `link` (up or down and the speed, 0 when the device
does not say), `offloads`, `filter`, `counters` (received and sent frames
and bytes, device reports refused, frames refused, ring full, bad
completions, interrupts, link changes; since piece 4 frames gathered
from several buffers), `receive(budget, f)` (each frame
a borrowed slice; the buffer goes back on the ring as soon as `f`
returns), `transmit(len, fill)` (the frame written by `fill` straight
into a transmit buffer, zeroed up to 60 bytes; never waits: `Full`,
`Length` for less than 14 or more than 1514 bytes, `LinkDown`, `Dead`),
`reclaim`, `tx_free`, `tx_capacity`, `wait_tx(deadline)` (sleeps on the
transmit interrupt, which is on only while someone waits: the sleepers are
counted under the ring's lock, `TxSleepers`), `rearm`, `take_link_event`
(up, down, or a new speed of a link that is up), `watch` (above) and
`inject_fault` (the drivers' test hooks: a received length or buffer the
device did not report, a device that finishes nothing or asks for a reset,
a configuration that never holds still, a link speed; `mend` lifts those
that last; piece 4 added `set_rx_buffer_length`, which makes virtio-net
post short buffers).
Only what virtio-net
needs today is in the enums: the receive filter has one value
(`Everything`: without its control queue virtio-net passes every frame)
and the checksum verdict one (`NotChecked`); the others come with
checksum offload and filtering devices (pieces 4 and 9; piece 9's are
below).
`Interface::send_wait` sends with a deadline (reclaiming, then sleeping
for a buffer). Interfaces are numbered from 2 (1 is kept for loopback)
and named "Ethernet", "Ethernet 2", ... in the order their devices are
found; the LUID, the GUID and the registry come with the stack (piece 2).

virtio-net (`kernel/src/drivers/virtio_net.rs`, PCI 1AF4:1041, also 1000
when legacy is disabled) negotiates VERSION_1, MAC, STATUS and
SPEED_DUPLEX when offered (QEMU's device has no speed to report). Both
queues are up to 256 entries of one descriptor each: buffer `i` belongs
to descriptor `i`, two 2 KiB buffers per page. MSI-X entry 0 is receive,
1 transmit, 2 configuration changes (one vector for all when a device has
fewer entries). The receive handler writes VIRTQ_AVAIL_F_NO_INTERRUPT
into the receive queue's driver ring (no lock: it is one word of DMA
memory) and wakes the `net` thread; `rearm` clears it with a full fence
and looks at the used ring and the configuration flag once more. The
driver notifies the device only when its used ring does not say
VIRTQ_USED_F_NO_NOTIFY (QEMU sets it while its transmit bottom half
runs, so a burst costs few exits). A configuration interrupt only sets a
flag: the thread reads the status and the speed under the configuration
generation and reports a change once. The read is tried 100 times while
the generation moves on: then the probe fails, and later the link stays as
it was and is read again a second later. A used element is refused and counted when its
buffer is not one the device holds, when its length cannot hold the
12-byte header and an Ethernet header, is longer than the buffer or than
1514 bytes of frame, when the header names a segmentation offload that
was not negotiated, or when a frame is said to be spread over more buffers
than the longest needs at the length they were posted with (one, of 2 KiB);
the buffer (if it is a real one) goes back on the ring, and so do the
others of a refused frame, unread. The shared transport (`virtio.rs`) gained what this needs:
`pop_used`, `peek_used`, `publish` and `kick` apart, `set_interrupts`,
`mask_queue` for interrupt handlers, and the configuration generation.

**What piece 9 added to the interface.** `Filter::OwnAndMulticast` (the
device's own address, broadcast and every multicast frame: a device that
filters, before the stack names its groups). `Checksum::Checked { ipv4,
l4 }`, each `Option<bool>`: whether the device found the IPv4 header's and
the TCP or UDP checksum right, `None` where it did not look
(`NotChecked` when it looked at neither, as for frames that are not IP).
`TxChecksum { ipv4_header, l4 }` asks for checksums on a frame sent:
`ipv4_header` is where the IPv4 header starts, `l4` an `L4Checksum {
start, offset }` (offset 16 for TCP, 6 for UDP) whose field holds the
pseudo-header's sum beforehand (folded, not complemented), the convention
Intel's devices and virtio's `VIRTIO_NET_F_CSUM` share.
`Device::transmit_with(len, csum, fill)` sends with them; its default
fills them in software (`net::complete_checksums`, with UDP's zero sent
as 0xFFFF), so the stack may always ask and a device that offers the
offload in `offloads` overrides it. `Interface::send_wait_with` is
`send_wait` with checksums. `Fault::RxError` makes a device report a
receive error (a hook virtio-net does not have; the e1000e has no
`RxUnknownBuffer`, its descriptors naming no buffers: a hook a driver
lacks answers false).

**The e1000e** (`kernel/src/drivers/e1000e.rs`, PCI 8086:10D3 and 10F6),
from Intel's 82574 datasheet. Set-up follows its initialisation
sequence: interrupts masked (IMC), receive and transmit off, a global
reset (CTRL.RST), the interrupts masked again, the NVM's automatic read
waited for (EECD.AUTO_RD), bus mastering on; the MAC address from receive
address 0 (RAL0/RAH0, loaded from the NVM by the reset), or from NVM
words 0-2 through EERD when its valid bit is clear; CTRL.SLU with speed
and duplex from the PHY's auto-negotiation, no flow control (FCAL, FCAH,
FCT, FCTTV zero, CTRL.RFCE and TFCE clear), no VLANs; the PHY's
identifier read through MDIC at MDIO address 1 (QEMU's answers
0x01410CB1) and auto-negotiation turned on if it was off. Both rings are
256 16-byte descriptors in one page, buffer `i` of 2 KiB belonging to
descriptor `i` (two per page).

* **Receive:** legacy descriptors (RFCTL.EXSTEN clear), RCTL.BSIZE 2048,
  no long frames, the CRC stripped (SECRC), BAM and MPE (the filter
  above), RXCSUM.IPOFLD and TUOFLD. The device holds every descriptor but
  the one before the next to be read (RDT is written once per batch). The
  thread takes descriptors while their DD bit is set and refuses (counts
  in `rx_errors`, hands nothing on) a descriptor without EOP and the rest
  of its frame, one with a frame error (CE, SE, SEQ, CXE, RXE), and a
  length under 14 or over 1514 bytes or the buffer. The checksum verdict
  comes from IPCS, TCPCS and UDPCS with IPE and TCPE (`NotChecked` when
  IXSM is set or none was checked). QEMU's e1000e pads frames shorter than
  60 bytes with zeros to 60, as a frame on a real wire would be: the tests
  expect that of this device.
* **Transmit:** a frame without checksums is one legacy descriptor (EOP,
  IFCS, RS). A frame with them is an extended data descriptor (DTYP 1,
  DEXT, POPTS.IXSM and TXSM) after a context descriptor (IPCSS, IPCSO,
  IPCSE from the header's IHL, TUCSS, TUCSO, TUCSE 0 for the frame's end,
  TUCMD.IP and TCP), written only when the context differs from the one
  the device holds. A frame's descriptors are reclaimed together when its
  data descriptor's DD is set, and its bytes live in its first
  descriptor's buffer. Offsets the context's byte fields cannot hold go
  to the software fallback. TIPG is the datasheet's copper value
  (8, 8, 6), TCTL collision threshold 15 and distance 63.
* **Interrupts:** MSI-X entries 0 (receive queue 0), 1 (transmit queue 0)
  and 2 ("other": the link status change), through IVAR, with EIAC so a
  cause clears itself when its message is sent; CTRL_EXT.PBA_CLR and
  DRV_LOAD set. The receive handler masks RXQ0 (IMC) and wakes the
  thread; `rearm` clears a cause left from while it was masked, unmasks
  it and looks at the next descriptor once more. Sending a message also
  masks its cause when CTRL_EXT.IAME is clear (QEMU does so; the driver
  found it when the link's second change never came), so the "other"
  handler unmasks its causes after it has read and cleared ICR. The
  transmit cause stays masked unless a sender waits. The receive
  interrupt is throttled adaptively (EITR of the receive vector, and
  ITR): to 8,000 a second (488 units of 256 ns) once the thread finds 32
  frames or more at once, not at all again when it finds two or fewer.
  A fixed 8,000 a second made a lone frame wait for its interval to end
  (and the host's timers are coarser than 125 µs): a 60-byte round trip
  averaged 586 µs on the e1000e against 115 µs on virtio-net in the same
  run; adaptive, the two are within 10% of each other, and a burst takes
  fewer interrupts (8.5-12.5 per thousand frames rather than 13.7-14.9). The driver masking the
  interrupt while it drains already holds a burst to about 600 interrupts
  a second unthrottled, so throttling matters only below that. The
  datasheet's interval is a minimum gap between interrupts; under QEMU a
  burst throttled to 250 a second took more interrupts than its intervals
  (32 for 24), as if the message postponed to an interval's end were
  followed at once by the next, so the test allows two an interval.
* **Link:** STATUS.LU and SPEED (10, 100 or 1000 Mb/s; 0 while down). The
  "other" handler only notes a change; the thread reads STATUS and reports
  it once. A renegotiation that is over before the thread looks shows only
  a new speed: that is a change too.

The e1000e takes an MMIO write (TDT) per frame sent, which QEMU handles at
once; it sends about two thirds as many frames a second as virtio-net,
whose notifications are suppressed while QEMU's transmit half runs, and
needs no transmit interrupts at all in a burst (QEMU has finished each
frame by the time the write returns).

Measured (OPOS-METRIC `net_frames`, QEMU/TCG): on virtio-net 20,000
frames of 1514 bytes come in at about 65,000 a second (98 MB/s) with 8
interrupts per thousand frames, and go out at about 24,000 a second
(36 MB/s; the test writes every byte of every frame) with 2 per thousand;
a 60-byte frame goes to the peer and back in about 210 µs on average. On
the e1000e, in the same runs, frames come in as fast (about 64,500 a
second) with 8.5-12.5 interrupts per thousand, go out at about 15,500 a
second (23 MB/s) with none, and the round trip is within 10% of
virtio-net's.

### Buffers and copies

* **Receive:** device buffer → (one copy by the `net` thread) → the
  socket's receive buffer (TCP's byte ring, or UDP's queue of datagrams)
  → (one copy, outside the stack's lock, see below) → the program.
* **Send:** the program → (one copy) → the socket's send buffer → (one
  copy as each segment is built) → the device's slot. TCP keeps the bytes
  in its send buffer until they are acknowledged, so a retransmission
  copies them again; there is no list of packets in flight.
* Socket buffers have Windows's default sizes (SO_RCVBUF and SO_SNDBUF, to
  be measured in piece 5) and the receive window grows by auto-tuning (piece
  4) up to a cap. They are charged to the process, as pipe quotas are, and
  all of the stack's buffers together (socket buffers, reassembly, held
  packets) stay under one eighth of RAM: beyond that, received data that
  would need more memory is dropped and the sender retransmits.
* Packets in the stack are never chains of buffers: a frame is parsed as
  a borrowed slice and built in place in a transmit slot. The loopback
  interface queues whole frames (owned copies) for the `net` thread, so
  a send on loopback never re-enters the stack from inside itself.

### The network thread, locking and timers (piece 1 built the thread, piece 2 the lock and the timers)

* **One stack, one lock, one thread** (for Phase 6). The whole of
  `opos-net`'s state is one object behind a sleeping mutex. The `net`
  kernel thread (above user threads' priority) drains the devices, the
  loopback queue and the expired timers, all under that lock. A program's
  send takes the lock in its own thread, appends to the send buffer and
  lets TCP transmit at once, so a send costs no thread switch. Splitting
  the lock (per connection) and one thread per queue and processor come
  later, when the figures show contention.
* **Nothing that can fault or wait for another process runs under the
  lock.** Data for a program is copied out of the socket's buffer into a
  kernel buffer under the lock (at most 64 KiB at a time) and written into
  the program's memory after the lock is released; requests that complete
  (`io::Irp`: their status block, event, APC or completion packet) are
  collected while the lock is held and completed after it is released.
  The same holds for user memory read by a send. (Writing into another
  process's memory can fault and read a file from disk; the Phase 5 review
  found the spin-lock version of this mistake in the window manager.)
* **Time** is the kernel's monotonic clock (the TSC) in microseconds,
  passed into `opos-net` with each call; the crate never reads a clock, so
  the host tests run it on simulated time and every timer can be tested
  exactly. The crate keeps its deadlines (retransmission, delayed ACK,
  persist, keep-alive, TIME_WAIT, neighbour and ARP resolution and
  ageing, reassembly, DHCP's T1, T2 and lease, router and prefix
  lifetimes, DAD) in one binary heap with lazy removal and returns the
  earliest after every call; the `net` thread sleeps until then or until
  it is woken. With no traffic and no deadline it does not run: an idle
  network costs no timer interrupts, as the rest of the kernel.
* **Piece 1** built the thread (`net::start`, priority 11, above user
  threads and below the display and raw input threads at 12) and its
  wake-up (`net::wake`, safe in interrupt handlers: a flag and a wait
  queue). It drains each interface in turn, receive up to `BUDGET` (64)
  frames into the interface's `Sink` (the stack from piece 2; a test's
  while it runs; with none the frame is counted as unclaimed), reclaims
  transmissions, reports link changes, and goes round again while any
  device had a full budget or `rearm` found more.
* **Piece 2** put the stack behind the lock: `kernel/src/net/mod.rs`
  keeps `opos-net`'s `Stack` and the interfaces in one `sched::Mutex`.
  Each device's interface has the stack as its `Sink` (a received frame
  takes the lock once; a link change goes to `Stack::set_link`); frames
  the stack sends are written straight into the device's transmit slot
  under the lock (`Devices`, the stack's `Driver`: a full ring is
  reclaimed once, then the frame is dropped and counted). After draining
  the devices the thread calls `net::poll`: the timers that are due and
  up to 64 loopback datagrams run, and the thread sleeps until the
  stack's next deadline (`WaitQueue::wait_timeout`) or until a device or
  a caller wakes it; a call that makes a deadline earlier than the one
  the thread sleeps for wakes it (`net::wake_needed`). The thread stores
  that time under the stack's lock at the end of its pass, so a call
  after the pass compares with the time it will sleep to (until piece 5
  it stored it after the release, and a datagram queued between the two
  waited for the next timer; waking the thread for any work already due
  instead cost loopback TCP two thirds of its speed, the thread taking
  the lock for one pass after another during a transfer). With nothing to do and no deadline it
  sleeps without a timer. `net::with` is the one way in: it runs a
  closure on the stack and then, with the lock released, writes leases to
  the registry, logs, wakes waiting sockets (one wait queue and a
  sequence number for the kernel's own sockets) and records events for
  whoever waits on them (`net::wait_event`). The timer heap is
  `opos_net::timer`: one deadline per owner (an interface's neighbour
  cache, its addresses, its DHCP client, reassembly), lazy removal, and
  the heap rebuilt if stale entries ever outnumber live ones eightfold.
  The tests of piece 1, which drive a device directly, take the
  interface away from the stack while they run (`net::pause`, `resume`).

### Interfaces, addresses and configuration (piece 2 built)

Each device is an interface with an index (the loopback interface is 1,
as on Windows), a LUID, a GUID (made the first time a MAC address is seen
and kept in the registry) and a name ("Ethernet", "Ethernet 2", ...;
"Loopback Pseudo-Interface 1"). Its configuration is read from where
Windows keeps it,
`HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{GUID}`
(`EnableDHCP`, `IPAddress`, `SubnetMask`, `DefaultGateway`, `NameServer`),
and the DHCP client writes its results there under Windows's names
(`DhcpIPAddress`, `DhcpSubnetMask`, `DhcpDefaultGateway`,
`DhcpNameServer`, `Lease`, `LeaseObtainedTime`, ...), so the last address
is known for INIT-REBOOT. The host name is the registry's `Hostname` value
under `Tcpip\Parameters` (sent in DHCP's option 12). Booted from the ISO
the registry is volatile, so this lasts until the next boot.

The kernel shell's `net` command shows interfaces, addresses, routes,
neighbours, sockets and counters (piece 1: the interfaces, their devices,
links and counters); `ping` sends echoes. Programs get the
same through iphlpapi (piece 11).

**What piece 2 built** (`kernel/src/net/config.rs`). An adapter is found
by its MAC address under the network class,
`HKLM\SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}\NNNN`,
whose values are Windows's (`NetCfgInstanceId`, the GUID, upper-case
and random, version 4, from the kernel's generator; `NetLuidIndex`;
`*IfType` 6; `DriverDesc`) and OpOS's own `OpOSMacAddress` (how the key
is found again; Windows finds its adapters by their device instance).
The first time a MAC is seen the key is made (`NNNN` the first number no
key has, so a gap in the numbering is filled and never makes two adapters
share a key), with the connection's name under `Control\Network\{4D36E972-...}\{GUID}\Connection\Name`.
The LUID is the interface type in bits 48-63 and the index in bits
24-47, as NET_LUID packs them; Ethernet indices start at 32768 (the build
PC's `netsh interface ipv4 show interface` shows "ethernet_32768"), the
loopback interface is type 24, index 0. The interface's key under
`Tcpip\Parameters\Interfaces\{GUID}` is made with `EnableDHCP` 1 when
missing; `IPAddress`, `SubnetMask` and `DefaultGateway` (REG_MULTI_SZ)
configure it by hand when `EnableDHCP` is 0, and `DhcpIPAddress` is read
back at boot for INIT-REBOOT. A lease is written as Windows writes it
(`DhcpIPAddress`, `DhcpSubnetMask`, `DhcpSubnetMaskOpt`, `DhcpServer`,
`DhcpDefaultGateway`, `DhcpNameServer` space-separated, `DhcpDomain`,
`Lease`, and `LeaseObtainedTime`, `T1`, `T2`, `LeaseTerminatesTime` in
seconds since 1970); a lease that ends (expiry, NAK, DECLINE) leaves
`DhcpIPAddress` "0.0.0.0", as Windows does, while one lost to a down
link is kept. The host name is `Tcpip\Parameters\Hostname`, written
as "OPOS" (with `NV Hostname`) when there is none. The kernel prints
each interface's LUID and GUID at boot.

Addresses have an origin (loopback, by hand, DHCP) and a state: tentative
while they are probed, preferred, or duplicate when another host has
them. Routes have an origin too, and connected routes go with the
address that made them; a route through a gateway goes when no address
is left on the gateway's subnet. Windows's "weak host" receive is off
(netsh says so on the build PC): a datagram is taken only on the
interface whose address it is for.

### Protocols (piece 2 built IPv4, ARP, ICMP, UDP and the DHCP client, piece 3 TCP's connections, piece 4 TCP's throughput and recovery)

Written from the RFCs named in the roadmap's pieces; the values Windows
uses where an RFC leaves a choice were read from the build PC
(`netsh interface tcp show global` and `show supplemental`, Windows 11)
or are measured with probes in the pieces:

* **IPv4:** TTL 128; a routing table by longest prefix (connected
  networks, the default gateway, host routes); fragmentation on output
  when DF is clear, reassembly on input; options are skipped, never
  acted on (source routes are dropped); broadcasts to the interface's
  subnet and 255.255.255.255 are received.
* **ARP:** requests for addresses being resolved are retried three times
  a second apart; a reply that answers nothing asked is not cached unless
  an entry exists (no cache poisoning by unsolicited replies); probes and
  announcements by RFC 5227 when an address is configured; a conflict
  declines a DHCP address.
* **ICMP:** echo answered; destination unreachable, time exceeded and
  parameter problem sent (rate-limited) and received (passed to the
  connection they quote, after the checks of RFC 5927).
* **UDP:** checksums verified (a zero checksum on IPv4 accepted, as RFC 768
  allows), port unreachable sent for closed ports (rate-limited),
  broadcast with SO_BROADCAST.
* **TCP:** RFC 9293 with RFC 5961's challenge ACKs (rate-limited), RFC
  6528's sequence numbers (a keyed hash of the connection's addresses and
  ports with a secret from the kernel's generator, plus a clock), RFC
  6056's port choice, RFC 6298's timer with a 1 s initial and 300 ms
  minimum RTO, delayed ACKs (every second segment, 40 ms), Nagle, the MSS
  option, window scaling, SACK, timestamps when the peer offers them
  (Windows 11 "allows" them and does not offer), CUBIC with HyStart++, an
  initial window of ten segments, PRR, RACK-TLP, path MTU discovery,
  keep-alives (Windows's two hours and one second, to be measured), SYN
  retransmitted four times (Windows 11's "Max SYN Retransmissions"),
  receive-window auto-tuning. Not planned: ECN (off on Windows), TCP Fast
  Open (on in Windows 11, rarely used by programs), SYN cookies, MD5 and
  TCP-AO signatures.
* **DHCP (v4):** the client of RFC 2131 with the options programs and the
  stack need (subnet mask 1, router 3, DNS servers 6, host name 12,
  domain name 15, lease 51, message type 53, server 54, parameter list 55,
  T1 58, T2 59, client identifier 61); broadcast replies asked for (the
  stack has no address yet); retransmissions with RFC 2131's randomised
  back-off.
* **IPv6:** hop limit 128; extension headers in RFC 8200's order with
  unknown options handled by their two high bits; type 0 routing headers
  dropped (RFC 5095); fragments; neighbour discovery with the neighbour
  cache's five states; router lists and the default router; prefixes and
  their lifetimes; SLAAC with three DAD probes (Windows's setting) and
  interface identifiers that are random but kept per interface and prefix
  (RFC 7217's aim; Windows also randomises them), RDNSS. Not planned:
  temporary addresses (RFC 8981; on in Windows), DHCPv6, multicast
  routing, mobile IPv6.
* **Multicast** is joined only for what the stack itself needs (all-nodes,
  solicited-node groups, with MLDv2 reports). IP_ADD_MEMBERSHIP and IGMP
  for programs are left for later.

**What piece 2 built** (`net/stack`, `opos-net`; `wire.rs` the formats,
`arp.rs`, `frag.rs`, `dhcp.rs`, `timer.rs`, `stack.rs`):

* **Ethernet:** frames for our MAC or broadcast, EtherTypes 0x0800 and
  0x0806; frames from our own MAC are dropped (a reflection).
* **ARP:** requests for an address are sent three times a second apart
  (`netsh`: retransmission 1000 ms); then the held packets (three per
  address, the oldest dropped first; 64 in all) are dropped, and an echo
  request among them tells its echo socket "host unreachable" from this
  host, as Windows's ping prints it. An answer keeps an entry reachable
  for a random time between 15 and 45 s (Windows's base reachable time
  30 s), then stale: still used, and the first use sends a unicast
  request; three unanswered and it goes. The merge rule of RFC 826
  updates an entry for any sender, but only a request for one of our
  addresses makes one; announcements (sender and target the same) and
  packets that claim our own addresses make none and are not answered.
  512 entries per interface, stale ones evicted first. Packets waiting
  for an address are kept whole and fragmented when they go.
* **Address conflicts (RFC 5227):** a new address is tentative: three
  probes a second apart (Windows's "DAD transmits 3" and its
  retransmission time; RFC 5227's random waits are not used), used one
  second after the last, then announced twice two seconds apart. A
  probe or claim from another host while it is tentative makes a DHCP
  address declined and a static one a duplicate (never used). An address
  in use is defended with one announcement at most every ten seconds and
  never given up (RFC 5227's third choice); each claim is an event and a
  warning on the console.
* **IPv4:** every header field checked (version, header length, total
  length against what came, which may be followed by link padding, the
  checksum, the reserved flag, a fragment ending past 65,535 bytes,
  options walked within the header); a malformed option draws a
  parameter problem pointing at it; loose and strict source routes are
  dropped (Windows's "dontforward" would deliver them; the design keeps
  them out). Martian sources on a wire (0/8, 127/8, multicast, broadcast,
  reserved, our subnet's broadcast) are dropped. TTL 128, identifiers
  from a counter with a random start, DF clear unless asked for. Routes
  by longest prefix, then metric, then interface index; our own
  addresses and 127/8 go through the loopback interface; the limited
  broadcast goes out of the source address's interface. Fragments of
  the largest multiple of eight that fits the MTU.
* **Reassembly** within the limits of "Hostile packets": fragments kept
  sorted, an exact copy ignored, any other overlap or two different ends
  drop the datagram and the fragments that follow it until its time is
  up; after 60 s a datagram whose first fragment came draws ICMP time
  exceeded (code 1).
* **ICMP:** echo answered from the address it was sent to (not when sent
  to a broadcast address, as Windows); destination unreachable (protocol,
  port), time exceeded and parameter problem sent, never about an ICMP
  error, a broadcast (IP or link), a fragment after the first or a source
  that is not one host's, quoting up to 548 bytes of the datagram, from
  a bucket of ten per interface refilled one per 100 ms. Errors received
  are passed to the socket they quote (the quote's source must be ours
  and its ports or echo identifier a socket's): a UDP socket reports
  port unreachable once as "connection reset" (Windows's WSAECONNRESET
  on UDP) and other errors as unreachable; an echo socket hears them
  with the sequence number. Redirects, timestamps and address masks are
  not acted on.
* **UDP:** checksums checked (zero accepted) and always sent; a datagram whose
  UDP length is shorter than its IP payload ends where the UDP length says. A
  datagram goes to the most specific socket: connected, then bound to the
  address, then bound to 0.0.0.0; broadcasts reach sockets bound to 0.0.0.0.
  Each socket has its own receive buffer (`Stack::udp_set_rcvbuf`, 64 KiB by
  default, 4 MiB at most) with Windows's rule (measured by `sockudp.c`): a
  datagram is taken whole while the socket holds less than the buffer, or
  nothing (so the largest fits even a buffer of 0); more is dropped and
  counted; a smaller buffer drops nothing that is queued. Datagrams that
  receives already wait for do not count, and one without data counts 64
  bytes. With its record of 64 bytes each, what a socket holds never takes
  more than twice the buffer and 68 KiB (`udp_memory`; so datagrams much
  smaller than their records may fill it before Windows's count of bytes
  does), and everything queued, with what waiting receives are about to take,
  never more than the largest buffer's. When receives stop waiting without
  their datagrams (cancelled, or a peek), what the buffer has no room for is
  dropped. Ephemeral ports are drawn at random from 49152-65535 (RFC 6056's
  first algorithm). Sending to a broadcast address needs the broadcast option.
  Sockets are slots with a generation, so a closed socket's handle never
  reaches a new one.
* **The loopback interface** (index 1, 127.0.0.1/8, "Loopback
  Pseudo-Interface 1") carries whole datagrams of up to 65,535 bytes
  (its MTU; Windows's is larger still) in a queue of 1,024 datagrams or
  8 MiB that the `net` thread empties: a send never re-enters the stack.
* **The DHCP client** (`dhcp.rs`, a state machine that returns actions
  for the stack): DISCOVER with the broadcast flag, the client identifier
  (type 1 and the MAC), the host name and the parameter list (mask,
  router, DNS, domain), padded to BOOTP's 300 bytes; retransmitted after
  4, 8, 16, 32 and 64 s, each ±1 s at random (RFC 2131 4.1), with one
  transaction id per exchange; the first valid offer is requested; the
  ACK's address is probed (above), then bound, or declined (DECLINE with
  the address and the server, ten seconds before DISCOVER again).
  RENEWING at T1 unicast to the server, REBINDING at T2 broadcast, the
  next request at half the time left and at least 60 s apart (RFC 2131
  4.4.5); the lease counts from the REQUEST that obtained it; at expiry
  the address goes and the client starts again from DISCOVER. A NAK
  takes the address away at once. A link that goes down takes the
  address away but keeps it for INIT-REBOOT when the link comes back
  (REQUEST with the address, no server identifier, two tries, then
  DISCOVER). Replies count only with our transaction id and hardware
  address, a usable address and (for offers) a server identifier; a
  reply sent to the address being offered (not yet ours) is taken
  while the client is acquiring. Lease times are put in order (T1 < T2 <
  lease, else 0.5 and 0.875 of it); a missing mask is the address's
  class's, a mask that is not contiguous drops the reply.
* **Sockets inside the kernel** (`net::UdpSocket`, `net::Pinger`): bind,
  send, receive with a timeout; echo sockets with an identifier no other
  has. They serve the tests and the shell's `ping`, which prints what
  Windows's ping prints. Programs get sockets in piece 5.

**What piece 3 built** (`net/stack/src/tcp/`: `seg.rs` the segment
format, `conn.rs` one connection, `cc.rs` congestion control, `mod.rs`
the timing, counters and sequence numbers; the sockets in `stack.rs`).
A connection does no I/O, as the rest of the stack: each call carries the
time and leaves the segments to send in a context the stack turns into
datagrams. Addresses are `SockAddr` (an `IpAddr` of either family and a
port) everywhere, and the checksum's pseudo-header is written for both;
since piece 8 both families reach TCP.

* **The state machine** is RFC 9293's, all eleven states, with
  simultaneous open (SYN-SENT to SYN-RECEIVED on a SYN) and simultaneous
  close (CLOSING), and the segment-arrival steps in the RFC's order. In
  SYN-SENT an ACK outside ISS..SND.NXT draws a RST (unless it is one), a
  RST counts only with an acceptable ACK, and a SYN without an ACK means
  a simultaneous open. A refused SYN is sent twice more, 500 ms apart,
  before the connect fails with WSAECONNREFUSED (since piece 13; Windows
  11 tries for about 2 s, measured on 127.0.0.1). In the synchronized
  states the sequence check is
  the RFC's four cases (a zero window takes only a segment at RCV.NXT); a
  segment that fails it draws an ACK (not when it is a RST).
* **RFC 5961:** a RST is acted on only when its sequence number is
  exactly RCV.NXT; one elsewhere in the window draws a challenge ACK, one
  outside is dropped. A SYN in a synchronized state always draws a
  challenge ACK (never a reset). An ACK is acceptable from SND.UNA minus
  the largest window the peer has offered up to SND.NXT; one outside that
  (too old, or for data never sent) is dropped with a challenge ACK.
  Challenge ACKs come
  from a bucket per connection: ten, one more each 500 ms (RFC 5961's
  example of ten in five seconds; Windows's figure is not visible), and
  from a limit for the stack of up to 1,000 a second whose size is drawn
  anew each second (since piece 13: one bucket for the stack let an
  off-path sender count another connection's challenge ACKs, RFC 5961's
  CVE-2016-5696). A SYN that finds a connection in TIME-WAIT opens a new
  one when its timestamp or sequence number is newer (RFC 6191), the new
  ISN above the old connection's.
* **Initial sequence numbers (RFC 6528):** a keyed hash of the four-tuple
  (ChaCha20 under a 256-bit secret from the kernel's generator, the
  addresses and ports chained through it) plus a clock that ticks every
  4 µs. **Ephemeral ports (RFC 6056):** its first algorithm, a random
  port from 49152-65535 that no other TCP socket holds, as UDP does.
* **Retransmission (RFC 6298):** SRTT and RTTVAR with K = 4 and the
  RFC's gains, an RTO of at least 300 ms and at most 60 s (Windows's
  minimum; its initial 1 s), doubled on each timeout; Karn's rule (no
  sample from a segment sent twice); 3 s after a SYN was sent again.
  Retries before the connection ends with a timeout: SYN four (connect
  gives up after 1 + 2 + 4 + 8 + 16 s, as Windows 11's "Max SYN
  Retransmissions 4"), SYN-ACK two, data five (`TcpMaxDataRetransmissions`
  and `TcpMaxConnectResponseRetransmissions`'s documented defaults; not
  measured). A timeout sends again from the oldest unacknowledged byte
  (piece 4: only what the scoreboard holds as lost, which after a
  timeout is everything not acknowledged).
* **Congestion control** (`cc.rs`): the `Congestion` trait (window,
  threshold, and what happens on an ACK, entering and leaving recovery, a
  partial ACK, a timeout) and RFC 5681's Reno with RFC 6582's NewReno
  recovery: slow start and congestion avoidance (counted in bytes), an
  initial window of RFC 5681's two to four segments (piece 4 brought
  Windows's ten with CUBIC, and PRR in place of the window's inflation),
  fast retransmit on the third duplicate ACK. The window does not
  restart after idle (Windows: "Congestion Window Restart disabled").
* **Flow control:** the receive window is the free part of the receive
  buffer (64 KiB, at most 65,535 until window scaling), never shrunk
  (the right edge never moves left), and opened by the receiver's side of
  RFC 9293's silly-window avoidance (a full segment or half the buffer).
  The sender's side: send a segment when it is full, when it holds all
  that is queued and Nagle allows, or when it is at least half the
  largest window the peer has offered. A zero window starts the persist
  timer: one-byte probes on the RTO's back-off, which never end the
  connection while they are answered.
* **Delayed ACKs:** every second segment at once (RFC 5681 asks at least
  every second full one; Windows counts segments too), otherwise after
  40 ms (Windows 11's "Delayed Ack timeout 40ms, frequency 2"); at once
  for out-of-order data, for a segment that fills a hole, for a FIN and
  for a window update; on loopback, for a short segment as soon as the
  program has read all there is (since piece 13: Nagle's short segment
  waited 40 ms for the delayed ACK of the one before, where Windows
  delivers at once; an ACK at once for every loopback segment let each
  short write go alone, nothing outstanding for Nagle to merge behind,
  and bulk loopback TCP sent 2.5 times the segments). **Nagle** (on unless TCP_NODELAY): a
  short segment waits while data is unacknowledged.
* **Out of order:** data inside the window is kept in at most 256
  separate ranges per connection (a segment that would make more is
  dropped), merged as holes fill, and acknowledged at once with a
  duplicate ACK.
* **Options:** MSS sent on SYN and SYN-ACK (the interface's MTU less 40:
  1460 on Ethernet); 536 when the peer sends none (RFC 9293), at least 64
  whatever it says. Other options were skipped until piece 4 (below).
* **Closing:** FIN after the queued data; FIN-WAIT-2 waits 120 s for the
  peer's FIN once the socket is closed; TIME-WAIT is 2 MSL = 120 s
  (`TcpTimedWaitDelay`'s default) and is taken back early (oldest first)
  when the stack runs out of room for a new connection. A connection
  in TIME-WAIT does not hold its port against a new bind, its socket
  closed or not (since piece 8, as Windows: piece 7 found a listener
  refused beside one; piece 13 measured the socket still open). Closing a socket
  with unread data, or getting data after it was closed, resets the
  connection (RFC 9293 3.10.4 and 2525). **Keep-alives** (when asked
  for): after two hours idle, then each second, ten unanswered and the
  connection ends (`KeepAliveTime`, `KeepAliveInterval` and Windows's ten
  probes). ICMP port, protocol and host unreachable end a connection
  only in SYN-SENT (RFC 5461's advice); elsewhere they are soft errors.
* **Listeners:** a backlog of up to 200 (Windows's cap), a connection
  joining the accept queue once established. A SYN to a full backlog is
  refused with a RST (as Windows refuses one); half-open connections are
  limited to 1,024 for the stack, the oldest dropped first (no SYN
  cookies). A closed listener resets the connections not yet accepted.
  A port held by a listener on 0.0.0.0 and one on a specific address may
  coexist; a SYN goes to the connection, then the specific listener, then
  the wildcard. A segment for nothing draws RFC 9293's RST.
* **Sockets inside the kernel** (`net::TcpSocket`): bind, listen, accept,
  connect, send and receive with timeouts, shutdown, abort, close (which
  finishes on its own); the shell's `net` lists TCP connections with
  their state and the counters. Programs get them in piece 5.

**What piece 4 built** (TCP's throughput and recovery, all in
`net/stack/src/tcp/` and `stack.rs`, written from the RFCs; the kernel
socket interface piece 5 builds on is unchanged).

* **Options (RFC 7323, RFC 2018):** a SYN offers MSS, a window shift and
  SACK-permitted, laid out as Windows lays them (MSS, NOP, window scale,
  NOP, NOP, SACK-permitted); timestamps are answered when the peer's SYN
  offers them and never offered (Windows 11's "allowed"). The shift is
  the smallest that lets the largest receive buffer auto-tuning may reach
  (16 MiB) be offered: 8. A SYN's window is never scaled, and scaling
  holds only when both sides sent the option. With timestamps: TS.Recent
  is updated only by a segment covering Last.ACK.sent, PAWS drops a
  segment whose TSval went back (with an ACK), a segment without a
  timestamp is dropped (not a RST), and RTT samples come from TSecr (every
  ACK, Karn's rule not needed); the clock is the connection's own
  microseconds over 1,000 plus an offset from its ISS. SACK blocks
  (three with timestamps, four without) name the out-of-order ranges, the
  one just changed first, then the others by recency; a duplicate
  segment is reported as a D-SACK (RFC 2883).
* **The scoreboard** replaces go-back-N: each segment in flight is a
  record (start, length, time sent, times sent, SACKed, lost), so
  retransmission resends exactly what is lost and a segment resplits when
  the MSS shrinks. The pipe is RFC 6675's: bytes sent less those SACKed
  and those deemed lost, plus those sent again. A peer without SACK gets
  NewReno (RFC 6582) on the same scoreboard: the third duplicate ACK
  marks the first segment lost, a partial ACK the next, and each
  duplicate ACK counts a segment as delivered for PRR.
* **Loss detection, RACK-TLP (RFC 8985):** a segment sent before the most
  recently delivered one, by more than the reordering window, is lost;
  the window is a quarter of the minimum RTT (0 in recovery until
  reordering is seen), widened by each D-SACK round and kept 16 rounds; a
  timer fires for segments still within it. A tail-loss probe goes after
  2·SRTT (plus 200 ms for a single segment, the delayed-ACK allowance)
  when SACK is on: new data if the window allows, else the last segment
  again; a probe that repaired a loss counts as a congestion event (RFC
  8985 7.4).
* **Recovery (RFC 6937's PRR)** paces what is sent during recovery:
  proportionally to what is delivered while the pipe is above ssthresh,
  then slow start up to it (the "SSRB" bound); the first segment of
  recovery goes at once. Recovery ends when the ACK passes the point it
  began at; the window then is ssthresh, and that ACK grows nothing.
* **CUBIC (RFC 9438)** is the controller (`Timing::congestion`; Reno
  stays for tests): β 0.7, C 0.4, fast convergence, the Reno-friendly
  estimate (α = 3(1-β)/(1+β)), K and W(t) in fixed point (an integer cube
  root by bisection over 128-bit values, time in microseconds); a timeout
  starts again from slow start with W_max and K kept as the RFC says.
  **HyStart++ (RFC 9406)** leaves the first slow start when a round's
  minimum RTT rises by an eighth (clamped to 4-16 ms), with conservative
  slow start (growth divided by 4) for five rounds before avoidance, and
  back to slow start if the RTT falls again. The initial window is ten
  segments (RFC 6928's min(10·MSS, max(2·MSS, 14,600))).
* **Path MTU discovery (RFC 1191, RFC 5927's checks):** every TCP datagram
  carries DF. ICMP "fragmentation needed" is believed only when the
  quoted segment's sequence number is in flight for a connection, the
  MTU is below the quoted datagram's size and at least 576 (an MTU of 0,
  from routers older than RFC 1191, picks the next plateau of its section
  7). The stack keeps the path MTU per destination (256 entries, 10
  minutes, the oldest dropped first) and new connections take it at once;
  a connection's MSS falls, and segments in flight that no longer fit
  are sent again in pieces at once, without a congestion response.
* **Buffers that tune themselves:** the receive buffer starts at 64 KiB
  and, once a round trip as the receiver measures it (the time a window's
  worth takes to arrive, or TSecr), doubles towards twice what the
  program read in the last round when that was over half the buffer
  (Dynamic Right-Sizing's rule); the send buffer grows to twice the
  congestion window. Both stop at their maximum (16 MiB) and come out of
  a budget for the whole stack (64 MiB beyond the starting sizes),
  returned when a connection ends. A program that sets SO_RCVBUF or
  SO_SNDBUF fixes that buffer, as on Windows.
* **Checksum offload:** TCP's checksum is left to the device when it can
  do it (`Driver::transmit_l4`, falling back to software), a received
  segment whose checksum the device checked is not summed again
  (`Stack::receive_checked`), and loopback computes and checks no TCP
  checksum (nothing between the two ends can damage it).
* `TcpInfo` and the shell's `net` show the threshold, the controller and
  its phase (slow start, conservative slow start, avoidance, recovery),
  the buffers, the shifts, SACK and timestamps; the counters gained SACK
  recoveries, tail-loss probes and the losses they repaired, D-SACKs
  received, PAWS drops, segments without timestamps, path MTU updates
  and refusals, and receive-buffer growth.

**What piece 8 built** (IPv6: `net/stack/src/ip6.rs` the formats and the
walk of the extension headers, `frag6.rs` reassembly, `nd.rs` the
neighbour cache, `stack/v6.rs` the rest; `addr.rs` gained `Ipv6`):

* **Packets:** the fixed header (no jumbograms); extension headers walked
  in RFC 8200's way: hop-by-hop options only first, unknown options by
  their two high bits (skip, drop, parameter problem, parameter problem
  unless multicast), a routing header with segments left a parameter
  problem pointing at its type (type 0 included, RFC 5095), at most 8
  headers, unknown next headers a parameter problem pointing at the field
  that names them. ICMPv6 errors are never sent about an ICMPv6 error, a
  redirect or a packet cut before its type, the chain read without
  judging it (`ip6::upper`), and are rate-limited by the interface's
  bucket. UDP over IPv6 needs its checksum (RFC 8200 8.1): a zero one is
  dropped. Checksums of IPv6 traffic are computed in software (no device
  offload yet).
* **Fragments:** reassembly reuses IPv4's limits; an overlap drops the
  whole packet silently (RFC 5722), a middle fragment whose length is not
  a multiple of 8 is a parameter problem pointing at the payload length, a
  first fragment without the whole header chain is code 3 (RFC 7112), a
  fragment beyond 65,535 points at its offset, an atomic fragment is
  delivered as is (RFC 6946); a first fragment left alone for 60 s is time
  exceeded (code 1). Sending fragments to the path MTU with a random
  identification per packet (RFC 7739).
* **Neighbour discovery** (`nd.rs`): RFC 4861's five states, three
  multicast solicitations a second apart while incomplete, stale after
  the reachable time (random between half and one and a half times the
  base, 30 s, or the advertisement's), five seconds of delay, then three
  unicast probes; held packets (whole, before fragmentation) as ARP's;
  when a neighbour never answers, an echo socket hears "address
  unreachable" (type 1 code 3) from this host and a datagram socket the
  same error, as Windows reports them. Advertisements' router, solicited
  and override flags handled as the RFC's table; a router that stops
  being one leaves the router list. Every message needs hop limit 255 and
  code 0; router advertisements come from link-local addresses only; an
  option of length 0 refuses the whole message.
* **Routers and prefixes:** the default router list (8), on-link prefixes
  (16) and their lifetimes, an advertisement's MTU (1280 up to the
  device's), hop limit, reachable time and retransmission timer;
  redirects (256 destinations) only from the current first-hop router for
  that destination, to a link-local target or to the destination itself
  (on-link). Next hop: a redirect, else the longest on-link prefix, else
  the first default router that is not known to be unreachable.
* **Addresses:** a link-local address on every Ethernet interface when
  IPv6 is enabled on it (`Stack::enable_ipv6`, with a secret), SLAAC
  addresses from prefixes with the A flag and length 64; interface
  identifiers by RFC 7217 (a ChaCha20-keyed hash of the prefix, the MAC
  address and the DAD counter with the secret), never a reserved one (RFC
  5453), formed again up to three more times after a duplicate (RFC 7217's
  IDGEN_RETRIES). Duplicate address detection by RFC 4862: three probes a
  second apart (the setting the roadmap asked for) after a random delay
  of up to a second, from ::, the address tentative meanwhile (it
  receives nothing but neighbour discovery); a duplicate is an
  advertisement for it or another host's probe. Lifetimes with the
  two-hour rule; a deprecated address is used only when nothing better
  is; when the valid lifetime ends the address goes (`Address6Gone`).
  Router solicitations once the link-local address is ready, three, four
  seconds apart, until an advertisement comes. `::1` on loopback.
* **DNS servers** from RDNSS options (RFC 8106; 8 kept, each with its
  lifetime) join DHCP's in `Stack::dns_servers`, for the resolver of
  piece 7; `Event::Dns6` reports changes.
* **MLDv2** (RFC 3810): reports to ff02::16 with the router alert, hop
  limit 1, from the link-local address (from :: before it is ready, RFC
  3590): CHANGE_TO_EXCLUDE twice a second apart on joining a group
  (solicited-node groups of every address; all-nodes is never reported),
  CHANGE_TO_INCLUDE on leaving, MODE_IS_EXCLUDE records in answer to a
  query (which needs the router alert and hop limit 1), at a random time
  within its maximum response delay.
* **Path MTU** (RFC 8201): packet too big lowers the path MTU of the
  destination (never below 1280; above the link's is ignored), TCP's
  segments follow (MSS = path MTU - 60; a peer without the MSS option is
  taken as 1220).
* **Source and destination selection** (RFC 6724): rules 1, 2, 3, 5, 6 and
  8 for the source (same address, scope, avoid deprecated, outgoing
  interface, label, longest matching prefix), rules 1, 2, 3, 6, 8 and 9
  to sort destinations (`Stack::sort_destinations`, for getaddrinfo),
  with the default policy table, which is Windows's.
* **Sockets:** `Family` is IPv4, or IPv6 with or without IPv4
  (IPV6_V6ONLY, on by default as on Windows, set only before a bind). A
  dual-stack socket's IPv4 peers are IPv4 addresses in the stack; AFD
  maps them to `::ffff:a.b.c.d` for the program. A dual-stack TCP
  listener on `[::]` takes IPv4 connections the IPv4 sockets do not; a
  bind conflicts with another family's only where the two overlap. UDP
  and TCP sockets are now indexed by port (`udp_ports`, `tcp_ports`), and
  free sockets kept on a list, so a connect or a bind no longer looks at
  every socket.
* The shell's `net` shows each interface's IPv6 addresses (state and
  lifetimes), MTU, routers, prefixes, DNS servers and neighbours, and
  IPv6's counters; `ping` takes IPv6 addresses and prints as Windows's
  does for them (no bytes or TTL). The registry keeps the secret
  (`Tcpip6\Parameters\OpOSStableSecret`, made at the first boot) and
  honours `DisabledComponents` (bit 0x10: no IPv6 on the network
  interfaces).

### Sockets: AFD endpoints (piece 5 built the endpoints, their control codes and the poll; piece 6 event select and the other waiting requests)

A socket is a file object opened with `NtCreateFile` on
`\Device\Afd\Endpoint`, with the address family, type and protocol in its
extended-attribute buffer (Windows passes them the same way, in its own
layout); `kernel/src/net/afd.rs` keeps the endpoint. Every other call is
`NtDeviceIoControlFile` with OpOS's own control codes in
`opos_winabi::afd` (as the console's are in `opos_winabi::console`): bind,
connect, listen, accept, receive, send, receive-from, send-to,
disconnect, poll, event select, enumerate events, options, names,
address-list sort, transmit file. `NtReadFile` and `NtWriteFile` on a
socket are receive and send. No new system calls.

What piece 5 built (`kernel/src/net/afd.rs`, `kernel/src/syscall/socket.rs`,
`opos_winabi::afd`): the open packet (an extended attribute named
`OpOSAfdOpenPacket`: family, type, protocol, flags), and the codes BIND,
CONNECT, LISTEN, ACCEPT, RECV, SEND (both with a `Transfer`: flags, buffer,
the address and its length for the datagram calls), SHUTDOWN, GET_NAME,
GET_PEER, GET_OPTION, SET_OPTION (the options the kernel keeps, numbered by
OpOS; ws2_32 maps Winsock's levels, names and lengths onto them), POLL,
CLOSE (SO_LINGER's wait) and INFO (family, type, protocol, state). Every
length is checked before anything is read; a socket's code on a handle that
is not a socket is STATUS_INVALID_DEVICE_REQUEST (ws2_32's WSAENOTSOCK). An
address of another family than AF_INET is STATUS_INVALID_ADDRESS
(WSAEAFNOSUPPORT). Since piece 8 a socket is AF_INET or AF_INET6: an
AF_INET6 socket's addresses are SOCKADDR_IN6 (28 bytes, ACCEPT's reply
40 bytes), IPv4-mapped addresses on a socket with OPT_V6ONLY off, a
link-local address's scope id its interface; an address shorter than
the socket's family needs is STATUS_BUFFER_TOO_SMALL (WSAEFAULT).

* **The service.** The stack lists the sockets whose state changed
  (`Stack::take_ready`, at most 1,024, then "any may have"); `net::with`
  hands the list to `afd::note_ready`, and `afd::service` (run by the
  `net` thread after each poll and by every socket call once it has
  released its locks) moves on each such endpoint's waiting requests and
  polls. An endpoint's own lock is a sleeping mutex taken before the
  stack's, never after; the service only tries it, and an endpoint whose
  lock is held is looked at again by the holder's own call to the
  service. Data is copied out of the stack under its lock into a kernel
  buffer, and the caller's memory is written after.
* **Readiness** is read from the stack when asked (a poll), not kept:
  receive (data, or an ICMP error a datagram socket will report), send
  (the endpoint holds less than SO_SNDBUF; a datagram socket always), disconnect (the
  peer's FIN), abort (a reset, an aborted connection), connect, connect
  failed, accept, and close (the endpoint went while the poll waited).
  ws2_32's select maps them onto its three sets (write: send only;
  connect stays set while connected and says nothing about room).
* **Errors as Windows reports them**, measured: a receive whose buffer
  cannot be written while data waits aborts the connection
  (WSAECONNABORTED here, WSAECONNRESET at the peer); data that comes after
  SD_RECEIVE aborts it too; a reset after the peer's FIN is an abort; a
  datagram socket reports one WSAECONNRESET for each ICMP port
  unreachable it was sent (up to 16 kept); a connect that failed is tried
  again with a new connection on the same address when the program
  connects again; a non-blocking connect's failure stays in SO_ERROR, a
  blocking one's does not.
* **Sending.** What the stack's send buffer does not take, the endpoint
  holds, and the send is done, while the endpoint holds less than
  SO_SNDBUF; a send is taken whole however large (measured: a non-blocking
  send of 4,000,000 bytes on loopback is taken, the next is
  WSAEWOULDBLOCK until the peer reads; up to 4 MiB here). Past that a
  blocking send waits until less than SO_SNDBUF is held ahead of it, and
  SO_SNDBUF 0 makes every send wait for the stack. Before a send is
  refused or made to wait, the loopback queue (the `net` thread's work)
  runs in the call: Windows delivers on loopback within the send, so a
  sender there fills its peer's buffer before its own counts as full. A shutdown of sending
  goes after the sends held; a graceful close leaves them to the service,
  which gives them to the stack and then closes the connection (measured:
  the peer reads them all after closesocket returned). SO_LINGER with a
  timeout waits for the endpoint's sends to reach the stack, not for the
  peer's acknowledgment: Windows returns at once when what is left fits
  its transport's buffer, then resets the connection if the time runs out.
* **Charging.** SO_RCVBUF and SO_SNDBUF (64 KiB each by default, as on
  Windows, any value kept as set) are charged to the process that made the
  socket, as commit (`AddressSpace::charge_kernel`), and all sockets
  together to at most an eighth of memory; a size larger than the default
  grows TCP's buffers in the stack (up to 4 MiB each), a smaller one
  leaves them. A UDP socket's SO_RCVBUF, small or large, is its queue's
  limit in the stack (a negative one counts as the largest, as on
  Windows), and it is charged what that queue may take (`udp_memory`);
  after the option is made smaller, what is still queued stays charged
  until it is received.

What piece 6 added (`kernel/src/net/afd/events.rs`, `mswsock.rs`):

* **Overlapped transfers.** RECV and SEND take a vector of WSABUFs
  (`XFER_VECTOR`) and say when the caller has an OVERLAPPED
  (`XFER_OVERLAPPED`): such a request waits even on a non-blocking
  socket, as on Windows. Cancelling one receive cancels every receive
  waiting on the socket (measured); a receive pending when the socket
  closes ends with STATUS_CONNECTION_ABORTED (kernel32's 1236), and the
  peer gets a reset. A truncated datagram completes with
  STATUS_BUFFER_OVERFLOW (WSAEMSGSIZE). WSARecvMsg gives RECV its WSAMSG
  as the output buffer: the kernel writes the control length (0) and the
  flags (MSG_TRUNC) there with the datagram, before the request completes,
  however late it comes; a request that fails leaves them (measured by
  `sockmsx.c`). A receive that would wait, and a
  poll, first let the loopback queue run, since Windows delivers on
  loopback within the send.
* **The event-select record** (EVENT_SELECT, ENUM_EVENTS) lives in the
  endpoint: from the first selection on, events are recorded whether
  selected or not, and enumeration clears only the selected ones. FD_READ
  is recorded on each arrival and again after a receive or peek that
  leaves data; FD_ACCEPT likewise; FD_WRITE with the connection, a
  datagram socket's bind, and after a send that would block once all that
  was sent is acknowledged; FD_CONNECT with its error when a connect ends;
  FD_CLOSE when the peer's FIN arrives (0) or the connection resets
  (WSAECONNABORTED). Each change found by the service (`events::observe`)
  sets the event when the recorded events meet the selected ones.
  Selecting makes the socket non-blocking (FIONBIO 0 is then
  WSAEINVAL); accepted sockets inherit the selection; closing signals
  nothing. WSAAsyncSelect selects through the same code with
  `SELECT_ASYNC` and no event.
* **AcceptEx** (ACCEPT_INTO) names the accept socket, which must be a
  fresh TCP socket (or one DisconnectEx left for reuse); it is always
  left pending, takes the next connection into that socket's endpoint
  (and the first data if the buffer has room for it), and writes the
  local and remote SOCKADDRs at the start of their slots after the data
  (in the accept socket's family: an IPv4 peer of a dual-stack listener
  is IPv4-mapped).
  The socket has no names until SO_UPDATE_ACCEPT_CONTEXT. Closing the
  listener or the accept socket cancels it. **ConnectEx** (CONNECT_EX)
  needs a bound socket, connects, sends its data and completes with the
  bytes sent; the peer's name waits for SO_UPDATE_CONNECT_CONTEXT.
  **DisconnectEx** (DISCONNECT) shuts the sending side; with
  TF_REUSE_SOCKET it completes once the connection has ended, and the
  endpoint goes back to bound with its old names, ready for AcceptEx or
  ConnectEx. **SIO_KEEPALIVE_VALS** (KEEPALIVE_VALS) sets the connection's
  own keep-alive times in the stack.
* **Readiness** reports the peer's FIN as soon as it arrives (disconnect,
  with data still unread), and a connection closed without an error is
  not an abort (WSAPoll: POLLHUP without POLLERR).

* **The endpoint** holds the family, type and protocol, its state
  (open, bound, listening, connecting, connected, closing), a reference to
  its protocol control block in `opos-net` (an index with a generation, so
  a stale one is never followed), its options, its readiness (readable,
  writable, out-of-band data, accept, connect, close, connect failed,
  address list changed), the event-select record (an event object, the
  events asked for, the events and errors recorded since the last
  WSAEnumNetworkEvents), and the requests waiting on it.
* **Requests that wait** (a receive with no data, a send with a full
  buffer, an accept with nothing queued, a connect in progress, a poll)
  are `io::Irp`s owned by the endpoint (`io::Owner`), so completion,
  cancellation (CancelIo, CancelIoEx, a thread or process ending),
  completion ports, APCs and `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` behave
  as they already do for pipes. A request on a non-blocking socket that
  would wait fails at once (WSAEWOULDBLOCK). Data that is there completes
  the call at once, reported the way Windows reports it (the pieces
  measure it).
* **Accept** makes a new endpoint and a handle in the caller's process;
  AcceptEx takes a socket the program made and may also receive the first
  data. The listen backlog is the program's value, capped as Windows caps
  SOMAXCONN.
* **Poll** (select and WSAPoll) is one request over many handles with a
  timeout: it registers on each endpoint and completes at the first change
  of readiness or at the timeout, and cleans up every registration
  whichever way it ends.
* **Closing.** When the last handle to a socket closes (closesocket is
  CloseHandle in the end), the endpoint closes: gracefully (queued data,
  then FIN) unless SO_LINGER says otherwise (a zero timeout resets the
  connection; a timeout is waited for by closesocket's CLOSE code, and
  the close is abortive if the data was not sent by then); its waiting
  requests complete as cancelled, except a receive, which ends with
  STATUS_CONNECTION_ABORTED and resets the connection, as Windows does
  (measured: WSAECONNABORTED in the thread that waited, WSAECONNRESET at
  the peer); a socket duplicated into another process lives until both
  have closed it. The connection may outlive the endpoint (FIN_WAIT,
  TIME_WAIT) inside the stack.
* **Addresses** are SOCKADDR_IN and SOCKADDR_IN6 as Windows lays them out,
  their lengths checked before anything is read.

Windows's own AFD control codes are private to its Winsock DLLs, so OpOS's
need not match them. Programs that open `\Device\Afd` themselves to call
its poll control code directly (libuv, which Node.js uses, and Rust's
`mio`, under Tokio) will not work: that interface's layout is documented
only by third-party projects, so it is left out until it can be measured
on Windows without them.

### Winsock and iphlpapi (piece 5 built ws2_32's Berkeley calls and wsock32, piece 6 the asynchronous calls and mswsock)

* **ws2_32.dll** keeps the process's Winsock state (WSAStartup's count,
  the version asked for, WSANOTINITIALISED before it), turns each call
  into control codes on the socket's handle, and maps the statuses that
  come back to WSA errors with a table measured on Windows (as
  `opos_rtl::error` maps NTSTATUS to Win32 errors), kept in the thread's
  last error as Windows does (WSAGetLastError is GetLastError). Its
  Berkeley functions keep Windows's export ordinals (some programs import
  them by number; the ordinals are read from the host's DLL as `dumpbin
  /exports` shows them; `win/ws2_32/build.rs` lists every export with its
  number, so none gets one of the linker's choosing). Blocking calls issue
  the request with the thread's own event (kept in the TEB's WinSockData)
  and wait on it; SO_RCVTIMEO and SO_SNDTIMEO are that wait's timeout
  followed by a cancel (WSAETIMEDOUT), and so is select's timeout. The
  option table (levels, names, which kind of socket has each, BOOL,
  BOOLEAN and int lengths) and the conversions (`inet_addr`'s BSD forms,
  `inet_pton`'s strict ones, RFC 5952 text with Windows's choice of when
  an IPv4 part is written) are Windows's as `sock*.c` measured them
  (since piece 8 `sock6.c`: AF_INET6 sockets take and give SOCKADDR_IN6,
  shorter buffers are WSAEFAULT, an address of the other family
  WSAEFAULT or WSAEAFNOSUPPORT as Windows says; IPV6_V6ONLY reads as a
  BOOLEAN on UDP and a BOOL on TCP, and an AF_INET socket keeps it
  without effect). `fd_set` is Windows's (a count and an array of handles,
  FD_SETSIZE 64 unless the program defines it), and select ignores
  `nfds`. Since piece 6 the overlapped calls (`overlapped.rs`) issue
  the request with the caller's OVERLAPPED as its status block, its
  event (none to the port when the handle's low bit is set), a
  completion routine as an APC, or the socket's completion port, and
  report WSA_IO_PENDING; WSAGetOverlappedResult reads the status block.
  WSAAsyncSelect (`asyncsel.rs`) is a helper thread of ws2_32: it waits
  on one kernel POLL over every socket selected that way (cancelled and
  issued again when the table changes), posts the messages with user32's
  PostMessageW (loaded when first needed, so the kernel never calls
  user32) in Windows's order (FD_CONNECT, FD_ACCEPT, FD_READ, FD_OOB,
  FD_WRITE, FD_CLOSE), and keeps Windows's rule that a message is not
  posted again until its re-enabling call (a receive, an accept, a send
  that would block, WSAAsyncSelect itself). WSAPoll (`poll.rs`) is the
  same POLL with entries that are not sockets reported as POLLNVAL. The
  rest of WSAIoctl, WSADuplicateSocket (the handle duplicated into the
  other process, in dwProviderReserved) and WSAEnumProtocols are in
  `ioctl.rs`. Name resolution calls into dnsapi. No layered service
  providers: WSAEnumProtocols lists the built-in TCP and UDP entries,
  IPv4's then IPv6's.
* **mswsock.dll** has the extension functions (AcceptEx, ConnectEx,
  DisconnectEx, TransmitFile, GetAcceptExSockaddrs, WSARecvMsg,
  WSASendMsg), which programs usually get through WSAIoctl's
  SIO_GET_EXTENSION_FUNCTION_POINTER rather than by import; both work.
  As measured, the pointers WSAIoctl gives are not mswsock's named
  exports (AcceptEx, GetAcceptExSockaddrs, TransmitFile and WSARecvEx
  are exported by name with Windows's ordinals): they are exports without
  names, which ws2_32 looks up by ordinal. WSARecvMsg and WSASendMsg only
  call ws2_32, whose WSARecvMsg has an ordinal past Windows's and no name.
  TransmitFile reads the file
  into a buffer and sends head, file and tail as one SEND (the kernel
  copies what it sends in the call); with TF_DISCONNECT it then issues
  the DISCONNECT with the caller's OVERLAPPED.
* **wsock32.dll** is Winsock 1.1's DLL: forwarders to ws2_32 with its own
  ordinals (and to mswsock for the functions it had, from piece 6);
  getsockopt, setsockopt, recv and recvfrom are its own code, which
  imports ws2_32's by ordinal (Winsock 1.1's IP-level option numbers
  differ; OpOS has none yet, so they pass the call on).
* **iphlpapi.dll** asks the kernel for interfaces, addresses, routes
  and connection tables through control codes on an AFD socket of its
  own and fills Windows's structures (IP_ADAPTER_ADDRESSES, MIB_IF_ROW2,
  MIB_IPFORWARD_ROW2, ...) with Windows's rules for buffer sizes and
  errors. IcmpSendEcho is an echo request the stack sends and matches on
  behalf of the caller (programs get no raw sockets: SOCK_RAW fails with
  WSAEACCES, as it does for a program that is not an administrator on
  Windows). Built by piece 11: see
  [iphlpapi, the network tools and the Network page](#iphlpapi-the-network-tools-and-the-network-page-piece-11-built).

### Name resolution (piece 7 built)

`dnsapi.dll` (`win/dnsapi`, at 0x7FFB_1000_0000) holds the stub
resolver; its messages, cache, hosts file, address order and the resolver
itself are `opos-dns` (`net/dns`, no_std, `forbid(unsafe_code)`, tested on
the host with a simulated transport and clock). ws2_32's resolver calls
(`win/ws2_32/src/resolver.rs`) ask dnsapi through `DnsQuery_UTF8`; dnsapi
imports nothing of ws2_32 (it speaks to AFD endpoints itself), so neither
DLL loads the other in a cycle. Windows measured with `dnsquery.c` and
`dnsgai.c` (each with its own DNS server on 127.0.0.1, named in DnsQuery's
pExtra) and with probes in the session's scratchpad:

* **Messages** (RFC 1035, AAAA by RFC 3596, EDNS(0)'s OPT by RFC 6891)
  are parsed as hostile input: every length and offset checked, at most 64
  records a section, a compression pointer only to an offset below every
  one read so far for that name (so no loop and no forward reference),
  names of at most 255 bytes and labels of 63, one OPT only in the
  additional section, owned by the root, and the message read to its
  exact end. Names are kept uncompressed in wire form and compared without
  case.
* **Order of sources**, as Windows: the empty name (the computer's
  addresses; loopback's when it has no other, as offline); an address as
  text (itself, TTL 604800; IPv4 text asked as AAAA is
  ERROR_INVALID_NAME); `localhost` and any name under it (127.0.0.1 and
  ::1, TTL 1200, the name as given), the computer's own name with or
  without the suffix (its addresses) and the reverse names of its
  addresses (its name, with the owner's final dot added), all in the
  question section (Section 0) as Windows marks them; then the hosts file
  (`C:\Windows\System32\drivers\etc\hosts`, re-read when what the
  process read is a second old, at most 1 MiB); then the process's cache;
  then DNS. A single-label name without a final dot gets the DNS suffix
  (the registry's `Domain`, else DHCP's option 15, the first interface's
  that has one). LLMNR, mDNS and NetBIOS names are not planned.
* **The servers** come from the kernel through AFD's `RESOLVER` control
  code (numbered 64, apart from piece 6's codes; any socket's handle):
  each interface's static `NameServer`, else its lease's option 6, in
  interface order, each tagged with its interface; the usable addresses
  (loopback flagged); the host name; the suffix; asked again when what
  the process has is a second old. Since piece 8 each interface's
  IPv6 servers from router advertisements (RDNSS) follow its IPv4 ones,
  and its ready IPv6 addresses (::1 flagged loopback) follow its IPv4
  ones, so getaddrinfo's RFC 6724 sort has both families' sources and
  the computer's own name answers AAAA with them (a link-local one with
  its interface as scope id, as Windows gives it).
* **A query** has one random id and one socket bound to a random port of
  the dynamic range (RFC 5452; a port in use is tried again, then the
  stack's choice) for all its retries, as Windows keeps them. A datagram
  counts only if it comes from the address and port of a server this
  query asked (and that has not failed), is a response with the id and
  repeats the question (name ignoring case, type, class); anything else
  is dropped and the wait goes on. The schedule is Windows's: the first
  adapter's first server; after 1 s each adapter's first; after 3 s and
  7 s every server; ERROR_TIMEOUT (1460) after 11 s (Windows measured
  with two silent servers also sends to the second server 25 ms after the
  first; OpOS does not). SERVFAIL, REFUSED and NOTIMP take that server out
  and the next is asked at once; when all fail the first server's code is
  the error (9002, 9005...), even if another server only stayed silent.
  NXDOMAIN (9003) and an answer without records of the type (9501) end the
  query when all servers are one adapter's; with several adapters they
  rule out that adapter's servers only, the others are asked at once and
  their records win (Windows's documented rule for multi-homed machines;
  it matters in the harness, where slirp's server says NXDOMAIN to names
  only the peer knows). A truncated answer is asked again over TCP of the
  same server (RFC 7766, as Windows); DNS_QUERY_ACCEPT_TRUNCATED_RESPONSE
  takes it as it is, and a truncated answer with no records is then
  DNS_ERROR_BAD_PACKET (9502), as measured. A FORMERR to a query with
  EDNS(0) is asked again without it. Queries advertise EDNS(0) with 1232
  bytes (Windows 11 measured sends no OPT record; the larger answers over
  UDP are worth it, and the FORMERR fallback covers old servers).
* **CNAME chains** are followed within the answer (at most 8, loops
  refused); an answer that stops at an alias is the chain, without a
  query for the alias, as Windows does (the server asked recursed). The
  records keep the answer's order; one RRset's records get the smallest
  TTL of the set, as Windows reports them.
* **The cache** is the process's (Windows's DNS client is a service with
  one cache for the machine; OpOS has no services yet), shared by its
  threads under a lock held only to look or store: answers no longer than
  their TTL (at most a day), negative answers for the SOA's TTL or
  minimum, whichever is less (RFC 2308; at most 15 minutes, none without
  an SOA), 256 names, the expired evicted first, then the soonest to
  expire. A cached answer's TTL counts down.
* **DNS_RECORD lists** are Windows's x64 layout, each record one heap
  block with its strings (ANSI, UTF-8 or UTF-16 as the call was; the
  charset in Flags); wDataLength as Windows reports it (A 4, AAAA 16, PTR
  and CNAME 8, MX 16, TXT 8 + 8 a string). DnsRecordListFree and DnsFree
  free them; a NULL results pointer is allowed.
* **getaddrinfo, GetAddrInfoW and GetAddrInfoExW** follow Windows's
  rules as `dnsgai.c` measured them: WSANOTINITIALISED before WSAStartup;
  numeric hosts with ai_flags 4 (AI_NUMERICHOST); `inet_addr`'s BSD forms
  ("127.1", "0x7f.1") only with AI_NUMERICHOST, otherwise a DNS name;
  IPv4 text with AF_INET6 only with AI_V4MAPPED; a numeric scope ("%5")
  on IPv6 text; no node: loopback, or the unspecified addresses with
  AI_PASSIVE (IPv6 first); AI_CANONNAME with no node is WSAEINVAL;
  services from Windows's services file as a built-in table (tcp and
  udp), numbers read as `strtol` reads them ("65536" is 0, "-1" 65535,
  "80 " an error); WSAESOCKTNOSUPPORT, WSAEAFNOSUPPORT and
  WSATYPE_NOT_FOUND where Windows gives them; the canonical name is the
  computer's for localhost, the text itself for numbers (GetAddrInfoW's
  with the port, as measured). Results are sorted by RFC 6724's rules 1,
  2, 5, 6, 8 and 9 (rule 9 also between IPv4 addresses, as Windows) with
  the default policy table, the source of each destination from the
  interfaces' addresses. GetAddrInfoExW with an OVERLAPPED completes
  before it returns: it sets the result, signals the event, calls the
  completion routine and returns WSA_IO_PENDING; FreeAddrInfoExW frees.
* **getnameinfo and GetNameInfoW**: the computer's own addresses and
  loopback are its name; others are a PTR query; NI_NUMERICHOST,
  NI_NAMEREQD, NI_NOFQDN, NI_NUMERICSERV and NI_DGRAM as Windows; a
  buffer too small is error 122 (ERROR_INSUFFICIENT_BUFFER), as measured.
  **gethostbyname**, **gethostbyaddr** and **gethostname**: the `hostent`
  is the thread's, as on Windows (the last result of each thread, freed
  by its next; slots for 128 threads at once, kept by the TEB's thread
  id).

`net_dns_peer` (the network step) runs `w32dns.exe` against the peer's
DNS server on 192.0.2.1 and 192.0.2.2 (`xtask/src/netpeer/dns.rs`, its
own encoder, written apart from `opos-dns`): A, AAAA, a chain, NXDOMAIN,
SERVFAIL and the next server, a lost reply retried at 1 s, a truncated
answer over TCP, forged answers (another id, source port, question,
source address) ignored, the cache's countdown, getaddrinfo with the
lease's server and suffix on a machine with slirp's server as well.

### iphlpapi, the network tools and the Network page (piece 11 built)

**The kernel's side** (`kernel/src/net/view.rs`, the codes in
`opos_winabi::afd`). Five control codes on any AFD socket, numbered 80-84
apart from the sockets' 1-20 and the resolver's 64:

* `NET_STATE`: a 32-byte header (the room needed, the counts, a change
  counter) and fixed-size records of the interfaces (index, type, LUID,
  GUID, MAC, MTU, flags, speed, gateway, DHCP server and lease times as
  FILETIMEs, counters, the connection's name, the adapter's description,
  the DNS suffix), their addresses (with Windows's prefix and suffix
  origins and DAD states: loopback 2/2, by hand 1/1, DHCP 3/3, IPv6
  link-local 2/5, SLAAC 4/5), routes and DNS servers (DHCP's, then the
  registry's `NameServer`, then RDNSS). The routes are drawn in Windows's
  shape from what the stack knows, not read from its table: the loopback
  interface's 127.0.0.0/8, 127.0.0.1/32, 127.255.255.255/32, 224.0.0.0/4
  and 255.255.255.255/32 (protocol 2, metric 256, the host routes marked
  loopback), each address's subnet, host and broadcast routes, the
  default route through the gateway (protocol 3, metric 0, immortal with
  the lease's lifetime under DHCP), and for IPv6 ::1/128, fe80::/64, each
  address's /128, the router advertisements' prefixes and routers and
  ff00::/8, sorted by family, destination and prefix. The answer is cut
  to the caller's room; the header always fits and says how much is
  needed, which is how iphlpapi grows its buffer.
* `NET_SOCKETS`: TCP sockets other than closed or only bound ones, and
  bound UDP sockets, with their process and creation time. AFD records
  who made each stack socket (`afd::owners`); a connection its program
  closed keeps its process while it finishes (`SocketId::is_or_closed`:
  `tcp_close` gives the connection the next generation), as Windows still
  lists a closed connection in FIN_WAIT_2 under its process; one in
  TIME_WAIT has none (0), and a socket the kernel made has the System
  process's 4.
* `NET_ECHO`: an echo request (family, destination, source, TTL or hop
  limit, DF, timeout, data of up to 65,535 bytes) sent through the
  kernel's pinger (`Stack::echo_send_with`, which now takes the TTL and
  the source) and its reply, matched by sequence number, waited for until
  the timeout (killable). The reply's status is Windows's IP_STATUS
  (success, timed out, unreachable codes from ICMP errors, packet too
  big); a source that is not the machine's is STATUS_INVALID_ADDRESS_COMPONENT
  (iphlpapi's ERROR_INVALID_NETNAME).
* `NET_WAIT_CHANGE`: waits (at most 60 s, killable) until the change
  counter moves past what the caller saw; the counter moves after each
  of the stack's events and link changes.
* `NET_CONFIGURE`: applies an interface's configuration as the registry
  holds it: with `EnableDHCP` 1 the static addresses go and the DHCP
  client starts; with 0 the client stops (`Stack::disable_dhcp`, which
  takes its address and routes away) and `IPAddress`, `SubnetMask` and
  `DefaultGateway` are added. The loopback interface and unknown indexes
  are STATUS_INVALID_PARAMETER. The same values are read at boot, so a
  configuration applied and saved is the one the next boot has.

**iphlpapi.dll** (`win/iphlpapi`, at 0x7FFB_2000_0000) reads those
answers and lays out Windows's structures in two passes (measure, then
write), so every size rule is exact: GetAdaptersAddresses (IPv6
addresses first, the loopback interface last with its site-local DNS
servers fec0:0:0:ffff::1-3 in zone 1, prefixes from the on-link routes,
gateways from the default routes; GAA_FLAG_SKIP_FRIENDLY_NAME is ignored,
as by Windows 11), GetAdaptersInfo (IPv4 adapters only, lease times as
time_t), GetNetworkParams (600 bytes and 48 per further DNS server),
GetIfTable2(Ex) and GetIfEntry2(Ex) (the LUID wins over the index),
FreeMibTable, GetIpForwardTable2, GetBestRoute2 (longest prefix, then
metric, with the source address chosen as the stack chooses it; a source
not the machine's is ERROR_INVALID_NETNAME), GetExtendedTcpTable and
GetExtendedUdpTable (every table class, sorted by local address and port
when asked, the module classes' rows without module information),
if_nametoindex and if_indextoname, the ConvertInterface* family (names
like "ethernet_32768" made from the LUID alone, as Windows makes them,
even for interfaces that do not exist; aliases found by a case-insensitive
prefix, as measured), IcmpCreateFile and Icmp6CreateFile (an AFD socket
of the family), IcmpSendEcho, IcmpSendEcho2(Ex), Icmp6SendEcho2 (with an
event or an APC routine the call returns ERROR_IO_PENDING and a thread
of iphlpapi's waits for the reply, then sets the event or queues the APC
to the caller's thread), IcmpParseReplies and Icmp6ParseReplies,
NotifyIpInterfaceChange (the initial notification on the calling thread
before it returns, once per family; later ones from a thread that waits
on NET_WAIT_CHANGE) and CancelMibChangeNotify2. Every rule was measured
on Windows 11 by probes and is kept by the `iphlp*.c` tests: which
argument errors come first, ERROR_BUFFER_OVERFLOW against
ERROR_INSUFFICIENT_BUFFER, what is written on failure (a short ICMP
reply buffer gets IP_GENERAL_FAILURE in its status; a timeout of 0 gets
nothing), which last-error values `if_nametoindex` and
`if_indextoname` leave. `OpOSConfigureInterface(index)` is OpOS's own
export, for Settings: NET_CONFIGURE.

**The tools** (`desktop/nettools`, console programs on the public calls
only, so they run on Windows too): `ping` (-t, -a, -n, -l, -f, -i, -v,
-w, -4, -6; Ctrl+Break shows the statistics and goes on, Ctrl+C shows
them and stops; Windows's lines and statistics), `ipconfig` and
`ipconfig /all` (the labels dotted to column 37 as Windows's are; the
loopback interface left out; lease times from GetAdaptersInfo, as OpOS
has no time zones, in UTC), `netstat` (-a, -n, -o, -p, -r as `route
print` lays it out, -e, an interval). They are OpOS's own programs: the
first line of `ipconfig` says "OpOS IP Configuration", the usage texts
are shorter, and `ipconfig /release`, `/renew` and the DNS cache
options are not there (Settings changes the configuration). Without
`-n`, netstat names remote addresses through the resolver and ports
through the services table; local addresses stay numeric.

**Settings' Network page** (`desktop/settings/src/network.rs`): the
first adapter's state (from GetAdaptersAddresses: connected or not, the
MAC, IPv4 addresses with their masks, gateways, DNS servers, IPv6
addresses, refreshed every second) and its IPv4 configuration:
Automatic (DHCP) or Manual (address, mask, gateway) and DNS servers.
Apply checks what was typed (a unicast address, a contiguous mask, not
the subnet's own or broadcast address, a gateway on the subnet, at
most three DNS servers), writes Windows's values (`EnableDHCP`;
`IPAddress`, `SubnetMask`, `DefaultGateway` as REG_MULTI_SZ, "0.0.0.0"
under DHCP; `NameServer` comma-separated), saves the hive at once
(RegFlushKey) and calls `OpOSConfigureInterface`. `settings /network
dhcp` and `settings /network static ADDRESS MASK [GATEWAY] [DNS,...]`
do the same without a window. Tests: the five `iphlp*.c` programs
compared with Windows; `w32afd.exe` throws hostile arguments at the five
codes; the GUI test's `terminal-ping`, `terminal-ipconfig`,
`terminal-netstat`, `settings-network` and `settings-network-static`
(the desktop's machine has a virtio-net adapter on slirp, and
`opos.ipv6secret` on the command line fixes the stable IPv6 addresses'
secret); the install test sets a static address through `settings
/network static`, sees it in `net` at once and again after a reboot.

### The App Store and the installer (piece 12 built)

```
 store.exe (window)   oppkg.exe (console)          both user mode, on Win32
          └──────┬──────┘
 opos-pkgsys (desktop/pkgsys): the System and Connector below on kernel32,
   advapi32 and ws2_32; the store's settings and trusted keys from HKLM
 opos-pkg (desktop/pkg, no_std + alloc): ZIP read and write, deflate,
   manifests and catalogues, signatures, repositories (http: and folders),
   the installer and its recovery; no I/O of its own
 opos-http (net/http, no_std + alloc): an HTTP/1.1 client with no I/O of
   its own: requests out, bytes in, a response or an error
 opos-inflate (desktop/inflate): inflate, zlib, CRC-32, Adler-32 (moved out
   of opos-image, which uses it)
 opos-crypto (crypto/): SHA-512 (FIPS 180-4), Ed25519 (RFC 8032)
```

**Crypto.** `sha512.rs` is FIPS 180-4's SHA-512, checked against NIST's
examples, a million `a`s, and 21 digests Windows's own SHA512 class
computed over lengths around the padding's edges. `ed25519.rs` is RFC
8032's Ed25519: the field modulo 2^255-19 in five 51-bit limbs with
128-bit products, points in extended coordinates with the RFC's
addition and doubling formulas, the constants (d, sqrt(-1), the base
point) computed once from their definitions and checked against the
RFC's decimal values. Signing handles secrets in constant time: scalar
multiplication is double-and-add-always with a masked select, scalars are
reduced modulo L bit by bit with a masked subtraction, and the expanded
secret is wiped when the key is dropped. Verification refuses S at or
above L and a non-canonical point encoding, and checks the cofactored
equation [8][S]B = [8]R + [8][k]A. Tested with RFC 8032's vectors (TEST
1, 2, 3, 1024 and SHA(abc)) and with every single-bit change to the key,
message and signature refused.

**Formats.** A package is a ZIP file (PKWARE's APPNOTE: stored and
deflated entries, no encryption, no ZIP64, no multi-disk) holding
`opos-package.txt` and the app's files:

```
name=Hello                 the folder under Program Files; letters, digits, - _ .
version=1.1                numbers separated by dots, compared as numbers (1.2 = 1.2.0)
display=Hello App          the launcher's and Uninstall key's name
publisher=OpOS tests
command=helloapp.exe       what the launcher starts, a file in the package
description=The App Store's test app.
```

The reader takes the central directory as the truth and checks each
entry's local header against it: names relative, no `.` or `..` component, no device names (`CON`,
`NUL`, `COM1` ...), no characters Windows refuses, none ending in a dot or
a space, at most 160 characters (so
`C:\Program Files\<name>\` plus the name stays under MAX_PATH); no two
entries with one name (ignoring case) or overlapping data; sizes and
CRC-32 checked as each entry is extracted; 4,096 entries, 128 MiB an
entry and 256 MiB in all at most. Backslashes in names are taken as
slashes, because Windows PowerShell 5.1's `Compress-Archive` writes them.
The writer (`store-pack`) uses its own deflate: LZ77 on hash chains and
one block of the fixed Huffman codes, which every inflater reads; dates
are a fixed 2026-01-01 so a package is the same bytes every time.

A repository is a folder, on a web server or a disk, with `catalog.txt`,
`catalog.sig` and each package with its signature beside it:

```
opos-catalogue 1
repository=OpOS apps       the repository's name, always the same
serial=1798761600          higher in every catalogue it publishes (a u64)

[Hello]
version=1.1
display=Hello App
publisher=OpOS tests
description=The App Store's test app.
file=hello-1.1.zip
size=5723
sha512=<128 hex digits>
```

**Signatures and trust.** A signature file is text: `opos-signature 1`,
`key <64 hex digits>`, `signature <128 hex digits>`. What is signed is
`OpOS signed file 1\0`, the kind (`catalogue` or `package`), `\0`, and
the SHA-512 of the file, so a package's signature never passes for a
catalogue's. The store downloads the catalogue (1 MiB at most) and its
signature, refuses it unless the key is one this system trusts and the
signature verifies, and only then reads it. A package must have the size
and SHA-512 the signed catalogue gives, then its own signature must
verify by a trusted key, then its manifest's name and version must be
the catalogue's. Nothing is unpacked before all of that.

**Old catalogues.** A signature says who made a catalogue, not that it is
the latest: whoever controls the server or the network could replay an
old one and so hide updates. So `serial` and `repository` are required
in the signed text, and a system remembers the last catalogue it
accepted from each repository (`opos-pkg`'s `replay.rs`): a lower serial
is refused, and so is a second catalogue with the same serial (the
SHA-512 is remembered too).

* *The key* is the repository's location as the settings or `/repo` give
  it. No server has a say in it (a redirect moves a download, not the
  key), so nothing sent can reach a fresh memory; and repositories at
  different places cannot block each other, as they would with the
  signing key as the key, since one key may sign several. The signed name
  is remembered with it: with one key signing several repositories,
  another one's catalogue served here would pass every other check, and
  its serial could lock the real one out. For a folder the name is part
  of the key instead, because sticks holding different repositories take
  the same drive letter.
* *The value*: `HKLM\SOFTWARE\OpOS\Store\Catalogues` holds one REG_SZ a
  repository, `serial=N sha512=HEX repository=NAME`, named by the first
  16 bytes of the key's SHA-512 (value names ignore case, locations do
  not). One value is written whole or not at all, and flushed. It is
  written before the catalogue is used, and only after its signature has
  verified; if it cannot be written the catalogue is refused.
* *Damage*: a value that does not read back exactly refuses that
  repository's catalogues and names itself in the message, until someone
  deletes it: read as "nothing remembered" it would let a replay in.
* *Two programs*: `store.exe` and `oppkg` both load through
  `Signed::accept`, which compares and writes holding the mutex `OpOS
  Store catalogues`, so the serial never goes down.
* *Going back on purpose* is publishing the older content with a higher
  serial.
* *Limits*: the first catalogue from a location is taken as it comes, and
  a server that keeps serving the last accepted one is not noticed
  (catalogues do not expire).

The keys a system trusts are the REG_SZ values (64 hex digits each, any
value name) of `HKLM\SOFTWARE\OpOS\Store\TrustedKeys`, and the release
key built into `opos-pkg` from `desktop/pkg/keys/release.pub` when that
file holds one. The repository's file holds no key yet: the user makes
the real key offline (`cargo xtask store-key new FILE`, which refuses to
write inside the repository) and commits only its public half. The test
key (`desktop/pkg/keys/TEST-KEY-NOT-SECRET.seed`, public half
`test.pub`) is public by design: the harness writes it into the
registry of the images it tests and nothing else trusts it.
`cargo xtask store-pack` and `store-sign` make and sign packages and
catalogues; `desktop/pkg/keys/README.md` says how.

**HTTP.** `opos-http` is sans-I/O: `request()` makes the bytes of a GET
(Host, `Connection: close`, no body), a `Parser` is fed what the socket
gives and returns the status, headers and body. It reads RFC 9112's
message framing: Content-Length (one value, or repeated equal values),
chunked (chunk extensions skipped, trailers read and dropped), or the
body to the connection's close; a response with both Transfer-Encoding
and Content-Length, an unknown transfer coding, 101, or bytes after the
end of the message is refused; 1xx responses are skipped. Limits: the
head 64 KiB and 100 lines, the body the caller's limit (a catalogue's 1
MiB, a package's size from the catalogue). `get()` follows 301, 302,
303, 307 and 308 to the same host and port only, five at most. The
store's connector (`opos-pkgsys`) is Winsock: getaddrinfo, connect, and
15-second send and receive timeouts. Repositories can be `file:` paths
or plain folder paths too, read with the same size limits.

**Installing.** `opos-pkg`'s installer works through a `System` trait
(files and registry), so the host tests run it on a system in memory
that can stop after any operation, and the store and `oppkg` on kernel32
and advapi32. The folders are the truth and the registry follows them:

* **Install** unpacks into `<Program Files>\.opos-staging\<name>`, the
  manifest last, and renames the folder to `<Program Files>\<name>`: a
  rename is one step, so the app is there whole or not at all. Then the
  registry: `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\<name>`
  with Windows's values (DisplayName, DisplayVersion, Publisher,
  InstallLocation, DisplayIcon, UninstallString and QuietUninstallString
  as `oppkg.exe remove "<name>"`, InstallDate, EstimatedSize, NoModify,
  NoRepair) and OpOS's (OpOSPackage, OpOSLauncher, OpOSRepository), and
  the launcher's entry `HKLM\SOFTWARE\OpOS\Shell\Programs\<display>`
  (Command, Package). An app whose display name another program already
  has in the launcher is refused before anything changes.
* **Update** moves the old folder to `.opos-old\<name>`, the new one in,
  writes the registry, deletes the old folder.
* **Remove** renames the folder to `.opos-removing\<name>` (the app is
  gone at once), deletes its keys, then the folder.
* **Recover**, before every operation and when the store or `oppkg`
  starts, finishes or undoes what an interruption left: staging deleted,
  an old version moved back if its new one never arrived or deleted if
  it did, a removal finished, and the registry rewritten from each app
  folder's manifest (and entries without a folder deleted). The host
  test cuts the power after every single operation of an install, an
  update and a removal and checks that recovery leaves either the old
  state or the new one, never a mix.
* **Failures** that are no interruption (a full disk, a file in use) run
  recovery before they are reported, so nothing half done waits for the
  next operation; a host test fails every single operation once.
* **An app that is running** cannot be updated or removed: the kernel
  does not move a folder with a file open in it, and a running program's
  file is. The move is tried for 5 seconds (a program that has just ended
  may hold its file a moment longer); then the operation is refused with
  "Hello App is running, or one of its files is open: close it and try
  again", and the app is as it was.

`%ProgramFiles%` (`C:\Program Files`, set by the kernel's default
environment since this piece) is the root.

**The programs.** `store.exe` lists the catalogue (name, version, status
as installed, update available or not installed, publisher), filters it
as the search box is typed in, shows the chosen app's description, and
installs, updates and removes with a progress bar (downloading,
checking, installing); refusals are shown in red in the details and in a
message box. It reads its repository from `HKLM\SOFTWARE\OpOS\Store`
value `Repository` (or `/repo URL` on its command line). Everything that
may take time runs on a worker thread that posts its progress to the
window: recovery and loading the catalogue (at the start and on Refresh;
a server may take a minute to fail), installs, updates and removals. The
window answers meanwhile, with its buttons off; its caption says
"Loading" while a catalogue loads, and a refreshed list stays until the
new one is there. Closing it while a catalogue loads ends the program at
once (nothing is half done then); during any other work it closes when
the work has ended. `oppkg.exe`:
`list`, `search TEXT`, `installed`, `install NAME|FILE.zip`, `update
[NAME]`, `remove NAME`, `recover`, `keys`, each taking `/repo URL`; exit
code 0, 1 (refused or failed) or 2 (usage).

### Hostile packets

Every parser takes its input as hostile: lengths and offsets are checked
before they are used (slices with `get`, no indexing that can panic),
nothing recurses, every loop is bounded by the input's size, and every
table has a size limit with a rule for what happens when it is full. The
host tests feed each parser mutated and truncated packets (with valid
checksums, so the mutations reach the parsers behind them) and require no
panic, no hang and no allocation beyond these limits:

| What | Limit |
| --- | --- |
| Frames | 14 to 1514 bytes received (virtual devices and slirp do not pad short frames to 60), padded to 60 when sent; anything else is dropped and counted |
| ARP and neighbour caches | 512 entries per interface, stale ones evicted first; 3 packets held per address being resolved, 64 in all |
| IPv4 and IPv6 reassembly | 64 datagrams at once, 64 fragments and 64 KiB each, 1 MiB in all; 60 s to finish; overlapping fragments drop the datagram; IPv6's header chain must be whole in the first fragment |
| IPv6 extension headers | 8 at most, options walked within their header's length |
| ICMP and ICMPv6 errors sent | rate-limited by a token bucket per interface; never in answer to an ICMP error, a broadcast or multicast, or a non-first fragment |
| ICMP errors received | acted on only when the quoted header matches a connection (and, for TCP, a sequence number in flight); a path MTU below 576 (IPv4) or 1280 (IPv6) is ignored |
| TCP listen queue | the program's backlog (capped), and 1,024 half-open connections in all, the oldest dropped first |
| TCP out of order | only within the receive window, and at most 256 separate ranges per connection |
| TCP RST and SYN | in-window but not exact: a challenge ACK, rate-limited |
| TCP retransmissions | SYN four times, SYN-ACK twice, data five times (Windows's defaults), each after the RTO doubles (60 s at most); then the connection ends with a timeout |
| UDP | each socket's queue holds what SO_RCVBUF allows (4 MiB at most) and one datagram more; the rest is dropped |
| NDP | messages need hop limit 255 and code 0; router advertisements only from link-local addresses; an option of length 0 refuses the message; 8 routers, 16 prefixes, 16 addresses, 32 groups and 256 redirects per interface, 8 DNS servers |
| DHCP | the reply must match the transaction id and hardware address; options walked within the message (option overload followed once); lease times put in order (T1 below T2 below the lease) |
| DNS | 512 bytes over UDP without EDNS(0), 1232 with it, 65,535 over TCP; names of 255 bytes and labels of 63; compression pointers only to earlier bytes; 64 records read per section; CNAME chains of 8 |
| HTTP (the store) | the head 64 KiB and 100 lines at most, a chunked body's size lines and trailer the same; a body no longer than the caller allows (the catalogue 1 MiB, a package its catalogue entry's size); five redirects, to the same host and port only; 15-second send and receive timeouts |
| ZIP (the store) | 4,096 entries, 128 MiB an entry, 256 MiB in all; names of 160 characters; entries' data in order and not overlapping; each entry inflated into exactly its stated size |
| Memory | socket buffers charged to their process; everything the stack holds under one eighth of RAM |

Random numbers that an attacker must not guess (sequence numbers, ports,
DNS ids, DHCP transaction ids, interface identifiers) come from the
kernel's ChaCha20 generator, seeded from RDSEED and RDRAND where the
processor has them and from TSC jitter otherwise.

**The kernel's random numbers (piece 1 built).** `opos-crypto`
(`crypto/`, no_std, `#![forbid(unsafe_code)]`) has ChaCha20 as RFC 8439
defines it (tested on the host against the RFC's quarter-round, block and
encryption vectors, sections 2.1-2.4 and appendices A.1 and A.2) and the
generator: a `Pool` that XORs each 32-byte piece of input into a 256-bit
key and replaces the key with the first half of a ChaCha20 block under it
(one-way; each bit of input reaches the whole key), and a fast-key-erasure
`Generator` (eight blocks per refill under the key and a zero nonce, the
first 32 bytes the next key at once, every byte wiped from the buffer as
it is handed out). `kernel/src/random.rs` seeds it at boot from up to 64
bytes each of RDSEED and RDRAND, 4,096 TSC deltas around a small piece of
work whose length depends on the last delta, and the time of day; it
reseeds itself (hardware bits and 64 more deltas) after each MiB of
output. `random::fill`, `u64` serve the kernel (the installer's GUIDs
already); `OpGenRandom` (system service 90) serves user mode: advapi32's
`RtlGenRandom` (`SystemFunction036`), the C runtimes' `rand_s` and a new
`bcrypt.dll` (`BCryptGenRandom` with the system's preferred generator, an
RNG provider handle or the RNG pseudo-handle, and
`BCryptOpen`/`CloseAlgorithmProvider`, their errors as measured on
Windows). The old generator of `opos-rtl` (RDRAND, else xorshift) is gone.

### Testing the network (piece 1 built the peer and named every run's devices, piece 2 the network step, piece 3 the peer's TCP and the TCP service, piece 4 the link model and the peer's SACK and path MTU)

* **Host tests** (`cargo xtask test`'s host step): `opos-net`, `opos-dns`,
  `opos-http`, `opos-crypto` and `opos-pkg`. Scripted exchanges are
  written out packet by packet (the bytes sent, the bytes expected). Two
  `opos-net` stacks are joined by a simulated link with a seeded random
  plan of losses, duplicates, reordering and delays, on simulated time,
  and must deliver byte-exact streams; a failing seed is printed so it
  can be replayed. Mutated packets of every protocol go through a whole
  stack. Crypto is checked against the RFCs' and NIST's vectors.
* **Two peers in QEMU.** The network step runs QEMU with two devices: one
  on `-netdev stream` to the harness's **peer** (`xtask/src/netpeer/`), one
  on `-netdev user` (**slirp**, QEMU's user-mode network: an independent
  TCP/IP implementation with its own DHCP server, which reaches the host's
  real sockets through 10.0.2.2 and the host's port forwards). Then the
  same run with the two device models swapped, so both drivers meet both
  peers. Nothing needs installing or changing on the host (no TAP device,
  no bridge, no firewall rule).
* **The peer** reads and writes Ethernet frames on a TCP connection from
  QEMU (each frame preceded by its length as four big-endian bytes). The
  link is lossless and ordered, so frames are lost, duplicated, delayed or
  reordered only where a script says so: the tests are deterministic. Its
  encoders and decoders are written apart from `opos-net`'s, from the
  RFCs, as the harness's PNG reader is apart from `opos-image`; it has
  scripts for each protocol (exact frames to send, frames expected with
  the fields that must match), a DHCP server, a DNS server (UDP and TCP),
  router advertisements and a scripted TCP endpoint. A test in the guest
  asks for a script with an `OPOS-NETPEER <script>` line on the serial
  port; the harness runs it and answers on the serial port with its
  verdict, as it injects input for `OPOS-INJECT`.
* **Services on the host** (`xtask/src/netsvc.rs`, Rust's standard
  library, on 127.0.0.1 ports chosen at run time): TCP echo, a TCP source
  and sink of a given size, UDP echo, and an HTTP server for the store's
  test repository. The guest reaches them through slirp at 10.0.2.2; the
  harness passes the ports on the kernel command line and in the C tests'
  arguments.
* **Every QEMU run names its network devices.** The q35 machine adds an
  e1000e on slirp when nothing is said, so the runs that need no network
  get `-nic none`, and only the network step, the C tests and the
  desktop's store scenes get devices. (Piece 1: `qemu::Qemu::command`
  always passes `-nic none`; the runs that want devices add `-netdev` and
  `-device` arguments of their own.)
* **What piece 1 built.** `xtask/src/netpeer/` (`frame.rs`: the stream's
  framing, Ethernet II headers, the test frames' pattern; `mod.rs`: the
  peer and its scripts; both host-tested, the peer against a client that
  plays QEMU). QEMU connects to the peer with `-netdev
  stream,server=off,addr.host=127.0.0.1` and the guest's device is
  `virtio-net-pci,id=opos-net0,disable-legacy=on,mac=52:54:00:12:34:56`.
  For now the peer is on the kernel self-tests' machine (and the
  interactive shell's, for `net`); the network step with slirp and the
  swapped device models comes with piece 2 and piece 9. Scripts so far:
  `rx-lengths`, `tx-lengths`, `rx-burst`, `tx-burst`, `echo`, `link
  up|down` (QMP `set_link` on `opos-net0`), `expect-none` and `drain` (each
  network test starts by emptying the peer's queue, so a failed test does
  not spoil the next). Frames that are not test frames (EtherType 0x88B5)
  are skipped and counted: the firmware's own network drivers send a few
  (IPv6 and the like) before OpOS starts. The verdict goes back on the
  serial port as `netpeer: <verdict> |<length>`: QEMU's serial input on
  Windows drops bytes the UART refuses, so the guest checks the length
  and asks again with `OPOS-NETPEER-AGAIN` (and the kernel's UART now
  interrupts at 14 bytes or after its character timeout rather than at
  every byte, so it refuses far fewer).
* **What piece 9 changed.** One peer for each device model the harness
  tests (`netpeer::MODELS`: virtio-net and e1000e), each on its own
  stream link: link `n`'s device is `opos-net<n>` on backend `peer<n>`,
  with the harness's MAC address plus `n` in its last byte (52:54:00:12:34:56
  and :57), which is how the guest's tests find a device's peer. A test
  names the peer after the first word, `OPOS-NETPEER@<n> <script>` (no `@`
  is peer 0). The kernel self-tests' machine has both devices
  (`opos.expect_nics=2`) and every network test runs on each, as the
  desktop's scenes run on both display back ends. New scripts: `rx-to MAC
  SEQ LEN` (a test frame to another address, broadcast or a multicast
  group) and `echo-ipv4 N`, which checks each IPv4 frame's header, TCP and
  UDP checksums with the peer's own code (`netpeer/ipv4.rs`, written from
  RFC 791, 768 and 1071 apart from the kernel's) before sending it back,
  its verdict listing `ok`, `bad-ip`, `bad-l4` for each. The shell step's
  machine keeps one virtio-net.
* **What piece 2 built.** `opos-net`'s host tests (60): every IPv4,
  ARP, UDP and DHCP rule with packets written out by the tests' own
  encoders; fragments in all 24 orders of four, overlaps, limits and the
  60-second timeout with its ICMP error; ARP resolution, holding,
  retries, ageing and poisoning attempts; probes, announcements, defence
  and duplicates; ICMP errors sent, rate-limited and matched; UDP
  delivery, buffers, ports, broadcasts and loopback; the DHCP client on
  simulated time against a server written in the tests (the exchange
  field by field, back-off, renewal at T1, rebinding at T2, expiry, NAK,
  DECLINE after a conflict, INIT-REBOOT, replies that are not ours); two
  stacks on a link that loses 5% of frames, duplicates 3% and reorders
  and delays them, on 200 seeds, every datagram that arrives one that
  was sent; and a million mutated or truncated packets of each of ARP,
  IPv4/ICMP, UDP, fragments and DHCP (release builds; checksums put right
  after seven mutations in eight) through a whole stack, its tables and
  buffers checked against their limits as it goes. The peer gained its
  own encoders above Ethernet (`ip.rs`: checksum, ARP, IPv4 with
  fragments and reassembly, ICMP, UDP, a DHCP server) and scripts
  (`scripts.rs`: `dhcp lease|renew|rebind|silent|nak|reboot|conflict`,
  `arp-ask`, `arp-unsolicited`, `ping-guest`, `serve`, `udp-closed`,
  `proto-unknown`, `icmp-burst`, `frags`); it is 192.0.2.1 on
  192.0.2.0/24 (TEST-NET-1) and answers ARP for its address in all of
  them. `xtask/src/netsvc.rs` has the UDP echo service. The **network
  step** is its own QEMU run (`opos.netstep`, after the kernel
  self-tests): the device on the peer's link (`opos-net0`, MAC
  52:54:00:12:34:56) and one on slirp (`-netdev user`, `opos-net1`, MAC
  52:54:00:12:34:57, link 1 as piece 9 numbers them), the echo service's
  port in `opos.udpecho`; it runs only the stack's twelve tests
  (`NET_TESTS`). It runs twice (`NET_RUNS` in `xtask/src/main.rs`):
  virtio-net on the peer's link and e1000e on slirp, then the other way
  round, so each model meets both peers. The tests of pieces 1 and 9
  stay on the self-tests' machine; each `Wire` they drive keeps the stack
  off its interface while it lives.
* **What piece 3 built.** `opos-net`'s TCP host tests (53 more, 113 in
  all, and a replay test that runs only when asked): unit tests of the
  segment format, sequence arithmetic, Reno and the sequence numbers;
  `tests/tcp_scripted.rs`, about forty exchanges written out segment by
  segment against one stack (every opening and closing path, simultaneous
  open and close, TIME-WAIT and its reuse, each RST and SYN rule with its
  challenge ACK, SYN-SENT's rules, the SYN, SYN-ACK and data back-offs to
  their timeouts with the times written out, RTT samples, delayed ACKs,
  Nagle, silly-window avoidance on both sides, zero-window probes,
  keep-alives, the MSS option, out-of-order data and its range limit, fast
  retransmit and NewReno, a window that never shrinks, closes with unread
  data or data after close, FIN-WAIT-2's timeout, aborts, a closed
  listener, a full backlog, the half-open limit, port sharing, ICMP
  errors, 200 KB over loopback); `tests/tcp_two_stacks.rs`, two stacks on
  the lossy link (each seed one of four plans: losses up to 5%,
  duplicates up to 5%, frames held back 20-60 ms so that many pass them,
  the rest delayed up to 3 ms; and a random program on each side
  writing and reading in random sizes, shutting down and closing), 2,000
  seeds in release builds (150 in debug; `OPOS_TCP_RUNS` for more,
  `OPOS_TCP_SEED` and `OPOS_TCP_TRACE` to replay one segment by segment),
  every stream byte-exact both ways and every connection closed, and the
  test checks that retransmission, fast retransmit, timeouts, persist
  probes and out-of-order data all happened; and a million mutated TCP
  segments (to a listener and to a connection, rebuilt as they die) in
  `tests/mutated.rs`. The peer gained a TCP endpoint of its own
  (`netpeer/tcp.rs`: segments, checksum and options written apart from
  `opos-net`) and scripts: `tcp-sink` (accepts, loses the data segments
  it is told to the first time they come, checks the stream), `tcp-source`
  (connects to the guest and sends in swapped pairs with every fifth
  segment twice), `tcp-zero-window` (closes its window for 3 s, counts
  the probes), `tcp-rst` (RSTs outside the window, inside it and exact),
  `tcp-refuse` (a RST for the guest's SYN, a SYN to a closed port) and
  `tcp-syn-late` (ignores SYNs, timing them). `netsvc.rs` gained the TCP
  service: one port on 127.0.0.1 whose connections choose `echo`,
  `source N` or `sink N` in a first line, passed as `opos.tcpsvc`. The
  network step's `NET_TESTS` gained ten (`kernel/src/tests/nettcp.rs`):
  16 MiB each way at once on loopback, 500 connections on loopback,
  refused connections, TIME-WAIT and aborts, and against the peer: three
  segments lost, reordered and duplicated segments, a zero window, RSTs,
  refusals and SYNs sent again 1 s and 2 s apart; and through slirp to
  the host: echo, a 64 MiB source and a 64 MiB sink.
* **Piece 4** added host tests in `tests/tcp_recovery.rs` (the options
  offered and answered, scaling both ways, timestamps with PAWS and RTT
  from TSecr, SACK blocks with D-SACK and their limit with timestamps,
  SACK recovery under PRR ACK by ACK, RACK's timer and its reordering
  window, a tail-loss probe, a timeout forgetting SACKs, NewReno with PRR
  over two holes, a path MTU of 1280 with the refused ICMP cases, and a
  driver that finishes checksums as a device would) and
  `tests/tcp_throughput.rs`: a link model (a rate, a one-way delay, a
  drop-tail queue and random loss, on simulated time) on which a bulk
  transfer must reach three quarters of the rate at RTTs of 2, 20 and
  100 ms, half of Mathis's figure with delayed ACKs (MSS/RTT·√(3/4p))
  at 0.1% and 1% loss, sending again at most one and a half times what
  was lost, and on a 100 ms path at least five times what fixed 64 KiB
  buffers allow, the receive buffer growing past the path's
  bandwidth-delay product (auto-tuning).
  `cc.rs` checks CUBIC's K and window every 100 ms against the RFC's
  equation computed in floating point, fast convergence, timeouts, the
  Reno-friendly region and HyStart++'s exits. The mutated segments
  include SACK blocks and a SYN with timestamps. The peer's TCP gained
  options (SACK-permitted, window shift, SACK blocks) and two scripts:
  `tcp-sink-sack` (agrees SACK and a shift of 4, loses chosen segments,
  names out-of-order data in SACK blocks, counts what is sent again) and
  `tcp-sink-pmtu` (a link of a given MTU: longer datagrams are lost and
  answered with ICMP "fragmentation needed", DF checked on every data
  segment). `NET_TESTS` gained `net_tcp_peer_sink` (16 MiB, the
  throughput figure), `net_tcp_peer_sack` and `net_tcp_peer_pmtu`; the
  kernel step gained `net_virtio_merged_buffers` and short frames in
  `net_checksum_offload`.
* **Winsock against Windows.** The C programs (`win/tests/c/sock*.c`,
  `wsa*.c`, `dns*.c`, `iphlp*.c`) run as the earlier ones do, on the
  Windows host and in OpOS, and must print the same bytes. Most talk to
  themselves over loopback (127.0.0.1 and ::1, both ends in one program or
  between processes). Those that need a remote end take `%PEER%` and port
  arguments from `tests.txt`, which the harness fills with 127.0.0.1 on
  Windows and 10.0.2.2 in OpOS, its services running for both. They print
  nothing that depends on the machine: no addresses or ports the system
  chose, no times, no sizes that depend on buffering (relations instead,
  as the window tests print). On the host they listen only on loopback
  addresses: a program listening on the wildcard address makes Windows's
  firewall ask the user, and answering would change the host's settings
  (binding to the wildcard address without listening is fine). Anything
  that depends on the host's adapters, DNS or firewall is printed as a
  relation or reported as NOT-COMPARED with its reason.
* **The store** (piece 12) is tested in the desktop step: the harness
  signs a test repository with a test key (its private half is in the
  repository, trusted only by test images) and serves it over HTTP
  (`netsvc::HttpRepo`, on 127.0.0.1 only and only for the step; package
  signatures sent chunked, one catalogue behind a redirect, which slirp
  reaches as 10.0.2.2). It writes the repository's address and the test
  key into the guest's registry with the kernel shell's `reg set`, and
  the compositor's `store` scene drives `store.exe`: install Hello App
  1.0, start it from the launcher (it shows the version it was installed
  as), have `oppkg` refused its update and removal while it runs, update
  it to 1.1 from a second repository, try a tampered package (refused,
  with a message box), open a third repository whose catalogue another
  key signed (refused, the message in the window), remove the app, and
  look for it in the launcher (gone); then read a repository with
  `oppkg` whose server goes back to its older catalogue (`/replay/`:
  refused by the store and by `oppkg`), and open the store on one that
  never ends its answer (`/slow/`: the window shows that it loads, and
  closes when told to). Afterwards the harness reads the disk image back
  and requires `C:\Program Files` to be empty, and checks the store's
  log lines.

### What is measured

OPOS-METRIC lines, never pass or fail, compared across runs on the same
host load (A B B A for a change, as before):

| Metric | What |
| --- | --- |
| `net_frames` | frames and MB a second each way between a device and the peer; interrupts per thousand frames (each device) (piece 1) |
| `net_frame_rtt` | a 60-byte frame to the peer's echo and back, 500 times (µs) (piece 1) |
| `kernel_random` | the kernel generator's MB a second (piece 1) |
| `net_ping` | echo round trips: to the peer, to slirp's gateway, on loopback (µs) |
| `net_udp_rr` | UDP request and response round trips (peer, loopback) |
| `net_tcp` | MB a second each way: loopback (the stack alone, both ways at once), to the peer's sink (16 MiB), through slirp to the host (a 64 MiB source and sink); processor time per MB (busy microseconds over all CPUs per 10^6 bytes) and retransmissions per MB (piece 3; the peer's sink and the per-MB figures since piece 4) |
| `net_tcp_connect` | connections set up, one byte sent and closed a second on loopback (piece 3) |
| `net_dhcp` | link up to lease (peer, slirp) |
| `net_dns` | a query answered by the peer, cold and from the process's cache (µs, printed by `w32dns.exe`) (piece 7) |
| `winsock_loopback` | a C program's (`sockperf.c`) MB a second over a 32 MiB TCP transfer and TCP and UDP round trips (µs) over 127.0.0.1, on OpOS and on Windows; the C-test harness takes the lines out of the comparison and reports both sides, for scale (not compared) (piece 5) |
| `store_install` | the test package downloaded, verified and installed: bytes and milliseconds, printed by `store.exe` (piece 12) |

Under TCG these say how the code compares with itself across changes,
not what hardware would do (QEMU's slirp in particular is slower than a
real network); STATUS.md gives them with the host's load.

### Out of scope, and where it goes

* **TLS** (1.3 and 1.2) is not in Phase 6. It will live in user mode,
  never in the kernel: the protocol in a no_std crate of its own on
  `opos-crypto`'s primitives (which Phase 6 starts with ChaCha20, SHA-512
  and Ed25519), behind Windows's interfaces for it: Schannel through
  SSPI (`secur32.dll`'s AcquireCredentialsHandle,
  InitializeSecurityContext, EncryptMessage, DecryptMessage),
  `bcrypt.dll` for the primitives and `crypt32.dll` for certificates and
  their chains against a root store; WinHTTP (and later WinINet) on top.
  The plan puts it in the first pieces of Phase 11, since the browser is
  its first large user; the App Store's downloads move to HTTPS then
  (they are already signed). It can be moved earlier, as a phase of its
  own, if programs that download need it before the browser.
* **Later phases or later work:** HTTP/2 and HTTP/3, QUIC, the browser's
  own HTTP stack (Phase 11 and on), SMB and network drives, named pipes
  and RPC over the network, the Windows Filtering Platform and a firewall,
  IPsec, VPNs, Wi-Fi and Bluetooth (drivers and their security), proxies,
  multicast for programs, raw sockets, several queues per device, the
  classic `e1000`, DHCPv6 and IPv6 temporary addresses, Windows
  installers (`.msi`, and setup programs, which need shell32, ole32 and
  comctl32 first).

## Audio and game input (Phase 7)

The design the pieces of Phase 7 were built on (their order is in
[ROADMAP.md](ROADMAP.md#phase-7-audio-and-game-input-done)). What they share was
fixed here first, to the byte, so that nineteen of them could be built at the
same time ([The interfaces](#the-interfaces)); how each part came out is under
[Sound as built](#sound-as-built) and
[Controllers as built](#controllers-as-built).

### Where the parts run

```
 program ── dsound.dll, winmm.dll, xaudio2_*.dll, mmdevapi + audioses
                 │  opos-audioclient (one Rust library in each)
                 │  interface B: a stream, its ring in shared memory
 ───────────── kernel/src/audio/stream.rs ─────────────────────────────
                 │  views of every ring, the clients' events
 audiodg.exe: opos-audio (convert, resample, volumes, mix), one thread at 24
                 │  interface A: the device's cyclic buffer, its position
 ───────────── kernel/src/audio/, drivers/hda.rs ──────────────────────
                 codec (opos-hda's paths) ── jack, HDMI, speakers

 xinput*.dll, dinput8.dll, raw input ── interface C ── kernel/src/pads.rs
                 ◄── usb/gamepad.rs (HID), xusb.rs, gip.rs ◄── xhci.rs
```

**The mixer is a user process**, as Windows's `audiodg.exe` is:

* Windows's mix format is 32-bit float, and the kernel is built without
  SSE (soft-float; kernel threads keep no vector state).
* It reads memory that programs write while it reads. A mistake there ends
  a process the kernel starts again, not the system.
* What it needs is there: sections shared between processes, events, waits
  with deadlines, and the example of the compositor, which owns the
  display in the same way.

**Streams are kernel objects**, not something agreed over a pipe: when a
program dies its handles close, so the mixer learns of it at once; a
program's identity needs no trust; and the kernel starts the mixer when
the first stream starts (`audiodg.exe` from the initrd), with or without
the desktop.

**The audio DLLs do not sit on one another.** On Windows waveOut and
DirectSound end in WASAPI. Here each links `opos-audioclient`, so they need
neither COM nor each other and can be built side by side; no program can
tell.

### The driver

From the High Definition Audio Specification 1.0a. The controller is PCI
class 04/03: reset through GCTL, codecs found in STATESTS, verbs through
CORB and RIRB (the immediate command registers only as a fallback), one
output stream descriptor, a cyclic buffer listed page by page in the
buffer descriptor list (so ordinary section pages serve, below 4 GiB when
GCAP says the device has no 64-bit addresses), an interrupt per period,
and MSI. The driver's interrupt handler only acknowledges, stamps the time
and wakes the owner.

What QEMU 11.1 has, tried before this plan through its qtest interface:

* `intel-hda` (8086:2668) and `ich9-intel-hda` (8086:293e), four output
  and four input streams, 64-bit addresses, one MSI capability and no
  MSI-X.
* Codecs `hda-output`, `hda-duplex` and `hda-micro`: one function group,
  one converter on one pin, 16-bit samples only, 16 to 96 kHz. The
  converter's amplifier has steps of 1 dB up to 0x4A, which is 0 dB; at
  that setting, and with `mixer=off`, 14,400 random 48 kHz frames (and
  13,230 at 44.1 kHz) reached the WAV file bit for bit from frame 0.
* The position register moves in uneven lumps of milliseconds. Positions
  given to programs are therefore interpolated between readings with the
  TSC, and never go back.

What real hardware needs beyond that, written from the specification and
tested on graphs made by hand, since QEMU has none of it:

* codecs of many widgets: `opos-hda` walks connection lists from each
  output pin back to a converter through selectors and mixers, and sets
  every amplifier, power state, EAPD and pin control on the way; pins are
  chosen by their configuration defaults (speaker, headphone, line out,
  digital);
* jacks: unsolicited responses, or a question once a second where a jack can
  sense but not report (or the rings are not used), and the speaker muted
  while headphones are in;
* 24 and 32-bit samples, which QEMU's codec refuses.

Not in this phase: vendor-specific codec settings that no public document
describes (some laptops stay silent without them), HDMI and DisplayPort
audio (it needs the GPU driver, Phase 8), laptops whose sound goes through
a DSP or SoundWire rather than HD Audio, USB headsets (isochronous
transfers), more than two channels out, and recording.

### The mixer and its deadlines

* **Format:** 32-bit float, stereo, 48 kHz. Windows 11 on the build PC
  answers the same from GetMixFormat, with a period of 10 ms (480 frames)
  and a 1,056-frame buffer for an event-driven stream; programs see these
  values here too. The one conversion to the device's integers is at the
  end; samples beyond full scale saturate.
* **Resampling** is per stream (`opos-audio`'s polyphase filter), only when
  rates differ. A stream at the device's rate, at full volume and alone,
  is passed on exactly: the tests rest on that.
* **Latency:** the device's ring holds four periods, of which the mixer
  keeps two filled ahead of the position: 20 ms, and up to 10 ms more in
  the program's own ring. The target is 30 ms from a program's write to
  the converter. IAudioClient3 reports 480 frames as its only period
  (Windows on the build PC offers 128 to 480).
* **A period:** woken by the device's interrupt, the mixer reads the
  position, mixes what is due, and signals all programs' events in one
  call. If it wakes late it mixes everything the ring now lacks, in one go.
* **Deadlines:** its thread runs at 24, above every ordinary program
  (which reaches 15 at most, or 16 to 23 through avrt with a bounded
  share); everything it touches is committed and touched before it starts;
  it allocates nothing and writes no log; the kernel paths it uses take
  spinlocks or mutexes with priority inheritance. Its budget is a fifth of
  a period for 32 resampled streams on the build PC's QEMU.
* **Underruns** are heard as silence, never as old samples: the mixer
  clears what the device has played. Each is counted with its cause. The
  period interrupt carries a time stamp and so does the mixer's waking: an
  interrupt that itself came late is the host's (QEMU stalled), one that
  came on time while the mixer ran late is OpOS's fault, and only that
  fails a test. (QEMU's instruction-counted clock, which would take the
  host's load out altogether, was tried and stops with "Bad icount read"
  while OpOS boots.)
* **Idle:** ten seconds after the last stream stops, the device stops and
  the mixer sleeps without a timer, so silence costs no processor time.

### Priorities and timers (pieces 2 and 3 built)

| Priority | Who |
| --- | --- |
| 1 to 15 | programs, by class and level as on Windows |
| 16 | the kernel's service threads (network, USB, display, input) |
| 17 | the balancer: a thread that is ready, or waits for a mutex, for 4 s without running gets 15 for 6 ms; one no boost lifts goes to another processor |
| 16 to 23 | multimedia threads (`avrt.dll`) |
| 24 | the mixer alone |
| 30 | the timers thread |

* **One place** (`sched/priority.rs`) joins a thread's base priority, its
  boost, its multimedia priority and what waiting threads lend it, under
  one lock (`KEY`) that neither a plain context switch nor an uncontended
  mutex takes. Lock order: a process's threads, `KEY`, a run queue; no
  thread is switched while one is held. Whoever queues or runs a thread
  notes where it is and then reads the priority; whoever changes the
  priority stores it and then looks where the thread is, so one of the two
  sees the other.
* **Sleeping mutexes** lend their holder the waiters' priority, along
  chains, and wake the highest waiter first. A holder that a multimedia
  thread waits for is not charged to the share.
* **The share.** Multimedia threads have 80 % of each processor in every
  10 ms and run at 4 after that. What a late timer interrupt let them run
  too long is owed, for at most four periods.
* **Timers.** Every timer is as exact as a high-resolution one; the flag only
  changes what the timer refuses. Periodic timers keep their rhythm however
  late one expiry is, and timers due together fire in the order of their due
  times. A due date that has passed counts as now. A timer with a completion
  routine stops when the thread that set it ends. Timer queues and registered
  waits (`kernel32`'s `timerq.rs`) run on ntdll's thread pool; callbacks that
  ask for the timer, wait or persistent thread share one thread per process.

### The interfaces

Everything two pieces share is written out here, so that the pieces on
both sides of each could be built at the same time. Piece 1 put these
definitions into the tree as they stand (no structure has hidden padding),
each refusing honestly; simple stand-ins served until the real parts were
merged, and none is left.

Rules for every device call below (`\Device\Audio\*`, `\Device\Pads`):

* NtCreateFile opens it, NtDeviceIoControlFile does the rest, always
  synchronously: an event or an APC gives STATUS_NOT_SUPPORTED, and the
  waits block their thread until something happens, their time is up or
  the thread ends. Closing a handle does not end a wait on it: CANCEL ends
  every wait on that handle, now and later, with STATUS_CANCELLED, and
  whoever joins a waiting thread calls it first.
* Lengths must be exactly the structures' sizes, else
  STATUS_INFO_LENGTH_MISMATCH. Where records follow a header, as many whole
  ones as fit are given: `count` says how many there are, the status
  block's length how many were given, and callers use the smaller. Reserved
  fields are zero, else STATUS_INVALID_PARAMETER, as any value out of the
  range written beside it.
* A code of another device gives STATUS_INVALID_DEVICE_REQUEST; a call out
  of turn (OPEN or FORMAT twice, START before them) gives
  STATUS_INVALID_DEVICE_STATE.
* Times are QueryPerformanceCounter's, converted to units of 100 ns, as
  WASAPI gives them.
* The kernel has no floating point: an `f32` passes through it as 32 bits.
  Who reads one treats what is not a number as 0 and clamps the rest.

#### Audio devices (`win/abi/src/audio.rs`; piece 5, used by 6)

```rust
pub const RENDER: &str = "\\Device\\Audio\\Render"; // interface A, the mixer's
pub const MIXER: &str = "\\Device\\Audio\\Mixer"; // interface B, the mixer's side
pub const STREAM: &str = "\\Device\\Audio\\Stream"; // interface B, a program's stream
pub const CONTROL: &str = "\\Device\\Audio\\Control"; // interface B, volumes and sessions
pub const DEVICE_TYPE: u32 = 0x8001;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }

pub const RATE: u32 = 48_000; // the mix: f32, stereo
pub const PERIOD: u32 = 480; // frames mixed at a time (10 ms)
pub const PERIODS: u32 = 4; // of the device's buffer
pub const AHEAD: u32 = 2; // periods the mixer keeps filled
pub const MAX_OUTPUTS: usize = 8;
pub const MAX_CHANNELS: usize = 8;
pub const MAX_STREAMS: usize = 256;
pub const MAX_SESSIONS: usize = 64;
pub const MAX_RING_BYTES: u32 = 4 << 20;
```

**Interface A, the render device**, opened by one process at a time (else
STATUS_SHARING_VIOLATION). The cyclic buffer is filled with integer
samples; the device repeats it for ever, so whoever fills it also clears
what has been played.

```rust
// ---- RENDER ----------------------------------------------------------
pub const OUTPUTS: u32 = code(1); // out: Outputs (CONTROL answers it too)
pub const OPEN: u32 = code(2); // in: OpenOutput, out: OpenedOutput
pub const START: u32 = code(3); // STREAM too
pub const STOP: u32 = code(4); // STREAM too
pub const WAIT: u32 = code(5); // in: WaitOutput, out: OutputNow
pub const AMPLIFIER: u32 = code(6); // in: i32, out: i32 (hundredths of a dB)
pub const CANCEL: u32 = code(7); // CONTROL too

#[repr(C)] #[derive(Clone, Copy)]
pub struct Output {
    pub id: u32, // card << 8 | output of the card; lasts while the system runs
    pub kind: u32, // KIND_*
    pub plugged: u32, // 0 or 1; 1 where a jack cannot tell
    pub rates: u32, // bit i: RATES[i]
    pub bits: u32, // BITS_*
    pub quietest: i32, // the amplifier's range, hundredths of a dB
    pub loudest: i32,
    pub reserved: u32,
    pub name: [u16; 64], // zero-terminated
}
pub const KIND_NULL: u32 = 0; // plays in time and is heard by nobody
pub const KIND_SPEAKER: u32 = 1;
pub const KIND_HEADPHONES: u32 = 2;
pub const KIND_LINE: u32 = 3;
pub const KIND_DIGITAL: u32 = 4;
pub const RATES: [u32; 6] = [32_000, 44_100, 48_000, 88_200, 96_000, 192_000];
pub const BITS_16: u32 = 1; // i16
pub const BITS_24: u32 = 2; // i32, the low 8 bits zero
pub const BITS_32: u32 = 4; // i32

#[repr(C)] #[derive(Clone, Copy)]
pub struct Outputs {
    pub serial: u32, // moves when an output, a stream or a level changes
    pub count: u32,
    pub outputs: [Output; MAX_OUTPUTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct OpenOutput {
    pub output: u32,
    pub rate: u32,
    pub bits: u32, // one BITS_*
    pub period: u32, // frames; period * frame size is a multiple of 128 bytes
    pub periods: u32, // 2 to 16
    pub reserved: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct OpenedOutput {
    pub section: u64, // handle: the cyclic buffer, zeroed, stereo, from offset 0
    pub bytes: u32,
    pub frame: u32, // bytes of a frame: 4 or 8
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct WaitOutput {
    pub periods: u64, // return once more than this many have been played
    pub serial: u32, // or once the serial is not this one
    pub timeout: u32, // or after this many ms (u32::MAX: no limit)
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct OutputNow {
    pub periods: u64, // played since OPEN
    pub period_time: u64, // when the last one's interrupt came
    pub position: u64, // frames played since OPEN
    pub time: u64, // when the position was read
    pub serial: u32,
    pub late: u32, // of them, how many came late (below)
}
```

Behind it stand cards, one Rust trait (`kernel/src/audio/mod.rs`; piece 5,
implemented by 4 for `drivers/hda.rs` and by 5 for the null card):

```rust
/// A sound card: `drivers/hda.rs`, and the null card. One output at a time.
pub trait Card: Send + Sync {
    /// The outputs, always in the same order; `audio` makes the ids.
    fn outputs(&self) -> Vec<abi::Output>;
    /// Whether the buffer's frames must lie below 4 GiB.
    fn low_memory(&self) -> bool;
    /// `frames`: the buffer's pages in order, zeroed, kept until `close`.
    fn open(&self, how: &abi::OpenOutput, frames: &[u64]) -> Result<(), NtStatus>;
    fn start(&self) -> Result<(), NtStatus>;
    fn stop(&self);
    fn close(&self);
    /// Frames played since `open` and when that was so; never goes back.
    fn position(&self) -> (u64, u64);
    /// Sets the amplifier (hundredths of a dB); what it could give.
    fn amplifier(&self, value: i32) -> i32;
}
pub fn register(card: Arc<dyn Card>); // at start-up, the null card last
pub fn period(card: &dyn Card, time: u64); // from the card's interrupt
pub fn plugged(card: &dyn Card); // from any context: an output changed
```

One interrupt may stand for several periods when the host stalls:
`period()` counts one and then raises `periods` to the position divided by
the period's length if that is more. `late` counts the interrupts since
OPEN that came more than half a period after they were due, with the ones
skipped; `late_host` below is how far it moved, and every other missed
period is the mixer's own (`late_own`).

**Interface B, a program's stream.** Opening `STREAM` makes one; closing
its handle ends it.

```rust
// ---- STREAM ----------------------------------------------------------
pub const FORMAT: u32 = code(16); // in: StreamFormat, out: StreamOpened; once
pub const EVENT: u32 = code(17); // in: u64, an event's handle or 0
pub const RESET: u32 = code(18); // stopped streams only: both counters to 0
pub const VOLUME: u32 = code(19); // in: [f32; MAX_CHANNELS], 0 to 1
pub const INFO: u32 = code(20); // out: StreamInfo

#[repr(C)] #[derive(Clone, Copy)]
pub struct StreamFormat {
    pub rate: u32, // 1,000 to 200,000
    pub channels: u32, // 1 to MAX_CHANNELS
    pub mask: u32, // SPEAKER_* bits, 0: the usual ones for the count
    pub sample: u32, // SAMPLE_*
    pub ring: u32, // frames, any number; at most MAX_RING_BYTES in bytes
    pub flags: u32, // LOOPBACK
    pub session: [u8; 16], // a GUID; zeros: the process's own session
}
pub const SAMPLE_U8: u32 = 1;
pub const SAMPLE_I16: u32 = 2;
pub const SAMPLE_I24: u32 = 3; // 3 bytes
pub const SAMPLE_I32: u32 = 4;
pub const SAMPLE_F32: u32 = 5;
pub const LOOPBACK: u32 = 1; // the program reads what the mixer mixed

#[repr(C)] #[derive(Clone, Copy)]
pub struct StreamOpened {
    pub section: u64, // handle: a Ring page, then the samples at RING_DATA
    pub bytes: u32, // of the section
    pub frame: u32, // bytes of a frame
    pub id: u32,
    pub reserved: u32,
}
pub const RING_DATA: usize = 4096;
#[repr(C)]
pub struct Ring {
    pub written: core::sync::atomic::AtomicU64, // frames ever written
    pad: [u64; 7],
    pub read: core::sync::atomic::AtomicU64, // frames ever read
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct StreamInfo {
    pub played: u64, // the stream's own frames mixed so far
    pub time: u64, // when the last of them is heard, mostly in the future
    pub starved: u64, // mixed frames of silence while it had nothing
    pub state: u32, // STOPPED, RUNNING or LOST (no mixer, no output)
    pub reserved: u32,
}
pub const STOPPED: u32 = 0;
pub const RUNNING: u32 = 1;
pub const LOST: u32 = 2;
```

* The program alone stores `written`, the mixer alone `read` (the other way
  round for loopback), each with release order after the samples and read
  with acquire order. Both only grow; frame `n` lies at `n % ring`.
* The mixer trusts neither: `written` that went back, or is more than
  `ring` ahead of `read`, makes the ring empty.
* STOP returns once a DONE carries a serial at or after the one STOP made
  (or after 100 ms, or at once if no mixer runs). The mixer never touches
  the ring of a stream its list calls STOPPED, so nobody does afterwards.
  RESET returns at once if the STOP before it was acknowledged so, else it
  waits the same way. After it the program sets both counters to 0; the
  stream's `epoch` tells the mixer, and a DONE with an older one is
  ignored.
* The event is set after every period in which the stream ran, whether or
  not it had samples, and once when the stream becomes LOST. The client's
  `padding`, `commit` and `position` keep working on a LOST stream.
* `played` counts the stream's frames mixed so far, and `time` is when the
  last of them reaches the converter, mostly in the future. The kernel
  stores what DONE says and INFO gives it back unchanged; the client turns
  it into a position (below).
* A pass takes what the ring holds, even less than a period, and gives the
  resampler zeros for what is missing; those count in `starved`, not in
  `played`. So while a stream runs, `played` equals `written` within three
  periods of the last commit, at every rate, and whoever waits for the end
  of a sound sees it come.
* Loopback: `played` counts the frames mixed since the first START, those
  dropped because the ring was full too, and `starved` the dropped ones.
* Loopback gives the mix before the master volume, as `f32` at 48 kHz
  stereo; other formats are refused.
* The first START makes the kernel start `audiodg.exe` from the initrd. If
  it does not open `MIXER` within two seconds, or dies and does not come
  back, streams are LOST and START gives STATUS_DEVICE_NOT_READY.

**Volumes and sessions.** Any process may open `CONTROL`, as on Windows any
may turn the volume.

```rust
// ---- CONTROL ---------------------------------------------------------
pub const LEVELS: u32 = code(32); // out: Levels, then its Sessions
pub const SET_MASTER: u32 = code(33); // in: Level
pub const SET_SESSION: u32 = code(34); // in: SessionLevel
pub const NAME_SESSION: u32 = code(35); // in: SessionName
pub const SET_OUTPUT: u32 = code(36); // in: u32, an output's id or DEFAULT
pub const WAIT_CHANGE: u32 = code(37); // in: WaitChange, out: u32 serial
pub const DEFAULT: u32 = u32::MAX; // the rule below

#[repr(C)] #[derive(Clone, Copy)]
pub struct Level {
    pub volume: f32, // 0 to 1, a factor of the samples
    pub muted: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Levels {
    pub serial: u32,
    pub count: u32, // sessions there are; their records follow
    pub master: Level,
    pub chosen: u32, // what SET_OUTPUT gave
    pub output: u32, // what plays now
    pub peak: [f32; 2], // of the last period, after the master volume
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Session {
    pub id: [u8; 16],
    pub process: u32,
    pub active: u32, // streams that run
    pub level: Level,
    pub peak: [f32; 2],
    pub name: [u16; 64], // NAME_SESSION's, else empty
    pub program: [u16; 64], // the process's file name, by the kernel
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct SessionLevel {
    pub id: [u8; 16],
    pub process: u32,
    pub reserved: u32,
    pub level: Level,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct SessionName {
    pub id: [u8; 16], // of the calling process
    pub name: [u16; 64],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct WaitChange {
    pub serial: u32,
    pub timeout: u32,
}
```

DEFAULT is plugged-in headphones, else the first plugged output that is not
KIND_NULL, else the first that is not, else the null card, which is
registered after the real ones and listed beside one only when booted with
`opos.fakes`.

SET_SESSION for the caller's own process, and NAME_SESSION, make the
session if there is none yet; a session lasts until its process ends.

**The mixer's side of B**, for the process the kernel started, or any one
process when booted with `opos.fakes` and no mixer runs. (`opos.test` would
not do: it runs the kernel's tests and ends. The harness gives
`opos.fakes` to those, to the C programs and to the sound and pad steps.)

```rust
// ---- MIXER -----------------------------------------------------------
pub const STREAMS: u32 = code(48); // out: Streams, then its MixStreams
pub const DONE: u32 = code(49); // in: Mixed, then StreamDones; out: u32 serial

#[repr(C)] #[derive(Clone, Copy)]
pub struct Streams {
    pub serial: u32,
    pub count: u32,
    pub master: Level,
    pub output: u32, // to play on: SET_OUTPUT's, resolved
    pub reserved: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct MixStream {
    pub format: StreamFormat, // the kernel's copy, checked
    pub section: u64, // a handle of the mixer's, the same in every answer
    pub id: u32, // never used again
    pub epoch: u32, // moves with RESET
    pub state: u32, // STOPPED or RUNNING
    pub reserved: u32,
    pub played: u64, // as last stored: a new mixer goes on from them
    pub starved: u64, // and from Ring.read
    pub volume: [f32; MAX_CHANNELS],
    pub session: Level,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Mixed {
    pub time: u64, // when the last frame of this pass is heard
    pub peak: [f32; 2],
    pub late_host: u32, // periods missed since the last call: the interrupt
    pub late_own: u32, // came late; it came in time and the mixer did not
    pub count: u32,
    pub serial: u32, // Streams.serial of the list this pass used
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct StreamDone {
    pub played: u64,
    pub starved: u64,
    pub id: u32,
    pub epoch: u32,
    pub peak: [f32; 2],
}
```

A pass: the thread at 24 returns from WAIT, reads the rings, writes the
device's buffer and calls DONE, which stores the positions and peaks, sets
every running stream's event and returns the serial. When the serial has
moved, a second thread of the mixer, at 23, calls STREAMS, maps new rings
and touches their pages, and hands the first a new list by swapping a
pointer. The first calls DONE after every new list, even an empty one and
even while the device is stopped, as STOP waits for it. The kernel makes a
stream's section handle when the stream first appears in STREAMS and never
closes it: the mixer keeps it, and unmaps and closes it once the stream is
gone from the list and the first thread no longer uses it.

**Volumes last in the registry, and the kernel keeps them** (piece 5), so
that they are right before a mixer runs and a new mixer cannot undo them:
`HKLM\Software\OpOS\Audio` (`Volume`, `Muted`, `Output`: the output's
name, as ids do not outlast the system) is read when an audio device is
first opened, `HKCU\Software\OpOS\Audio\Programs\<file name>` (`Volume`,
`Muted`) when a session is made. A kernel thread writes them a second after
the last change. The mixer uses no registry.

#### The audio client (`audio/client`, `opos-audioclient`; piece 6, used by 14, 15, 16, 18, 19 and 20)

```rust
pub struct Stream { /* the handle, the view, the format */ }
pub struct Position { pub frames: u64, pub time: u64 }

impl Stream {
    pub fn open(format: &StreamFormat) -> Result<Stream, i32>; // an NTSTATUS
    pub fn set_event(&self, event: usize) -> Result<(), i32>;
    pub fn start(&self) -> Result<(), i32>;
    pub fn stop(&self) -> Result<(), i32>;
    pub fn reset(&self) -> Result<(), i32>;
    pub fn set_volume(&self, channels: &[f32]) -> Result<(), i32>;
    /// Frames written and not yet read by the mixer (loopback: ready).
    pub fn padding(&self) -> u32;
    /// Room for up to `frames` frames, in two parts where the ring wraps.
    /// Nothing is played until `commit`.
    pub fn space(&self, frames: u32) -> (*mut [u8], *mut [u8]);
    pub fn commit(&self, frames: u32);
    /// Loopback: what can be read, and that it was.
    pub fn ready(&self) -> (*const [u8], *const [u8]);
    pub fn consume(&self, frames: u32);
    pub fn position(&self) -> Position; // frames heard, and now
    pub fn info(&self) -> Result<StreamInfo, i32>;
}

pub struct Control { /* the handle */ }
impl Control {
    pub fn open() -> Result<Control, i32>;
    pub fn outputs(&self) -> Result<Outputs, i32>;
    pub fn levels(&self, sessions: &mut [Session]) -> Result<Levels, i32>;
    pub fn set_master(&self, level: Level) -> Result<(), i32>;
    pub fn set_session(&self, id: [u8; 16], process: u32, level: Level) -> Result<(), i32>;
    pub fn name_session(&self, id: [u8; 16], name: &[u16]) -> Result<(), i32>;
    pub fn set_output(&self, id: u32) -> Result<(), i32>;
    pub fn wait(&self, serial: u32, timeout_ms: u32) -> Result<u32, i32>;
    pub fn cancel(&self); // ends `wait`, now and later
}

/// A slider's place (0 to 1) to the master volume's factor, and back.
pub fn factor(slider: f32) -> f32; // slider * slider
pub fn slider(factor: f32) -> f32; // its square root
```

`Stream` and `Control` are `Send` and `Sync`: one thread at a time fills or
reads a stream while any others ask, stop or start it. The pointers of
`space` stay good until `commit`, so they can be WASAPI's GetBuffer, which
uses a buffer of its DLL's own where the room is in two parts. Dropping a
`Stream` unmaps the ring and closes both handles.

The client imports from `ntdll` alone.

`position` is `played` less what is still to be heard, `(time - now)` at
the stream's rate if `time` is ahead: never below 0, above `played` or, until
`reset`, below what it last gave. It moves smoothly between passes. The
count of resets is kept in the same word, so a position that another thread
asked for just before a reset cannot come back after it.

The master volume is a factor of the samples; what a person moves is not,
as the ear hears ratios. The panel, the volume keys, Settings and WASAPI's
endpoint scalar all go through `factor` and `slider` (the curve is OpOS's
own: Windows's cannot be read without setting its volume). Streams' and
sessions' volumes are factors as they are.

#### Sample mathematics (`audio/dsp`, `opos-audio`; piece 7, used by 4, 6, 14 to 18 and the harness)

```rust
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sample { U8, I16, I24, I32, F32 } // little-endian, I24 in 3 bytes
/// x / 2^(bits-1) and back: scaled, rounded to nearest (ties to even),
/// saturated; NaN gives 0. `out` and `bytes` hold the same samples.
pub fn to_f32(kind: Sample, bytes: &[u8], out: &mut [f32]);
pub fn from_f32(kind: Sample, samples: &[f32], out: &mut [u8]);

/// gains[to][from]: Windows's folding of up to 8 channels to 1 or 2.
pub struct Matrix { pub from: usize, pub to: usize, pub gains: [[f32; 8]; 2] }
/// A gain that moves in a straight line over the frames of one call.
#[derive(Clone, Copy)]
pub struct Ramp { pub from: f32, pub to: f32 }
impl Matrix {
    pub fn standard(channels: usize, mask: u32, to: usize) -> Matrix;
    /// out += input through the matrix, times the gain (interleaved).
    pub fn mix(&self, gain: Ramp, input: &[f32], out: &mut [f32]);
}

pub struct Resampler { /* its filter and the last input */ }
impl Resampler {
    pub fn new(channels: usize, from: u32, to: u32) -> Resampler; // allocates here only
    pub fn set_ratio(&mut self, input_per_output: f64);
    /// Whole frames taken from `input` and given to `out`.
    pub fn run(&mut self, input: &[f32], out: &mut [f32]) -> (usize, usize);
    pub fn latency(&self) -> f64; // input frames; zeros bring the last ones out
    pub fn reset(&mut self);
}

pub struct Wav<'a> { pub channels: u16, pub rate: u32, pub format: WavFormat, pub data: &'a [u8] }
pub enum WavFormat { Pcm(Sample), Adpcm { block: u16, samples: u16 } }
pub fn wav(file: &[u8]) -> Result<Wav<'_>, WavError>;
/// One MS ADPCM block, its header first, to interleaved samples; frames made.
pub fn adpcm(block: &[u8], channels: usize, out: &mut [i16]) -> Result<usize, WavError>;

// `measure`, for tests and the harness
/// The samples of the exact tests: x ^= x >> 12; x ^= x << 25; x ^= x >> 27;
/// the sample is the top 16 bits of x * 0x2545_F491_4F6C_DD1D (wrapping).
pub fn noise(seed: u64, out: &mut [i16]); // x begins as the seed, not 0
pub fn tone(rate: u32, hertz: f64, level: f32, out: &mut [f32]); // a sine from 0
pub struct Loudness { pub peak: f32, pub rms: f32 }
pub fn loudness(samples: &[f32]) -> Loudness;
/// The strongest tone, its level, and the level of all the rest.
pub struct Strongest { pub hertz: f64, pub level: f32, pub rest: f32 }
pub fn spectrum(rate: u32, samples: &[f32]) -> Strongest;
/// Where `sound` lies in `recording` and how alike they are (0 to 1).
pub fn find(sound: &[f32], recording: &[f32]) -> Option<(usize, f32)>;
```

Sines, powers and logarithms come from `opos-rtl`'s C mathematics, which
the host and OpOS compute alike.
Resamplers of the same rates in a process share one filter table, which goes
with the last of them; a mono stream is filtered once.

#### COM objects (`win/com`, `opos-com`; piece 8, used by 12, 14, 16 and 18)

```rust
#[repr(C)] #[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid { pub a: u32, pub b: u16, pub c: u16, pub d: [u8; 8] }
pub const fn guid(text: &str) -> Guid; // "BCDE0395-E52F-..."; else no build

/// The head of every interface's table.
#[repr(C)]
pub struct Unknown {
    pub query: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    pub release: unsafe extern "system" fn(*mut c_void) -> u32,
}
/// What an interface pointer points to: its table, then the object it is
/// a face of. Tables are `#[repr(C)]` structs that begin with `Unknown`.
#[repr(C)]
pub struct Face<V: 'static> { pub table: &'static V, pub object: *const Head }
/// The first field of every object: its count and what `query` answers.
#[repr(C)]
pub struct Head { pub refs: AtomicU32, pub kind: &'static Kind }
pub struct Kind {
    pub faces: &'static [(Guid, usize)], // offset of the Face for each IID;
    pub destroy: unsafe fn(*mut Head), // the first answers IUnknown
}
pub unsafe extern "system" fn query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32;
pub unsafe extern "system" fn add_ref(this: *mut c_void) -> u32;
pub unsafe extern "system" fn release(this: *mut c_void) -> u32;
pub const UNKNOWN: Unknown = Unknown { query, add_ref, release };

pub fn alloc(bytes: usize) -> *mut c_void; // CoTaskMemAlloc: the process heap
pub unsafe fn free(p: *mut c_void);

/// OpOS's own classes; ole32 looks here after the registry.
pub const CLASSES: &[(Guid, &str)] = &[
    (guid("BCDE0395-E52F-467C-8E3D-C4579291692E"), "mmdevapi.dll"), // MMDeviceEnumerator
    (guid("47D4D946-62E8-11CF-93BC-444553540000"), "dsound.dll"), // DirectSound
    (guid("3901CC3F-84B5-4FA4-BA35-AA8172B8A09B"), "dsound.dll"), // DirectSound8
    (guid("25E609E4-B259-11CF-BFC7-444553540000"), "dinput8.dll"), // DirectInput8
    (guid("5A508685-A254-4FBA-9B82-9A24B00306AF"), "xaudio2_7.dll"), // XAudio2 2.7
];
/// A DLL's DllGetClassObject: a class factory around `create`.
pub type Create = fn(iid: &Guid, out: *mut *mut c_void) -> i32;
pub unsafe fn get_class_object(classes: &'static [(Guid, Create)], clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> i32;
```

An object is a `#[repr(C)]` struct: `Head`, one `Face` for each chain of
interfaces, then its own fields. The memory of anything a caller frees
with CoTaskMemFree comes from `alloc`, so no DLL needs `ole32` for that.

#### Interface C: controllers (`win/abi/src/pads.rs`, `kernel/src/pads.rs`; pieces 9 and 10 fill it, 11, 12 and 15 use it)

```rust
pub const DEVICE: &str = "\\Device\\Pads";
pub const DEVICE_TYPE: u32 = 0x8002;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }
pub const SLOTS: usize = 8; // 0 to 3 are XInput's users

pub const LIST: u32 = code(1); // out: Pads
pub const STATE: u32 = code(2); // in: u32 slot, out: PadState
pub const REPORT: u32 = code(3); // in: ReportRequest, out: its bytes
pub const RUMBLE: u32 = code(4); // in: Rumble
pub const WAIT: u32 = code(5); // in: WaitPads, out: PadsNow
pub const INJECT: u32 = code(6); // in: Inject; only when booted with opos.fakes
pub const CANCEL: u32 = code(7);

#[repr(C)] #[derive(Clone, Copy)]
pub struct Pads {
    pub serial: u32, // moves when a controller comes or goes
    pub present: u32, // bit i: slot i
    pub pads: [Pad; SLOTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Pad {
    pub kind: u32, // HID, XUSB, GIP or INJECTED
    pub instance: u32, // never used again
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    pub subtype: u16, // XINPUT_DEVSUBTYPE_* (1: gamepad)
    pub flags: u32, // CAN_RUMBLE
    pub report: u32, // bytes of its longest input report, with the ID
    pub descriptor: u32, // bytes of its report descriptor (HID; else 0)
    pub reserved: u32,
    pub name: [u16; 64],
}
pub const HID: u32 = 1;
pub const XUSB: u32 = 2;
pub const GIP: u32 = 3;
pub const INJECTED: u32 = 4;
pub const CAN_RUMBLE: u32 = 1;

#[repr(C)] #[derive(Clone, Copy)]
pub struct PadState {
    pub time: u64, // when the report came
    pub reports: u32, // moves with every report
    pub instance: u32, // the Pad's: a slot may have a new controller
    pub packet: u32, // moves when anything below does (XInput's)
    pub buttons: u16, // XINPUT_GAMEPAD_* bits, 0x0400 the guide button
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub left_x: i16, // right and up are positive
    pub left_y: i16,
    pub right_x: i16,
    pub right_y: i16,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct ReportRequest {
    pub slot: u32,
    pub what: u32, // 0: the last input report, 1: the report descriptor,
                   // 0x100 | id: the last input report with that ID
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Rumble {
    pub slot: u32,
    pub low: u16, // the left, slow motor
    pub high: u16, // the right, fast one
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct WaitPads {
    pub serial: u32, // return once the serial is not this one
    pub slot: u32, // or this slot's `reports` (ANY: none)
    pub reports: u32, // is not this one
    pub timeout: u32, // or after this many ms (u32::MAX: no limit)
}
pub const ANY: u32 = u32::MAX;
#[repr(C)] #[derive(Clone, Copy)]
pub struct PadsNow {
    pub serial: u32,
    pub reports: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Inject {
    pub slot: u32, // ANY: attach to the first free slot
    pub what: u32, // 0: the state below, 1: attach, 2: detach
    pub state: PadState,
}
```

The kernel's side, for the drivers:

```rust
pub trait Motors: Send + Sync { fn rumble(&self, low: u16, high: u16); }
/// The slot, or None if all are taken. From the enumeration thread.
pub fn attach(pad: &abi::Pad, descriptor: &[u8], motors: Option<Arc<dyn Motors>>) -> Option<u32>;
/// From interrupt context, for every input report: `raw` with its ID's
/// byte if it has one, `state` the last one where the report has none of
/// it. `pads` fills in `time`, `reports`, `instance` and `packet`.
pub fn report(slot: u32, state: abi::PadState, raw: &[u8]);
pub fn detach(slot: u32);
```

STATE, REPORT and RUMBLE of an empty slot give
STATUS_DEVICE_NOT_CONNECTED. Closing the handle that last set a rumble
stops it, so a program that dies leaves no pad shaking.

The buttons' bits are XInput's, which are also the ones an Xbox 360 pad
sends. Piece 1 builds this table whole, with INJECT: a test program then is
a controller, and XInput, DirectInput and the joystick functions need no
USB to be written. `input/client` (`opos-pads`) wraps the codes for DLLs.

HID pads differ in which button is which. The report descriptor says where
the values are, a small table by USB id says which one is "A", and an
unknown pad gets the order most of them use. Xbox pads are not HID
devices: Xbox 360 pads speak the protocol of MS-XUSBI (interface class
0xFF, subclass 0x5D, protocol 1; a 20-byte report) and later ones that of
MS-GIPUSB, both Microsoft Open Specifications.

#### HID descriptors (`input/hid`, `opos-hid`; piece 9, used by 12)

```rust
pub struct Descriptor { pub collections: Vec<Collection>, pub fields: Vec<Field> }
pub struct Collection { pub kind: u8, pub page: u16, pub usage: u16, pub parent: Option<u16> }
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind { Input, Output, Feature }
pub struct Field {
    pub kind: Kind,
    pub id: u8, // report ID, 0: the device has none
    pub bit: u32, // of the first value, after the ID's byte
    pub bits: u8, // of one value, 1 to 32
    pub count: u16,
    pub flags: u16, // as the item has them: 1 constant, 2 variable, 4 relative
    pub page: u16,
    pub usages: Vec<u16>, // variable: value i is usages[min(i, last)]
    pub collection: u16,
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    pub unit: u32,
    pub exponent: i8,
}
pub fn parse(descriptor: &[u8]) -> Result<Descriptor, Error>;
impl Descriptor {
    /// Bytes of a report, with its ID's byte if it has one.
    pub fn report_bytes(&self, kind: Kind, id: u8) -> usize;
}
impl Field {
    /// Value `i`, signed if the logical minimum is negative.
    pub fn get(&self, report: &[u8], i: u16) -> Option<i32>;
    pub fn set(&self, report: &mut [u8], i: u16, value: i32) -> bool;
}
```

Values of a report are read here alone, in the kernel and in `hid.dll`.
Until piece 9's `parse` is in, piece 12 builds a `Descriptor` by hand.

#### XAudio2's engine (`audio/xaudio`, `opos-xaudio`; piece 17 built it, 18 uses it)

The types and every call are in `audio/xaudio/src/{lib,engine}.rs`. What a
user of it must know:

* **Making voices.** `master`, `submix` and `source` take their effects,
  and the last two their routes (none: to the master). `effects` and
  `destroy` give the old effects back. `Error` says why a call was refused;
  the DLL has XAudio2's code for each.
* **Setters** (`set`) take XAudio2's operation set: 0 acts now, others at
  `commit`. While the engine is stopped everything acts at once.
* **`run(out, event)`** is one pass, a hundredth of a second
  (`with_quantum(8, 375)` makes passes of 1,024 frames at 48 kHz). `event`
  is called in XAudio2's order and gets the engine too, so a buffer
  submitted from BufferEnd goes on in the same pass, without a gap. Routes,
  effects, a new master and `destroy` are refused with `Busy` during a pass.
* **`Event::Effects`** comes when a voice's effects are due, with the
  engine out of the way: the DLL calls `Aside::run` without its locks, as a
  program's effect may wait for them. If it does not, the engine runs them.
* **Gains glide** to a new value in the first millisecond of a pass, as
  Windows's do, and are there at once after a pass without sound.

The engine takes no locks, starts no thread and has no clock: the DLL owns
those, decodes ADPCM before `submit`, holds back what other threads ask for
during a pass, and writes the wrappers for the effects of programs.

How it was compared: `tests/windows/record.cpp` plays scenes on Windows
without a sound and prints callbacks, states, refusals and the bits of
every sample; `tests/recordings.rs` replays the 504 recordings.

#### Smaller seams

```rust
// desktop/sounds: the system sounds (20 fills it, 19 calls it)
pub enum Sound { Default, Asterisk, Exclamation, Hand, Question, Notification }
pub fn alias(sound: &Sound) -> &'static str; // ".Default", "SystemAsterisk", ...
pub fn play(sound: &Sound) -> bool; // on a thread of its own; false: off or none
pub fn enabled() -> bool;
pub fn set_enabled(on: bool);
pub fn file(alias: &str) -> Option<&'static [u8]>; // the WAV file built in

// win/user32/src/rawhid.rs: controllers in raw input (12 fills it, 13 calls it)
pub fn devices() -> Vec<usize>; // their hDevice values
pub fn info(device: usize, command: u32, data: &mut [u8]) -> Result<u32, u32>; // bytes needed
pub fn register(page: u16, usage: u16, flags: u32, window: usize) -> bool; // false: not one of its
pub fn input(raw: usize, command: u32, data: &mut [u8]) -> Option<u32>; // GetRawInputData's part
```

* **MessageBeep** (user32, piece 20) calls NtUserShell's new `SH_SOUND`
  with its argument; the kernel posts "SHELLHOOK" with the code
  `HSHELL_OPOS_SOUND` (0x4F53) and the argument in lParam, and the shell
  (piece 19) calls `opos_sounds::play`. Piece 1 adds the code and the post.
* **System sounds** lie in `C:\Windows\Media` as WAV files and are named by
  `HKCU\AppEvents\Schemes\Apps\.Default\<alias>\.Current`, where winmm's
  PlaySound (15) looks them up. The initrd carries them and the installer
  copies them there; on a system that is not installed, as in most tests,
  PlaySound falls back on `opos_sounds::file`.
* **avrt** (2) marks a thread through NtSetInformationThread; the mixer
  alone, started by the kernel, gets 24 without asking.

### Which part of each API, and why

2,801 programs and DLLs installed on the build PC, taken at random, were
searched for the names of the APIs (totals only): `ole32` is named by 284 and
CoCreateInstance by 150; `winmm` by 94, mostly for timeGetTime and
timeBeginPeriod (37 and 38), waveOutOpen and PlaySoundW by 4 each;
XAudio2, DirectSound, XInput, DirectInput and `hid` by about 5 to 11
each. So COM and winmm's timers matter to ordinary programs, and
the rest to games.

| DLL | Built | Left out |
| --- | --- | --- |
| `ole32` | apartments, in-process classes, memory, GUIDs, PROPVARIANT, memory streams | proxies between apartments and processes, DCOM, class servers in `.exe`s, structured storage, OLE clipboard and drag and drop; `oleaut32` |
| `mmdevapi`, `audioses` | shared mode, events or polling, conversion, clocks, sessions, volumes, meter, loopback | exclusive mode (refused as when Windows's setting forbids it), microphones, spatial audio, offload |
| `winmm` | timers, waveOut, PlaySound, mmio, joysticks | recording, MIDI, mixers and CD audio (none present), MCI (its strings fail) |
| `dsound` | software buffers, 3D, notifications | hardware buffers (Windows has had none since Vista), effects, recording |
| `xaudio2_9`, `_8`, `_7` | the whole voice graph, X3DAudio, volume meter, reverb, ADPCM | xWMA; the reverb's sound is OpOS's own |
| `xinput1_4`, `1_3`, `9_1_0` | everything a gamepad has | headset audio, wireless adapters, `xinput1_1` and `1_2` |
| `dinput8` | keyboard, mouse, controllers, simple force feedback | `dinput.dll` (versions before 8), action mapping's screens |
| `hid` | HidP_* on raw input's data | opening devices by path (`setupapi`) |

Windows.Gaming.Input and GameInput wait: programs that use them fall back
to XInput.

New system DLLs' base addresses (`opos_winabi::dll`), reserved here:

| DLL | Base | DLL | Base |
| --- | --- | --- | --- |
| `avrt` | `0x7FFB_3000_0000` | `xaudio2_7` | `0x7FFB_B000_0000` |
| `ole32` | `0x7FFB_4000_0000` | `x3daudio1_7` | `0x7FFB_C000_0000` |
| `winmm` | `0x7FFB_5000_0000` | `xinput1_4` | `0x7FFB_D000_0000` |
| `mmdevapi` | `0x7FFB_6000_0000` | `xinput1_3` | `0x7FFB_E000_0000` |
| `audioses` | `0x7FFB_7000_0000` | `xinput9_1_0` | `0x7FFB_F000_0000` |
| `dsound` | `0x7FFB_8000_0000` | `dinput8` | `0x7FFC_0000_0000` |
| `xaudio2_9` | `0x7FFB_9000_0000` | `hid` | `0x7FFC_1000_0000` |
| `xaudio2_8` | `0x7FFB_A000_0000` | | |

### Sound as built

What the interfaces above leave open, and what was decided on the way.

**The driver** (`kernel/src/drivers/hda.rs`, `opos-hda`). `start` after
`stop` resets the engine and begins at the next block of 128 bytes, so up to
31 frames are skipped: QEMU begins its buffer list anew where hardware goes
on in place. Rounds of the ring that nobody saw are not counted in the
position. QEMU's card fetches nothing between a period's end and its
interrupt's handling, so periods below 10 ms stutter there; a stalled host
leaves zeros, takes exactly 2,048 frames, or repeats old frames from a
period's end. The harness's recorder names every such frame and tells it
from a fault of OpOS.

**The kernel's devices** (`kernel/src/audio/`). No sample passes through the
kernel.

* MIXER and RENDER serve only the process that opened them; when it ends
  they are free, even if another process holds a duplicate of the handle.
* In the registry `Volume` is a REG_DWORD of the float's bits, `Muted` one of
  0 or 1, `Output` a REG_SZ. Anything else is ignored.
* A program's last level, set in any of its sessions, is what each new
  session of a program of that file name begins with. With 64 sessions
  there, the oldest without a stream makes room.
* A chosen output that is unplugged does not play: DEFAULT's rule decides.
* An interrupt more than half a period early was already counted with the
  one before it, and is ignored.
* Whoever fills the card's buffer comes back to WAIT within two periods;
  otherwise the kernel silences what has been played.
* The mixer's first thread runs at 16 from its first instruction, so that
  busy programs at 15 do not keep it from its device; the thread that mixes
  then gets its 24.
* An output that cannot be opened (its card failed) falls back on the null
  card, which RENDER lists behind the real ones, so that streams go on.
* A mixer is given up when it does not open its device in time (2 s, 10 s
  with `opos.fakes`), or goes three times within 2 s of opening it while
  streams run. Then streams are LOST and their events set; the next START
  tries again.

**The mixer** (`audio/mixer`, `audiodg.exe`). `shared.rs` reads and writes a
stream's section with atomics only, as its program writes it at the same
time; `voice.rs` takes one stream from its ring to stereo `f32`, with one
matrix for channel layout and all volumes that moves in a straight line over
a period; `list.rs` hands the streams of a pass over by swapping pointers;
`engine.rs` knows what is due and who was late. `starved` is the time mixed
less the time the taken frames last, so a fed stream counts none, whatever
its resampler's delay. After ten seconds without a stream that runs the card
is closed. A ring that cannot be mapped stays silent and is not tried again.

**WASAPI.** One period, 10 ms; the smallest buffer is 1,056 frames; rates
above 200,000 are not taken. The endpoint has one volume, so setting one
channel sets both. A session's channel volumes, icon and grouping are its own
process's, and E_ACCESSDENIED for another's. rustc 1.99.1 crashes in
`audioses`' LTO when the stub of `__CxxFrameHandler3` is inlined, hence its
`#[inline(never)]`. Session callbacks come from one thread, in the process's
implicit multithreaded apartment, which the first registration makes and
nothing ends. Taking back an IAudioSessionNotification waits for a call in
progress; an IAudioSessionEvents does not.

**DirectSound.** All buffers of a process are mixed in the DLL into one stream
by a thread that wakes every 10 ms. All that can change lies in one state
behind one lock, and the COM objects hold keys into it; a buffer whose device
is gone answers DSERR_INVALIDPARAM where Windows reads freed memory. The write
cursor is what was mixed, the play cursor 30 ms behind; Stop moves the play
cursor to the write cursor; a one-shot buffer has ended once it is mixed; a
looping buffer told to end goes on from its write cursor to the end of the
buffer; an event is set in the pass that moves the play cursor over its
offset. The exports have Windows's ordinals, as the SDK's `dsound.lib` imports
by them.

**XAudio2.** All code is in `win/xaudio2`; the DLLs only have the exports, and
2.8 forwards to 2.9 as on Windows. There are two locks: `pass` is held for a
whole mixing pass, callbacks included, so DestroyVoice, StopEngine, new sends
and new effects wait for its end; `lock` guards the engine and is given up
around each callback and each effect's Process and, in a pass, SetParameters,
so one that waits holds up none of the other calls. Voices made in
OnProcessingPassStart are in that pass; those made later in it begin with the
next. Default matrices are computed: speakers on a circle (front 30, side 110,
back 135 degrees), constant-power panning to the neighbours, divided by the
greatest row sum, rounded to thousandths, then the low channel's share; all
371 recorded from 2.9 and 2.7 come out bit for bit. Without a device the graph
runs by the clock, so the DLLs also run on Windows beside a test program,
which is how they were first compared.

**winmm.** 16 timer events share one time-critical thread on a waitable timer,
and missed periods are made up for, as on Windows. Each open waveOut device is
a stream with a thread that fills it, and callbacks may call waveOut. A stream
that is LOST goes on by the clock and is started again after 1 s, then after
twice as long each time. `kernel32`'s Beep calls winmm's `OpOSBeep`, so no
process carries the audio client that does not beep.

**The volume in the desktop.** `desktop/shell/src/sound.rs` is the system's
sound as the desktop shows it, and Settings includes the same file. A thread
waits in `Control::wait` and posts one message at a time, so the dock, the
panel and the page follow each other. A program's slider is its factor; a
volume key moves the master's slider 2 of 100, and turning it up unmutes. The
panel opens from the dock's speaker or with Ctrl+Win+V, and
`settings /volume [0-100]` sets or says the volume without a window.

**System sounds.** `desktop/sounds/gen` computes the six files, the same
bytes on every build: peak below -12 dBFS, no two more than half alike. One
thread in a process plays them; the latest wins and the older one fades out
in 5 ms. Off is Windows's "No Sounds" scheme (`.None`), so PlaySound's
aliases follow the same switch. The kernel adds missing sound keys to the
default hive at every start and changes nothing that is there.

### Controllers as built

**USB pads** (`kernel/src/drivers/usb/{gamepad,xusb,gip}.rs`, `opos-hid`,
`opos-xbox`). Reports go to the table from the interrupt handler; slots are
given and taken on the USB thread, with no lock held. Every well-formed report
reaches the table and counts, also one without the controls, which leaves the
state as it was; a malformed one changes nothing. A ninth pad gets the first
slot that becomes free, with what it said last while it waited. A mouse or
media keys in the same HID interface as a pad work beside it (`hid.rs` decodes
their reports).

* `send` queues an output packet and never waits, also from a report's
  handler; `send_latest` (the motors) replaces the value that still waits.
  At the third failure of one packet the OUT pipe is given up; the pad
  stays a controller.
* A wired Xbox 360 pad has its slot when it is enumerated, a wireless one
  with its link's packet or its first controls. An Xbox One or Series pad
  has it from its first input report on: headsets speak the same protocol,
  and nothing before that report says that it is a gamepad. (Its metadata
  would; the document names the payload of the acknowledgement which that
  takes and does not lay it out.)

**XInput** (`win/xinput`). The packet number is the program's own, so
XInputEnable(FALSE) moves it when it hides a pressed button. Motors stop when
XInput is disabled or its DLL unloads, and go on when it is enabled. A held
key repeats after 400 ms, then every 100 ms: OpOS's choice, as no controller
could be measured.

**DirectInput** (`win/dinput8`, rules in `opos-dinput`). Keyboard and mouse
are raw input on a hidden window in DirectInput's own thread, as on Windows. A
controller has a thread only while it is acquired and its program wants to be
told; it waits for `reports`, and reads the last report of each ID, so nothing
is lost behind a report of another kind. A relative axis is the sum of its
reports' motion; only the last report can be read, so the motion of one that
another follows at once is lost. A lost device sets the program's event, and
answers DIERR_INPUTLOST until Acquire or Unacquire; a refused Acquire leaves
it not acquired; a buffer outlives Unacquire.

**Raw input and `hid.dll`.** A pad that is no HID device (Xbox, injected)
appears as the gamepad `opos_hidp::pad` describes, the same in DirectInput
and raw input. Its path has `IG_` in it when it is in one of XInput's four
slots, which is how programs that use both leave it out of one. A report is
delivered when it differs from the last one with its ID.

### Testing sound and controllers

**In QEMU.** A run that wants sound gets `-audiodev wav` and an HD Audio
controller with `hda-output`; no run uses the host's speakers (`cargo
xtask run --sound` is the one exception, for a person). The harness must
end such a run with QMP's `quit`: killed, QEMU loses up to its last 4 KiB.
The WAV's lengths stay 0 either way, so the recorder goes by the file's
size. The checks, in order
of strength:

1. *Exact.* The test plays seeded random 16-bit samples; the harness makes
   the same ones, finds them in the file and compares every one. Where a
   run differs, the seed says which frames are missing or repeated, and
   the gaps must match the glitches OpOS counted and their lengths.
2. *Computed.* For volumes and mixes the harness runs `opos-audio` on the
   host and compares its output, exactly.
3. *Measured.* For resampled sound, the resampler's own bounds on tones:
   frequency, level and noise by a Fourier transform; the system sounds are
   recognised by correlation.

QEMU's sound card runs on the machine's clock, so a stalled host makes gaps.
They count as the host's only if the mixer says so when the card stops
(interrupts late, no period missed by itself); the test then plays again,
three times at most. Where nothing is proved it plays once more and then
fails. The programs' lines and exit codes count too: only a missing C
compiler leaves a scenario out. The mixer also writes in which periods each
fault was, and which stream was starved for how long. The two-minute runs
of four streams (`xtask/src/sound/long.rs`) hold every gap, repeat and
silence of the recording against those lines: one that was not counted
fails, and the host excuses only what happened while it was late.

**Against Windows, silently.** Programs that run on the host follow these
rules (the harness refuses a program whose source calls what they
forbid): buffers hold zeros (or carry AUDCLNT_BUFFERFLAGS_SILENT); no volume, mute
or default device is ever set; WASAPI streams take
AUDCLNT_STREAMFLAGS_NOPERSIST; never exclusive mode (it would silence
whatever is playing) nor the communications role (it turns other programs down);
never MessageBeep, Beep or a system sound. What is compared is what silence
shows: formats, sizes, errors, the order of calls, events and callbacks,
positions within a stated tolerance. A program that needs sound in the
stream runs in OpOS only.

XAudio2 is the exception where samples can be compared too: an effect on
a submix voice notes what reaches it and passes on zeros, and the
mastering voice's volume is 2^-20 besides. Tried on Windows 11: of 9,568
samples at 48 kHz none differed from the input, in mono and stereo;
4,800 frames at 44.1 kHz came out as 5,223.

A host without an output device makes the comparisons NOT-COMPARED, as an
idle desktop does for `insend`.

**Controllers.** QEMU has no gamepad, and the host may get no driver, so the
harness plays one over `-device usb-redir` and a local socket, written from
the protocol's public description. In the trial OpOS enumerated such a pad and
opened the interrupt pipe of such a mouse. It needs the capabilities for
packet sizes, 64-bit ids and 32-bit bulk lengths, or QEMU refuses it on xHCI.
Reports are sent when the test asks (`OPOS-INJECT pad0:...`), and rumble comes
back to the harness, which says what it got when it is asked (`OPOS-USBPEER`).
The answer is typed on the serial port: a program that the kernel's shell
runs reads it from its console (`input/tests/harness.h`). Interrupt endpoints
are listed to QEMU as bulk ones: of an interrupt endpoint it keeps one report
and drops the others.

The kernel's tests play ten models. `cargo xtask pads` runs programs
(`input/tests`) with such pads, from the report on the wire to XInput,
DirectInput and raw input; the Windows C programs inject their controllers,
which have no report descriptor, and compare with Windows only what a PC
without a controller shows.

### What is measured (Phase 7)

| Metric | What |
| --- | --- |
| `wake_latency` | from an event to a thread at 24 running, idle and with hogs on every processor (µs) (piece 2) |
| `hda` | interrupts a second and how late they come (piece 4) |
| `audio_mix` | time a period for 1, 8 and 32 streams, with and without resampling (piece 6) |
| `audio_latency` | from a program's write to the converter's position (ms) (piece 6), and per API from the pieces 14, 15, 16 and 18 |
| `audio_glitches` | periods missed, the host's and OpOS's own apart, over the run (piece 6) |
| `pad_latency` | a report's arrival to the waiting program (µs) (piece 9) |
| `xinput_poll` | one XInputGetState (ns), on OpOS and on Windows (piece 11) |
| `mm_timer` | the intervals of a 1 ms timeSetEvent timer (piece 15) |

## GPU (Phase 8)

*Being built.* The design the pieces of Phase 8 follow (their order is in
[ROADMAP.md](ROADMAP.md#phase-8-gpu)). What they share is fixed here first,
to the byte, so that twenty-four of them can be built at the same time
([The shared interfaces](#the-shared-interfaces)). Phase 9's Direct3D 9, 11
and 12 are written on the graphics layer described here, so it is cut to
their needs.

### What this rests on

Checked on the build PC (Windows 11, QEMU 11.1.0, i7-14700K, RTX 3060)
before the plan was written:

| Question | Measured |
| --- | --- |
| Does QEMU's 3D device start here? | `virtio-gpu-gl-pci` starts with `-display egl-headless` and `sdl,gl=on`, not with `none` (no OpenGL) nor `sdl,gl=es` (it crashes); with `gtk` it warns that its console lacks DMABUF support. |
| Does it draw? | Yes, with virgl: a script over qtest made a context, cleared a 64x64 target and read back exactly the colour asked for. The host's side is ANGLE over Direct3D 11 on the RTX 3060; the first read back took 0.75-0.8 s. ANGLE could not be moved to WARP or SwiftShader with `ANGLE_DEFAULT_PLATFORM`, so results depend on the host's card. |
| Venus (Vulkan)? Native contexts? | No: "Render server support was not enabled in virglrenderer", "DRM native context support was not enabled". The device then answers nothing. |
| Blobs? | The GL device offers them with `hostmem`; making one was not tried. The 2D device refuses: "need rutabaga or udmabuf". |
| OpOS on the GL device? | No display: SET_SCANOUT is answered with an error, and the start took 21 s instead of 2. |
| Faster than emulation (WHPX)? | "No accelerator found": the Windows feature is off, and turning it on is a change to the host. |
| SIMD in OpOS under emulation | 120-160 million float additions with a multiplication a second and processor (natively 9,000-10,000), 190-355 million pixels of integer blending (2,800-2,900), 13 million gathered values (1,060). Four threads do four times the work of one. AVX2 and FMA work. |
| Code a program makes itself | Runs: PAGE_READWRITE, then PAGE_EXECUTE_READ, FlushInstructionCache. |
| A reference for pixels | WARP, Windows's software Direct3D (feature level 11.1), draws off the screen, the same twice. `fxc` and `dxc` are in the installed SDK. |
| A reference for Intel's machine code | `iga64.dll`, Intel's own assembler, comes with the installed graphics driver, assembles and disassembles Xe-LP code, and does not need the GPU. |
| The PC's own Intel GPU | A UHD Graphics 770 (8086:A780), **disabled** in Windows; OpenCL and Direct3D do not see it. |
| Changes of the screen's size | A VNC client's resize request (`-vnc` with `-display none`) raises virtio-gpu's display event: OpOS logged 1600x900. No window is needed. |

**virtio-gpu's 3D mode is therefore not used.** It runs on this host, but:
the OASIS specification calls what SUBMIT_3D carries "an opaque command
stream", and the stream, the capability sets and the shader text (TGSI) are
described only by the headers and pages of Mesa and virglrenderer, from
which OpOS derives nothing; Mesa's developers declared virgl unmaintained in
2026; and Venus, whose commands follow a published standard, is not in this
build. virtio-gpu stays what it is, a screen, and learns to change its size.

What takes its place:

* **A software GPU of OpOS's own**, behind the same graphics layer as the
  real one. It is the reference: its picture of a scene is compared with
  what WARP draws on Windows. It also serves machines whose GPU has no
  driver, as WARP does on Windows. Under emulation it is slow (a shader of
  20 operations over a full 1280x800 screen takes about a tenth of a second
  on one processor), so in QEMU it proves that drawing is right, not fast.
* **A test engine in the kernel**: a made-up GPU that fills, copies, waits,
  faults and hangs through page tables of its own, so that submission,
  fences and recovery are tested in QEMU as they would run on a card.
* **A model of the real GPU's engine**, written from Intel's manuals by
  another session than the driver, on which the driver runs in host tests.

### The first real GPU

| Family | Public | Missing | Verdict |
| --- | --- | --- | --- |
| **Intel Xe-LP** (Gen12: Tiger Lake, Rocket Lake) | All of it: 17 volumes for Tiger Lake (over 7,000 pages: registers, commands, structures, memory, 3D pipeline, instruction set, display, workarounds) and 5 more for Rocket Lake (configuration, display registers, display workarounds). Work is submitted by registers; the firmware files are for power saving and scheduling. | A manual for the 12th to 14th generation processors, whose GPU is the same family. | **First.** |
| Intel Gen9 (Skylake), Gen11 (Ice Lake) | As complete | Old | Second choice |
| Intel Arc (DG2) | 18 volumes | Starting the card and its firmware were not checked | Later: the same compiler and state serve most of it |
| AMD (GCN, RDNA) | Instruction sets; packets of older chips | No register, packet or display manual was found for RDNA; every chip needs several signed firmware files | No |
| NVIDIA (Turing and later) | Class headers | The instruction set; the GPU starts only through NVIDIA's signed firmware | No: the PC's RTX 3060 cannot be driven from public documents |
| VMware SVGA, QXL | 2D | QEMU's have no 3D | No |

**The target is Rocket Lake's GT1** (UHD 750: 32 execution units). Its own
volumes cover its configuration and its display; everything about the engine
comes from Tiger Lake's, the same architecture, and each workaround taken
over says so ("Tiger Lake, assumed"). The build PC's UHD 770 has the same
architecture and number of units, no manual of its own, and is taken as *the
same until it shows otherwise*: the driver knows it by a table entry marked
"unproven", which is used only with the boot option `opos.gpu=try`. Intel's
terms allow software written from a manual for "the Intel product(s)
referenced" in it, which the UHD 770 is not: a question for the project's
owner (ROADMAP, "Decisions").

**Nothing of it has run on the chip when the phase ends**, unless the owner
says yes to starting OpOS on the PC. STATUS.md must say so in those words.

### Where the parts run

```
 program ── d3d9, d3d11, d3d12 (Phase 9) ─┐      opcomp.exe: the GPU renderer
                                          ▼      ▼
                opos-gpu, the graphics layer (interface L)
                 │ records commands, checks them, keeps memory alive
        ┌────────┴── interface B: a back end ──┐
        ▼                                      ▼
  opos-soft: the software GPU          opos-xe-user: Xe-LP
  opos-raster  opos-jit  opos-texture  opos-xe-compiler  opos-xe-isa
        │  threads of the program              │ batches of commands
 ───────┴──── interface D: \Device\Gpu ────────┴───────────────────────
  kernel/src/gpu: devices, memory, addresses, queues, fences, chains
        │ interface K: an engine
        ├── test.rs, the test engine
        └── drivers/xe.rs over opos-xe (tables, contexts, submission)
  kernel/src/gui/display.rs ── interface S: a screen
        ├── the firmware's framebuffer   ├── virtio-gpu   └── Xe's planes
```

* **As much as possible is in user mode**, as on Windows: a program's
  shaders are compiled and its commands written in its own process. The
  kernel gives memory and addresses, starts jobs, keeps fences and
  recovers. It never looks into a job: the GPU's page tables keep one
  process out of another's memory.
* **Both back ends are libraries in the layer**, linked into whoever uses
  it. A mistake in one ends that program.
* **Everything that can be is a `no_std` crate tested on the host**, the
  software GPU included: it runs natively in `cargo test`, sixty times
  faster than in QEMU.

### The kernel's part

`\Device\Gpu` ([interface
D](#interface-d-the-gpu-device-winabisrcgpurs-piece-2-chains-15)). A handle
on which OPEN was called is a *device*: one adapter, one space of GPU
addresses, up to 64 queues. It belongs to the process that called OPEN:
closing it, or that process dying (even if another holds a duplicate of the
handle), ends its jobs, waits until no engine can reach its memory, and
frees it.

* **Adapters.** Real ones first, in the order found; the software adapter
  is always there and always last. The software adapter has memory, fences
  and chains but no queues: its jobs run on threads of the program, which
  signal the fences themselves. The test engine is listed only with
  `opos.fakes`.
* **Memory is a section** (`DataSection::resident`: its pages never move). A
  program maps it with NtMapViewOfSection, shares it by duplicating the
  handle and frees it by closing. Integrated GPUs of this family share the
  processor's last-level cache, so the memory is ordinary cached memory;
  other cache kinds are given at BIND for the GPU's side and, from piece 3,
  as section attributes for the processor's (SEC_WRITECOMBINE, SEC_NOCACHE).
  **Only such sections have pages a device may use**: a section is marked as
  plain, resident or for the screen, and BIND, CHAIN and OpPresentMemory
  refuse a plain one. A process may have at most half of the machine's
  memory this way. Memory on a card is not in this phase; NewMemory has a
  flag kept for it.
* **Addresses are chosen by the program's library**, as Direct3D 12 needs:
  BIND puts pages of a section at a GPU address, or takes them away. A
  binding holds its section. Taking pages away clears their entries, then
  flushes every engine that ran this space, with its address caches, and
  waits for that; only then are the pages freed. Waiting for earlier jobs
  alone would leave stale entries behind.
* **Jobs.** SUBMIT names a queue, the address and length of commands, up to
  eight fence points to wait for and eight to signal. The kernel holds a job
  back until its waits are reached, then hands it to the engine; at most two
  are in the hardware, so one is ready when the other ends. A queue runs its
  jobs in order; different queues are only ordered by fences.
* **Fences** are 64-bit counters that only grow, objects of their own that
  processes share by handle. Programs and engines signal them; programs
  wait for several, with a time limit, or have an event set. This is
  Direct3D 12's fence and carries 9's and 11's queries. A job that failed
  signals its fences too, so nobody hangs behind it: the device's STATE
  says what happened.
* **Recovery.** A job that has run for two seconds without ending is hung:
  the engine is reset, that device is lost (every later SUBMIT, BIND and
  QUEUE says so; its fences and chains go on) and the others go on. Jobs in
  the hardware that had not begun run again. One that had begun cannot: it
  may have blended or counted already. It ends, and its device is lost too.
  A page fault of the GPU does the same as a hang, at once.
  Resets are counted for the process that caused them: after three in a
  minute it may not OPEN again. The adapter itself is given up only when a
  reset fails, or an empty job hangs after one.
* **Locks.** The window manager's lock, then the table of devices, a device,
  a queue, a chain, a fence; an engine's own locks come last. Under the
  window manager's lock a chain is only unlinked: the GPU thread signals its
  fences and drops its sections, as `unmap_retired` does for surfaces.
  `Done::done` may be called from an interrupt, so it only marks the job and
  wakes the GPU thread (priority 16), which signals fences and starts what
  waited.

As built (piece 2), in `kernel/src/gpu`; the head of `mod.rs` is the map,
with the order of the locks:

* MEMORY, BIND, QUEUE, SUBMIT and STATE answer only the process that called
  OPEN; the codes of fences, ADAPTERS, FIGURES and CANCEL answer any handle.
  Queues are numbered from 1; a DeviceState's queue 0 is none.
* BIND over what is bound replaces it, and pages are let go only when the
  engine has forgotten them.
* Only the job in front of a queue waits in a fence. Jobs end on the GPU
  thread or on the thread that ends the device, under the queue's order.
* A job is hung two seconds after its engine began it (`Queue::begun`), so
  one behind another device's long job is not. The device is blamed first,
  then the engine starts again, then the queues are killed; an empty job
  then shows whether the engine works.
* Recovery needs no memory: the empty job's addresses are made with the
  adapter, and one that finds no room is tried again. Engines are watched by
  kind, so one that stops is seen while others are busy. The GPU thread ends
  at most 64 jobs of a queue in one go. `Queue::kill` and `Space::unbind`
  return soon also on a dead engine.
* Limits: 64 devices, 65,536 sections, 262,144 bindings and 65,536 waiting
  events a process; 4,096 jobs a device; 4,096 events a fence.

### Windows that present whole pictures

A program that draws with the GPU does not draw into the window's surface:
it makes a *chain* of two to four pictures for the window and presents
them in turn (Direct3D's swap chain).

* A present names the picture, a fence point that says when it is drawn,
  and how many frames it must stay. **The kernel shows it to the compositor
  only once that point is reached**, so a program whose GPU work hangs
  leaves its last picture on the screen and nobody waits for it.
* A present is *due* when its point is reached and the one before it has
  stayed for its frames. Each time one becomes due the scene's serial rises,
  so the compositor wakes; the kernel keeps a deadline on the frame clock
  for the next one waiting.
* The compositor asks for the picture that is due (SHOWN), draws from it
  and says when it has finished with older ones (RELEASE); the kernel then
  signals the chain's `released` fence, which is what the program waits
  for. So nothing is copied and no picture changes while it is read.
* A chain belongs to its window's client area. GDI drawing in the same
  window is covered by it, as on Windows. A new chain takes the old one's
  place when its first present is due.
* **With nobody looking** (no compositor, a hidden or minimized window, a
  compositor that crashed) the kernel retires presents itself on the frame
  clock and signals `released`, so a program never waits for a compositor.
  When the owner's handle goes, all it held counts as released.
* **Nothing in a chain is trusted.** The kernel checks size, stride, offset,
  format and damage against the section before the compositor sees them.
* The CPU renderer reads the pictures too, as a layer whose pixels lie in
  a mapped section (`Content::Frame`): programs with chains work on every
  machine.

As built (piece 15), in `kernel/src/gpu/chain` and the compositor's `chains`:

* A present stays for its interval from the frame it is first seen in; with
  interval 0 the newest that is ready wins. Four presents may wait, a fifth
  waits for room, and one that CANCEL ends never was: its serial is free, and
  those before it go on and come back. `turns.rs` is this rule alone, without
  locks or a clock.
* `released` never reaches the picture that shows: it comes back once another
  has its place and the compositor is done with it.
* Only a window on the desktop may have a chain; a child window's is refused
  with STATUS_NOT_SUPPORTED. A process has at most 64.
* What GDI drew is untouched below the pictures: it shows until the first one
  is ready, and again when the chain ends.
* In the compositor a picture is a layer just above the window's body. It
  takes the body's `dest`, opacity and visibility each frame, and as its clip
  the body's rounded rectangle one pixel inside the border, so it follows the
  opening and closing animations. A picture of another size than the client
  area is stretched over it. A window that closes takes its last picture along.
* `Shown` does not carry PRESENT_NO_FLIP, so a compositor cannot know of it.
  Formats 24 and 10 are taken, but the CPU renderer shows nothing for them.
* While such a window fades, what GDI drew shows through a little: both layers
  have the window's opacity.

### The screen

`Backend` in `display.rs` becomes a trait, [interface
S](#interface-s-a-screen-kernelsrcguiscreenrs-piece-14-xes-by-21), with the
framebuffer and virtio-gpu behind it, and Xe's planes later.

* **Presenting from memory** (`OpPresentMemory`): the compositor gives a
  section instead of a pointer, a fence point to wait for and one to
  signal. The call returns at once; one present may wait, a second blocks.
  A screen that can flip shows that memory from the next vertical blank,
  without a copy or a tear. For the others the display's thread copies the
  damage from its pages once the point is reached, then signals `gone`.
* **The frame clock** follows the screen's vertical blank interrupt where
  there is one, else the timer, as today. Programs cannot tell.
* **Modes.** virtio-gpu takes any size: its display event (the host's
  window, or the harness's VNC client) or `OpSetMode` from Settings makes a
  new scan-out, from a list of pages, so that it does not fail for want of
  one free block. The scene's serial rises and `DisplayInfo`'s last word
  counts the changes; the owner, seeing it move, asks for the display's data
  again and draws everything; the window manager sends
  WM_DISPLAYCHANGE, moves windows that would be lost and gives maximized
  ones their new size. The mode is kept in the registry. The list comes from
  the screen's EDID, written from VESA's standard. The firmware's
  framebuffer has one mode.
* **Xe's planes**: the driver keeps the mode the firmware lit. It reads the
  pipe, the size and the plane from the registers, saves the plane's
  control, stride and address, and changes only those (a flip; the address
  is written last and arms the others), the cursor and the vertical blank
  interrupt. The cursor plane is offered only where the firmware left it
  room in the display's buffer. EDID is read over AUX (DisplayPort, Tiger
  Lake's manual) or GMBUS (HDMI; only Skylake's manual describes it, so
  unproven); without it, the lit mode is the only one. Setting other modes
  needs clocks and voltage tables of each board: not in this phase, and so
  neither is sound over HDMI.

As built (piece 14): the scan-out is a list of pieces, large blocks first,
then single pages, so it needs no contiguous memory; it is mapped at
0xFFFF_E800_0000_0000, 64 places of 1 GiB. The screen follows `set_mode` and
the host's display events, and `mode_serial` and the scene's serial rise. An
owner that has not asked for the display's data since then presents for the
size it knows, clipped. An ordinary present, or the owner's end, takes the
place of a present that waits, and signals its `gone`.

As built, changing the size (piece 23):

* `opos-edid` reads a screen's modes from its EDID: the base block, CTA-861
  and DisplayID, block by block. A block with a wrong sum is passed over; at
  most 8 blocks are read.
* `kernel/src/gui/resize.rs` has OpListModes, OpSetMode and what follows a
  change: the work area is cut to the screen, the cursor and its clip stay on
  it, and every top-level window is sent WM_DISPLAYCHANGE, for which nobody
  waits. `Mode.flags` 4 lends a mode to the calling program until it ends
  (CDS_FULLSCREEN).
* Each program moves its own windows. user32 does it before the window's
  procedure sees WM_DISPLAYCHANGE, or WM_SETTINGCHANGE for the work area
  (`minmax::refit`): a maximized window fills the work area, a snapped one its
  zone, and one whose caption could no longer be reached comes in, also where
  a minimized window will be restored. Windows put outside the screen on
  purpose stay there.
* The shell draws its wallpaper for the new size, places the dock, the toasts
  and its panels, sets the work area again and tells every window. The
  compositor takes the size at its next frame and draws all of it.
* The mode kept with CDS_UPDATEREGISTRY is in `DefaultSettings.*` under the
  key EnumDisplayDevices names
  (`HKLM\System\CurrentControlSet\Control\Video\OpOS\0000`). The shell sets it
  when it starts.
* gdi32 asks for the screen's size each time instead of keeping it.

### The graphics layer

[Interface
L](#interface-l-the-graphics-layer-gpulayer-opos-gpu-piece-4-used-by-13-25-and-phase-9)
has the shape of Direct3D 12, the lowest of the three it must carry:

| Direct3D 12 | The layer | Direct3D 11 and 9 (Phase 9) |
| --- | --- | --- |
| Command lists, queues | `List`, `Queue` | The immediate context records a list and submits it at Flush, Present or when it waits |
| Root signature, tables | 80 *root* words for each of graphics and compute: the 64 a program may have, and 16 for the translator (static samplers, its own constants). A shader finds a view at `root[table] + index` in the view heap; a root buffer is an address in two words | Each draw puts its bindings into a ring in the heap and one index into the root |
| Heaps, placed resources | `Memory` and resources placed in it | A pool in the translator |
| Pipeline states | `graphics()`, `compute()`: whole states, compiled at once | Combined from the separate states, kept by their hash |
| Barriers, fences | the same | Written by the translator |
| Shader bytecode (DXBC, DXIL, 9's) | OpOS's own form, below | |

* **What a command may do is Direct3D 11.3's functional specification**
  (Microsoft publishes it): the rasterization rules, filtering, blending,
  what a shader's arithmetic gives. Where it allows a range, the software
  GPU's answer is the layer's.
* **Commands are Rust values** (`Command`), recorded into a list. `finish`
  checks the list (states, sizes, formats) and has the back end translate
  it, on the thread that recorded it. A list can be submitted many times.
* **Lifetime.** A list holds what it names; a queue holds submitted lists
  until their fence is reached. Phase 9's Direct3D 12, whose programs keep
  things alive themselves, asks for lists that hold nothing
  (`Hold::Nothing`).
* **Errors.** Recording never fails: the first mistake is kept and comes
  out of `finish`. A lost device fails every call with `Error::Lost`, and
  fences count as reached.
* **Which back end:** `Device::open` picks it by the adapter's kind:
  `opos_soft::backend` or `opos_xe_user::backend`; the test engine gives
  `Unsupported`.
* **Not in this phase:** geometry, hull and domain shaders and stream
  output (the enumerations have their places; `Info` says they are absent),
  tiled resources, ray tracing, mesh shaders, video.

As built (piece 4):

* Rules are about data, not about a resource's state. A write is seen by the
  use that made it and by the uses barriers carried it to; a write after a
  read, or after a write of another kind, needs a barrier. Textures are
  followed by plane, mip and layer, buffers by ranges of bytes, within a
  list; between lists everything is visible.
* Shaders reach views through heaps, where the layer does not look, so after
  a barrier to a use that use is taken as having happened. A barrier from a
  write that did not happen is a mistake; one from a read that did not is
  none, since a state of Direct3D 12 can be several.
* A shader's stores through an address in the root are writes as storage.
  Heaps, and what was imported to be read, are never written. Depth that is
  only tested needs no barrier in the use that writes it.
* `layer` and `layers` of an attachment or a view of a volume are its
  slices. Depth may be larger than the targets of colour, whose size counts.
* Memory goes back to the system with its last Arc. A list that holds takes
  what its commands name when it is recorded, and what its heaps' views name
  when it is submitted, until the queue's own fence passes it. What finished
  work held goes at the next submission, `idle`, a new queue, or when memory
  runs out: the layer has no thread of its own.
* `idle` on a lost device answers Lost; after a wait for a fence one looks at
  `Device::lost`. A back end's `submit` takes all of a call or nothing, up to
  MAX_POINTS points each way.
* Copies between blocks and texels of the same size, which Direct3D allows,
  go through a buffer.

### Shaders

`opos-shader` is the one form every front end writes and every back end
reads ([the shared
form](#a-shaders-form-gputypessrcshaderrs-piece-1-opos-shader-passes-it-on)).

* **Scalar and typed.** Every value is one number (Bool, I32, F32, I64,
  F64). Both back ends run eight or sixteen lanes at a time, one value a
  register, and DXIL is scalar already; vectors of the older bytecodes are
  taken apart.
* **Structured.** Blocks nest through `If` and `Loop`; there is no goto.
  Each value is made once and seen in its block and those inside it; what
  must cross blocks goes through *variables*. So a front end needs no phi
  nodes and a back end no analysis of the graph: a variable is a register
  written under the mask of the lanes that run.
* **Meaning.** That of Direct3D's bytecode: denormal floats count as zero,
  minimum and maximum give the number when one side is not one, conversion
  to integers saturates and turns NaN into 0, shifts use five bits, an
  integer divided by zero gives all ones, reads outside a view give 0 and
  writes there do nothing. Direct3D 9's "zero times anything is zero" is an
  operation of its own.
* **What must be equal, and what may differ.** Add, Sub, Mul, Mad (rounded
  after the multiplication and after the sum), Fma (rounded once),
  comparisons, conversions and integers give the same bits everywhere; of
  two zeros Min and Max give the first; all NaNs count as one. Only Rcp, Div,
  Sqrt, Rsqrt, Exp2, Log2, Sin and Cos may differ, within the error the
  functional specification allows. Phase 9 turns Direct3D's `mad`, which may
  be either, into the one `Info::fused` names.
* **Three ways to run it:** the interpreter, plain and slow, defines what
  is right; `opos-jit` makes x86-64 code for eight lanes (AVX2 and FMA;
  without them the interpreter serves); `opos-xe-compiler` makes Xe-LP code
  for 8 and 16 lanes. Random shaders of the exact operations run through all
  three and give the same bits; the inexact ones are checked one by one
  against their bounds, since an error of one grows in the next.
* **Passes** (`opos-shader-passes`) work on the shared form, before either
  compiler: folding, dead code, variables that become values, common
  expressions, which values are the same in all lanes, how long each lives.
* **There is no shading language.** The compositor's shaders are Rust
  functions over the `Builder`; a text form exists for tests and dumps.
* **Compiled code is not kept on disk** in this phase.

As built, memory for devices (piece 3):

* Mappings in the window for devices' memory are not global, so one shootdown of
  all processors takes them back, also the page tables that became empty.
* A program's page keeps its cache kind in its state byte: private memory has the
  one it was reserved with, a view its section's. What only a view asks for shows
  in `VirtualQuery` until a page is touched, and becomes true for a copy of a page
  that nobody had touched. So no frame is ever mapped in two ways.
* The kernel's direct map stays cached: code that reads or writes a frame of an
  uncached section there calls `vmm::flush_lines` around it.

As built, the passes (piece 6, `opos-shader-passes`):

* `optimize` walks a shader forward (folding, common expressions, variables made
  values, conditions that are known, small blocks made Selects) and sweeps it
  backward, in turns until nothing changes, eight at most. Folding computes with
  the interpreter's own arithmetic, so the inexact operations keep its bits too.
* They work without phi nodes: a variable carries a value from block to block,
  and what it holds is known, one of two by a condition, or unknown.
* A loop that changes nothing is taken to end, so it goes.
* A constant is no instruction: all stand at the start of block 0, and both
  compilers put them into what reads them.
* `last_use` counts the first instruction as 1, blocks follow their If or Loop,
  and the end of a loop counts one more; 0 is unused. A value from before a loop
  that is read in it lives until the loop's end.
* `varies`: a compute group's number, root words and constants are the same for
  all lanes; inputs, other system values, atomics, counters and scratch differ.
  Slopes differ where lanes of a quad may be missing.
* Xe-LP's compiler takes a cube sampled with a z of constant 0 for a flat
  texture. A shader in which the passes would make such a zero is compiled as it
  was.

#### Programs that draw through it (`gpu/tests/apps`, piece 25)

* `cubes`: 1,000 lit cubes with mipmapped textures and a shadow map; host
  tests hold each pixel against a ray tracer. `particles`: 16,384 of them,
  moved by a compute shader with exact operations only, so plain Rust has the
  same bits after any step. `gpuresize`: a picture that shows its own size.
* The step `gpu` (`xtask/src/gpu/apps.rs`) runs them in OpOS on the software
  adapter: three beside each other show what the host draws, are sized with the
  mouse, and one that hangs is ended through Task Manager while the others go
  on and its GPU memory comes back; two draw for two minutes while windows
  open, move and close, and no picture changes while the compositor reads it;
  Task Manager's figures stand beside a test engine kept busy for a known time.

### The software GPU

* **Memory** is the program's own mapping of the section; its "GPU address"
  is the pointer. Textures are linear, laid out by `opos_texture::Layout`.
* **Drawing.** Vertices are shaded eight at a time and kept for reuse,
  clipped, and set up with 8 bits below the pixel, as Direct3D asks.
  Triangles go into bins of 64x64 pixels, in order; the crew's threads each
  take a bin, test coverage and depth, run the pixel shader on two quads at
  once and blend. Within a bin the order is the program's, so the result
  does not depend on the number of threads.
* **Tolerance.** Coverage must equal WARP's where a scene gives its corners
  on the grid of 1/256 pixel and nothing is clipped. Colours may differ by
  one step of the format (floats: 1 in 255 of the value, or 1/255 near
  zero). A scene that needs more says why beside it; at most one pixel in a
  thousand may then differ by more, only on an edge, and the report lists
  every such scene.
* **Compute** runs groups on the crew. A barrier switches stacks between
  the bundles of a group.
* **Queues** are one thread each, which waits for fences, runs lists, and
  signals through the kernel.
* **Without AVX2 and FMA** the interpreter runs every shader.

As built (pieces 7 to 10):

* **Rasterizer.** A draw goes in rounds: up to 64 chunks of 1,024 primitives
  are shaded, clipped, set up and sorted into bins side by side, then the
  bins are drawn side by side, each going through the chunks in order.
  Coverage is exact, in whole numbers, an 8x8 block at a time. A viewport
  without a scissor shows nothing, as in Direct3D 12. `Call.system` holds
  only the values the shader's `Op::System` instructions name. Where the
  specification leaves something open, WARP's choice is taken; `lib.rs` lists
  them.
* **Textures.** A direction with several equal longest sides goes to the
  cube's face of x, then y, then z, as WARP has it.
* **Compiled shaders** keep to the win64 convention and have no unwind
  information: nothing may unwind through them. The exception flags of mxcsr
  are set before a shader runs, since the first inexact result of a bundle
  would otherwise cost over 100 cycles. Four words of all lanes are read with
  eight loads and a transposition rather than gathers; an add of one value at
  one address is one locked add for all lanes. A shader that needs more than
  32 KiB of stack is interpreted.
* **Commands.** An indirect dispatch of more than 65,535 groups on a side
  does nothing; shared and scratch memory start as zeros; a clear holds
  colours to the range of whole numbers; the depth plane of D24UnormS8 is
  four bytes a texel in a buffer, the highest 0. A shader that never ends is
  not stopped.

### Intel Xe-LP

`opos-xe` (`gpu/xe/engine`) holds everything of the kernel driver that is
not the kernel, over the traits `Mmio` and `Frames`; `drivers/xe.rs` joins
it to PCI, interrupts and threads.

* **Starting:** map 16 MiB of BAR 0 (registers in the first 2, the global
  table in the last 8); clear the wake requests, then wake the common
  domain (A188h, acknowledged in 130044h) and the render domain (A278h,
  0D84h), and hold both while the driver runs, so that no register is lost to
  power saving; read the units, stolen memory and the clock of timestamps
  (0D00h); keep the global entries the firmware's picture uses; fill the 64
  entries of memory kinds (MOCS); set the split of the L3 cache; apply the
  manual's workarounds from a table that names each one's place in it.
* **Memory kinds are a contract** between the kernel, which fills the table,
  and the back end, which writes its numbers into its state: `mocs` below.
  Number 61 is the hardware's own for pictures on the screen and keeps out
  of the last-level cache; what the processor drew into such memory is
  flushed before a flip.
* **Addresses:** a page table of four levels for each device, 48 bits, like
  the processor's. Taking pages away flushes the engines with their address
  caches; the global table has a flush of its own (101008h).
* **Submission:** a context for each queue (its image is first saved by the
  hardware itself, as the manual says; the driver writes the ring's and the
  tables' part), a ring, the execution list's queue (2510h) and its load
  bit (2550h). A new list interrupts the one that runs: the driver allows
  that between draws and between thread groups only, so no area to save
  threads in is needed. Around each job the ring drops the address caches,
  sets what a batch could have changed (the L3's split), writes the job's
  start mark, starts the program's batch at its address, flushes, writes
  the job's number and raises an interrupt.
* **Reset:** stop the ring and its prefetching, ask for the reset, wait
  (after a fault that the manual calls catastrophic the handshake is
  skipped), then set up everything of "Starting" again. The firmware's
  scheduler (GuC) is not used; that it is not needed is read out of the
  manual's description of direct submission, not a sentence in it.
* **A batch relies on nothing:** it begins with a flush that drops the
  state, texture, constant and instruction caches, chooses the 3D pipeline,
  sets the base addresses, the compute mode, the binding tables' pool, the
  URB's and the constants' shares, and then all the state it uses. Binding
  tables lie at multiples of 256 bytes, which the batch itself switches on
  in GT_MODE: a pool's entries have only 16 bits otherwise.
* **Views and samplers are bindless.** The surface and sampler bases are
  one fixed region of 4 GiB for each device; heaps and a pool of border
  colours are bound inside it, so a sampler copied to another heap keeps
  its colour.
* **Depth with stencil is two surfaces**, as the hardware wants it:
  `Layout::stencil`, and `plane` 1 where a command or a view means it.
* **No 64-bit floats:** the chip lacks part of them. `Info::doubles` is
  false.
* **The compiler** writes 128-bit instructions, never the short form, and
  marks dependencies between them itself (Gen12's software scoreboard). A
  wrong mark gives wrong results now and then on real hardware and none in
  an interpreter, so a checker of its own proves for every program that
  each value read has been waited for.
* **Queues:** graphics and compute on the render engine, copies on the
  copy engine.

What checks it, without the chip:

| Part | Checked against |
| --- | --- |
| Instruction encodings | `iga64.dll` in both directions: every form the compiler can emit |
| Compiled shaders | a simulator of an execution unit (piece 24) runs them; results equal the interpreter's |
| Commands and state | the model's decoder (19), which names every field, and its replay (24): the batch drawn from its own bytes, tiled surfaces and compiled shaders included, must give the software GPU's picture. The back end's author writes none of it |
| Tables, contexts, submission, resets | the model of the engine: registers, both page tables, execution lists, faults and hangs; in host tests, and in QEMU with `opos.xe=model`, where the kernel's own driver runs on it |
| The screen | the model's display registers, set as a firmware leaves them, there too |

These find mistakes in the code. They do not find a mistake in how both
sessions read the manual, nor what the manual leaves out. That is what the
probe stick (piece 22) and the first light on the PC (piece 27) are for.

As built, the instructions (piece 16, `opos-xe-isa`): 54 opcodes, each form
the same as `iga64.dll` makes it, and refused with the rule's name where the
manual forbids it.

* Not on Xe-LP, so refused: Lrp and Madm of the interface, math's division
  and power of floats, and 64-bit numbers.
* Mach, Addc and Subb always write the accumulator too.
* Stricter than the manual's text: no product of two dwords in mad, no
  saturation of lzd and subb, no packed half-float result of math on floats.
* Operands have no register-indirect form but the source of Movi.
* The base of math's LOG and EXP: LOG is base 2 by volume 9, "natural" by a
  line of volume 2b; that EXP is base 2 follows only as its inverse. To be
  measured on the chip (piece 27).

As built, the compiler (piece 17, `opos-xe-compiler`):

* A shader is compiled once for each width, and one description holds for
  both. Vertices come eight at a time, so they have 8 lanes alone, as has a
  shader that is too large for 16.
* `Kernel::root` may name two words after the 80 of the root: 80
  (`ROOT_VIEWS`) and 81 (`ROOT_SAMPLERS`), where the bound heaps begin,
  counted from `HEAPS` (1 << 40) in views of 64 and samplers of 16 bytes.
* The shader form does not tell a view's kind. Where constants do not settle
  it the code reads the view's state: its type, its samples, and for a buffer
  what fields that the hardware ignores without an auxiliary surface hold:
  dwords 10 and 11 (`STATE_COUNTER`) the page of its counter, dword 12
  (`STATE_ELEMENT`) the bytes of an element in bits 17:6 and the counter's
  word in its page in bits 27:18.
* `Counter` is a stateless atomic at that address: the append counter's own
  message reaches the first word of a page alone.
* A token can mean different messages on two paths. Waiting for its result
  tells nothing of a message that has none, so marks and checker keep the
  operands of the two apart. All is waited for before a loop begins and
  before it turns.
* No `break` is made: the manual contradicts itself on where it goes on.
* The base of LOG and EXP is one constant (`TWOS` in `arith.rs`).
* A cube sampled with a z that is the constant 0 is taken for a flat texture.

As built, the model (piece 19, `opos-xe-model`):

* It is strict: what a manual forbids is refused and kept as a `Breach` with
  its volume and page. `packets.txt` has the bytes of 285 examples, worked out
  apart from its decoder.
* It has two functions more than the shared interface: `Model::breaches`
  (rules broken and faults since the last call) and `Model::picture` (what
  pipe A shows).
* Draws, dispatches and XY copies change no memory in it, and the state that a
  draw points at is not checked; whoever takes the packets does their work
  (`replay`).
* Where the manuals at hand say nothing: the bits of CTXT_SR_CTL have names
  and no places, so bit 0 is taken for the first, by its namesake in
  MI_SET_CONTEXT, and the second is not modelled. No register of GMBUS is
  named, so there is none.

As built, state and commands (piece 18, `opos-xe-user`):

* Tile Y for colour, depth and stencil, which is a surface of its own.
* A batch begins with all at rest and written back, then the pipeline, bases
  and mode, then what was read by the old ones forgotten. Flushes never stand
  in one command with what forgets. After ten draws the engine rests.
* One page is mapped behind every memory of a program: vertices are fetched
  past their buffer's end.

As built, the driver (piece 20, `opos-xe` and `drivers/xe.rs`):

* `chip.rs` wakes, resets and sets up; `kinds.rs`, `workarounds.rs` (also those
  left out, each with its reason) and `regs.rs` hold what is written, with its
  place; `context.rs` is a queue's image and ring of 32 places; `commands.rs`
  the words around a job; `engine.rs` decides what runs.
* A list has the contexts with jobs left, high priority first, then the
  longest waiting. A job writes its number when it begins and when it ends, and
  nothing else is believed. A context that waits for a value in memory leaves
  its engine to the next; an idle engine with jobs left gets its list again
  after a millisecond.
* So several jobs of one engine can have begun at once. `begun` tells the
  kernel only of the first; the two seconds a job may run count for the others
  once that is over.
* Memory taken away, a queue's end and a reset are done by the driver's own
  context, which goes before all others: once its empty job has ended, every
  other context is saved and the caches are dropped. An engine that does not
  get there in 500 ms (20 ms if it is in the very queue that ends) is started
  again, and only the job it was in is lost. A job that lets nobody by has 2.5 s
  from its beginning, so that the kernel's rule of two seconds comes first. A
  queue without jobs ends at once; its memory stays until the engine has left it.
  One killed with jobs on the GPU's thread may wait those 2.5 s for a job of
  another program; if that one hangs, no reset is charged to its program. `opos-xe` never sleeps: `ask_...`
  gives a ticket and `settled` says when it is done.
* `drivers/xe.rs` has one spinlock around `opos-xe`. The interrupt takes no
  lock: it notes events and wakes the thread `gpu-xe`. Ends are told with no
  spinlock held and in order.

As built, the screen (piece 21, `opos-xe`'s `display.rs` and
`drivers/xe_display.rs`):

* `Planes::find` takes the one lit pipe, if it knows how its plane is set up.
  Anything else, also two lit screens, is left alone, and the kernel goes on
  copying to the firmware's framebuffer. The mode, the clocks and the voltages
  stay the firmware's.
* `Chip::is_ours` is the list of registers that may be written: the plane's
  control, stride and address; the cursor's control, address and place; the
  pipe's three event registers, the display's and the master interrupt's; the
  AUX channel's and its power. `Chip::write` writes nothing else.
* `unflip` takes no lock and does not wait: a panic calls it. Dropping `Planes`
  restores what the firmware left.
* On a chip the canvas is the loader's framebuffer, and only if the plane shows
  just that memory. On the model it is memory of its own, copied at each flush.
* A flip maps the presented pages into the global table. The last six pictures
  stay mapped. What a plane cannot show is refused, and the display copies it.
* The EDID, over AUX, only tells which exact refresh rate the measured one is.
* The engine is not needed: if it does not start, the planes take the chip's
  interrupt themselves.

As built, the simulator (piece 24, `opos-xe-eu`):

* What a batch forgets shows: a state packet that a draw needs and that did
  not come is an error; colours reach memory only with a flush of their cache,
  and a texture once sampled stays as it was until one invalidates it.
* A shader is held to its state: that it kills, gives coverage or depth, runs
  for each sample, and ends with a last message. What a payload leaves
  undefined is filled with 0xcd.
* Refused as Unsupported: geometry, tessellation, stream output, HiZ and
  compression, attribute planes, pixel shaders of 32 lanes only, stencil
  without a depth buffer or beside D16, wide lines, masks and references that
  differ for back faces, sample places other than Direct3D's, and Tile4 and
  Tile64.

To be measured on the chip (piece 27), because the manual contradicts itself or
says nothing; each is one constant or function:

| What | Taken for now | Where |
| --- | --- | --- |
| The base of LOG and EXP | 2 | the compiler's `TWOS` |
| Stencil's tiles | Y, as its packet and the surface state have it (volume 2d); volume 5 says W | `layout::STENCIL`, the simulator's `STENCIL` |
| Stencil's pitch | a multiple of 128 bytes, counted in the 64 of a tile | `layout::STENCIL_ROW` |
| The distance between layers (QPitch) | in fours of rows, not one less | `layout::qpitch` |
| What mips of blocks begin on | four blocks each way | `layout::BLOCK_ALIGN` |
| The code of shared memory's size | the powers of two from 1 KB on, from 1 | `compute::shared_size` |
| The band without clipping | -16384 to 32767 pixels | `draw::BAND` |
| The near plane | where depth is 0 | `draw` |
| Threads of vertex shaders on small chips | 192 | `device` |
| Lower half of a fault's address | CEB8h, by the name of CEBCh | `regs.rs` |
| How finely compute jobs are interrupted (20E4h[2:1]) | never written | `regs.rs` |
| A new context's own part | what the engine saved of its first context, the driver's | `context.rs` |
| Not restoring a context's own part | bit 0 of CTXT_SR_CTL, by its namesake in MI_SET_CONTEXT | `regs.rs` |
| The places of GMBUS's registers (EDID over HDMI) | not given by any manual at hand: no EDID there | `display/port.rs` |
| Whether a firmware leaves the cursor room in the display's buffer | no cursor plane without it | `has_room_for_cursor` |
| Whether the cursor's place waits for its address | the address is written after each move | `Planes::move_cursor` |
| Bit 16 of 190010h | written back, or the interrupt stays up (volume 12 p.199; volume 2c p.1040 calls it read only) | `Planes::interrupt` |
| AUX power of the type C ports | never asked for: used only where it is on | `display/port.rs` |
| The scratch memory of two pixel threads that run as a pair | one space each (volume 2d p.61; volume 9 p.274 may mean one for both, and their spills would then overwrite each other) | the compiler's `lane_memory` |
| The unit of the depth bias | the chip's own: 1/65535 for D16 (volume 9 p.257), where WARP has 1/65536 | `graphics.rs` |
| The bit "legacy global depth bias" (volume 2d p.94) | clear: with it the bias would not be scaled at all | `graphics.rs` |
| Holes among the targets, and a depth buffer of another mip, layer or size | a null surface of 1 x 1; allowed as Direct3D does (volume 2d p.784 and 805 want them alike) | `draw.rs` |
| The sample mask of a draw without targets | the program's, as Direct3D has it (volume 2d p.82 wants all ones) | `graphics.rs` |
| A stall at the pixel scoreboard before binding tables change their targets (volume 2a p.1127) | the full stall is taken to hold it | `caches.rs` |
| Whether a fault's address stays valid after it was read | no: it is taken for the new fault's | `engine.rs` |
| What a wait distance counts | instructions of its pipe, as the compiler and its checker both read it | the compiler's `marks.rs` |

As built, the probe (piece 22, `probe/`, `opos-probe`), shared by the kernel
and xtask: text in pages with a checksum, the QR code (ISO/IEC 18004, level
M), a page's layout, and the fixed list of registers with the manual's pages.
The loader hands over `\OPOS\CMDLINE.TXT` of the stick (BootInfo version 4);
its words follow those of fw_cfg, whose values win, and an installation does
not copy it. A file that is there but cannot be read, is longer than 1024
bytes or is not plain ASCII stops the start (`opos_bootinfo::words`), and
`probe stick` takes no ISO whose loader or kernel does not know that rule: an
ordinary start instead of the probe would open the disks. The probe writes
to the configuration space of the chip (its BARs' sizes) and, after the first
page, of the xHCI controllers (the same, decoding, bus mastering, MSI); every
other function is only read. Of the chip's registers it writes two, the wake
requests A188h and A278h, and gives them back; those of a chip that is not on
the list are not touched. No USB disk is attached in it. The south display's registers (panel
power, hot plug) are in no public volume and are not read.

### The compositor's renderers

`desktop/compositor/src/render.rs` is the seam that Phase 5's plan named and
never got (the scenes call `Scene::compose` and `present` in some thirty
places): [interface
R](#interface-r-a-renderer-desktopcompositorsrcrenderrs-piece-1-cpu-by-12-gpu-by-13).

* **The CPU renderer** is today's code, spread over the crew's threads: the
  damage is cut into bands, and glass is blurred in bands before them. It
  gives the same pixels bit for bit whatever the number of threads. Reading
  the windows' surfaces is spread too. It is what should bring the
  animations that miss frames to 60 a second in QEMU: drawing is 13-45 ms on
  one processor there. Four processors would make 45 ms into 11 at best, of
  the 16.7 a frame has, with the presenting and the programs beside it, so
  the frame-rate tests run with eight (the PC has 28 threads), and with four
  for the figures.
* **The GPU renderer** is a library of its own (`desktop/render-gpu`), so
  that it is tested on the host. It keeps a texture for each layer's
  picture, uploads what changed, and draws the damage with four pipelines:
  pictures and colours with rounded corners, shadows, and the blur's two
  passes. Its picture may differ from the CPU's by 2 in 255 in any channel;
  the 128 reference pictures stay as they are.
* **Chains** are read where they lie. `chains.rs` keeps the section and the
  mapping of each picture until the renderer says it no longer reads it
  (`released`), and only then sends RELEASE.
* **The compositor has two devices:** the software adapter, opened on a
  handle of its own, for SHOWN, LOOK and RELEASE, and the one the GPU
  renderer draws with. Losing the second does not touch the first.
* **Which one:** the GPU's where the adapter is real, the CPU's on the
  software adapter. `opcomp --renderer=cpu|gpu`, or `Renderer` under
  `HKLM\SOFTWARE\OpOS\Gpu`, says otherwise.

As built, the CPU renderer (piece 12):

* `opos_gfx::share` cuts work for a crew: `jobs` says into how many pieces so
  many pixels are worth cutting; `Parts`, `Grid` and `Pool` hand a job what
  only it writes. Little damage (the pointer, a caret) is one job, which the
  caller does alone and nobody is woken for.
* The blur is three steps, each of which can be cut anywhere: lines of half
  pixels summed along the rows, columns of them, rows of full pixels. Lines
  are made 16 at a time, so that the picture behind them is still in the
  processor's cache when they are summed.
* A run of the crew is open rather than handed out: helpers join while it is,
  and the caller, who works too, waits only for those that did. A helper
  watches for the next run for a tenth of a millisecond before it sleeps;
  between frames all of them sleep.
* Fresh memory costs more than drawing: a page fault takes the address
  space's one lock, so threads that touch new pages at once are slower than
  one. A window being sized is drawn in the memory of its picture before, and
  a surface just mapped is touched by one thread before the crew reads it.

As built, the GPU renderer (piece 13):

* Its shaders repeat the CPU renderer's arithmetic: on the software GPU not
  one pixel differs. A real GPU may differ by the 2 in 255.
* Only what shows is drawn (`parts.rs`): what an opaque layer hides is cut
  away, and such a layer's picture is copied, not shaded. Parts with neither
  corners nor opacity have shaders without them.
* A program chooses how large its pictures are, not what they cost: of one
  larger than four screens that cannot be read where it lies, only what shows
  is copied, already as large as it shows. Where there is no memory for a
  picture, that one is black, and the renderer goes on.
* What is behind glass is kept, blurred, in memory that shaders read through
  an address in the root, and made anew only where it changed. The blur is one
  weighted sum each way, from a table, equal to the CPU's three boxes to the
  bit.
* A frame is over, and the device well, before the picture is given out. After
  any error the CPU renderer draws the whole scene anew.
* `--renderer=gpu:N` loses the device at frame N, for tests.

### When the GPU is not there

Each step falls back on the one below it, without a restart:

| What fails | What happens |
| --- | --- |
| No adapter with a driver, or `opos.gpu=off` | The software adapter alone; the CPU renderer; the firmware's framebuffer or virtio-gpu, as today |
| The engine does not start, but the screen's registers answer | As above; the plane still flips |
| A program's job hangs or faults | That program's device is lost; it can open another |
| The compositor's device is lost | The next frame is drawn by the CPU renderer. Nothing is lost: windows' pixels are in sections |
| The compositor crashes | The kernel gives the screen back to the console, as today, from the memory it kept for it |
| A panic | The console's picture is written into the memory on the screen; Xe's plane is pointed back at the firmware's |

### The shared interfaces

Piece 1 puts these definitions into the tree as they stand, each refusing
honestly (`Error::Unsupported`, STATUS_NOT_SUPPORTED). A piece that needs
one changed asks piece 1's session, or the coordinator once that has ended,
and does not edit it itself.

The crates depend on each other only in this direction, and piece 1 makes
them so:

```
opos-winabi ─► opos-gputypes ─► opos-shader ─► opos-shader-passes, opos-jit, opos-texture
opos-texture ─► opos-raster ─► opos-soft ◄─ opos-jit, opos-shader-passes
opos-xe-isa, opos-shader-passes ─► opos-xe-compiler ─► opos-xe-user
opos-soft, opos-xe-user, opos-crew ─► opos-gpu ─► opos-gpuscenes, opos-render-gpu, programs
opos-shader ─► opos-scene-shaders ─► opos-gpuscenes, and the tests of the compilers
opos-gputypes ─► opos-crew, opos-gfx ─► opos-render-gpu ─► the compositor
opos-xe, opos-edid ─► the kernel; opos-xe ─► opos-xe-model ─► the kernel's test build
opos-xe, opos-xe-isa, opos-raster, opos-xe-model ─► opos-xe-eu
```

#### Interface D: the GPU device (`win/abi/src/gpu.rs`; piece 2, chains 15)

The rules are those of Phase 7's devices ([above](#the-interfaces)):
always synchronous, exact lengths, reserved fields zero, CANCEL ends the
waits of its handle. Times are in units of 100 ns. Before OPEN a handle
answers ADAPTERS, FENCE, VALUE, SIGNAL, WAIT, EVENT, FIGURES and CANCEL;
the others give STATUS_INVALID_DEVICE_STATE. SHOWN, RELEASE, LOOK and a high
priority are the display's owner's: STATUS_ACCESS_DENIED for others.

```rust
pub const GPU: &str = "\\Device\\Gpu";
pub const DEVICE_TYPE: u32 = 0x8003;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }

pub const MAX_ADAPTERS: usize = 4;
pub const MAX_QUEUES: usize = 64; // of one device
pub const MAX_POINTS: usize = 8; // fence points in one call
pub const MAX_BUFFERS: usize = 4; // pictures of a chain
pub const MAX_RECTS: usize = 16;

pub const ADAPTERS: u32 = code(1); // out: Adapters
pub const OPEN: u32 = code(2); // in: OpenAdapter, out: Adapter
pub const MEMORY: u32 = code(3); // in: NewMemory, out: NewHandle (a section with resident pages)
pub const BIND: u32 = code(4); // in: Bind
pub const QUEUE: u32 = code(5); // in: NewQueue, out: QueueId
pub const SUBMIT: u32 = code(6); // in: Submit
pub const FENCE: u32 = code(7); // in: NewFence, out: NewHandle (a fence)
pub const VALUE: u32 = code(8); // in: FencePoint, value 0; out: u64
pub const SIGNAL: u32 = code(9); // in: FencePoint
pub const WAIT: u32 = code(10); // in: WaitPoints, out: Waited
pub const EVENT: u32 = code(11); // in: FenceEvent
pub const STATE: u32 = code(12); // out: DeviceState
pub const FIGURES: u32 = code(13); // in: AskFigures, out: Figures
pub const CANCEL: u32 = code(14);
pub const CHAIN: u32 = code(15); // in: NewChain, out: ChainId
pub const PRESENT: u32 = code(16); // in: Present
pub const SHOWN: u32 = code(17); // the display's owner. in: AskChain, out: Shown
pub const RELEASE: u32 = code(18); // the display's owner. in: Release
pub const LOOK: u32 = code(19); // the display's owner. in: Look, out: NewHandle (a section, read-only)

pub const KIND_XE: u32 = 1;
pub const KIND_TEST: u32 = 2; // the kernel's made-up GPU (opos.fakes)
pub const KIND_SOFTWARE: u32 = 3; // no queues: jobs run in the program

pub const ADAPTER_SCREEN: u32 = 1; // a screen hangs on it
pub const ADAPTER_CACHED: u32 = 2; // it shares the processor's caches

pub const QUEUE_GRAPHICS: u32 = 0; // graphics, compute and copies
pub const QUEUE_COMPUTE: u32 = 1; // compute and copies
pub const QUEUE_COPY: u32 = 2;

pub const MEMORY_SCREEN: u32 = 1; // can be shown (what the screen's hardware asks)
pub const MEMORY_CARD: u32 = 2; // kept for GPUs with memory of their own: refused

pub const BIND_WRITE: u32 = 1; // the GPU may write
pub const BIND_UNCACHED: u32 = 2; // the GPU does not keep it in its caches

pub const PRESENT_NO_FLIP: u32 = 1; // never straight to the screen

pub const DEVICE_WELL: u32 = 0;
pub const DEVICE_HUNG: u32 = 1;
pub const DEVICE_FAULT: u32 = 2;
pub const DEVICE_GONE: u32 = 3; // the adapter was given up

#[repr(C)] #[derive(Clone, Copy)]
pub struct Adapter {
    pub id: u32, // lasts while the system runs
    pub kind: u32, // KIND_*
    pub vendor: u32, // PCI's numbers; 0 without
    pub device: u32,
    pub revision: u32,
    pub flags: u32, // ADAPTER_*
    pub queues: [u32; 3], // engines behind each QUEUE_*
    pub units: u32, // execution units; processors for software
    pub memory: u64, // bytes one device may have
    pub timer: u64, // timestamps a second; 0: none
    pub address_bits: u32, // of GPU addresses
    pub unproven: u32, // 1: taken for a relative of a documented chip
    pub name: [u16; 64], // ends with 0
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Adapters { pub count: u32, pub reserved: u32, pub list: [Adapter; MAX_ADAPTERS] }
#[repr(C)] #[derive(Clone, Copy)]
pub struct OpenAdapter { pub id: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewMemory { pub size: u64, pub flags: u32, pub reserved: u32 } // whole pages, MEMORY_*
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewHandle { pub handle: u64, pub size: u64 } // a fence's size is 0
#[repr(C)] #[derive(Clone, Copy)]
pub struct Bind {
    pub address: u64, // a GPU address; address, size and offset in whole pages
    pub size: u64,
    pub memory: u64, // a section made by MEMORY; 0 takes the pages away
    pub offset: u64,
    pub flags: u32, // BIND_*
    pub reserved: u32,
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewQueue { pub kind: u32, pub priority: u32 } // QUEUE_*; 0 ordinary, 1 high (the display's owner)
#[repr(C)] #[derive(Clone, Copy)]
pub struct QueueId { pub queue: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct FencePoint { pub fence: u64, pub value: u64 } // fence 0: no point
#[repr(C)] #[derive(Clone, Copy)]
pub struct Submit {
    pub queue: u32,
    pub waits: u32, // used in `wait`
    pub signals: u32, // used in `signal`
    pub reserved: u32,
    pub commands: u64, // a GPU address the engine starts at
    pub length: u64, // bytes; 0: only waits and signals
    pub wait: [FencePoint; MAX_POINTS],
    pub signal: [FencePoint; MAX_POINTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct NewFence { pub value: u64 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct WaitPoints {
    pub count: u32,
    pub all: u32, // 1: all of them; 0: any
    pub timeout: i64, // from now; negative: for ever
    pub points: [FencePoint; MAX_POINTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Waited { pub index: u32, pub reserved: u32 } // the first reached; STATUS_TIMEOUT: none
#[repr(C)] #[derive(Clone, Copy)]
pub struct FenceEvent { pub fence: u64, pub value: u64, pub event: u64 } // set once, at once if reached
#[repr(C)] #[derive(Clone, Copy)]
pub struct DeviceState { pub state: u32, pub queue: u32, pub address: u64 } // DEVICE_*, of a fault: the engine may tell only its upper bits
#[repr(C)] #[derive(Clone, Copy)]
pub struct AskFigures { pub adapter: u32, pub reserved: u32, pub process: u64 } // 0: all processes
#[repr(C)] #[derive(Clone, Copy)]
pub struct Figures { pub busy: [u64; 3], pub memory: u64, pub jobs: u64, pub resets: u64 } // time by QUEUE_*

#[repr(C)] #[derive(Clone, Copy)]
pub struct NewChain {
    pub window: u64, // of the calling process
    pub width: u32,
    pub height: u32,
    pub stride: u32, // bytes, a multiple of 64
    pub format: u32, // DXGI's numbers: 87, 88 (BGRA, BGRX), 28 (RGBA), 24, 10
    pub buffers: u32, // 2 to MAX_BUFFERS
    pub reserved: u32,
    pub memory: [u64; MAX_BUFFERS], // sections made by MEMORY
    pub offset: [u64; MAX_BUFFERS],
    pub released: u64, // a fence, for the serials of presents that have left
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct ChainId { pub chain: u32, pub reserved: u32 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct Present {
    pub chain: u32,
    pub buffer: u32,
    pub interval: u32, // frames it stays at least; 0: the newest wins
    pub flags: u32, // PRESENT_*
    pub serial: u64, // grows with every present of the chain
    pub ready: FencePoint, // when it is drawn
    pub count: u32, // used in `damage`; 0: everything
    pub reserved: u32,
    pub damage: [[i32; 4]; MAX_RECTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct AskChain { pub window: u64 }
#[repr(C)] #[derive(Clone, Copy)]
pub struct Shown {
    pub chain: u32, // 0: the window has none due
    pub buffer: u32,
    pub serial: u64,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: u32,
    pub offset: u64,
    pub count: u32, // damage since the serial released last; 0: everything
    pub reserved: u32,
    pub damage: [[i32; 4]; MAX_RECTS],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Release { pub chain: u32, pub reserved: u32, pub serial: u64 } // done with all up to it
#[repr(C)] #[derive(Clone, Copy)]
pub struct Look { pub chain: u32, pub buffer: u32 }
```

* The software adapter refuses BIND, QUEUE and SUBMIT with
  STATUS_NOT_SUPPORTED; the rest works on it.
* A signal may not lower a fence (STATUS_INVALID_PARAMETER); the same value
  again is allowed. On a lost device, SUBMIT, BIND and QUEUE give
  STATUS_DEVICE_REMOVED.
* Sums are checked: an address, offset or length that wraps, passes its
  section's end or the adapter's address bits, or is not in whole pages gives
  STATUS_INVALID_PARAMETER; so do counts above their limits.
* A present that becomes due raises the scene's serial as a surface's damage
  does, so `OpWaitDesktop` wakes. `SceneWindow::reserved` becomes `chain`
  (0: none), so SHOWN is asked only for windows that have one. The window's
  process ending removes its chains; the sections live until the owner has
  closed what LOOK gave it.
* PRESENT with four pictures waiting blocks until one has gone.

Three calls of win32u join the display's (`win/abi/src/lib.rs`, `mod gui`;
numbers 0x102B to 0x102D, `user::END` moves behind them; the first is piece
14's, the others 23's):

```rust
#[repr(C)] #[derive(Clone, Copy)]
pub struct PresentMemory {
    pub memory: u64, // a section made with MEMORY_SCREEN
    pub offset: u64,
    pub stride: u32,
    pub format: u32, // DXGI's 87 or 88
    pub ready: super::gpu::FencePoint, // shown once it is reached
    pub gone: super::gpu::FencePoint, // signalled when the screen no longer reads it
    pub frame: u64, // the frame it was composed for
    pub count: u32, // 0: everything
    pub reserved: u32,
    pub rects: [[i32; 4]; 16],
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct Mode { pub width: u32, pub height: u32, pub refresh_mhz: u32, pub flags: u32 } // 1: preferred, 2: current
pub type OpPresentMemory = extern "system" fn(display: usize, present: *const PresentMemory) -> i32;
pub type OpListModes = extern "system" fn(display: usize, modes: *mut Mode, room: u32, count: *mut u32) -> i32;
pub type OpSetMode = extern "system" fn(display: usize, mode: *const Mode) -> i32; // any process; the owner hears of it
```

`DisplayInfo::flags` gains FLIP (8), VBLANK (16) and MODES (32), and its
`reserved` becomes `mode_serial`, which grows with every change of the mode.

#### Interface K: an engine (`kernel/src/gpu/mod.rs`; piece 2, engines by 2 and 20)

```rust
pub enum Outcome { Done, Fault { address: u64 }, Hung, Killed }
#[derive(Clone, Copy)]
pub struct Job { pub serial: u64, pub commands: u64, pub length: u64 } // length 0: nothing to do

/// An adapter's driver.
pub trait Engine: Send + Sync {
    fn adapter(&self) -> abi::Adapter;
    fn space(&self) -> Result<Arc<dyn Space>, NtStatus>;
    fn queue(&self, kind: u32, priority: u32, space: Arc<dyn Space>, done: Arc<dyn Done>) -> Result<Arc<dyn Queue>, NtStatus>;
    /// Time each kind of engine has worked, in units of 100 ns.
    fn busy(&self) -> [u64; 3];
    /// Starts the engine again; one beside it that is healthy goes on. Jobs
    /// of queues not killed run again if they had not begun; one that had
    /// ends as `Hung`, and its device is lost: the kernel then kills its queues.
    fn reset(&self) -> Result<(), NtStatus>;
}
/// A device's GPU addresses.
pub trait Space: Send + Sync {
    fn bind(&self, address: u64, frames: &[u64], flags: u32) -> Result<(), NtStatus>;
    /// Returns once no engine can reach the pages any more, its address
    /// caches included. With an error one still may: they are not freed.
    fn unbind(&self, address: u64, pages: u64) -> Result<(), NtStatus>;
}
pub trait Queue: Send + Sync {
    /// Jobs it takes now.
    fn room(&self) -> u32;
    /// The serial of the last job the engine has begun, 0 before the first;
    /// the default is for engines that cannot tell.
    fn begun(&self) -> u64 { u64::MAX }
    /// Starts a job whose waits are over. Never blocks.
    fn submit(&self, job: Job) -> Result<(), NtStatus>;
    /// Its jobs end as `Killed`, also one that hangs; none is running when
    /// this returns.
    fn kill(&self);
}
/// Told of each job once, in the queue's order; may be called from an interrupt.
pub trait Done: Send + Sync { fn done(&self, serial: u64, outcome: Outcome); }

pub fn add(engine: Arc<dyn Engine>) -> u32; // the adapter's id
/// The process is going: its devices end (`finish_process` calls it, before the address space goes).
pub fn process_ending(pid: u32);

/// `kernel/src/gpu/fence.rs`, for chains (15) and the screen (14) too.
pub struct Fence { value: u64 }
impl Fence {
    pub fn new(value: u64) -> Arc<Fence>;
    pub fn value(&self) -> u64;
    pub fn signal(&self, value: u64) -> Result<(), NtStatus>;
    /// Calls `then` once when the value is reached: on the GPU thread, with no lock held.
    pub fn when(self: &Arc<Self>, value: u64, then: Box<dyn FnOnce() + Send>);
}
/// The fence, or the section made by MEMORY with its frames, behind a handle of `process`.
pub fn fence_of(process: &Process, handle: u64) -> Result<Arc<Fence>, NtStatus>;
pub fn memory_of(process: &Process, handle: u64, write: bool) -> Result<(Arc<DataSection>, Arc<[u64]>), NtStatus>;
```

#### Interface S: a screen (`kernel/src/gui/screen.rs`; piece 14, Xe's by 21)

```rust
pub const FLIP: u32 = 1;
pub const VBLANK: u32 = 2; // calls display::vblank(time) while asked to
pub const CURSOR: u32 = 4;
pub const MODES: u32 = 8;

#[derive(Clone, Copy)]
pub struct ScreenMode { pub width: u32, pub height: u32, pub refresh_mhz: u32 }
/// Memory the processor draws into.
#[derive(Clone, Copy)]
pub struct Canvas { pub base: u64, pub stride: u32, pub format: u32, pub masks: [u32; 3] }
/// Memory to show without a copy. Whoever flips keeps the frames alive.
pub struct Picture<'a> { pub frames: &'a [u64], pub offset: u64, pub stride: u32, pub format: u32 }

pub trait Screen: Send + Sync {
    fn caps(&self) -> u32;
    fn mode(&self) -> ScreenMode;
    fn modes(&self) -> Vec<ScreenMode>; // the preferred one first
    fn canvas(&self) -> Canvas;
    /// Shows what was drawn on the canvas; returns once it is on the screen.
    fn flush(&self, rects: &[[i32; 4]]) -> Result<(), NtStatus>;
    /// Shows `picture` from the next vertical blank.
    fn flip(&self, picture: &Picture) -> Result<(), NtStatus>;
    /// Whether the last flip has happened.
    fn flipped(&self) -> bool;
    /// Back to the canvas (the console, a panic). May be called with interrupts off.
    fn unflip(&self);
    fn set_mode(&self, mode: ScreenMode) -> Result<(), NtStatus>;
    fn vblank(&self, on: bool);
    /// 64x64, premultiplied; None hides it.
    fn cursor(&self, image: Option<&[u32; 4096]>, hot: [u32; 2]) -> Result<(), NtStatus>;
    fn move_cursor(&self, x: i32, y: i32);
}

// kernel/src/gui/display.rs (14), called by 20, 21 and 23
pub fn use_screen(screen: Arc<dyn Screen>); // takes the place of the one in use
pub fn vblank(time: u64); // from an interrupt
pub fn modes() -> Vec<ScreenMode>;
pub fn set_mode(mode: ScreenMode) -> Result<(), NtStatus>; // then calls resize::changed

// desktop/edid, opos-edid (23; `no_std`; for 14 and 21, which read the bytes)
pub fn edid_modes(edid: &[u8]) -> Vec<(u32, u32, u32)>; // width, height, refresh in mHz; the preferred one first
```

#### Shared words of the layer (`gpu/types`, `opos-gputypes`; piece 1)

```rust
/// DXGI's numbers, so that Phase 9 needs no table.
#[repr(u16)] #[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Unknown = 0,
    Rgba32Float = 2, Rgba32Uint = 3, Rgba32Sint = 4,
    Rgb32Float = 6, Rgb32Uint = 7, Rgb32Sint = 8,
    Rgba16Float = 10, Rgba16Unorm = 11, Rgba16Uint = 12, Rgba16Snorm = 13, Rgba16Sint = 14,
    Rg32Float = 16, Rg32Uint = 17, Rg32Sint = 18,
    D32FloatS8 = 20, R32FloatX8 = 21, X32G8Uint = 22, // the last two: its depth, its stencil in a view
    Rgb10a2Unorm = 24, Rgb10a2Uint = 25, R11g11b10Float = 26,
    Rgba8Unorm = 28, Rgba8Srgb = 29, Rgba8Uint = 30, Rgba8Snorm = 31, Rgba8Sint = 32,
    Rg16Float = 34, Rg16Unorm = 35, Rg16Uint = 36, Rg16Snorm = 37, Rg16Sint = 38,
    D32Float = 40, R32Float = 41, R32Uint = 42, R32Sint = 43,
    D24UnormS8 = 45, R24UnormX8 = 46, X24G8Uint = 47,
    Rg8Unorm = 49, Rg8Uint = 50, Rg8Snorm = 51, Rg8Sint = 52,
    R16Float = 54, D16Unorm = 55, R16Unorm = 56, R16Uint = 57, R16Snorm = 58, R16Sint = 59,
    R8Unorm = 61, R8Uint = 62, R8Snorm = 63, R8Sint = 64, A8Unorm = 65,
    Rgb9e5 = 67,
    Bc1Unorm = 71, Bc1Srgb = 72, Bc2Unorm = 74, Bc2Srgb = 75, Bc3Unorm = 77, Bc3Srgb = 78,
    Bc4Unorm = 80, Bc4Snorm = 81, Bc5Unorm = 83, Bc5Snorm = 84,
    B5g6r5Unorm = 85, B5g5r5a1Unorm = 86,
    Bgra8Unorm = 87, Bgrx8Unorm = 88, Bgra8Srgb = 91, Bgrx8Srgb = 93,
    Bc6hUf16 = 95, Bc6hSf16 = 96, Bc7Unorm = 98, Bc7Srgb = 99,
    Bgra4Unorm = 115,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error { Unsupported, Invalid(&'static str), NoMemory, Lost, Shader(&'static str), Os(i32) }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dimension { D1, D2, D3, Cube }

pub mod usage { // of a texture or buffer
    pub const SAMPLED: u32 = 1;
    pub const STORAGE: u32 = 2;
    pub const TARGET: u32 = 4;
    pub const DEPTH: u32 = 8;
    pub const SCREEN: u32 = 16; // linear, as a chain or the screen wants it
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TextureDesc {
    pub dimension: Dimension,
    pub format: Format,
    pub width: u32,
    pub height: u32,
    pub depth: u32, // 1 but for D3
    pub layers: u32, // 6 a cube
    pub mips: u32,
    pub samples: u32, // 1, 2, 4 or 8
    pub usage: u32,
}
/// Where a texture's parts lie in its memory.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    pub size: u64,
    pub align: u64,
    pub tiling: u32, // 0: linear; else the back end's own number
    pub layer: u64, // bytes from one layer to the next
    pub mips: Vec<MipPlace>,
    pub stencil: Option<Box<Layout>>, // where stencil is a surface of its own; offsets from the texture's start
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct MipPlace { pub offset: u64, pub row: u32, pub slice: u64 } // bytes from row to row (of blocks), from depth to depth

/// Memory the GPU and the program see.
pub struct Memory { pub handle: u64, pub size: u64, pub cpu: *mut u8, pub address: u64, pub owner: Option<Arc<dyn Owner>> }
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}
impl Drop for Memory {
    fn drop(&mut self) {
        if let Some(owner) = self.owner.take() { owner.free(self) }
    }
}
/// Who takes a memory back when nothing holds it any more. Only the layer
/// sets one. `free` must not panic: it runs in a drop.
pub trait Owner: Send + Sync { fn free(&self, memory: &Memory); }
#[derive(Clone)]
pub struct Buffer { pub memory: Arc<Memory>, pub offset: u64, pub size: u64 }
#[derive(Clone)]
pub struct Texture { pub memory: Arc<Memory>, pub offset: u64, pub desc: TextureDesc, pub layout: Arc<Layout> }

pub const VIEW_BYTES: usize = 64; // one view in a view heap
pub const SAMPLER_BYTES: usize = 16; // one sampler in a sampler heap
pub const ROOT_WORDS: usize = 80;
/// Kinds of memory in Xe-LP's state, numbers of the table the kernel fills.
pub mod mocs {
    pub const CACHED: u8 = 2;
    pub const UNCACHED: u8 = 3;
    pub const SCREEN: u8 = 61; // the hardware's own
}

#[derive(Clone)]
pub enum ViewDesc {
    Null(Dimension),
    /// `stride` 0: typed by `format`, or raw with `Unknown`.
    /// `counter`: a word that `Op::Counter` counts in.
    Buffer { buffer: Buffer, stride: u32, format: Format, write: bool, counter: Option<Buffer> },
    Texture { texture: Texture, format: Format, dimension: Dimension, mip: u32, mips: u32, layer: u32, layers: u32, plane: u8, swizzle: [u8; 4], write: bool }, // plane: 1 stencil; swizzle: 0-3 a channel, 4 zero, 5 one
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter { Point, Linear }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Wrap { Repeat, Mirror, Clamp, Border, MirrorOnce }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Compare { Never, Less, Equal, LessEqual, Greater, NotEqual, GreaterEqual, Always }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SamplerDesc {
    pub min: Filter, pub mag: Filter, pub mip: Filter,
    pub anisotropy: u32, // 1 to 16
    pub wrap: [Wrap; 3],
    pub bias: f32, pub min_lod: f32, pub max_lod: f32,
    pub compare: Option<Compare>,
    pub border: [f32; 4],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Topology { Points, Lines, LineStrip, Triangles, TriangleStrip, TriangleFan, LinesAdjacent, LineStripAdjacent, TrianglesAdjacent, TriangleStripAdjacent, Patches(u8) } // Patches: of 1 to 32 points
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Element { pub slot: u32, pub format: Format, pub offset: u32, pub instances: u32, pub input: u32 } // instances 0: a vertex's; input: the shader's slot
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cull { None, Front, Back }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Raster { pub wire: bool, pub cull: Cull, pub front_ccw: bool, pub bias: i32, pub bias_clamp: f32, pub bias_slope: f32, pub clip_depth: bool }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StencilOp { Keep, Zero, Replace, IncClamp, DecClamp, Invert, IncWrap, DecWrap }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StencilFace { pub fail: StencilOp, pub depth_fail: StencilOp, pub pass: StencilOp, pub test: Compare }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Depth { pub test: Option<Compare>, pub write: bool, pub stencil: bool, pub read_mask: u8, pub write_mask: u8, pub front: StencilFace, pub back: StencilFace }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Factor { Zero, One, Src, InvSrc, SrcAlpha, InvSrcAlpha, Dst, InvDst, DstAlpha, InvDstAlpha, SrcAlphaSat, Constant, InvConstant, Src1, InvSrc1, Src1Alpha, InvSrc1Alpha }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BlendOp { Add, Sub, RevSub, Min, Max }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Blend { pub src: Factor, pub dst: Factor, pub op: BlendOp, pub src_alpha: Factor, pub dst_alpha: Factor, pub op_alpha: BlendOp }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target { pub format: Format, pub blend: Option<Blend>, pub logic: Option<u8>, pub mask: u8 } // logic: Direct3D 12's numbers; mask: red 1 ... alpha 8

#[derive(Clone)]
pub struct GraphicsDesc {
    pub vertex: Arc<Shader>,
    pub middle: Option<Middle>, // "Phase 9's interfaces"
    pub pixel: Option<Arc<Shader>>,
    pub elements: Vec<Element>,
    pub topology: Topology,
    pub strip_cut: bool, // the highest index of its width starts a new strip
    pub raster: Raster,
    pub depth: Depth,
    pub depth_format: Format, // Unknown: none
    pub targets: Vec<Target>, // at most 8
    pub alpha_to_coverage: bool,
    pub samples: u32,
    pub sample_mask: u32,
}
#[derive(Clone)]
pub struct ComputeDesc { pub shader: Arc<Shader> }

/// One part of a texture.
#[derive(Clone)]
pub struct Part { pub texture: Texture, pub mip: u32, pub layer: u32, pub plane: u8 } // plane: 0 colour or depth, 1 stencil
#[derive(Clone)]
pub struct Attachment { pub part: Part, pub format: Format, pub layers: u32 }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Viewport { pub x: f32, pub y: f32, pub width: f32, pub height: f32, pub near: f32, pub far: f32 }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Area { pub x0: u32, pub y0: u32, pub z0: u32, pub x1: u32, pub y1: u32, pub z1: u32 }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Use { Common, Target, DepthWrite, DepthRead, Sampled, Storage, CopyFrom, CopyTo, Vertex, Index, Constant, Indirect, Screen }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueryKind { Samples, AnySample, Time, Statistics, Output(u8) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndirectArg { Draw, DrawIndexed, Dispatch, Root { compute: bool, first: u8, count: u8 }, Vertices { slot: u8 }, Indices } // Direct3D 12's layouts, one after another; a draw or dispatch comes last

#[derive(Clone)]
pub enum Command {
    Pipeline(Arc<dyn Pipeline>),
    /// GPU addresses of the view and the sampler heap.
    Heaps { views: u64, samplers: u64 },
    Root { compute: bool, first: u8, count: u8, words: [u32; 16] },
    Vertices { slot: u32, address: u64, size: u32, stride: u32 },
    Indices { address: u64, size: u32, wide: bool },
    Viewports(Vec<Viewport>),
    Scissors(Vec<[i32; 4]>),
    BlendConstant([f32; 4]),
    StencilRef(u8),
    Targets { color: Vec<Option<Attachment>>, depth: Option<Attachment> },
    ClearColor { target: Attachment, color: [f32; 4], areas: Vec<[i32; 4]> }, // no areas: all of it
    ClearDepth { target: Attachment, depth: Option<f32>, stencil: Option<u8>, areas: Vec<[i32; 4]> },
    Draw { vertices: u32, instances: u32, first: u32, first_instance: u32 },
    DrawIndexed { indices: u32, instances: u32, first: u32, base: i32, first_instance: u32 },
    Dispatch { groups: [u32; 3] },
    Indirect { layout: Arc<[IndirectArg]>, args: Buffer, stride: u32, most: u32, counter: Option<Buffer> }, // counter: how many, at most `most`
    FillBuffer { to: Buffer, value: u32 },
    CopyBuffer { from: Buffer, to: Buffer },
    CopyTexture { from: Part, area: Area, to: Part, at: [u32; 3] },
    Upload { from: Buffer, row: u32, slice: u32, to: Part, area: Area },
    Download { from: Part, area: Area, to: Buffer, row: u32, slice: u32 },
    Resolve { from: Part, to: Part, format: Format },
    Barrier { buffer: Option<Buffer>, texture: Option<Texture>, before: Use, after: Use },
    QueryBegin { kind: QueryKind, to: Buffer },
    QueryEnd { kind: QueryKind, to: Buffer }, // u64 results; Statistics: Direct3D 11's eleven
    Predicate { from: Option<Buffer>, equal_zero: bool }, // while the u64, read here, is (not) zero: skips draws, dispatches, indirects, copies, clears, fills and resolves
    Marker(String),
    // From here on Phase 9's: "Phase 9's interfaces".
    Topology(Topology),
    Outputs([Option<Output>; 4]),
    DrawFilled { filled: Buffer, stride: u32 },
    ClearStorage { view: ViewDesc, value: ClearValue, areas: Vec<[i32; 4]> },
    ResolveArea { from: Part, area: Area, to: Part, at: [u32; 2], format: Format, how: ResolveHow },
}

/// What a back end made of a pipeline description.
pub trait Pipeline: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
```

#### Interface B: a back end (`gpu/types/src/backend.rs`; software 10, Xe 18, used by 4)

```rust
#[derive(Clone, Debug)]
pub struct Info {
    pub name: String,
    pub software: bool,
    pub lanes: [u32; 2], // fewest and most a shader may see
    pub max_texture: u32, // side
    pub address_align: u64, // of Memory
    pub geometry: bool, // geometry shaders and stream output
    pub tessellation: bool,
    pub doubles: bool,
    pub fused: bool, // Fma is the fast one, else Mad
    pub timer: u64, // timestamps a second
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Purpose { Data, Code, Views, Samplers } // a back end may keep heaps in a place of their own
pub trait Backend: Send + Sync {
    fn info(&self) -> &Info;
    /// `usage` bits the format can have.
    fn format(&self, format: Format) -> u32;
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error>;
    /// Makes `memory` reachable and returns its GPU address.
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error>;
    /// Called once nothing submitted uses it.
    fn unbind(&self, memory: &Memory);
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error>;
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error>;
    /// The slow part. Any thread. `Code` and `Codes`: "Phase 9's interfaces".
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error>;
    /// Microseconds, where the codes need nothing of the state.
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error>;
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error>;
    /// Called by `List::finish`, on its thread, with commands that were checked.
    fn translate(&self, queue: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error>;
    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error>;
    /// A loss the system does not know of: a software GPU's. None: well.
    fn state(&self) -> Option<abi::DeviceState> { None }
}
/// A list as the back end runs it.
pub trait Ready: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
pub trait BackQueue: Send + Sync {
    /// Runs `lists` in order after `wait`, then signals. Does not block.
    fn submit(&self, lists: &[Arc<dyn Ready>], wait: &[Point], signal: &[Point]) -> Result<(), Error>;
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Point { pub fence: u64, pub value: u64 } // a fence's handle

/// The system under the layer: `\Device\Gpu` in OpOS, plain memory and
/// threads in host tests (`opos-gpu`'s feature `host`).
pub trait System: Send + Sync {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error>; // mapped; its address is 0 until bound
    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error>; // made by MEMORY, here or in another process
    fn free(&self, memory: &Memory);
    fn bind(&self, memory: &Memory, address: u64, flags: u32) -> Result<(), Error>;
    fn unbind(&self, address: u64, size: u64);
    fn queue(&self, kind: u32) -> Result<u32, Error>;
    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error>;
    fn fence(&self, value: u64) -> Result<u64, Error>;
    fn close_fence(&self, fence: u64);
    fn value(&self, fence: u64) -> u64;
    fn signal(&self, point: Point) -> Result<(), Error>;
    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error>; // false: time is up
    fn event(&self, point: Point, event: u64) -> Result<(), Error>;
    fn state(&self) -> Option<abi::DeviceState>; // None: well
    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error>; // Unsupported on the host
    fn present(&self, present: &abi::Present) -> Result<(), Error>;
    fn crew(&self) -> Arc<dyn Crew>;
}
/// `opos_soft::backend` and `opos_xe_user::backend` have this form.
pub type Open = fn(system: Arc<dyn System>, adapter: &abi::Adapter) -> Result<Arc<dyn Backend>, Error>;

/// Threads that share a piece of work (`desktop/crew`, `opos-crew`; piece 12).
pub trait Crew: Send + Sync {
    fn threads(&self) -> usize;
    /// Calls `work(i)` once for each `i` below `jobs`, on any thread, the
    /// caller's included; returns when all are done. Not from inside `work`.
    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync));
}
```

A process has one crew for all its devices, `opos_crew::shared`. Who finds its
helpers at work does not wait: it begins alone, and they come once they are free.

#### Interface L: the graphics layer (`gpu/layer`, `opos-gpu`; piece 4, used by 13, 25 and Phase 9)

```rust
pub fn adapters() -> Vec<abi::Adapter>;

/// One adapter opened. Everything made from it keeps it alive.
#[derive(Clone)] pub struct Device { inner: Arc<Inner> }
impl Device {
    pub fn open(adapter: u32) -> Result<Device, Error>;
    /// For host tests and for running over a given system and back end.
    pub fn over(system: Arc<dyn System>, back: Arc<dyn Backend>) -> Device;
    pub fn info(&self) -> &Info;
    pub fn lost(&self) -> Option<abi::DeviceState>;

    pub fn memory(&self, size: u64) -> Result<Arc<Memory>, Error>;
    pub fn buffer(&self, size: u64) -> Result<Buffer, Error>;
    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error>;
    pub fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error>;
    pub fn place(&self, desc: &TextureDesc, memory: &Arc<Memory>, offset: u64) -> Result<Texture, Error>;
    /// GPU memory of another process or device, by a section's handle.
    pub fn import(&self, section: u64, size: u64, write: bool) -> Result<Arc<Memory>, Error>;

    pub fn views(&self, count: u32) -> Result<ViewHeap, Error>;
    pub fn samplers(&self, count: u32) -> Result<SamplerHeap, Error>;
    pub fn graphics(&self, desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error>;
    pub fn compute(&self, desc: &ComputeDesc) -> Result<Arc<dyn Pipeline>, Error>;
    pub fn list(&self, queue: u32, hold: Hold) -> List; // QUEUE_*
    pub fn queue(&self, kind: u32) -> Result<Queue, Error>;
    pub fn fence(&self, value: u64) -> Result<Fence, Error>;
    /// A fence of another process or device, by its handle, which becomes the layer's.
    pub fn import_fence(&self, handle: u64) -> Fence;
    pub fn chain(&self, window: usize, width: u32, height: u32, format: Format, buffers: u32) -> Result<Chain, Error>;
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hold { Everything, Nothing }

pub struct ViewHeap { inner: Arc<Memory> }
impl ViewHeap {
    pub fn address(&self) -> u64;
    pub fn set(&self, index: u32, desc: &ViewDesc) -> Result<(), Error>;
    pub fn copy(&self, index: u32, from: &ViewHeap, first: u32, count: u32);
}
pub struct SamplerHeap { inner: Arc<Memory> }
impl SamplerHeap {
    pub fn address(&self) -> u64;
    pub fn set(&self, index: u32, desc: &SamplerDesc) -> Result<(), Error>;
    pub fn copy(&self, index: u32, from: &SamplerHeap, first: u32, count: u32);
}

/// Records commands; the first mistake comes out of `finish`.
pub struct List { commands: Vec<Command> }
impl List {
    pub fn push(&mut self, command: Command);
    pub fn root(&mut self, compute: bool, first: u32, words: &[u32]);
    pub fn root_address(&mut self, compute: bool, first: u32, address: u64);
    pub fn targets(&mut self, color: &[&Texture], depth: Option<&Texture>); // mip 0, layer 0; viewport and scissor to their size
    pub fn finish(self) -> Result<Finished, Error>;
}
#[derive(Clone)] pub struct Finished { ready: Arc<dyn Ready> }

#[derive(Clone)] pub struct Queue { inner: Arc<Inner> }
impl Queue {
    pub fn submit(&self, lists: &[&Finished], wait: &[(&Fence, u64)], signal: &[(&Fence, u64)]) -> Result<(), Error>;
    /// Until everything submitted so far is over.
    pub fn idle(&self) -> Result<(), Error>;
}
#[derive(Clone)] pub struct Fence { inner: Arc<Inner> }
impl Fence {
    pub fn handle(&self) -> u64;
    pub fn value(&self) -> u64;
    pub fn signal(&self, value: u64) -> Result<(), Error>;
    pub fn wait(&self, value: u64, timeout: i64) -> Result<bool, Error>;
    pub fn event(&self, value: u64, event: usize) -> Result<(), Error>;
}
/// A window's pictures.
pub struct Chain { inner: Arc<Inner> }
impl Chain {
    pub fn texture(&self, buffer: u32) -> &Texture;
    /// Waits for a picture the screen is done with.
    pub fn next(&mut self) -> Result<u32, Error>;
    pub fn present(&mut self, buffer: u32, ready: (&Fence, u64), interval: u32) -> Result<(), Error>;
}
```

#### A shader's form (`gpu/types/src/shader.rs`; piece 1, `opos-shader` passes it on)

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage { Vertex, Pixel, Compute, Hull, Domain, Geometry }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Type { Bool, I32, F32, I64, F64 }
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Value(pub u32); // index into Shader::values
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Var(pub u32); // index into Shader::vars
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)] pub struct Block(pub u32); // index into Shader::blocks

#[derive(Clone, PartialEq, Debug)]
pub struct Shader {
    pub stage: Stage,
    pub values: Vec<Type>, // of each value
    pub vars: Vec<Type>, // 0 when the shader starts
    pub blocks: Vec<Vec<Inst>>, // the first is the shader's
    pub inputs: Vec<Io>, // by slot
    pub outputs: Vec<Io>, // by slot; a pixel shader's slots 0-7 are its targets, 8 its depth, 9 its coverage, 10 its stencil reference
    pub group: [u32; 3], // threads of a compute group
    pub shared: u32, // bytes shared by a group
    pub scratch: u32, // bytes of each lane
    pub early: bool, // depth and stencil are tested before a pixel shader with side effects
    pub per_sample: bool,
    pub shape: Shape,
}
/// What a geometry, hull or domain shader says of its primitives.
#[derive(Clone, PartialEq, Debug)]
pub enum Shape {
    None,
    /// Runs `instances` times a primitive, each making `most` vertices at most.
    /// `output`: Points, LineStrip or TriangleStrip. Stream n's outputs start at slot 48 * n.
    Geometry { input: Primitive, output: Topology, most: u32, instances: u32 },
    /// Runs once for each control point it makes (`InvocationId`).
    Hull { input: u8, output: u8, tess: Tess },
    /// The part of a hull shader that runs once a patch, after all its points.
    /// `points`: the control points it made, for `PointOf`. Its outputs are the patch's constants.
    Patch { input: u8, output: u8, points: Vec<Io> },
    /// `points`: the patch's control points, for `PointOf`. Its inputs are the patch's constants.
    Domain { domain: Domain, count: u8, points: Vec<Io> },
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Primitive { Point, Line, Triangle, LineAdjacent, TriangleAdjacent, Patch(u8) }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Domain { Line, Triangle, Quad }
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Tess { pub domain: Domain, pub partition: Partition, pub output: TessOutput, pub most: f32 } // most: the largest factor
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Partition { Whole, Pow2, Odd, Even }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TessOutput { Point, Line, Clockwise, CounterClockwise }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Io { pub mask: u8, pub kind: Interpolate, pub system: Option<Sys> } // mask: components used
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interpolate { Flat, Smooth, Linear, Centroid, LinearCentroid, Sample, LinearSample }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sys { Position, ClipDistance, CullDistance, PointSize, Layer, ViewportIndex, EdgeFactor, InsideFactor, Barycentric }

#[derive(Clone, PartialEq, Debug)]
pub struct Inst { pub first: Value, pub count: u8, pub op: Op } // makes `count` values from `first` on

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Un { Neg, Abs, Not, Sqrt, Rsqrt, Rcp, Exp2, Log2, Sin, Cos, Fract, Floor, Ceil, Trunc, RoundEven, Saturate, CountBits, FirstLow, FirstHigh, FirstHighSigned, ReverseBits }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bin { Add, Sub, Mul, MulLegacy, MulHigh, MulHighU, Div, DivU, RemU, Rem, Min, Max, MinU, MaxU, And, Or, Xor, Shl, Shr, ShrU }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tri { Mad, Fma, BitsU, Bits } // a*b+c, rounded twice, rounded once; Bits: value, first bit, width
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmp { Eq, Ne, Lt, Le, LtU, LeU } // with NaN only Ne holds
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conv { Bits, FloatToInt, FloatToUint, IntToFloat, UintToFloat, Widen, WidenU, Narrow, HalfToFloat, FloatToHalf, BoolToInt }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AtomicOp { Add, And, Or, Xor, Min, Max, MinU, MaxU, Swap, CompareSwap }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SysValue { VertexId, InstanceId, PositionX, PositionY, PositionZ, PositionW, FrontFace, SampleIndex, Coverage, PrimitiveId, GroupX, GroupY, GroupZ, LocalX, LocalY, LocalZ, LaneAlive, InvocationId, DomainX, DomainY, DomainZ, LaneIndex, LaneCount }

/// A view or sampler: `root[table] + index` in its heap.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Bound { pub table: u32, pub index: Value, pub varies: bool } // varies: differs between lanes
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place { View(Bound), Root(u32), Shared, Scratch } // Root: an address in root words n and n+1
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lod { Auto, Bias(Value), Exact(Value), Gradient([Value; 3], [Value; 3]) }

/// Where an input is taken; Offset: I32, sixteenths of a pixel from its middle, -8 to 7;
/// Vertex: what corner 0, 1 or 2 has, not interpolated.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum At { Centroid, Sample(Value), Offset(Value, Value), Vertex(u8) }

#[derive(Clone, PartialEq, Debug)]
pub enum Op {
    Const(Type, u64),
    Unary(Un, Value), Binary(Bin, Value, Value), Ternary(Tri, Value, Value, Value),
    Compare(Cmp, Value, Value), Select(Value, Value, Value), Convert(Conv, Type, Value),
    Input { slot: u32, component: u32 }, // interpolated as its Io says
    Output { slot: u32, component: u32, value: Value },
    InputOf { vertex: Value, slot: u32, component: u32 }, // of one of the primitive's vertices: geometry and both parts of hull
    PointOf { point: Value, slot: u32, component: u32 }, // of one of the patch's control points: patch and domain
    InputAt { slot: u32, component: u32, at: At }, // a pixel shader's, interpolated elsewhere
    Emit(u8), Cut(u8), // a vertex of the stream from the outputs, which are anything afterwards; the end of its strip
    System(SysValue),
    RootWord(u32),
    Get(Var), Set(Var, Value),
    /// `count` 32-bit values from byte `at`. A structured view takes element * stride + offset.
    Load { from: Place, at: Value }, Store { to: Place, at: Value, values: [Value; 4], count: u8 },
    Atomic { op: AtomicOp, on: Place, at: Value, value: Value, compare: Option<Value> }, // gives the old value; I32, or I64 at multiples of 8
    Sample { view: Bound, sampler: Bound, at: [Value; 4], lod: Lod, least: Option<Value>, offset: [i8; 3], compare: Option<Value> }, // least: no mip below it; x, y, z, layer as the view's dimension needs; 4 values
    Gather { view: Bound, sampler: Bound, at: [Value; 4], channel: u8, offset: [i8; 3], compare: Option<Value> },
    Fetch { view: Bound, at: [Value; 4], lod: Value, sample: Value }, // whole texel coordinates; 4 values
    Write { view: Bound, at: [Value; 4], values: [Value; 4] },
    AtomicTexel { op: AtomicOp, view: Bound, at: [Value; 4], value: Value, compare: Option<Value> },
    Counter { view: Bound, add: bool }, // one up: gives the old value; one down: gives the new
    Size { view: Bound, lod: Value }, // width, height, depth or layers, mips
    LodOf { view: Bound, sampler: Bound, at: [Value; 4], slopes: Option<[[Value; 3]; 2]> }, // clamped, unclamped; slopes: by x and by y, None: a pixel shader's own
    Samples { view: Option<Bound> }, // how many a texture has; None: the pixel shader's targets
    Ballot(Value), // bit k: lane k runs this here too, and its Bool is true; helpers count
    ReadLane { value: Value, lane: Value }, // what `value` is in that lane; 0 where it does not run this
    Slope { y: bool, fine: bool, value: Value },
    Barrier { group: bool, memory: bool },
    Discard(Value),
    If { on: Value, then: Block, other: Option<Block> },
    Loop(Block), Break, Continue, Return,
}
```

#### Shaders (`gpu/shader`, `opos-shader`; piece 5, used by 6 to 11, 13, 17)

```rust
/// Writes a shader; blocks are closures. Types are checked as it goes.
pub struct Builder { shader: Shader, open: Vec<Block> }
impl Builder {
    pub fn new(stage: Stage) -> Builder;
    pub fn input(&mut self, slot: u32, component: u32, kind: Interpolate) -> Value;
    pub fn output(&mut self, slot: u32, component: u32, system: Option<Sys>, value: Value);
    pub fn f32(&mut self, v: f32) -> Value;
    pub fn i32(&mut self, v: i32) -> Value;
    pub fn var(&mut self, t: Type) -> Var;
    pub fn op(&mut self, count: u8, op: Op) -> [Value; 4]; // the first `count` count
    pub fn when(&mut self, on: Value, then: &mut dyn FnMut(&mut Builder), other: Option<&mut dyn FnMut(&mut Builder)>);
    pub fn repeat(&mut self, body: &mut dyn FnMut(&mut Builder));
    pub fn finish(self) -> Result<Shader, Error>;
}
pub fn check(shader: &Shader) -> Result<(), Error>;
pub fn write(shader: &Shader) -> String;
pub fn read(text: &str) -> Result<Shader, Error>;
```

**Running one** (`gpu/shader/src/run.rs`): how the software GPU calls the
interpreter and the compiler's code alike. Lanes 0 to 3 are one quad (top
left, top right, bottom left, bottom right), 4 to 7 the next.

```rust
pub const LANES: usize = 8;
pub type Lanes = [u32; LANES]; // I32, F32 bits; Bool all ones or zero; 64-bit values take two

#[repr(C)]
pub struct Call {
    pub live: u32, // lanes that run; pixel shaders run the others of a live quad too
    pub helpers: u32, // of those, the ones whose writes and outputs do not count
    pub killed: u32, // out: lanes discarded
    pub reserved: u32,
    pub inputs: *const Lanes, // slot * 4 + component, interpolated already
    pub outputs: *mut Lanes, // slot * 4 + component
    pub system: *const Lanes, // by SysValue
    pub root: *const u32,
    pub views: *const u8,
    pub samplers: *const u8,
    pub shared: *mut u8,
    pub scratch: *mut u8, // lane by lane, Shader::scratch bytes each
    pub help: *const Help,
    // From here on Phase 9's: "Phase 9's interfaces".
    pub vertices: *const Lanes,
    pub points: *const Lanes,
    pub primitive: *const c_void,
    pub stop: *const AtomicU32,
}
/// What compiled code calls. `at`, `out` and the like have four Lanes.
/// `atomic`: `op` is AtomicOp's number, plus 256 for 64 bits; `value`,
/// `compare` and `out` are then `[u64; LANES]`.
#[repr(C)]
pub struct Help {
    pub sample: unsafe extern "C" fn(call: *const Call, view: *const Lanes, sampler: *const Lanes, how: *const SampleHow, at: *const Lanes, lod: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub fetch: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, lod: *const Lanes, sample: *const Lanes, live: u32, out: *mut Lanes),
    pub write: unsafe extern "C" fn(call: *const Call, view: *const Lanes, at: *const Lanes, values: *const Lanes, live: u32),
    pub atomic: unsafe extern "C" fn(call: *const Call, view: *const Lanes, op: u32, at: *const Lanes, value: *const Lanes, compare: *const Lanes, live: u32, out: *mut Lanes),
    pub size: unsafe extern "C" fn(call: *const Call, view: *const Lanes, lod: *const Lanes, live: u32, out: *mut Lanes),
    pub barrier: unsafe extern "C" fn(call: *const Call),
    pub emit: unsafe extern "C" fn(call: *const Call, stream: u32, cut: u32, live: u32),
    pub at: unsafe extern "C" fn(call: *const Call, slot: u32, component: u32, how: u32, x: *const Lanes, y: *const Lanes, live: u32, out: *mut Lanes),
    pub samples: unsafe extern "C" fn(call: *const Call, view: *const Lanes, live: u32, out: *mut Lanes),
}
#[repr(C)] #[derive(Clone, Copy)]
pub struct SampleHow { pub kind: u32, pub channel: u32, pub offset: [i32; 3], pub reserved: u32 } // kind: 0 sample, 1 gather, 2 its lod; lod: Lanes of Lod's value(s), chosen by bits 8-9 (Auto, Bias, Exact, Gradient); bit 10: the seventh of them is the least mip

/// What the software GPU writes into a view heap: opos-texture fills it, the
/// interpreter and compiled code read buffers through it.
#[repr(C)] #[derive(Clone, Copy)]
pub struct SoftView { // what the software GPU writes into a view heap
    pub base: u64, // of mip 0, layer 0 of the texture, or the buffer
    pub layer: u64, // bytes from layer to layer
    pub width: u32, pub height: u32, pub depth: u32, // of mip 0; a buffer's bytes in width
    pub format: u16, pub dimension: u8, pub samples: u8, // dimension: 0 null, 1 buffer, 2 D1, 3 D2, 4 D3, 5 cube
    pub first_mip: u8, pub mips: u8, pub swizzle: u16, // 3 bits a channel
    pub first_layer: u32, pub layers: u32,
    pub stride: u32, // of a structured buffer
    pub write: u32,
    pub texture_mips: u32, // the texture's own count, for its layout
    pub counter: u64, // of a buffer; 0: none
}

/// A shader ready to run on eight lanes.
pub trait Program: Send + Sync {
    /// # Safety
    /// `call`'s pointers are valid for what the shader declares.
    unsafe fn run(&self, call: &mut Call);
}
pub fn interpret(shader: &Arc<Shader>) -> Arc<dyn Program>;
```

#### The software GPU's parts (pieces 7, 8 and 9, used by 10)

```rust
// gpu/jit, opos-jit
pub fn compile(shader: &Shader) -> Result<Arc<dyn Program>, Error>; // Unsupported without AVX2 and FMA

// gpu/shader-passes, opos-shader-passes (also used by 17)
pub fn optimize(shader: &mut Shader);
pub struct Facts { pub varies: Vec<bool>, pub last_use: Vec<u32> } // by value: differs between lanes; number of the instruction, counted in order
pub fn facts(shader: &Shader) -> Facts;

// gpu/texture, opos-texture
// (SoftView is opos-shader's, in run.rs)
pub fn layout(desc: &TextureDesc) -> Result<Layout, Error>; // linear: mips one after another, rows of 64 bytes
pub fn load(format: Format, texel: &[u8]) -> [u32; 4]; // f32 bits, or integers
pub fn store(format: Format, value: [u32; 4], texel: &mut [u8]);
pub fn store_bits(format: Format, value: [u32; 4], texel: &mut [u8]); // the low bits of each channel, unconverted: ClearValue::Bits
pub fn block(format: Format, block: &[u8]) -> [[u32; 4]; 16]; // BC1 to BC7
pub fn pack_sampler(desc: &SamplerDesc, border: u32) -> [u8; SAMPLER_BYTES]; // border: index into borders()
pub fn borders() -> &'static Borders;
pub struct Borders { list: () }
impl Borders { pub fn add(&self, color: [f32; 4]) -> u32; pub fn get(&self, index: u32) -> [f32; 4]; }
pub static HELP: Help; // every function of Help about textures; barrier, emit and at stop the program

// gpu/raster, opos-raster
/// A target's memory: one mip of `layers` layers.
#[derive(Clone, Copy)]
pub struct Plane { pub base: *mut u8, pub row: u32, pub layer: u64, pub layers: u32, pub width: u32, pub height: u32, pub samples: u32, pub format: Format }
#[derive(Clone, Copy)]
pub struct Stream { pub base: *const u8, pub size: u32, pub stride: u32 }
pub struct Drawing<'a> {
    pub state: &'a GraphicsDesc,
    pub topology: Topology, // counts in place of the state's
    pub vertex: &'a dyn Program,
    pub pixel: Option<&'a dyn Program>,
    pub color: [Option<Plane>; 8],
    pub depth: Option<Plane>,
    pub viewports: &'a [Viewport],
    pub scissors: &'a [[i32; 4]],
    pub blend: [f32; 4],
    pub stencil: u8,
    pub streams: [Option<Stream>; 32],
    pub indices: Option<(Stream, bool)>, // 32-bit ones?
    pub first: u32, pub count: u32, pub base: i32, pub first_instance: u32, pub instances: u32,
    pub root: &'a [u32; ROOT_WORDS],
    pub views: *const u8, pub samplers: *const u8,
    pub help: &'a Help,
    pub stop: &'a AtomicU32, // `Call::stop` of all shaders; not 0: nothing new begins
}
#[derive(Clone, Copy, Default)]
pub struct Counts { pub samples: u64, pub statistics: [u64; 11] }
/// # Safety
/// The memory named is valid and nobody else writes it.
pub unsafe fn draw(d: &Drawing, crew: &dyn Crew) -> Counts;
```

#### Xe-LP's parts (`gpu/xe/*`; pieces 16 to 21 and 24)

```rust
// gpu/xe/isa, opos-xe-isa (16; used by 17 and 24): instructions as the manual names them
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum File { Null, Grf, Address, Accumulator, Flag, Ip }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Num { Ub, B, Uw, W, Ud, D, Uq, Q, Hf, F, Df }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Region { pub v: u8, pub w: u8, pub h: u8 } // <v;w,h>; a destination uses h alone
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Operand {
    Reg { file: File, reg: u8, sub: u8, num: Num, region: Region, negate: bool, abs: bool }, // sub: in units of num
    Imm { num: Num, bits: u64 },
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Depend { pub distance: u8, pub pipe: u8, pub token: Option<(u8, TokenUse)> } // Gen12 has one pipe: 0
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenUse { Set, WaitWrite, WaitRead }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opcode { Illegal, Sync, Mov, Sel, Movi, Not, And, Or, Xor, Shr, Shl, Asr, Ror, Rol, Cmp, Cmpn, Csel, Bfrev, Bfe, Bfi1, Bfi2, Jmpi, Brd, If, Brc, Else, Endif, While, Break, Cont, Halt, Call, Ret, Send, Sendc, Math, Add, Mul, Avg, Frc, Rndu, Rndd, Rnde, Rndz, Mac, Mach, Lzd, Fbh, Fbl, Cbit, Addc, Subb, Mad, Madm, Lrp, Nop }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Desc { Imm(u32), Address(u8) } // Address: in a0.n; the descriptor itself only in a0.0
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Message {
    pub unit: u8,
    pub descriptor: Desc,
    pub extended: Desc,
    pub end: bool,
    pub alone: bool, // the two threads of a pair send it one after the other
    pub length: [u8; 2], // registers of src0 and src1
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Instr {
    pub op: Opcode,
    pub lanes: u8, // 1 to 32
    pub first_lane: u8,
    pub no_mask: bool,
    pub predicate: Option<(u8, bool, u8)>, // flag f0.0 to f1.1, inverted, how lanes combine
    pub condition: Option<(u8, u8)>, // the test, the flag it writes
    pub saturate: bool,
    pub function: u8, // of Math and Sync
    pub dst: Operand,
    pub src: [Option<Operand>; 3],
    pub message: Option<Message>,
    pub jump: [i32; 2], // JIP and UIP, bytes from this instruction
    pub depend: Depend,
}
pub fn encode(instr: &Instr) -> Result<[u8; 16], Error>;
pub fn decode(bytes: &[u8; 16]) -> Result<Instr, Error>;
pub fn show(instr: &Instr) -> String; // Intel's own notation
pub fn forms() -> Vec<Instr>; // one of every form: each Opcode with each Num and operand kind the manual allows; the compiler makes no other

// gpu/xe/compiler, opos-xe-compiler (17; used by 18)
pub struct Key { pub stage: Stage, pub elements: Vec<Element>, pub inputs: Vec<u32>, pub targets: u8, pub samples: u32, pub dual: bool } // inputs: where a pixel shader finds each slot
pub struct Kernel {
    pub code: Vec<u8>, // all widths
    pub starts: [Option<Start>; 3], // for 8, 16 and 32 lanes
    pub scratch: u32, // bytes a thread
    pub shared: u32,
    pub barrier: bool,
    pub inputs: Vec<u32>, // slots read, in the order they arrive
    pub outputs: Vec<u32>, // slots written, in the order they leave
    pub root: Vec<u32>, // root words pushed into registers, in order
    pub uses: u32, // USES_*
    pub barycentrics: u8, // 3DSTATE_WM's six bits, in its order: which sets arrive
    pub local_ids: bool, // a compute thread gets its lanes' X, Y, Z: three registers a set of 16 lanes, 16 bits each
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Start { pub offset: u32, pub payload: u8 } // first instruction, first register after the header
pub const USES_KILL: u32 = 1;
pub const USES_DEPTH_OUT: u32 = 2;
pub const USES_COVERAGE_OUT: u32 = 4;
pub const USES_POSITION: u32 = 8;
pub const USES_SAMPLE_RATE: u32 = 16;
pub const USES_WRITES: u32 = 32; // side effects
pub const USES_DEPTH_IN: u32 = 64;
pub const USES_W_IN: u32 = 128;
pub const USES_COVERAGE_IN: u32 = 256;
pub const USES_VERTEX_ID: u32 = 512;
pub const USES_INSTANCE_ID: u32 = 1024;
pub const USES_PRIMITIVE_ID: u32 = 2048;
pub fn compile_xe(shader: &Shader, key: &Key) -> Result<Kernel, Error>;

// gpu/xe/engine, opos-xe (20; its model by 19, its planes by 21)
pub trait Mmio: Send + Sync {
    fn read(&self, reg: u32) -> u32;
    fn write(&self, reg: u32, value: u32);
}
/// Pages of ordinary memory, and what the driver needs of its surroundings.
pub trait Frames: Send + Sync {
    fn take(&self) -> Option<u64>; // a zeroed page's physical address
    fn give(&self, frame: u64);
    fn read(&self, address: u64) -> u64; // eight bytes, aligned
    fn write(&self, address: u64, value: u64);
    fn flush(&self, address: u64, bytes: u64); // out of the processor's caches
    fn now(&self) -> u64; // units of 100 ns
}
pub struct Xe { state: () }
impl Xe {
    pub fn start(mmio: Arc<dyn Mmio>, frames: Arc<dyn Frames>, table: Arc<GlobalTable>, device: u32, revision: u32) -> Result<Arc<Xe>, Error>;
    /// From the interrupt; true: call `work` on the GPU thread.
    pub fn interrupt(&self) -> bool;
    /// Jobs that have ended: queue, serial, how.
    pub fn work(&self, ended: &mut dyn FnMut(u32, u64, Result<(), XeFault>));
    pub fn space(&self) -> Result<u32, Error>;
    pub fn free_space(&self, space: u32);
    pub fn bind(&self, space: u32, address: u64, frames: &[u64], flags: u32) -> Result<(), Error>;
    pub fn unbind(&self, space: u32, address: u64, pages: u64);
    pub fn queue(&self, space: u32, copy: bool, high: bool) -> Result<u32, Error>;
    pub fn submit(&self, queue: u32, serial: u64, commands: u64, length: u64) -> Result<(), Error>;
    pub fn kill(&self, queue: u32);
    pub fn reset(&self) -> Result<(), Error>;
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum XeFault { Page(u64), Hung, Killed }
/// The global table (20). Works without `Xe::start`, for the screen.
pub struct GlobalTable { state: () }
impl GlobalTable {
    pub fn over(mmio: Arc<dyn Mmio>) -> Arc<GlobalTable>;
    pub fn map(&self, frames: &[u64], screen: bool) -> Result<u32, Error>; // the address
    pub fn unmap(&self, address: u32, pages: u32);
}
/// The planes the firmware lit (21, `display.rs`).
pub struct Planes { state: () }
impl Planes {
    pub fn find(mmio: Arc<dyn Mmio>) -> Result<Planes, Error>;
    pub fn mode(&self) -> (u32, u32, u32); // width, height, refresh in mHz
    pub fn flip(&self, address: u32, stride: u32, format: u32); // DXGI's 87 or 88
    pub fn flipped(&self) -> bool;
    pub fn vblank(&self, on: bool);
    /// From the interrupt, before `Xe::interrupt`; true: a vertical blank.
    pub fn interrupt(&self) -> bool;
    pub fn has_cursor(&self) -> bool;
    pub fn cursor(&self, address: Option<u32>);
    pub fn move_cursor(&self, x: i32, y: i32);
    pub fn restore(&self); // everything as the firmware left it
    pub fn edid(&self, now: &dyn Fn() -> u64) -> Option<Vec<u8>>;
}

// gpu/xe/model, opos-xe-model (19; `no_std`, in host tests and, with the feature `xe-model`, in the kernel): the other side of Mmio
pub struct Model { state: () }
impl Model {
    /// `lit`: a firmware left a picture of this size on pipe A.
    pub fn new(frames: Arc<dyn Frames>, device: u32, lit: Option<(u32, u32)>) -> Arc<Model>; // implements Mmio
    /// Registers as the probe stick recorded them: a line `xe <device> <revision>`, then `<offset> <value>` a line, in hex.
    pub fn recorded(frames: Arc<dyn Frames>, text: &str) -> Result<Arc<Model>, Error>;
    /// Lets the engines work for `time`; the batches run are given to `seen`, decoded.
    pub fn step(&self, time: u64, seen: &mut dyn FnMut(&[Packet]));
    pub fn irq(&self) -> bool;
    pub fn hang(&self, on: bool);
}
#[derive(Clone, PartialEq, Debug)]
pub struct Packet { pub name: &'static str, pub address: u64, pub words: Vec<u32>, pub fields: Vec<(&'static str, u64)> } // fields: as the manual names them

// gpu/xe/eu, opos-xe-eu (24; host tests only)
/// Draws what a batch says, from its bytes alone: state, tiled surfaces, compiled shaders. Gives its targets' pixels, rows tight.
pub fn replay(packets: &[Packet], memory: &dyn Frames, crew: &dyn Crew) -> Result<Vec<Vec<u8>>, Error>;
/// Runs a compiled shader on one thread's registers. `send` gets the instruction, its two descriptors
/// (read from a0 where they lie there), the registers and the lanes that run. Err also for a value read
/// before it was waited for.
pub fn execute(code: &[u8], start: u32, lanes: u32, registers: &mut [[u8; 32]; 128], send: &mut dyn FnMut(&Instr, [u32; 2], &mut [[u8; 32]; 128], u32)) -> Result<(), Error>; // lanes: a bit for each that starts
```

`opos-xe-user` (18) implements interface B; it shares that, the compiler's
`Kernel` and `mocs` with the others, nothing else. `drivers/xe.rs` (20) owns
the interrupt: it asks `Planes::interrupt` first (true:
`display::vblank`), then `Xe::interrupt`.

#### Interface R: a renderer (`desktop/compositor/src/render.rs`; piece 1, CPU by 12, GPU by 13)

```rust
pub trait Renderer {
    fn name(&self) -> &'static str; // "cpu", "gpu"
    /// Draws the scene's damage and shows it; returns what it covered.
    /// Err: it cannot go on, and another renderer draws everything.
    fn frame(&mut self, scene: &mut Scene, display: &mut Display, when: When) -> Result<Drawn, Lost>;
    /// The newest present of this chain it no longer reads.
    fn released(&mut self, chain: u32) -> u64;
    /// The whole picture as it is on the screen, for screenshots and checks.
    fn picture(&mut self, display: &Display, out: &mut Vec<u32>);
}
pub struct Lost;
pub enum When { Tick, Now } // Now: between two frames, for the pointer
pub struct Drawn { pub region: Region, pub compose: u64, pub present: u64 } // counter ticks
/// `gpu::open(display)` where it is wanted and there, else `cpu::open(display)`; piece 1 makes both, the first giving None.
pub fn choose(display: &Display, wish: Option<&str>) -> Box<dyn Renderer>;
// display.rs: Display::present_memory(&mut self, p: &PresentMemory) -> i32
// windows.rs: Windows::resize(&mut self, screen: [i32; 4])

// desktop/gfx/src/scene.rs gains, for a renderer of its own:
pub struct Frame { pub base: *const u32, pub width: u32, pub height: u32, pub stride: u32, pub format: u32, pub section: u64, pub offset: u64, pub opaque: bool, pub chain: u32, pub buffer: u32, pub serial: u64 }
//   Content::Frame(Frame)            pixels in a chain's mapped picture (piece 15 fills it)
//   Layer::version(&self) -> u64     changes with anything of the layer
//   Layer::changed(&self) -> &Region what of its content changed since `Scene::seen`
//   Layer::clip: Option<(Rect, u32)>  drawn only inside this screen rectangle, whose corners are rounded instead of the layer's own; after `dest`
//   Layer::corners(&self) -> (Rect, u32)  the rectangle whose corners are rounded and their radius: the clip's, or the layer's own
//   Scene::set_clip(&mut self, id: u32, clip: Option<(Rect, u32)>) -> bool
//   Scene::take_damage(&mut self) -> Region
//   Scene::seen(&mut self)           a renderer has read every layer's changes
//   Scene::background(&self) -> u32
//   Scene::resize(&mut self, width: u32, height: u32)
//   Scene::compose_with(&mut self, target: &mut Target, crew: &dyn Crew) -> Region
```

#### Test scenes (`gpu/scenes`, `opos-gpuscenes`; piece 11)

Their shaders are a crate of their own (`gpu/scenes/shaders`,
`opos-scene-shaders`: `pub fn all() -> Vec<(&'static str, Shader)>`), which
the compilers' tests use.

```rust
pub struct Case {
    pub name: &'static str, // also of its reference, gpu/scenes/warp/<name>.png or .raw
    pub size: [u32; 2],
    pub format: Format,
    pub tolerance: Tolerance,
    pub draw: fn(&Device, &mut List, &Texture) -> Result<Keep, Error>,
}
#[derive(Clone, Copy)]
pub struct Tolerance { pub channel: u32, pub pixels: u32, pub why: &'static str } // steps of the format (floats: 1/255); pixels that may exceed it; {1, 0, ""} unless it says why
pub type Keep = Vec<Box<dyn core::any::Any>>; // what must live until it is drawn
pub fn cases() -> Vec<Case>;
pub fn run(device: &Device, case: &Case) -> Result<Vec<u8>, Error>; // tight rows
```

As built: references are `.raw`, tight rows of the scene's format. A scene
records into the layer over a back end that keeps the commands (`record.rs`);
`examples/warp.rs` writes them down for `windows/warp.cpp`, and `change.rs`
takes one command out, or shifts one draw, over any back end. What Direct3D
11 lacks is done by hand there; `gpu/scenes/warp/STATES.md` says how, and
lists each state with its scenes. Scenes keep off ties, where two answers are
right: samples on texel borders, lines halfway between pixels, values halfway
between two steps.

### What tests it

| Where | What |
| --- | --- |
| `cargo test` (no QEMU) | every crate of `gpu/`; all scenes on the software GPU against WARP's pictures; random shaders through the interpreter, the compiler and the simulator; the driver on the model |
| step `gpu-kernel` (new: a start of its own, with `opos.fakes`) | the device's calls with the test engine: order, waits, faults, hangs, processes that die, hostile calls; modes; chains. Again with `opos.xe=model`: the same tests over Xe's driver, with its own commands for fill, copy, wait, fault and hang. A third start without AVX2 and FMA runs a few scenes |
| step `gpu` (new) | `gpuscenes.exe` in OpOS on the software adapter, a third of the scenes (`OPOS_GPU_SCENES=all`: every one); windows with chains; the compositor's GPU renderer against the reference pictures; the harness's VNC client changing the size |
| `cargo xtask warp` | draws every scene again with Direct3D 11 on WARP and says what differs from the stored pictures; run by hand when scenes change |
| `cargo xtask xe-check` | every encoding against `iga64.dll`, where the host has Intel's driver, else "not compared" |
| `cargo xtask frames` | the frame-rate tests alone: refused while the host is more than 10% busy, five runs with eight processors, the middle one judged |

`gpu/scenes/windows/warp.cpp` draws the scenes on Windows, off the screen,
with `D3D_DRIVER_TYPE_WARP`: it opens no window and never uses the PC's
card. Its shaders are HLSL text beside each scene, built with the system's
`d3dcompiler_47.dll`; nothing of either is in OpOS. Direct3D 11 has no view
swizzles, partial depth clears, point sizes or 64-bit integers, and leaves
the pattern of alpha to coverage open: scenes with those are compared with
a small plain reference that piece 11 writes, and the list of states says
which reference each has.

**Checks that wait.** A check that needs a piece not yet merged stands in
one table, `xtask/src/gpu/waits.rs`, with the pieces it needs; host tests
carry `#[ignore = "waits: 10"]`. The merge of a piece marks it in the table.
From then on the check runs, `Unsupported` is a failure, and the harness
runs the ignored tests too. Every run lists what still waits, in the form
`OPOS-WAITS <check>: <pieces>`; the phase ends with none.

**Promises that are easy to forget**, and who tests them:

| Promise | Piece |
| --- | --- |
| Two processes share memory and fences by handle; a device dies with its process though its handle was duplicated | 2 |
| One program's resets shut out that program alone | 2 |
| A program with a chain goes on without a compositor, hidden, and after the compositor crashed | 15 |
| Every number in NewChain and Present is hostile | 15 |
| A new chain takes the old one's place; GDI drawing stays under it; `interval`; the fifth present waits | 15 |
| The compositor crashes after OpPresentMemory: the console comes back | 14 |
| `opos.gpu=off`, `try` and "unproven" | 20 |
| `--renderer`, the registry's `Renderer`, a device lost in an animation | 13 |
| `Hold::Nothing` | 4 |
| No AVX2: the interpreter serves | 10 |

### What is measured (Phase 8)

OPOS-METRIC lines without a pass mark, but for the frame rates in the
phase's exit criteria: `gpu_submit` (a job of nothing, from the call to its
fence), `gpu_scenes` (time a scene, natively and in OpOS), `soft_fill` and
`soft_triangles`, `jit_compile` (time a shader, speed against the
interpreter), `gui_*` for each renderer, `chain_latency` (from `ready` to
the screen), `present_copy` against `present_flip`.

### Out of scope, and where it goes

| Left out | Where |
| --- | --- |
| Direct3D itself, DXBC and DXIL, geometry and tessellation, a shader cache on disk | Phase 9 |
| Pictures of a full-screen program flipped straight to the screen | Phase 9 (Game Mode); PRESENT has what it needs |
| Memory on graphics cards, Intel Arc | after Phase 9 |
| Setting modes on real hardware, several screens, sound over HDMI | after the first light on a real PC |
| Video decoding, Vulkan, OpenGL | no phase yet |
| Other sizes than 96 DPI, colour management | the desktop's own leftovers |

## Direct3D and Game Mode (Phase 9)

Games draw with Direct3D 9, 11 or 12. OpOS gives them these three (and 10 on
top of 11) over its own [graphics layer](#the-graphics-layer), reads
Microsoft's shader bytecodes with translators of its own, and puts their
pictures on the screen through DXGI. Game Mode sees to it that a game in
front gets the machine. The pieces are in ROADMAP.md, Phase 9.

### What this rests on (Phase 9)

Measured on the build PC (Windows 11 build 26300) before the plan was
written: Microsoft's runtimes on WARP, Direct3D 9 on its reference device,
import tables of the games and programs installed there. No program was run.

| Question | Measured |
| --- | --- |
| What do games ask for? | Of 10 x64 games: `dxgi` 6 (and 1 loads it later), `d3d11` 5 (1), `d3d12` 2 (3), `d3d9` 1 (1), `d3dcompiler_47` 2, `d3dx9_43` and `d3dx11_43` 1. None: `d3d10*`, `ddraw`. Of `d3d9.dll` nobody imports more than the two Create functions and D3DPERF's |
| Do they start on OpOS? | None of the 10 got past the loader before this phase: each lacks 20 to 306 functions of kernel32, user32 and others (piece 6) |
| Who compiles HLSL while it runs? | At most 4 of the 10 (they hold the name `D3DCompile`; a call was not seen). Two of them bring their own compiler, two do not |
| Microsoft's helper DLLs | `d3dx*` and `d3dcompiler_43` are not part of Windows: a program or its installer brings them. The `d3dcompiler_47` that programs carry needs 8 functions OpOS lacks, `d3dx9_43` 23 |
| Can our own DLLs run on the PC? | Windows takes `d3d9`, `d3d11`, `d3d12` and `dxgi` from the program's folder first, none is a "known DLL": a test program with OpOS's DLLs beside it runs them natively, without QEMU |
| Is WARP a judge for everything? | For 10 to 12 yes. For 9 only as a second one: `Direct3DCreate9On12` takes a WARP device only if that says it is the display's adapter, and else quietly gives one of the PC's card (`gpu/d3d/sm3/windows/judge.cpp` does the first and checks before it draws). The reference device (`d3dref9.dll`, in the SDK) draws off the screen, shader model 3, and is exact for corners on 1/16 of a pixel |
| What does the software GPU manage? | 513 million samples and 3.4 million triangles a second with the simplest shaders on 8 threads, 4.5 µs a draw. Old and small games at 5 to 25 pictures a second on a real processor (judged, not measured); in QEMU 50 to 100 times less |
| COM tables without a tool | `macro_rules!` makes them: Microsoft's `d3d11.h` called an object made that way, the methods in their slots, those not written answering E_NOTIMPL |

**What follows:** Direct3D 11 and 12 with DXGI come first, 9 beside them,
10 falls out of 11. The answer to a wrong call is as much a part of the work
as the picture: games try things and read what comes back.

### Where the parts run (Phase 9)

```
 game.exe ── d3d11.dll  d3d12.dll  d3d9.dll  d3d10*.dll  dxgi.dll  d3dcompiler_47.dll
                 └────────┴──── forward to ────┴──────────┴───────────┘
                                    ▼
 opd3d.dll   opos-d3d-d3d11 (and 10)  opos-d3d-d3d12  opos-d3d-d3d9  opos-d3d-compiler
             opos-d3d-dxgi: factories, outputs, swap chains          (over opos-hlsl)
             opos-d3d-common: the process's GPU, shaders, pipelines, rings, barriers
             opos-dxbc  opos-dxil  opos-sm3: bytecode to the shader form
             opos-gpu: the layer, with both back ends
                                    ▼
 ───────────────────────── \Device\Gpu ─────────────────────────
             chains ─► the compositor, or straight to the screen
             Game Mode: processor and GPU for the program in front
```

* **One DLL holds everything**, `opd3d.dll`; the names programs know are thin
  DLLs that forward to it, as `xaudio2_8` does. DXGI makes a swap chain whose
  pictures belong to a Direct3D 11 device: objects of Rust cannot cross
  between two copies of the same crate. And a process needs one crew of
  threads, one cache of shaders, one list of windows with chains, one table
  of border colours. A copy of the layer in each DLL would have cost 1.2 MB
  each besides.
* **A program's own DLL wins.** `d3d*`, `dxgi` and `d3dcompiler*` are not among
  the names that always come from the system: a mod's `dxgi.dll` beside the
  game loads first and may load the system's by its full path. (Piece 6: a
  second DLL of the same base name from another folder is another DLL.)
* **`opd3d.dll` does nothing when it is loaded.** The GPU is opened and threads
  start at the first factory or device: DllMain may do neither.
* **Bases:** 0x7FFC_2000_0000 `opd3d`, then `dxgi`, `d3d11`, `d3d12`, `d3d9`,
  `d3d10`, `d3d10_1`, `d3d10core`, `d3dcompiler_47`, 256 MiB apart.
* **As a program on Windows:** the same crates built with the layer's `host`
  feature. That is how most tests run ([below](#what-tests-it-phase-9)).

### Objects

* **Tables** come from `interface!` (`win/d3d/abi`), one entry for each
  interface with its base, its IID and its methods in order. A class writes
  the methods it has; every other one says its name once in the debug output
  and answers E_NOTIMPL, zero or nothing. No slot is ever null.
* **Slots are checked against the SDK's headers**, not by eye: `cargo xtask
  d3d-check` has Microsoft's compiler build a small program that prints each
  method's slot (`offsetof` in the C form of an interface), the IIDs, and the
  size and offsets of each structure. Its result is a table in the repository that
  other hosts test against: names and numbers of an interface, nothing else
  of the headers.
* **A method that returns a structure** (`ID3D12Resource::GetDesc`,
  `GetCPUDescriptorHandleForHeapStart`, `GetAdapterLuid`) takes a hidden
  pointer after `this`, in C++ also for eight bytes.
* **Two counts.** What a program releases for the last time stays alive while
  a context has it bound or a view shows it, and `Get` returns the same
  pointer, with a count of 1. `Counts::refs` is the program's, `holds` ours.
  Each child holds its device.
* **One object, several faces.** The texture of a back buffer is also an
  IDXGISurface; a Direct3D 11 device is also IDXGIDevice and, made by
  `d3d10.dll`, ID3D10Device. A Direct3D 11 texture answers ID3D10Texture2D.
* **Private data** (names, interfaces that are counted) is one helper for all.
* **What is equal is shared:** state objects of Direct3D 10 and 11 with equal
  descriptions are the same pointer after fields without effect are put to
  their defaults (4,096 of a kind at most); so are Direct3D 12's root
  signatures. There is one ID3D12Device for each adapter in a process.

### Shaders on their way

* **Three translators, [one
  form](#a-shaders-form-gputypessrcshaderrs-piece-1-opos-shader-passes-it-on).**
  What they take and give stands in `gpu/types/src/front.rs`: `parse` checks the container and says what the
  shader needs before anything is bound (`Facts`); `translate` writes it in
  the shader form for one way of binding it (`Places`). DXBC (4.0 to 5.1),
  DXIL (6.0 up) and Direct3D 9's tokens (1.1 to 3.0) with its fixed functions
  each have a crate, `no_std`, without panics, fuzzed.
* **The form's new words.** Geometry, hull (once a point, once a patch) and
  domain shaders; attributes at another place in the pixel; which lanes run
  (`Ballot`, `ReadLane`), from which every wave operation is built; 64-bit
  atomics; the stencil reference; the least mip. The interpreter, `opos-jit`
  and the software GPU run them all; Xe-LP's compiler refuses them by name
  (`opos_shader::plain`); none computes wrongly.
* **What may not move.** Ballot and ReadLane depend on which lanes run: no
  pass takes them across an If or a Loop, and none joins two on different
  sides of one. Arithmetic on what they gave may move: it is each lane's own.
  Emit reads every output: no store to an output passes it.
* **Slots.** Direct3D's registers are slots 0 to 31; what the rasterizer reads
  (position, clip distances, layer) has slots of its own behind them. `link`
  joins two stages: it drops what nobody reads, gives 0 for what is missing
  and packs the rest into the rasterizer's 32. Direct3D 9 joins by meaning, not
  by register, and has a function of its own, `opos_sm3::join`: there a first
  colour that is missing reads 1, and so does the second one's alpha. Direct3D
  leaves that open; it is what the PC's card gave, while the reference device
  gives 0, so pictures of this are not compared with it.
  Where a geometry shader writes the primitive's number, it stands in an
  ordinary slot, and `link` makes the pixel shader read it from there instead
  of `System(PrimitiveId)`: no back end has to know.
* **A pixel shader that runs once a sample** sees the whole pixel's coverage
  each time, not one bit, and only inputs of the kind `sample` move; position
  and the rest stay where they were (WARP, measured).
* **Compiling is apart from pipelines.** A back end compiles a shader once
  (`Backend::code`), whatever states it is used with; a pipeline is then a
  matter of microseconds. Direct3D 9 and 11 choose states before every draw, so
  without this every new pair of states would compile again. Where a chip
  needs a state in the code (Xe-LP: vertex layouts, targets), the back end
  keeps variants of its own.
* **When.** `CreateVertexShader` and its kin parse at once (they must refuse
  bad bytes) and hand translating and compiling to `Workers`; the first draw
  waits for what is not ready. `CreateGraphicsPipelineState` waits for its
  own shaders, since programs call it from their loading threads.
* **The cache is in memory**, by a digest of the bytes and the places.
  **Nothing goes to the disk:** a compositor's shader takes 19 µs to compile,
  one of a game an estimated 0.1 to 2 ms, so ten thousand take seconds,
  spread over the workers. Machine code from a file would also have to be
  trusted. Piece 26 measures with real sizes (`d3d_shaders`); if a start loses
  more than five seconds, the *optimized form* is what gets stored, checked
  again when it is read. Direct3D 12's pipeline libraries and cached blobs work and hold
  digests.
* **An endless shader** ends: a loop looks at `Call::stop`. The software GPU sets
  it when a shader runs and none has ended for two seconds, not two seconds
  after the job began, as the kernel does with a real GPU: a slow processor's
  honest work may take longer. The device is lost, in its own process alone
  (`Backend::state`), and removed with DXGI_ERROR_DEVICE_HUNG.

### DXGI

* **Adapters.** The layer's, real ones first. **The software GPU is listed as
  an ordinary adapter** ("OpOS Software GPU", no SOFTWARE flag, with the
  screen as its output) wherever no other one can run geometry shaders: games
  pass over adapters marked as software, and refuse to start without
  dedicated memory, so it states what a program may take. `EnumWarpAdapter`
  and `D3D_DRIVER_TYPE_WARP` give the same GPU with the flag, no outputs, and
  the figures of Windows's.
* **Outputs and modes** come from user32 (`EnumDisplayMonitors`,
  `EnumDisplaySettings`; piece 6). `GetDisplayModeList` adds the usual smaller
  sizes: a full-screen picture of another size is stretched.
* **Swap chains.** `CreateSwapChain`, `...ForHwnd` for Direct3D 10, 11 and a
  Direct3D 12 queue. What each kind takes is measured: flip chains formats
  10, 24, 28 and 87, 2 to 16 buffers, one sample; the older kinds also sRGB,
  one buffer and several samples. A second flip chain on a window is
  E_ACCESSDENIED until the first is gone. Not `...ForComposition` or
  `...ForCoreWindow` (DXGI_ERROR_UNSUPPORTED).
  * *Flip, Direct3D 12:* every buffer is a picture of the kernel's chain, in
    turn. A program may ask for 16, so `MAX_BUFFERS` grows to that.
  * *Flip, Direct3D 11:* `GetBuffer(0)` is always the one to draw into and
    always the same object; its *picture* changes behind it at Present, and it is
    taken out of the output merger.
  * *The older kinds:* a back buffer of our own, copied (or resolved) into the
    chain's next picture at Present; it stays bound and keeps its contents.
* **Present** finishes what was drawn, waits while more pictures are on their
  way than the latency allows (3 at first), and gives the picture to the
  compositor. Interval 0 to 4. ALLOW_TEARING is accepted: the newest picture
  wins at the next vertical blank, nothing tears. DO_NOT_WAIT answers
  WAS_STILL_DRAWING. Damage rectangles are passed on.
* **The latency's waitable object** is a semaphore that a picture on the
  screen counts up. Frame statistics come from the kernel, which knows when a
  picture was shown (`Chain::shown`).
* **Hidden and covered.** A hidden window's Present answers S_OK and still waits
  for the screen (measured); OCCLUDED is for full screen without the
  front window, and for DXGI_PRESENT_TEST then.
* **Full screen is a window over the whole screen**, topmost while it is in
  front; the desktop's mode stays. `SetFullscreenState`, `ResizeTarget`,
  Alt+Enter and `MakeWindowAssociation` do what programs can see of it; the
  pictures go straight to the screen when they have its size (below).
* **ResizeBuffers** makes a new chain in the old one's place; the last picture
  stays until the first new one. While any buffer or view of one is held:
  INVALID_CALL, as Windows.
* **Windows inside windows** may have chains (piece 5): launchers and editors
  need them.
* **Colour** is sRGB: other colour spaces are "not supported", gamma ramps
  are drawn in by a last pass and only in full screen.

### Direct3D 11, and 10

* **Feature levels:** 11_0 when geometry and tessellation work, 11_1 with
  forced sample counts; lower ones when asked for (the first of the
  program's list that works). `CheckFeatureSupport` and `CheckFormatSupport`
  say what the layer has, from one table of formats in `common`: typeless
  formats are a texture of one format seen in its family.
* **The immediate context** records into a layer list and submits it at Flush,
  at Present, at a Map that must wait, after a thousand draws, or
  when the queue is idle. A second list for what must come before
  (uploads, clears of new textures) goes in front of it.
* **Binding.** Each graphics stage has 13 root words: where its views, its
  samplers and the storage views begin in the heaps, the address of its
  constant data, and the addresses of its first four constant buffers; the
  other ten are views. Five stages take 65 of the 80, the word that is always
  zero one more. Before a draw only what changed is written, into a ring of
  the heap, no further than the registers the shader names.
* **Constant buffers read 0 behind their end.** The translator keeps a shader
  inside the size it declares; where the bound buffer is smaller, or there is
  none, a padded copy or zeros take its place.
* **Map with DISCARD renames:** a dynamic buffer that the GPU may still read
  gets another piece of memory; if nothing used it since, the same pointer
  comes back (measured). Views and constant addresses follow by a serial in
  the buffer. NO_OVERWRITE writes where it is.
* **Hazards are silent and exact:** binding a resource as output takes it
  from every input slot of every stage; binding an output's resource as an
  input leaves the slot empty; compared part by part. An illegal
  `OMSetRenderTargets` changes nothing. `Get` shows all of this.
* **Barriers** come from `Tracker`: the last use of each part. Between two
  dispatches that store into the same view there is one.
* **Deferred contexts** write a command stream of their own with holds on
  what it names and copies of what was mapped; `ExecuteCommandList` plays it.
  THREADING therefore says "command lists: no", as WARP does. A list keeps the
  bytes its Maps gave: before anybody else writes into the buffer it moves
  away from them, or the list's next run would draw the change.
* **Queries** are parts that are added up, since a layer's query ends in its
  list. GetData with DONOTFLUSH never submits. Predication skips when the
  result *equals* the value given.
* **Counters of storage views belong to the view**, not to the buffer.
* **Depth and stencil in one texel** (D24S8: 4 bytes, D32S8: 8) exist only for
  Map and UpdateSubresource; the layer's two planes are joined there.
* **Generated mips, UAV clears, blocks copied as numbers** are small draws,
  dispatches and copies through a buffer; one set for all three runtimes
  (`common/src/blit.rs`).
* **Threads.** The device may be called from many threads. Each context is one
  lock around its state and its recorder; `ID3D11Multithread` gives programs
  a lock of their own over several calls (on by default in 10).
* **Direct3D 10 and 10.1** are other tables over the same objects.
  10's effects (`D3D10CreateEffectFromMemory`) are refused.

### Direct3D 12

It maps one to one, because the layer has its shape; what is left is
bookkeeping and forgiveness.

* **Lists.** Each command list is a layer list that holds nothing and is
  checked only for safety (`Hold::Nothing`, `Checks::Safe`). Bundles are
  recorded in our own stream and played into the list that calls them, with
  the state they inherit.
* **Mistakes have four answers**, measured, and each kind goes to its own:
  `Create*` returns an error at once; a wrong command comes out of `Close`,
  and the device lives; a wrong `Create*View` removes the device; a wrong or
  missing barrier does nothing. Programs live off the last: their barriers are
  translated from what our own books say, never refused.
* **Root signatures** use at most 64 words, root words as Direct3D counts
  them: a table one, an address two, constants one each. Of the 16
  left, one is always zero and ten are the addresses of the five
  stages' constant data. Versions 1.0 to 1.2 are read; their promises about
  what does not change are not used.
* **Static samplers** lie behind the program's own in every sampler heap: one
  table for the device, up to 2,048 different ones, reached through the word
  that is zero.
* **Descriptor heaps** are plain memory: 64 bytes a view, 16 a sampler (we say
  64 and 32: any size would do). A copy is a memcpy; games copy
  tens of thousands in a frame. CPU-only heaps are the program's own memory.
  Tier 3; a heap of a million views is 64 MB.
* **Memory.** Heaps are the layer's memory, committed resources come from the
  pool; what is released goes when the queues have passed the point they were
  at: programs do release too early when they end.
  `MakeResident` and `Evict` succeed and count, the budget is the kernel's limit.
* **Fences** are the kernel's. Direct3D 12 lets a value go down; ours only
  grow, so a fence that is signalled lower continues on a new one behind the
  scenes. After removal they read all ones.
* **Pipelines:** topology only by kind, the exact one is a command; sub-object
  streams; the library keeps names and digests.
* **ExecuteIndirect** with every argument but 11_1's incrementing constant.
* **Levels:** 11_0 and 11_1 first, shader model 6.6 as far as
  the translator goes, wave lanes 8, binding tier 3. **12_0 needs tiled
  resources and min/max filters** and is a piece of its own (25), on the
  software GPU. A program that asks for it before is told no.
* **Refused by the capabilities:** ray tracing, mesh shaders, sampler
  feedback, variable rates, work graphs, enhanced barriers, 16-bit
  arithmetic, tiled resources until 25, video. A game that asks finds "not
  supported", never a call that lies.
* **A game with its own `D3D12Core.dll`** (it exports `D3D12SDKVersion`) gets the
  system's: that DLL talks to a Windows driver. Any version number is
  accepted.

### Direct3D 9

* **What it is on the layer:** render, sampler and texture-stage states are a
  key; part of it goes into the pipeline, part into the shader (alpha test,
  fog, fixed functions, formats that need work after the filter), part into
  a block of device state that the shaders read as a second constant buffer
  (reference values, fog's numbers, the viewport, clip planes). Shaders with states in them
  are made when first drawn, by a worker if a frame can wait.
* **Constants:** a buffer for each stage in the ring, up to the highest
  register the shader reads, written when something changed.
* **Pixels lie half a pixel elsewhere**: middles at whole coordinates. **The
  translated vertex shader moves the position**, by numbers in the block of
  state; the runtime gives the viewport as it is and never moves it again.
* **Formats:** what a graphics card of today refuses is refused (R8G8B8, P8,
  D32); L8, A8L8, A2R10G10B10 are swizzles; a channel the format lacks reads 1.
  sRGB is by a second view.
* **Pools.** Managed is a copy in memory with the dirty rectangles, uploaded
  before a draw reads it; default, dynamic, system memory and scratch lock as
  measured (which flags fail where; buffers check nothing).
* **Lost devices.** Nothing is lost by itself: windowed programs never see it.
  A full-screen one that loses the front gets D3DERR_DEVICELOST from Present
  and TestCooperativeLevel until it is back, then DEVICENOTRESET, because
  programs are written for that. `Reset` fails while any default-pool
  resource, state block or query is held.
* **State blocks** record exactly the states Windows's do (103, 62 and 45 of
  them); SetRenderTarget(0) resets the viewport and scissor.
* **Point sprites** need no stage of their own: the vertex shader hands on
  the square's corner and 1 / its size, flat, in slot 12, and the pixel shader
  works out the coordinates. Only fill mode POINT uses a geometry shader that
  the runtime writes. **Copies** go only where they may; a stretched one is a draw.
* **Windows and full screen** through the same chains as DXGI, the older
  kinds; `FLIPEX` the newer. 9Ex: no lost device, no managed pool.
* **Left out:** texture-coordinate wrap (WRAP0 to 15), software vertex
  processing's extra 8,192 constants, `ProcessVertices`, N-patches,
  D3D9On12, video overlays.

### Geometry, tessellation and stream output

* **On the software GPU** they stand between shading the vertices and
  building primitives (`gpu/raster`). A chunk of primitives gathers its
  input, runs the shaders eight lanes at a time and hands corners on in the
  primitives' order, so that pictures do not depend on the number of threads.
* **Stream output keeps one order over all threads:** each round's chunks
  count first, one thread adds up, then all copy. Whole primitives only; what
  did not fit is counted.
* **The tessellator** is a crate without shaders, in fixed point: it must give
  WARP's points *and* WARP's order, since both show (`SV_PrimitiveID`,
  stream output, overlapping triangles). It is written from the functional
  specification and measured through WARP's stream output.
* **Xe-LP says no to all three**, and to the form's new words, as long as it has
  not run on a chip: `Info::geometry` and `tessellation` stay false,
  and DXGI then lists the software GPU as the one for games.

### The shader compiler

**It belongs in the phase.** One of the ten games imports Windows's own
`d3dcompiler_47.dll` and brings none, and debug overlays usually compile
their shaders when they start (known, not measured). Programs that bring
Microsoft's run that one: piece 6 gives it the eight functions.

* `opos-hlsl` reads HLSL up to shader model 5.1 without classes and
  interfaces: preprocessor, types and overloads, functions inline, loops
  unrolled where they must be. It gives the shader form, so the passes and
  the interpreter serve it as they are.
* **It writes DXBC**, not a private format: bytes stay valid on Windows, WARP
  runs them in our tests, reflection and stripping need no second way.
  Profiles 4_0 to 5_1 and 4_0_level_9_*. Not 2_0 and 3_0: programs of
  Direct3D 9 compile through `d3dx9_43`, which brings Microsoft's.
* Messages have fxc's form and numbers for the usual mistakes, with
  file, line and column: programs show them and some read them.
* `D3DReflect`, `D3DGetBlobPart`, `D3DStripShader`, `D3DPreprocess`,
  `D3DCreateBlob`, `D3DDisassemble` stand without the compiler.
* **Effects** (`fx_*`), linking and function graphs are refused.
* **`d3dx9_*`, `d3dx10_*`, `d3dx11_*` are not written.** They are not part of
  Windows; the program's own copy runs once the functions it imports exist (piece 6).

### Hostile bytes and calls

* A shader, a blob and a root signature are data from anywhere: every
  translator has limits (`front::limit`), a fuzz target, and gives an error.
* A call with a wild pointer ends the program that made it, as on Windows.
  It cannot reach further: the runtime has no rights the program lacks, the
  kernel trusts no number of it, and the software GPU's threads are its own.
* Views are bounded by the back end. Addresses in the root are not, in
  Direct3D either; a wrong one ends the program (software) or its device (a
  real GPU).
* The HLSL compiler limits nesting, expansion of macros, unrolling and the
  size of what it makes.

### Game Mode

Decided and built by piece 5; no other piece changes it.

* **A game** is the program whose window is in front, whose chain (or one in
  a window of its own inside) covers the whole screen, and that gave a picture
  in the last ten seconds. A smaller chain beside it does not replace it.
  Nothing is guessed from names. It stays one behind its own dialogs, the
  desktop's windows and Task Manager; one that left the front is itself held
  back. The switch is Windows's
  value (`HKCU\Software\Microsoft\GameBar\AutoGameModeEnabled`); a list in
  `HKCU\Software\OpOS\GameMode\Programs` says always or never for a program.
* **The processor.** The game gets no priority of its own, so pretending to
  be one gains nothing. Threads of *other* programs that use more than 5% of
  a processor run below it (25% for a program that plays sound), judged by the
  time in which they did not wait for one. Light threads, sound, the
  compositor, the shell and Task Manager run above. What the shell started in
  the last ten seconds is level with the busiest program until it has used a
  second. Nothing is paused or frozen, and nobody starves: who is
  held back for 0.1 s gets a turn, all together at most a tenth of the
  processors' time.
* **The GPU.** The game's jobs come first, then those of higher classes and
  levels, and processes of equal standing take turns; one that waits too long
  gets a turn; the compositor's own queue is never held.
* **Pictures straight to the screen.** When the topmost thing on the screen is
  one opaque picture of exactly its size, the screen reads it, Game Mode or
  not: no copy, no composing. Anything above it (the launcher, a
  notification, the volume) composes that same frame again.
* **Chains in windows inside windows.** The kernel tells the compositor what is
  seen of each (`PLACES`), with the windows locked for one chain at a time. A
  window that more than 256 others cut, or that falls into more than 256
  pieces, is not told of and shows what GDI drew.
* **`gamemode.dll`** (0x7FFC_F000_0000) says whether the program is in Game
  Mode; no processor is set aside for it.

### Phase 9's interfaces

Piece 7 puts these definitions into the tree as they stand, refusing
honestly. They were compiled against the crates of Phase 8; a change goes
through the coordinator.

```
opos-gputypes ─► opos-shader ─► opos-dxbc, opos-dxil, opos-sm3 (over opos-dxcontainer)
opos-gputypes ─► opos-tess ─► opos-raster
opos-com ─► opos-d3d-abi ─► opos-d3d-common ◄─ opos-gpu, the three translators
opos-d3d-common ─► opos-d3d-dxgi ─► opos-d3d-d3d11, opos-d3d-d3d12, opos-d3d-d3d9
opos-dxcontainer ─► opos-hlsl ─► opos-d3d-compiler
all of opos-d3d-* ─► opd3d.dll ◄─ (forwards) d3d9, d3d10, d3d10_1, d3d10core, d3d11, d3d12, dxgi, d3dcompiler_47
```

#### What the layer gains (`gpu/types`; piece 7, made to work by 9 to 11)

```rust
/// Patches: 1 to 32 points each.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Topology { Points, Lines, LineStrip, Triangles, TriangleStrip, TriangleFan, LinesAdjacent, LineStripAdjacent, TrianglesAdjacent, TriangleStripAdjacent, Patches(u8) }

/// `GraphicsDesc::middle: Option<Middle>`: what lies between the vertices
/// and the rasterizer.
#[derive(Clone, Default)]
pub struct Middle {
    pub hull: Option<[Arc<Shader>; 2]>, // once a point (Shape::Hull), once a patch (Shape::Patch)
    pub domain: Option<Arc<Shader>>,
    pub geometry: Option<Arc<Shader>>,
    pub out: Option<StreamOut>, // of the last of these stages, or of the vertices
}
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct StreamOut {
    pub entries: Vec<OutEntry>, // at most 128
    pub strides: [u32; 4], // bytes; 0: no such buffer
    pub drawn: Option<u8>, // the stream that is rasterized; None: none is
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct OutEntry { pub stream: u8, pub from: Option<u32>, pub first: u8, pub count: u8, pub buffer: u8 } // from: a slot; None: `count` words stay as they are

#[derive(Clone)]
pub struct Output { pub buffer: Buffer, pub filled: Buffer } // filled: a u64, the bytes written so far; draws read it and add to it
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ClearValue { Float([f32; 4]), Bits([u32; 4]) } // Bits: the low bits of each channel, unconverted
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResolveHow { Average, Min, Max, First }

/// What `Command` gains.
#[derive(Clone)]
pub enum Command {
    /// In place of the pipeline's, of the same kind (points, lines,
    /// triangles, patches of the same size), until the next Pipeline.
    Topology(Topology),
    Outputs([Option<Output>; 4]),
    /// As many vertices as `filled` bytes hold at `stride`.
    DrawFilled { filled: Buffer, stride: u32 },
    ClearStorage { view: ViewDesc, value: ClearValue, areas: Vec<[i32; 4]> },
    ResolveArea { from: Part, area: Area, to: Part, at: [u32; 2], format: Format, how: ResolveHow },
}
/// `QueryKind` gains `Output(stream)`: two u64, primitives written and needed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueryKind { Samples, AnySample, Time, Statistics, Output(u8) }

/// A shader as a back end compiled it, with no state in it.
pub trait Code: Send + Sync { fn any(&self) -> &dyn core::any::Any; }
/// The codes of a description's shaders, in its order.
pub struct Codes<'a> {
    pub vertex: &'a Arc<dyn Code>,
    pub hull: Option<[&'a Arc<dyn Code>; 2]>,
    pub domain: Option<&'a Arc<dyn Code>>,
    pub geometry: Option<&'a Arc<dyn Code>>,
    pub pixel: Option<&'a Arc<dyn Code>>,
}
/// What `Backend` gains, in place of `graphics` and `compute`.
pub trait Backend: Send + Sync {
    /// The slow part. Any thread.
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error>;
    /// Microseconds, where the codes need nothing of the state.
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error>;
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error>;
}
```

#### What a running shader gains (`gpu/shader/src/run.rs`; piece 7, made to work by 8, 10, 11)

```rust
/// New fields of `Call`, behind the others.
#[repr(C)]
pub struct CallMore {
    pub vertices: *const Lanes, // Op::InputOf: (vertex * inputs.len() + slot) * 4 + component
    pub points: *const Lanes, // Op::PointOf: the same over Shape's `points`
    pub primitive: *const c_void, // whoever runs it: for `emit` and `at`
    pub stop: *const AtomicU32, // not 0: every loop ends at its next turn
}
/// New functions of `Help`.
#[repr(C)]
pub struct HelpMore {
    /// The outputs as they are become a vertex of `stream`, or its strip ends.
    pub emit: unsafe extern "C" fn(call: *const Call, stream: u32, cut: u32, live: u32),
    /// Op::InputAt; how: 0 centroid, 1 sample `x`, 2 offset `x`, `y`, 3 vertex `x`.
    pub at: unsafe extern "C" fn(call: *const Call, slot: u32, component: u32, how: u32, x: *const Lanes, y: *const Lanes, live: u32, out: *mut Lanes),
    /// Op::Samples; view null: the targets'.
    pub samples: unsafe extern "C" fn(call: *const Call, view: *const Lanes, live: u32, out: *mut Lanes),
}
```

#### The tessellator (`gpu/tess`, `opos-tess`; piece 11)

```rust
/// A patch cut up: points in the domain, and the primitives between them.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Cut { pub points: Vec<[f32; 2]>, pub indices: Vec<u32> } // indices: 1, 2 or 3 a primitive
/// Factors as the hull shader gave them. The same points in the same order
/// as WARP. An *edge* of 0 or less, or no number, gives nothing; the inside of a
/// quad may be negative. Nobody holds factors to `maxtessfactor`. `into` keeps its memory.
pub fn cut(domain: Domain, tess: &Tess, edges: [f32; 4], inside: [f32; 2], into: &mut Cut);
```

#### What the layer's library gains (`gpu/layer`; piece 9)

```rust
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Checks {
    /// Every rule: the first mistake comes out of `finish`.
    Full,
    /// Only what keeps reads and writes inside memory. A command that breaks
    /// that is left out, the rest is drawn; barriers are never refused.
    Safe,
}
/// `Device` gains:
impl Device {
    /// Compiles ahead, on any thread. The same Arc is compiled once, by
    /// this or by the first pipeline that names it.
    pub fn prepare(&self, shader: &Arc<Shader>) -> Result<(), Error>;
    pub fn list_with(&self, queue: u32, hold: Hold, checks: Checks) -> List;
    /// A heap whose entries the layer does not know: only `Hold::Nothing`
    /// lists use it. Written with `pack_*`, copied with memcpy.
    pub fn plain_heap(&self, purpose: Purpose, bytes: u64) -> Result<Arc<Memory>, Error>;
    pub fn pack_view(&self, desc: &ViewDesc) -> Result<[u8; VIEW_BYTES], Error>;
    pub fn pack_sampler(&self, desc: &SamplerDesc) -> Result<[u8; SAMPLER_BYTES], Error>;
}
/// Memory in pieces of 64 KiB out of blocks, so that ten thousand textures
/// need a few hundred handles. A piece goes back when its last Arc does.
#[derive(Clone)] pub struct Pool { inner: Arc<Inner> }
impl Pool {
    pub fn new(device: &Device, block: u64) -> Pool;
    pub fn buffer(&self, size: u64) -> Result<Buffer, Error>;
    pub fn texture(&self, desc: &TextureDesc) -> Result<Texture, Error>;
    /// Gives empty blocks back. (used, taken from the system)
    pub fn trim(&self) -> (u64, u64);
}
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Shown { pub serial: u64, pub frame: u64, pub time: u64 } // the last picture that came to the screen; QPC
/// `Chain` gains:
impl Chain {
    /// Presents that do not wait: at most 4.
    pub fn room(&self) -> u32;
    pub fn shown(&self) -> Result<Shown, Error>;
    /// The fence that counts pictures that left the screen.
    pub fn released(&self) -> &Fence;
    pub fn present_part(&mut self, buffer: u32, ready: (&Fence, u64), interval: u32, damage: &[[i32; 4]]) -> Result<(), Error>;
}
```

#### COM tables (`win/d3d/abi`, `opos-d3d-abi`; piece 7)

`interface!` makes a module for each interface. Written and tried before
the plan: Microsoft's own `d3d11.h` called an object made with it.

```rust
/// What a method nobody wrote gives back: E_NOTIMPL, 0, null or nothing.
pub trait Stub { const VALUE: Self; }
/// One line in the debug output, once for each name.
pub fn stub(name: &'static str);
pub struct Slot { pub name: &'static str, pub slot: usize } // compared with the SDK's headers
/// An object that programs hold. `refs` is what they see; `holds` is what
/// keeps it alive besides: a context it is bound to, a view of it.
#[repr(C)]
pub struct Counts { pub refs: AtomicU32, pub holds: AtomicU32 }
pub trait Object: Sized + 'static {
    fn counts(&self) -> &Counts;
    fn query(&self, iid: &Guid) -> Option<*mut c_void>;
    /// The program's count reached 0, or left it again.
    fn released(&self) {}
    fn taken(&self) {}
}
/// A hold on an object; `Clone` and `Drop` count.
pub struct Held<T: Object>(NonNull<T>);
//  interface! { ID3D11Buffer: ID3D11Resource = guid("48570b85-d1ee-4fcd-a250-eb350722b037"); {
//      fn GetDesc(out: *mut D3D11_BUFFER_DESC);
//  } }
//  gives ID3D11Buffer::{Table, Methods, IIDS, SLOTS, Of<T>::TABLE}
```

#### What the runtimes share (`win/d3d/common`, `opos-d3d-common`; piece 12)

```rust
/// The process's one opening of an adapter, made by the first device.
pub struct Gpu {
    pub device: Device,
    pub pool: Pool,
    pub direct: Queue,
    pub shaders: Shaders,
    pub pipelines: Pipelines,
    pub workers: Workers,
}
pub fn gpu(adapter: u32) -> Result<Arc<Gpu>, Error>;

/// A shader the program gave, and what was made of it.
pub struct Source { pub digest: [u8; 16], pub program: Program }
pub enum Program { Dxbc(opos_dxbc::Program), Dxil(opos_dxil::Program), Sm3(opos_sm3::Program) }
/// Translated, optimized, its constants in a buffer. Compiled by a worker.
pub struct Ready { pub shader: Arc<Shader>, pub patch: Option<Arc<Shader>>, pub data: Option<Buffer> }
pub struct Shaders { list: () }
impl Shaders {
    /// Equal bytes give the same Arc.
    pub fn source(&self, kind: Class, bytes: &[u8]) -> Result<Arc<Source>, Refused>;
    /// `key`: `Places` and, for Direct3D 9, the states in the shader. Begins the
    /// work on a worker unless it is there.
    pub fn begin(&self, source: &Arc<Source>, key: &Key) -> Arc<Pending>;
}
pub enum Class { Dxbc, Dxil, Sm3 }
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key { pub bindings: Arc<[Binding]>, pub zero: Option<u32>, pub data: Option<u32>, pub state: Arc<[u32]> }
pub struct Pending { state: () }
impl Pending { pub fn wait(&self) -> Result<Arc<Ready>, Refused>; }

/// For Direct3D 10 to 12. Drops outputs nobody reads, gives 0 for what is missing, packs the
/// rest into the rasterizer's 32 slots. `primitive`: where a geometry shader
/// writes SV_PrimitiveID (slot * 4 + component), which `to` then reads, flat.
pub fn link(from: &Shader, to: &Shader, primitive: Option<u32>) -> (Shader, Shader);

/// Everything that chooses a pipeline, equal bit for bit.
pub struct Pipelines { list: () }
impl Pipelines { pub fn get(&self, device: &Device, desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error>; }

/// Threads for translating and compiling, below the program's own.
pub struct Workers { list: () }
impl Workers { pub fn run(&self, work: Box<dyn FnOnce() + Send>); }

/// Memory written once and read by the GPU soon after.
pub struct Ring { blocks: () }
pub struct Slice { pub cpu: *mut u8, pub buffer: Buffer }
impl Ring {
    pub fn new(pool: &Pool, block: u64) -> Ring;
    pub fn take(&mut self, size: u64, align: u64) -> Result<Slice, Error>;
    /// What was taken since the last call is free once `done` is reached.
    pub fn close(&mut self, done: u64);
    pub fn reached(&mut self, value: u64);
}

/// Writes the barriers of a context that has none (Direct3D 9 to 11).
pub struct Tracker { list: () }
impl Tracker {
    pub fn texture(&mut self, list: &mut List, texture: &Texture, mips: [u32; 2], layers: [u32; 2], to: Use);
    pub fn buffer(&mut self, list: &mut List, buffer: &Buffer, to: Use);
    /// Between two uses as storage; a program may ask for none.
    pub fn storage(&mut self, list: &mut List);
    pub fn submitted(&mut self);
}
```

#### Between DXGI and a device (`win/d3d/dxgi`, `opos-d3d-dxgi`; piece 13)

```rust
/// What a swap chain asks of the device (or queue) it was made with.
pub trait Draws: Send + Sync {
    fn gpu(&self) -> &Arc<Gpu>;
    /// Makes the program's objects of the back buffers: all of them with
    /// Direct3D 12, else one whose picture changes behind it.
    fn buffers(&self, textures: &[Texture], desc: &ChainDesc) -> Result<Vec<Box<dyn BackBuffer>>, i32>;
    /// Submits what was drawn so far, then `last` (a copy into the chain's
    /// picture, say). Returns the point after it.
    fn finish(&self, last: &mut dyn FnMut(&mut List)) -> Result<(Fence, u64), i32>;
    fn removed(&self) -> i32; // S_OK, or DXGI's reason
}
pub trait BackBuffer: Send + Sync {
    fn query(&self, iid: &Guid) -> Option<*mut c_void>;
    /// Nobody but the chain holds it or a view of it.
    fn free(&self) -> bool;
    /// From now on it is this picture (Direct3D 11's buffer 0).
    fn show(&self, texture: &Texture);
    /// Takes it out of the output merger, as a flip does.
    fn unbind(&self);
}
/// `number`: the program's name of `format`; DXGI's 89 is made in 24.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ChainDesc { pub width: u32, pub height: u32, pub format: Format, pub number: u32, pub buffers: u32, pub samples: u32, pub usage: u32, pub flags: u32, pub model: Model }
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Model { Discard, Sequential, FlipSequential, FlipDiscard }
/// Direct3D 9's chains, and DXGI's.
pub fn chain(draws: Arc<dyn Draws>, window: usize, desc: &ChainDesc) -> Result<Box<dyn Presents>, i32>;
pub trait Presents: Send {
    fn present(&mut self, interval: u32, flags: u32, damage: &[[i32; 4]]) -> i32;
    fn resize(&mut self, desc: &ChainDesc) -> i32;
    fn shown(&self) -> Result<Shown, i32>;
}
```

#### The HLSL compiler (`win/d3d/hlsl`, `opos-hlsl`; pieces 21 and 22)

```rust
pub struct Input<'a> {
    pub source: &'a [u8],
    pub name: &'a str,
    pub defines: &'a [(&'a str, &'a str)],
    pub include: Option<&'a mut Include<'a>>,
    pub entry: &'a str,
    pub profile: &'a str,
    pub flags: u32, // D3DCOMPILE_*
}
/// Gives a file: its name, whether it stands in "..." rather than <...>, and
/// how many files the `#include` is in, 0 in the source.
pub type Include<'a> = dyn FnMut(&str, bool, usize) -> Option<Vec<u8>> + 'a;
pub struct Output { pub container: Option<Vec<u8>>, pub messages: String } // messages: as fxc writes them
/// Checked, with every name resolved, every call inline: the front (21)
/// makes it, the writer of DXBC (22) reads it.
#[derive(Clone, PartialEq, Debug)]
pub struct Unit {
    pub shader: Shader, // bound as `Unit::bindings` says
    pub patch: Option<Shader>, // a hull shader's second part, once a patch
    pub data: Vec<u32>, // constants it indexes, by rows of four: at `Place::Root(DATA)`
    pub facts: Facts,
    pub names: Vec<Bound>, // of `facts.resources`, one for each
    pub constants: Vec<ConstantBuffer>,
}
/// What reflection says of a resource beyond `Facts`.
#[derive(Clone, PartialEq, Debug)]
pub struct Bound { pub name: String, pub kind: u32, pub flags: u32, pub samples: u32 } // kind: D3D_SHADER_INPUT_TYPE; flags: D3D_SHADER_INPUT_FLAGS
#[derive(Clone, PartialEq, Debug)]
pub struct ConstantBuffer { pub name: String, pub kind: u32, pub register: u32, pub space: u32, pub bytes: u32, pub variables: Vec<Variable> } // kind: D3D_CBUFFER_TYPE; 3: a structured buffer's element
#[derive(Clone, PartialEq, Debug)]
pub struct Variable { pub name: String, pub offset: u32, pub bytes: u32, pub kind: VariableKind, pub default: Vec<u8>, pub used: bool }
#[derive(Clone, PartialEq, Debug)]
pub struct VariableKind { pub name: String, pub class: u32, pub number: u32, pub rows: u32, pub columns: u32, pub elements: u32, pub members: Vec<(String, u32, VariableKind)> } // D3D_SHADER_VARIABLE_CLASS and _TYPE; members: offset

/// The root word whose address leads to `Unit::data`.
pub const DATA: u32 = 78;

impl Unit {
    /// Where its shaders look for registers: register r of a class in the
    /// n-th space is entry `root[class + 4 * n] + r` of the heap, constant
    /// buffers as raw views.
    pub fn bindings(&self) -> Vec<Binding>;
}

/// The class of a root word of [`Unit::bindings`], and which space.
pub fn table(word: u32) -> (Class, u32);
pub fn preprocess(input: &mut Input) -> Result<(Vec<u8>, String), String>;
pub fn read(input: &mut Input) -> Result<(Unit, String), String>;
pub fn write(unit: &Unit) -> Result<Vec<u8>, String>;
pub fn compile(input: &mut Input) -> Output;
```

### What tests it (Phase 9)

| Where | What |
| --- | --- |
| `cargo test` | translators against WARP's results of the same bytecode; tessellator, geometry and stream output against tables from WARP; the compiler's DXBC run on WARP; every runtime over the `null` back end; slots against the table of the SDK |
| `cargo xtask d3d` | every program of `win/tests/d3d` three times: on Windows with Microsoft's DLLs (WARP; the reference device for 9), on Windows with ours beside it, and, as the step `d3d`, in OpOS |
| step `d3d` | a share of them in QEMU (all with `OPOS_D3D=all`): pictures of at most 256x256, few draws |
| `cargo xtask d3d-check` | slots, IIDs, structures against the SDK's headers, where the host has them |
| `gpu/tests/games` | complete programs of our own, one for each API |

* **A program prints and draws.** `win/tests/d3d/helpers/judge.h` makes the
  device (never the PC's card: anything but WARP or the reference device ends
  the program), prints results, and saves pictures with a name. Lines must
  be equal; a picture within one step of 255 in each channel unless its
  program says more, and why, as scenes do.
* **References are made on the host** and kept in `build`, as for the C
  programs; the shaders are compiled there by the SDK's `fxc` and `dxc`.
  Nothing of Microsoft's is committed.
* **The three runs share the work:** the second finds nearly every fault in
  seconds, the third shows that it is true in OpOS too: windows, threads,
  the loader, chains.
* **Checks that wait** stay in `xtask/src/gpu/waits.rs`. Phase 9's pieces count
  from 101 there: piece 8 is `waits: 108`.

**Promises that are easy to forget**, and who tests them:

| Promise | Piece |
| --- | --- |
| A mod's `dxgi.dll` beside the game that loads the system's | 6, 13 |
| Two devices in a process share one crew, one cache | 12 |
| A bound texture lives on after the last Release, and Get gives it back | 14, 16 |
| Present unbinds a flip chain's buffer, and only that | 13, 15 |
| ResizeBuffers with a view still held | 13 |
| WRITE_DISCARD while eight draws still read | 15 |
| A barrier that is missing or wrong in Direct3D 12 draws anyway | 19 |
| Fences that go down; a wait before the signal | 18 |
| An endless shader ends that device, not the desktop | 8, 9 |
| A wave operation inside a loop that lanes leave one by one | 8 |
| Threads that record while another creates and a third presents | 15, 19 |
| Alt+Tab out of a full-screen Direct3D 9 program and back | 17, 26 |

### What is measured (Phase 9)

OPOS-METRIC lines without a pass mark: `d3d11_draws` and `d3d12_draws` (draws a
second through the runtime over `null`), `d3d_shaders` (time a shader, from
bytes to code), `d3d_map` (renamings a second), `soft_draws`, `soft_fill` and
`soft_triangles` before and after piece 24, `tess_cut`, `hlsl_compile`,
`d3d_latency` (from Present to the screen), pictures a second of the
programs in `gpu/tests/games`, natively and in OpOS.

### Out of scope of Phase 9, and where it goes

| Left out | Why, and where |
| --- | --- |
| Geometry, tessellation and wave operations on Xe-LP | the driver has not run on a chip; after the first light on a real PC |
| Ray tracing, mesh shaders, sampler feedback, variable rates, work graphs, enhanced barriers | games ask first and do without; after Phase 9, with hardware |
| `ddraw`, Direct3D 8 and older | nobody measured imports them from x64 programs |
| 32-bit programs | OpOS runs none; no game measured is 32-bit only |
| Direct2D, DirectWrite, DirectComposition, D3D11On12, OpenGL, Vulkan | `opengl32` loads and says no (piece 6); no phase yet |
| Video decoding, protected content, HDR | no phase yet |
| Anti-cheat drivers | Phase 10, as far as a driver model can |
| Several GPUs, sharing with another process | shared handles are refused; no game measured needs them |
| A setting for modes on real hardware | with Phase 8's leftovers |

## Testing

`cargo xtask test` keeps the PC busy instead of waiting: the host tests
are built with one command and run side by side; then the steps in QEMU
marked "side by side" below run at the same time, each as a process of its
own (`xtask step NAME`, `xtask/src/par.rs`) whose output is printed when it
ends (and kept in `build/steps`); then the rest run alone. A step that
fails does not stop the others beside it. Speed figures (`OPOS-METRIC`)
taken that way are not comparable: `cargo xtask test --one-by-one` runs
every step by itself, for figures. Only one full run works at a time on a
PC: those of other worktrees wait for it (a lock in `build/shared` of the
main checkout, freed by the system when the run ends, however it ends).
Runs of a few programs (`OPOS_CTEST_ONLY`) do not wait; only the programs
that need Windows's desktop take turns, by a lock of their own.

The tests' disks are opened with QEMU's `cache=unsafe`: a flush in the
guest does not wait for the host's disk. What the guest wrote is in the
host's cache either way, so the power cut (killing QEMU) loses exactly
what it did before.

It first runs the host tests:
- the image writers' tests, and those of the PNG reader and writer the GUI
  tests use (round trips, every kind of deflate block, damaged files);
- the storage crate's tests. They include a model-based random test of
  OpFS, and a crash simulator: a disk that keeps any random subset of the
  writes since the last flush. OpOS has to recover from it at hundreds of
  crash points per run.
- the registry hive tests (`opos-hive`): round trips of every kind of
  cell, random edit sequences against a plain model, damaged files (which
  must give errors without allocating more than the file holds), and hives
  exchanged with Windows through `RegLoadAppKey` (a private hive file in a
  temp folder; HKCU and HKLM are not touched).
- the compositing library's tests (`opos-gfx`): every pixel operation
  of the scalar code against a plain reference, the SSE2 code against the
  scalar code bit for bit, regions against a pixel model, the coverage of
  rounded corners, and random scene edits for which damage-limited
  composition must equal a full redraw and a reference renderer.
- the font tests (`opos-font`, `opos-fontgen`): the rasterizer's coverage
  of each pixel against exact areas computed another way (polygons
  clipped to the pixel) for random polygons, holes, overlapping and
  self-crossing contours and curves; the committed fonts must be the
  generator's output byte for byte, and the reader must read them.
- the image decoders' tests (`opos-image`): BMP, PNG and inflate against
  known pixels and data, files Windows encoded from known pixels (exact
  for BMP and PNG), JPEG within a stated tolerance of Windows's own
  decoding, and truncated and mutated files (errors, no panic, no
  allocation beyond the limits).

`cargo test --release -p opos-rtl` (not part of `cargo xtask test`) runs
the Windows layer's algorithm tests on the host, many of them differential
against the real Windows DLLs: printf, scanf (every option set of both
runtimes), strtod/strtof, the math library, qsort/bsearch, argv
splitting, code pages, sort keys (`LCMapStringEx`/`CompareStringEx`),
`setlocale` names, `localeconv` and character tables, resource
directories and version information, the NTSTATUS-to-Win32 table, path
rules, the heap allocator (model and stress tests) and the x64 unwinder.

Then it runs QEMU sessions on the release ISO (1, 4 and 5 and the two runs
of the network step side by side; then 2 and 3; then 6):

1. **Self-tests**, with a blank disk on each controller type (SATA, NVMe,
   virtio). `-fw_cfg name=opt/opos/cmdline,string=opos.test ...` makes the
   kernel run `tests.rs` in a thread. It prints `[TEST] name ... ok` and
   `OPOS-METRIC` lines over serial, then writes the verdict to QEMU's
   `isa-debug-exit` port (exit code 33 means success). QEMU also has a QMP
   socket here, and an xHCI controller with a USB keyboard and mouse, a
   hub with a tablet behind it, a SuperSpeed UAS adapter and a USB disk
   (`usb-storage` on a blank image, the fourth disk; `opos.usb`): the
   input tests ask for keys, moves, clicks, wheel turns and absolute
   positions with `OPOS-INJECT` lines, which the harness injects into the
   PS/2 or the USB devices, and the USB tests have devices (the disk among
   them) unplugged and plugged back the same way.
2. **Normal boot.** Measures the time from QEMU launch to `OPOS-READY`.
3. **Interactive shell.** The harness types commands on the serial port and
   presses keys on the emulated PS/2 keyboard through the QEMU monitor. It
   measures idle CPU time inside the guest and QEMU's host CPU use, and checks
   that `reboot` resets the machine. It also runs `w32conin.exe`
   (win/samples) and types at it: a 40,000-character console write, a line
   read with echo, a raw-mode read, ReadFile, Ctrl+C to a handler on a new
   thread, and Ctrl+C with no handler.
4. **Desktop** (`xtask/src/gui.rs`, also alone with `cargo xtask
   guitest`). QEMU runs with a QMP socket; the shell starts `opcomp test`,
   which owns the display and shows its test scenes one at a time. For
   each, the harness takes a screenshot with QMP's `screendump` and
   compares it exactly with the reference image in `desktop/tests/golden/`
   (on a mismatch the actual and a difference image go to `build/gui/`;
   `OPOS_GUI_BLESS=1` writes the reference images instead, to be looked at
   before they are committed). The `damage` scene, reached by ten
   damage-limited updates, must equal the same state drawn whole
   (`damage-full`) pixel for pixel; one screenshot is also taken as QEMU's
   own PNG, which the harness's reader must read as the same pixels; after
   the compositor exits, the console must have the screen again. The
   `animation` scene paces 120 frames on the frame clock and reports
   `OPOS-METRIC gui_animation` (frames per second, skipped frames, tick
   lateness, compose and present times, damaged pixels per frame) and
   `gui_full_frame` (one whole frame composed and presented). The cursor
   scenes are driven by input the compositor asks for and the harness
   injects (moves, a press on a button that lights up, the hot spot held
   on the screen at the corner and the edge; the moves to `cursor-moved`
   and `cursor-edge` go through the USB mouse on the xHCI controller, the
   rest through the PS/2 devices); the harness keeps its own
   model of where the hot spot must be, checks the compositor's report
   against it and finds the cursor in each screenshot. Then 30 injected
   moves give `gui_input_latency` (from the interrupt that took each move
   to the end of the present that shows it).
5. **Install, boot from disk, power cut.** The shell installs OpOS onto a
   blank NVMe disk. QEMU then boots that disk alone and runs a program from
   `C:`. While the shell's `stress` command writes files, the harness kills
   QEMU: a power cut. The host mounts a copy of the image with the same
   OpFS code (replaying the journal), checks it and verifies the written
   files. OpOS then boots again and checks the same with `verify`. A
   registry value flushed before the power cut must survive it, and one
   never flushed must survive a `reboot`.
6. **Windows C programs** (`win/tests/c`, also alone with `cargo xtask
   ctest`). Each program is compiled with every toolchain found on the host:
   MSVC `/MT` and `/MD` (Visual Studio 2022 Build Tools; C++ programs also
   `/MD /d2FH4-`, the older exception tables) and MinGW-w64 with the MSVCRT
   and UCRT runtimes (WinLibs; C++ programs with `g++ -static`). A program
   may carry an `.rc` file (compiled with rc.exe or windres). Each build runs on the Windows
   host to record its stdout, stderr and exit code; then the binaries go on
   an OpFS test disk, OpOS boots with it, the shell starts the runner
   (`win/runner`, which uses `CreateProcessW` with inherited file handles,
   the same way on both systems), and the host reads the disk back and
   compares byte for byte. The programs print nothing that depends on the
   machine (no paths, times or ids); `tests.txt` gives their command-line
   arguments; a program's standard input is `<program>.in` (a file) or
   `<program>.pipe` (written into a pipe by the runner) when there is one,
   else NUL. Helper DLLs and programs for the loader tests
   (`win/tests/c/helpers`: `x.dll.c`, `x.exe.c`, `x.def` for an import
   library; `// link:` and `// ship-as:` lines) are built once with MSVC;
   without MSVC they are skipped on both sides. `registry.c` writes only
   `HKCU\Software\OpOS-RegTest` on the host, deleted at the start and the
   end of each run. In these programs, never call a function and
   `GetLastError()` in the arguments of one `printf`: the order is
   unspecified, and MSVC evaluates right to left.

   To keep this step short:
   - The programs are compiled side by side and dealt out to four machines
     running OpOS at once (`OPOS_CTEST_MACHINES`). A program's builds stay
     on one machine, and the same programs always meet there.
   - What Windows did is kept between runs, for all worktrees
     (`xtask/src/winresults.rs`, `build/shared/windows`), with the built
     program. The key is a digest of everything the outcome depends on: the
     program's sources and headers, its input and arguments, the programs
     it starts, the helpers, the harness's services and runner, the
     compiler's version and Windows's. An outcome is kept only once OpOS
     has matched it, so a run that a busy PC disturbed is never kept.
     `OPOS_CTEST_FRESH=1` builds and runs everything again.
   - On Windows the programs with windows or console calls run one after
     another, as they share the desktop; the others run beside them in
     three lanes, on a console of their own.
   - A build that differs is run on Windows again, alone, after everything
     else has ended (twice at most while Windows cannot be compared; if it
     never can, the difference stands), and the summary names those that
     matched only then. OpOS's own run is never repeated: it has to print what
     Windows does.

`cargo xtask ktest` runs only the kernel self-tests, for quick iteration.
