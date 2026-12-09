# OpOS

OpOS is a from-scratch, performance-first x86-64 operating system. The goal
is to run Windows software and games, with its own desktop and its own web
browser. Every line that ships in the OS image is written for this project:
no Linux, BSD or other kernel code, and no third-party crates.

> **Current state: Phase 4 (Windows base) is complete; Phase 5 (desktop)
> has begun.**
> OpOS boots from its own UEFI loader into a 64-bit SMP kernel
> with a preemptive, tickless scheduler, with drivers for SATA (AHCI), NVMe,
> virtio and USB disks, its own journaling file system (OpFS) and FAT, and it
> installs itself to a disk and boots from it. It runs unmodified Windows
> console programs built with MSVC and MinGW: its own `ntdll`, `kernel32`,
> `advapi32`, `msvcrt`, `ucrtbase`, `vcruntime140`, `vcruntime140_1`,
> `version`, `user32` and `gdi32` load them and their DLLs, and 83 C and C++ test
> programs, each built up to five ways,
> print byte for byte what they print on Windows. It has a registry with
> Windows-format hive files, synchronisation objects, threads with APCs
> and suspension, the Windows thread pool, anonymous and named pipes,
> overlapped I/O with completion routines and completion ports, shared
> memory and files mapped into memory, `CreateProcess`, console input,
> resources and version information, the C runtimes' stdio, `scanf`, C99
> math and eleven locales, structured exception handling
> (`__try`/`__except`/`__finally`, vectored handlers, faults such as
> access violations) and C++ exceptions (`try`/`catch`, destructors while
> unwinding, `std::exception_ptr`, exceptions across threads and
> `std::async`) in MSVC `/MT` and `/MD` and MinGW `-static` programs.
> The first pieces of the desktop are there: a user-mode software
> compositor (`opcomp.exe`) owns the firmware framebuffer, composes layers
> with rounded corners, translucency and damage tracking, and paces its
> frames on a 60 Hz frame clock; the PS/2 keyboard and wheel mouse and
> USB keyboards, mice and tablets (on an xHCI controller, also behind
> hubs) feed a raw input queue, and the compositor's cursor follows the
> mouse.
> Windows and messages work as on Windows (the kernel half of the window
> manager and `user32`): classes, windows with global HWNDs, message
> queues, messages sent and posted between threads and processes, timers
> and `MsgWaitForMultipleObjects`, checked against Windows by C programs
> that print message sequences. Windows are on the screen: each top-level
> window has a surface that `gdi32` draws into in the program's own
> process and the compositor shows; showing, moving and activating
> windows, update regions, WM_PAINT and window DCs follow Windows's
> order, and lines, rectangles, polygons, regions and bitmaps of every
> depth come out pixel for pixel as on Windows. Input reaches windows: a
> raw input thread in the kernel routes keys and mouse messages, with hit
> testing, capture, activation by a click, the US keyboard layout and
> `SendInput`, and windows can be dragged and sized by their frames.
> Screenshots taken over QEMU's QMP, with input injected the same way, are
> compared with reference images, among them a Windows program's windows
> and another one dragged, sized and typed into.
> **Not yet:** text, window frames and the theme, the
> desktop shell, networking, sound.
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

### Comparing Windows C programs with Windows

The last step of `cargo xtask test` (or alone: `cargo xtask ctest`, about a
minute) compiles the C programs in `win/tests/c` with every toolchain it
finds, runs each build on Windows to record what it prints, runs the same
binaries in OpOS, and compares stdout, stderr and exit code byte for byte.
For the full comparison (four builds of each program, five of the C++
programs with MSVC's older exception tables) the host needs:

* **Visual Studio 2022 Build Tools** with the C++ workload (MSVC `/MT` and
  `/MD` builds, and the loader tests' helper DLLs), at its default path, or
  `OPOS_VCVARS` set to its `vcvars64.bat`.
* **Both WinLibs MinGW-w64 variants**, MSVCRT and UCRT (the winget packages
  `BrechtSanders.WinLibs.POSIX.MSVCRT` and
  `BrechtSanders.WinLibs.POSIX.UCRT`), or `OPOS_MINGW_MSVCRT` and
  `OPOS_MINGW_UCRT` set to their `mingw64\bin` folders.

Toolchains that are missing are left out (with no toolchain at all the
step is skipped, and without MSVC the loader tests' helpers are skipped on
both sides). `registry.c` writes `HKCU\Software\OpOS-RegTest` on the host
during the run and deletes it again.

The host tests of the Windows layer's algorithms (printf, strtod, math,
heap, unwinding, ... compared with the real Windows DLLs) run separately:

```powershell
cargo test --release -p opos-rtl
```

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
| `cargo xtask test` | host tests (image writers, PNG, input injection specs, storage and crash tests, registry hives, compositing, GDI), kernel self-tests in QEMU (with input injected over QMP), boot-time check, scripted shell session, desktop screenshot, input and frame-time test, install + power-cut test, Windows C program comparison |
| `cargo xtask ktest` | only the kernel self-tests |
| `cargo xtask guitest` | only the desktop screenshot, input and frame-time test (`OPOS_GUI_BLESS=1` writes new reference images) |
| `cargo xtask ctest` | only the Windows C program comparison |
| `cargo xtask run [--smp N] [--mem MB] [--cmdline S] [--headless] [--disk F[:bus]] [--from-disk]` | boot in QEMU, optionally with disk images |

`build/opos.iso` boots on UEFI machines from CD/DVD. It also carries an MBR
partition for the EFI system partition, so it can be written to a USB stick,
but booting from USB and on real hardware has **not been tested yet**.

## Repository layout

| Path | Contents |
| --- | --- |
| `boot/` | UEFI boot loader, including its own UEFI bindings |
| `bootinfo/` | Boot protocol shared by the loader and kernel |
| `kernel/` | The kernel: `arch/` (CPU tables, interrupts, APIC, syscall entry, FPU), `mm/` (frames, paging, heap, stacks, user address spaces), `sched/` (threads, scheduler, wait queues), `proc/` (processes, PE images, handles, synchronisation objects, exceptions), `drivers/` (PCI, AHCI, NVMe, virtio-blk, virtio-gpu, PS/2 keyboard and mouse, USB: xHCI, hubs, HID, mass storage), `fs/` (volumes, files, installer), `gui/` (the display device on the firmware's framebuffer or virtio-gpu, its frame clock and cursor plane, the raw input queue and the raw input thread, the window manager's windows, queues and surfaces), `syscall/` (system calls), `registry.rs`, `wincon.rs` (console), `io.rs` (file objects, I/O requests, completion ports), `npfs.rs` (named and anonymous pipes), shell, self-tests |
| `storage/` | Disk formats shared by the kernel and the host tools: GPT, OpFS (journaling file system), FAT12/16/32, with host tests including crash simulation |
| `hive/` | Windows registry hive files ("regf"), shared by the kernel and the host tests |
| `desktop/` | The desktop: `gfx` (`opos-gfx`: regions, blending, rounded corners, layers and damage, the cursor's arrow, tested on the host), `compositor` (`opcomp.exe`, with the pointer and other programs' windows), `tests/golden` (reference screenshots), `tests/programs` (the Windows program the screenshot test shows) |
| `win/` | The Windows layer: `ntdll`, `kernel32`, `advapi32`, `user32`, `gdi32` (with `gdi`, its host-tested algorithms, which the kernel shares), `win32u` (the GUI system calls), `version`, the C runtimes (`crt`, `msvcrt`, `ucrtbase`, `vcruntime` for `vcruntime140`, `vcruntime1` for `vcruntime140_1`), the shared ABI (`abi`), what the system DLLs need from the compiler's side (`dllmem`, `dllrt`) and host-tested algorithms (`rtl`), the C test runner, samples and the C test programs |
| `user/` | User-mode runtime of the boot programs and the boot programs `hello`, `utest`, `crash`, `spin`, `ftest` |
| `xtask/` | Host build tool: compiles everything, writes the FAT16 ESP and ISO 9660 image, drives QEMU (also over QMP, for screenshots compared with reference images, with its own PNG reader and writer, and for injecting keyboard, mouse and tablet input into PS/2 and USB devices and plugging USB devices in and out), checks disk images after power cuts, builds and compares the Windows C programs |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [roadmap](docs/ROADMAP.md), screenshots |

## Rules the project follows

* Every phase must boot in QEMU and pass automated tests before the next one starts.
* Nothing unfinished is presented as working. [STATUS.md](STATUS.md) is kept honest.
* Zero third-party code in the OS image. The host-side tools rely only on the
  Rust compiler and standard library, plus QEMU and its firmware for testing
  (and MSVC and MinGW to build the C test programs).
* No code taken from Wine, ReactOS or any other project: Windows behaviour
  comes from public documentation and from measuring Windows itself.
