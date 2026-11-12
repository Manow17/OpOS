# OpOS architecture (Phase 1)

## Boot flow

```
UEFI firmware
  └─ \EFI\BOOT\BOOTX64.EFI  (boot/)
       1. pick a GOP framebuffer mode
       2. read \OPOS\KERNEL.ELF, validate it, copy its segments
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
| `0x0000_0000_0000_0000`–`0x0000_7FFF_FFFF_FFFF` | user space (empty until Phase 2) |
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
