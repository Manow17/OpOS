# OpOS

OpOS is a from-scratch, performance-first x86-64 operating system. The goal
is to run Windows software and games, with its own desktop and its own web
browser. Every line that ships in the OS image is written for this project:
no Linux, BSD or other kernel code, and no third-party crates.

> **Current state: Phase 3 (storage) is complete.** OpOS boots from its own
> UEFI loader into a 64-bit SMP kernel with a preemptive, tickless scheduler.
> It runs isolated user processes: real PE32+ executables that make NT-style
> system calls. It has drivers for SATA (AHCI), NVMe and virtio disks, its
> own journaling file system (OpFS), FAT for EFI partitions, NT-style file
> system calls, and it installs itself to a disk and boots from it. It
> passes its automated tests in QEMU. It has no desktop, DLL loading or
> Windows API yet (the Windows layer starts in Phase 4).
> [STATUS.md](STATUS.md) lists exactly what works, what is partial and what
> is missing. [docs/ROADMAP.md](docs/ROADMAP.md) shows the order of the
> remaining phases.

![User programs started from the OpOS shell](docs/screenshots/phase2-user-mode.png)

## Quick start (Windows)

Prerequisites:

* [Rust](https://rustup.rs) 1.99 or newer (stable). The two cross targets
  are installed automatically from `rust-toolchain.toml`.
* [QEMU](https://www.qemu.org/download/#windows) for the tests and `run`. The
  Windows installer includes the UEFI firmware OpOS needs (edk2/OVMF).
* The `x86_64-pc-windows-msvc` Rust target for the user programs. It is the
  default on Windows; elsewhere, `rustup target add x86_64-pc-windows-msvc`.
  They are linked with Rust's bundled `rust-lld`, so no Visual Studio is
  needed.

```powershell
.\build.ps1          # build build\opos.iso and run all tests
.\build.ps1 run      # boot OpOS in a QEMU window (serial log in the terminal)
```

From Git Bash, Linux or macOS use `./build.sh` the same way. If PowerShell
refuses to run `build.ps1` (script execution policy), run `cargo xtask`
directly. Windows Smart App Control in enforcement mode blocks freshly
compiled, unsigned programs such as the build tool itself; it has to be off
to build OpOS.

To install OpOS onto a virtual disk and boot from it:

```powershell
cargo xtask run --disk build\disk.img              # then in the shell: install disk0 yes, reboot
cargo xtask run --disk build\disk.img --from-disk  # boots from the disk; try `vol` and `dir C:\`
```

Everything is driven by `cargo xtask`:

| Command | What it does |
| --- | --- |
| `cargo xtask` / `all` | build the ISO, then run every test |
| `cargo xtask build` | compile the boot loader and kernel |
| `cargo xtask iso` | write `build/opos.iso` (and `build/esp.img`) |
| `cargo xtask test` | host tests (image writers, storage and crash tests), kernel self-tests in QEMU, boot-time check, scripted shell session, install + power-cut test |
| `cargo xtask run [--smp N] [--mem MB] [--cmdline S] [--headless] [--disk F[:bus]] [--from-disk]` | boot in QEMU, optionally with disk images |

`build/opos.iso` boots on UEFI machines from CD/DVD. It also carries an MBR
partition for the EFI system partition, so it can be written to a USB stick,
but booting from USB and on real hardware has **not been tested yet**.

## Repository layout

| Path | Contents |
| --- | --- |
| `boot/` | UEFI boot loader, including its own UEFI bindings |
| `bootinfo/` | Boot protocol shared by the loader and kernel |
| `kernel/` | The kernel: `arch/` (CPU tables, interrupts, APIC, syscall entry, FPU), `mm/` (frames, paging, heap, stacks, user address spaces), `sched/` (threads, scheduler, wait queues), `proc/` (processes, PE images, handles, events), `drivers/` (PCI, AHCI, NVMe, virtio-blk, PS/2), `fs/` (volumes, files, installer), `syscall/` (system calls, including files), shell, self-tests |
| `storage/` | Disk formats shared by the kernel and the host tools: GPT, OpFS (journaling file system), FAT12/16/32, with host tests including crash simulation |
| `user/` | User-mode runtime (`opos_rt`, the seed of OpOS's ntdll) and the boot programs `hello`, `utest`, `crash`, `spin`, `ftest` |
| `xtask/` | Host build tool: compiles everything, writes the FAT16 ESP and ISO 9660 image, drives QEMU, checks disk images after power cuts |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [roadmap](docs/ROADMAP.md), screenshots |

## Rules the project follows

* Every phase must boot in QEMU and pass automated tests before the next one starts.
* Nothing unfinished is presented as working. [STATUS.md](STATUS.md) is kept honest.
* Zero third-party code in the OS image. The host-side tools rely only on the
  Rust compiler and standard library, plus QEMU and its firmware for testing.
