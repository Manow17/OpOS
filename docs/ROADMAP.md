# OpOS roadmap

Each phase must boot in QEMU and pass automated tests before the next one
starts. Each phase's exit criteria describe the tests that must pass.
After the kernel core, Windows compatibility comes first.

For scale: Wine and ReactOS have worked on Windows compatibility for
decades, and modern browser engines take large teams years. The later
phases are long-term work. [STATUS.md](../STATUS.md) always shows where the
project really is.

## Phase 0: boot foundation (done)

UEFI loader, higher-half kernel, GDT/TSS/IDT, exceptions, frame allocator,
paging with exact permissions, heap, framebuffer console, ACPI table
discovery, ISO/FAT writers, QEMU test harness.
*Exit:* 23 kernel self-tests and 6 host tests pass.

## Phase 1: kernel core (done)

Local APIC (x2APIC/xAPIC) and IO-APIC, tickless LAPIC timer (TSC-deadline
with a one-shot fallback), SMP start-up of every CPU, per-CPU data,
preemptive priority scheduler with per-CPU run queues and work stealing,
kernel threads, sleep, wait queues, mutex, semaphore, TLB shootdowns, PS/2
keyboard and serial input, a kernel debug shell.
*Exit:* 41 kernel self-tests (all CPUs scheduling, preemption, measured
wake-up latency, tickless idle, regression tests for review findings) plus
an interactive shell test over serial and the PS/2 keyboard.
*Deferred:* HPET (not needed while the TSC is invariant), ACPI power-off
(needs the AML interpreter), CPU hot-plug.

## Phase 2: user mode (done)

Per-process address spaces with NT reserve/commit semantics, demand paging,
copy-on-write image pages, ring 3 via `syscall`/`sysret`, NT-convention
system calls with NTSTATUS results, handle-based objects (processes,
threads, events), TEB/PEB, per-thread FPU/SSE/AVX state, SMEP/SMAP/UMIP,
user exceptions turned into NTSTATUS process exits. Boot programs are real
PE32+ executables loaded from an initrd.
*Exit:* 62 kernel self-tests, a user-mode suite that attacks the syscall
boundary with bad pointers, handles, parameters and service numbers, 15
deliberate user crashes and a memory hog that must only end their own
process, and regression tests for every finding of the security review.
*Deferred to Phase 4 (where they are needed):* sections and shared memory,
DLLs and imports, structured exception handling (SEH), cross-process
memory access. A page file needs storage (Phase 3) first. (Phase 4 added
image sections, DLLs and imports, the kernel side of SEH, and shared memory
with files mapped into memory; cross-process memory access and a page file
are still to come.)

## Phase 3: storage (done)

PCI/PCIe enumeration with MSI/MSI-X, AHCI, NVMe and virtio-blk drivers,
GPT, OpFS (the project's own journaling filesystem) with a block cache,
FAT12/16/32 for EFI partitions, volumes with drive letters, NT-style file
system calls, installing to disk and booting from it.
*Exit:* 73 kernel self-tests (every controller type, volumes, concurrent
file stress with remount, a user-mode file test on OpFS and FAT, programs
started from disk); storage host tests with a model-based random test,
crash simulation at hundreds of points (including torn sector writes),
fault injection and crafted images; an install, boot-from-disk and
power-cut test whose recovery is checked both on the host and in OpOS;
regression tests for every finding of the security reviews.
*Deferred:* booting from the ISO's CD drive (ATAPI), USB storage (xHCI,
Phase 5), queue depths above one, a shared page cache, TRIM, RAID.

## Phase 4: Windows base (done)

PE32+ loader in `ntdll` (imports, forwarders, relocations, static TLS,
`LoadLibrary`/`FreeLibrary`, the DLL search path), image sections, 78
kernel services (89 after the follow-up items below), `kernel32` (files,
processes with `CreateProcess`, threads, memory, synchronisation objects, pipes, console input and output,
NLS), the C runtimes `msvcrt`, `ucrtbase` and `vcruntime140`, the registry
with Windows "regf" hive files on disk and `advapi32`.
*Exit:* 50 C and C++ test programs, each built up to five ways (MSVC `/MT`
and `/MD`, MinGW with MSVCRT and with UCRT; the C++ ones also with `/MD`
and the older exception tables), print byte for byte what they print on
Windows and exit with the same code (199 comparisons); 88 kernel
self-tests; registry hive host tests including hives exchanged with
Windows; differential host tests of printf, strtod, the math library and
the unwinder against the real Windows DLLs; a scripted console-input test;
a registry value that survives a power cut. A correctness review of all
Phase 4 code was followed by fixes for everything it confirmed, each with a
test that failed first.
*Follow-up items of Phase 4,* finished before Phase 5 (what each leaves
out is listed with it):
1. **Structured exception dispatch.** Stack walking, `RaiseException`,
   vectored exception and continue handlers, the frame search with
   `__try`/`__except` filters (`__C_specific_handler`), the top-level
   filter, unwinding (`RtlUnwindEx`: `__except` blocks run, `__finally`
   blocks run on the way out) and `setjmp`/`longjmp` work, for software
   exceptions and for those the processor raises (access violations,
   divide by zero, illegal instructions, breakpoints), which the kernel
   hands to ntdll's `KiUserExceptionDispatcher`. C++ `try`/`catch` works
   in programs that carry their own C++ runtime (MSVC `/MT`, MinGW g++
   `-static`): ntdll's `RtlRestoreContext` runs a catch block for
   STATUS_UNWIND_CONSOLIDATE, and both runtimes' own frame handlers and
   unwinders do the rest. It works in MSVC `/MD` programs too, with OpOS's
   own `vcruntime140.dll` (`_CxxThrowException`, `__CxxFrameHandler3`,
   run-time type information) and `vcruntime140_1.dll`
   (`__CxxFrameHandler4`), and Microsoft's `msvcp140.dll` (which programs
   ship). `std::async` works with MSVC (all three kinds of build) and with
   MinGW. Still missing: room for handlers on a stack overflow.
2. *Done:* APCs (`QueueUserAPC`, alertable waits ending with
   WAIT_IO_COMPLETION, `NtTestAlert`, APCs queued to a thread before it
   starts, waitable-timer completion routines), `SuspendThread` and
   `ResumeThread` within the calling process, `CREATE_SUSPENDED` for
   threads and processes, and the Windows thread pool (`CreateThreadpool*`,
   work, timers, waits, cleanup groups, `QueueUserWorkItem`), each
   compared byte for byte with Windows. `GetThreadContext`/
   `SetThreadContext` and the legacy wait and timer queue functions
   (`RegisterWaitForSingleObject`, `CreateTimerQueue`) are not there.
3. *Done:* file, pipe and console-output handles are waitable objects
   (signaled when an I/O on them completes); overlapped `ReadFile`/
   `WriteFile` on files and pipes, `GetOverlappedResult(Ex)`,
   `CancelIo(Ex)`, `ReadFileEx`/`WriteFileEx` completion routines, I/O
   completion ports (`CreateIoCompletionPort`,
   `GetQueuedCompletionStatus(Ex)`, `PostQueuedCompletionStatus`,
   `SetFileCompletionNotificationModes`); named pipes (`CreateNamedPipe`
   in byte and message modes, `ConnectNamedPipe`, `DisconnectNamedPipe`,
   `WaitNamedPipe`, clients through `CreateFile`, `PeekNamedPipe`,
   `TransactNamedPipe`, `CallNamedPipe`, `GetNamedPipeInfo`,
   `Get`/`SetNamedPipeHandleState`), overlapped too, in one process and
   between processes; each compared byte for byte with Windows, including
   the order of notifications. Disk I/O completes inside the call (reported
   pending, as Windows reports it). Thread pool I/O (`CreateThreadpoolIo`)
   is not there.
4. *Done:* the `scanf` family in both runtimes (msvcrt's variadic
   functions with their `_s` and `_l` forms, the UCRT's
   `__stdio_common_v*scanf` with its option bits), each runtime's rules
   measured against the real DLLs; the C99 math functions and the float
   and long double forms the UCRT exports, with each runtime's errno,
   `_matherr` and NaN rules; locales other than "C" in the C runtimes
   (eleven Western locales with single-byte code pages: `setlocale` names,
   aliases and composite strings, `localeconv`, character tables and case
   maps, collation and `strxfrm` with Windows's sort keys, which kernel32's
   `CompareString` and `LCMapString` now use too, multibyte conversions,
   the decimal point, `_create_locale` and the `_l` functions); resources
   (`FindResource`, `LoadResource`, the enumerations, user32's
   `LoadString`, version.dll's `GetFileVersionInfo` and `VerQueryValue`).
   Each compared byte for byte with Windows. Not there: UTF-8 and
   double-byte locales, per-thread locales, LC_TIME names, complex and
   Bessel functions, the floating-point environment, `.mui` resources.
5. *Done:* programs and DLLs from a disk share their image templates
   between processes; sections of memory and of files (`NtCreateSection`,
   `NtOpenSection`, `NtMapViewOfSection`, `NtUnmapViewOfSection`,
   `NtFlushVirtualMemory`) and kernel32's file mappings, shared between
   processes by name and by inherited handles, coherent with `ReadFile`
   and `WriteFile`, with copy-on-write views, each compared byte for byte
   with Windows. Not there: paging section pages out (they stay in RAM
   while a section lives), a lazy writer (views' writes reach the file on
   a flush, an unmap or when the last section goes), views mapped into
   another process, `NtExtendSection`, `NtQuerySection`, large pages and
   the newer `MapViewOfFile3`/`VirtualAlloc2` placeholders.
*Deferred:* registry symbolic links and security, `HKLM\HARDWARE`,
change notifications; console APIs beyond the basics (cursor positioning,
filling, scrolling, several consoles), which the Phase 5 Terminal will
host.

## Phase 5: desktop

Compositor (software first, then GPU), window manager, dark glass theme,
rounded corners, animations, centre dock, searchable launcher, snap tiling,
notification panel, USB (xHCI) keyboard and mouse, `user32`/`gdi32` core, and
the built-in apps: Terminal, Notepad, File Manager, Settings, Task Manager,
Calculator, Image Viewer.
*Exit:* GUI `.exe` files open windows; frame-time tests at 60+ fps.

## Phase 6: networking

virtio-net and Intel Ethernet drivers, TCP/IP (ARP, IPv4/IPv6, TCP, UDP, DHCP,
DNS), Winsock subset, App Store/installer.

## Phase 7: audio and game input

HD Audio driver, mixer, Windows audio APIs (WASAPI/DirectSound subset),
XInput over USB HID gamepads.

## Phase 8: GPU

virtio-gpu 3D, then one real GPU family (one with public documentation
first), and OpOS's own graphics layer.

## Phase 9: Direct3D and Game Mode

Direct3D 9, then 11, then 12, translated onto the OpOS graphics layer. Game
Mode pauses background tasks and gives the game CPU and GPU priority.

## Phase 10: NT driver model

WDM/KMDF-compatible loading of kernel-mode `.sys` drivers.

## Phase 11 and later: Op Browser

HTML parser, CSS cascade and layout, JavaScript interpreter, then a baseline
JIT, then an optimising JIT. DOM, Canvas, WebAssembly, WebGL. The test262
and Web Platform Tests suites run in CI. Chrome-style UI with tabs, address
bar, extensions menu and dev tools.
