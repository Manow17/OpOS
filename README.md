# OpOS

OpOS is a from-scratch, performance-first x86-64 operating system. The goal
is to run Windows software and games, with its own desktop and its own web
browser. Every line that ships in the OS image is written for this project:
no Linux, BSD or other kernel code, and no third-party crates.

> **Current state: Phase 1 (kernel core) is complete.** OpOS boots from its
> own UEFI loader into a 64-bit kernel. The kernel starts every CPU and runs
> a preemptive, tickless SMP scheduler, takes keyboard and serial input, and
> offers a kernel debug shell. It passes its automated tests in QEMU. It has
> no user programs, storage, desktop or Windows compatibility yet.
> [STATUS.md](STATUS.md) lists exactly what works, what is partial and what
> is missing. [docs/ROADMAP.md](docs/ROADMAP.md) shows the order of the
> remaining phases.

![The OpOS kernel shell in QEMU](docs/screenshots/phase1-shell.png)

## Quick start (Windows)

Prerequisites:

* [Rust](https://rustup.rs) 1.99 or newer (stable). The two cross targets
  are installed automatically from `rust-toolchain.toml`.
* [QEMU](https://www.qemu.org/download/#windows) for the tests and `run`. The
  Windows installer includes the UEFI firmware OpOS needs (edk2/OVMF).

```powershell
.\build.ps1          # build build\opos.iso and run all tests
.\build.ps1 run      # boot OpOS in a QEMU window (serial log in the terminal)
```

From Git Bash, Linux or macOS use `./build.sh` the same way. Everything is
driven by `cargo xtask`:

| Command | What it does |
| --- | --- |
| `cargo xtask` / `all` | build the ISO, then run every test |
| `cargo xtask build` | compile the boot loader and kernel |
| `cargo xtask iso` | write `build/opos.iso` (and `build/esp.img`) |
| `cargo xtask test` | host unit tests, kernel self-tests in QEMU, boot-time check, scripted shell session |
| `cargo xtask run [--smp N] [--mem MB] [--cmdline S] [--headless]` | boot in QEMU |

`build/opos.iso` boots on UEFI machines from CD/DVD. It also carries an MBR
partition for the EFI system partition, so it can be written to a USB stick,
but booting from USB and on real hardware has **not been tested yet**.

## Repository layout

| Path | Contents |
| --- | --- |
| `boot/` | UEFI boot loader, including its own UEFI bindings |
| `bootinfo/` | Boot protocol shared by the loader and kernel |
| `kernel/` | The kernel: `arch/` (CPU tables, interrupts, APIC, IO-APIC), `mm/` (frames, paging, heap, stacks), `sched/` (threads, scheduler, wait queues), `smp.rs`, drivers, shell, self-tests |
| `xtask/` | Host build tool: compiles everything, writes the FAT16 ESP and ISO 9660 image, drives QEMU |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [roadmap](docs/ROADMAP.md), screenshots |

## Rules the project follows

* Every phase must boot in QEMU and pass automated tests before the next one starts.
* Nothing unfinished is presented as working. [STATUS.md](STATUS.md) is kept honest.
* Zero third-party code in the OS image. The host-side tools rely only on the
  Rust compiler and standard library, plus QEMU and its firmware for testing.
