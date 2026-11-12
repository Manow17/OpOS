# OpOS architecture (Phase 0)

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
       5. OPOS-READY, then self-tests (if `opos.test`) or idle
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
| `0xFFFF_F000_0000_0000` | scratch area for self-tests |
| `0xFFFF_FFFF_8000_0000` | kernel image: text R-X, rodata R--, data/bss RW- |

All 256 kernel-half PDPTs are created at boot. Later address spaces can share
the kernel half by copying PML4 entries 256-511, and kernel mappings never
need to be synchronised between address spaces.

PAT entry 7 is reprogrammed to write-combining. The framebuffer is mapped WC
and device registers UC. The direct map only covers RAM, so device memory is
never also mapped write-back.

## Interrupts

Every vector has a 16-byte stub generated with `.rept`. The stub pushes a
dummy error code where the CPU does not push one, then the vector number, and
jumps to a common routine that saves all registers and calls
`opos_interrupt_dispatch`. Double fault, NMI and machine check run on their
own IST stacks. Page faults and general-protection faults raised by the probe
routines (`probe.rs`) are turned into error returns. Later phases will use
the same mechanism to copy data to and from user memory safely.

## Testing

`cargo xtask test` boots the release ISO in QEMU with
`-fw_cfg name=opt/opos/cmdline,string=opos.test ...`. The kernel reads its
command line through fw_cfg (only when ACPI or CPUID shows it runs under a
hypervisor), runs `tests.rs`, prints `[TEST] name ... ok` lines over serial,
and writes the verdict to QEMU's `isa-debug-exit` port. QEMU then exits with
code 33 for success. The harness also boots normally and times how long it
takes to reach `OPOS-READY`.
