# OpOS

OpOS is a from-scratch, performance-first x86-64 operating system. The goal
is to run Windows software and games, with its own desktop and its own web
browser. Every line that ships in the OS image is written for this project:
no Linux, BSD or other kernel code, and no third-party crates.

> **Current state: Phase 8 (GPU) is complete but for its first start on a
> real chip; Phase 9 (Direct3D and Game Mode) is in progress.**
> OpOS boots from its own UEFI loader into a 64-bit SMP kernel
> with a preemptive, tickless scheduler, with drivers for SATA (AHCI), NVMe,
> virtio and USB disks, its own journaling file system (OpFS) and FAT, and it
> installs itself to a disk and boots from it. It runs unmodified Windows
> console and GUI programs built with MSVC and MinGW: its own `ntdll`,
> `kernel32`, `advapi32`, `msvcrt`, `ucrtbase`, `vcruntime140`,
> `vcruntime140_1`, `version`, `user32`, `gdi32`, `comdlg32` and `psapi`
> load them and their DLLs, and 276 C and C++ test programs, each built up
> to five ways, print byte for byte what they print on Windows. It has a
> registry with Windows-format hive files, synchronisation objects,
> threads with APCs and suspension, the Windows thread pool, pipes,
> overlapped I/O and completion ports, mapped files, `CreateProcess`,
> consoles, resources, the C runtimes' stdio, `scanf`, C99 math and
> eleven locales, structured exception handling and C++ exceptions.
> The desktop: a user-mode compositor (`opcomp.exe`) on the firmware
> framebuffer or virtio-gpu draws a dark glass theme with rounded
> corners, shadows, blur and animations at 60 frames a second; a shell
> with a centre dock, a searchable launcher, snap tiling and
> notifications; the PS/2 and USB (xHCI) keyboard, mouse and tablet.
> Windows, messages, painting, text, input, standard controls, menus,
> dialogs, the clipboard and the common file dialogs work as on Windows,
> checked against Windows by C programs and by real GUI programs
> compared byte for byte and by screenshots. The built-in apps are a
> Terminal with its own command shell, Notepad, a File Manager, an Image
> Viewer (BMP, PNG and JPEG decoders of its own), a Calculator, Settings
> and a Task Manager.
> The network: virtio-net and Intel e1000e drivers, its own TCP/IP stack
> (IPv4 and IPv6, ARP and neighbour discovery, DHCP and SLAAC, UDP, and
> TCP with window scaling, SACK, RACK-TLP and CUBIC), a DNS resolver, and
> Windows's `ws2_32` with its asynchronous calls, `mswsock`, `dnsapi` and
> `iphlpapi`, so ordinary Winsock programs (an IOCP echo server, a chat
> server on select, an HTTP downloader) print what they print on
> Windows; `ping`, `ipconfig` and `netstat`; and an App Store that
> installs signed packages over HTTP.
> Sound and games: an Intel HD Audio driver and a mixer of its own under
> WASAPI, waveOut, DirectSound and XAudio2, with the COM they need; HID,
> Xbox 360 and Xbox One controllers through XInput, DirectInput and raw
> input, with rumble; and a volume panel, volume keys and system sounds.
> Graphics: a graphics layer of its own over a software GPU, virtio-gpu and
> a driver for Intel's Xe-LP chips (run on a model of one so far), its own
> shader form with compilers, and the desktop drawn through it.
> **Not yet:** Direct3D, TLS, real hardware (OpOS has only
> run in QEMU; [A real PC](#a-real-pc) says how to try).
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

The last step of `cargo xtask test` (or alone: `cargo xtask ctest`) compiles the C programs in `win/tests/c` with every toolchain it
finds, runs each build on Windows to record what it prints, runs the same
binaries in OpOS, and compares stdout, stderr and exit code byte for byte.
A build that OpOS matched and that has not changed since is not run on
Windows again: what Windows did is kept in `build/shared`
(`OPOS_CTEST_FRESH=1` asks Windows afresh).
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
| `cargo xtask test` | host tests (image writers, PNG, input injection specs, storage and crash tests, registry hives, compositing, GDI), kernel self-tests in QEMU (with input injected over QMP), boot-time check, scripted shell session, desktop screenshot, input and frame-time test, install + power-cut test, Windows C program comparison. The steps run side by side; `--one-by-one` runs each alone, which takes much longer and is the way to get speed figures to compare |
| `cargo xtask ktest` | only the kernel self-tests |
| `cargo xtask guitest` | only the desktop screenshot, input and frame-time test (`OPOS_GUI_BLESS=1` writes new reference images) |
| `cargo xtask ctest` | only the Windows C program comparison |
| `cargo xtask probe stick`, `cargo xtask probe FILE...` | make the probe stick's image; read what it showed (see [A real PC](#a-real-pc)) |
| `cargo xtask run [--smp N] [--mem MB] [--cmdline S] [--headless] [--disk F[:bus]] [--from-disk]` | boot in QEMU, optionally with disk images |

`build/opos.iso` boots on UEFI machines from CD/DVD, and from a USB stick it
is written to; both are tested in QEMU only. See the next section before you
start a PC with it.

## A real PC

**OpOS has never run on a real PC.** It may hang, show nothing, or restart.
This section says how to try it with the least risk, and what can go wrong.

### First the probe

The probe stick starts OpOS's kernel, but no disk driver: it mounts nothing
and writes to no disk. It lists what the PC has and what the registers of its
Intel graphics hold (a fixed list, harmless to read by Intel's manuals). Once
the first page is on the screen it takes over the USB controllers, for a
keyboard. It writes to the settings of no other device than these and the
graphics. Switch the PC off to end it.

1. Make the image: `cargo xtask iso`, then `cargo xtask probe stick`. It is
   `build/opos-probe.iso`.
2. Write it to a USB stick byte for byte (`dd`, or an image writer's "DD"
   mode). **Everything on the stick is lost**, and a wrong choice there erases
   another disk: compare the size, and unplug what you do not need.
3. Start the PC from the stick, through the firmware's boot menu (often F8,
   F11 or F12 while it starts).
4. Photograph each page, all of the square code and a little of what is
   around it, and press the space bar for the next one; B goes back. If no key
   does anything, wait: the pages turn by themselves every 20 seconds.
5. Give the photos (JPEG or PNG) to
   `cargo xtask probe photo1.jpg photo2.jpg ...`. It says which pages are
   still missing. Or read the codes with the phone, put all the texts into
   one file and give it that. `build/probe` then has the text and the
   recording of the registers.

The pages name the PC's parts, but no serial numbers, no user and no files.

### Then OpOS itself

Write `build/opos.iso` to the stick the same way. It starts a shell:
`run opcomp desktop` starts the desktop, `help` lists the rest, `reboot` ends
it. An ordinary start opens the PC's disks: it mounts the FAT volumes it finds
(programs can write to those with a drive letter) and its own; NTFS and
others it leaves alone. `install diskN yes` **erases the whole disk N**, Windows and all your
files included, without asking again: look at `disks` first. Best is a PC, or
a disk, with nothing on it that you need.

### What can go wrong

* **Secure Boot** refuses the stick: OpOS's loader is not signed. It has to be
  off in the firmware's settings. With BitLocker or device encryption, Windows
  may then ask for its recovery key at the next start: have it before you
  change anything, and switch Secure Boot on again afterwards.
* **The stick is not in the boot menu**: the firmware wants its "CSM" or
  "legacy" mode off, "boot from USB" on or another port. OpOS starts with
  64-bit UEFI only.
* **The screen stays black.** The picture is the one the firmware set up, on
  the socket the firmware chose. With a graphics card, put the screen's cable
  where the firmware's own menu appears.
* **"\OPOS\CMDLINE.TXT is damaged or not plain text"**: the file that makes
  the stick a probe cannot be read, so OpOS does not start at all. Make the
  stick anew.
* **"no Intel graphics"** although the processor has some: it is switched off
  because a card is there. The firmware's settings have a switch for it (often
  "iGPU" or "internal graphics"). For a useful recording the screen has to be
  on the mainboard's own socket.
* **"not on the list: no register read"**: the probe knows Rocket Lake's
  graphics and the UHD 770 of Alder and Raptor Lake, and leaves every other
  chip alone.
* **No key works.** OpOS reads PS/2 keyboards and USB ones on xHCI ports, no
  Bluetooth ones. Try another port, without a hub.
* **It hangs or restarts.** Hold the power button; the PC starts as before,
  since nothing on it was changed. A photo of the last lines helps.
* **Something is missing**: there are no drivers for wireless networks, for
  most network and sound chips, for graphics cards, or for disks behind a RAID
  or VMD controller. Fans and heat are left to the firmware, and there is no
  sleep mode.
* **A code cannot be read from a photo**: go closer, hold still, dim the room
  against reflections. This was tried with made-up photos only, bent, blurred
  and seen from the side; no camera has taken one yet.

## Repository layout

| Path | Contents |
| --- | --- |
| `boot/` | UEFI boot loader, including its own UEFI bindings |
| `bootinfo/` | Boot protocol shared by the loader and kernel |
| `probe/` | The probe stick's text, its QR codes and the list of registers it reads, shared by the kernel and `xtask` |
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
