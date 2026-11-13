# OpOS architecture (Phase 2)

## Boot flow

```
UEFI firmware
  └─ \EFI\BOOT\BOOTX64.EFI  (boot/)
       1. pick a GOP framebuffer mode
       2. read \OPOS\KERNEL.ELF, validate it, copy its segments; load \OPOS\INITRD.IMG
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
       8. serial + PS/2 input, OPOS-READY, then the shell (or the self-tests)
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

## Testing

`cargo xtask test` runs three QEMU sessions on the release ISO:

1. **Self-tests.** `-fw_cfg name=opt/opos/cmdline,string=opos.test ...` makes
   the kernel run `tests.rs` in a thread. It prints `[TEST] name ... ok` and
   `OPOS-METRIC` lines over serial, then writes the verdict to QEMU's
   `isa-debug-exit` port (exit code 33 means success).
2. **Normal boot.** Measures the time from QEMU launch to `OPOS-READY`.
3. **Interactive shell.** The harness types commands on the serial port and
   presses keys on the emulated PS/2 keyboard through the QEMU monitor. It
   measures idle CPU time inside the guest and QEMU's host CPU use, and checks
   that `reboot` resets the machine.
