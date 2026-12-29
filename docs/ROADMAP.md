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
Phase 5; done in its piece 10), queue depths above one, a shared page
cache, TRIM, RAID.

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
filling, scrolling, several consoles), which the Phase 5 Terminal hosts
(done in Phase 5 piece 12).

## Phase 5: desktop (done)

Compositor (software first, then GPU), window manager, dark glass theme,
rounded corners, animations, centre dock, searchable launcher, snap tiling,
notification panel, USB (xHCI) keyboard and mouse, `user32`/`gdi32` core, and
the built-in apps: Terminal, Notepad, File Manager, Settings, Task Manager,
Calculator, Image Viewer.
*Exit:* GUI `.exe` files open windows; frame-time tests at 60+ fps.

The design these pieces follow (where the compositor and window manager
run, surfaces, input, headless tests, fonts) is in
[ARCHITECTURE.md](ARCHITECTURE.md#desktop-phase-5). Each piece is one
session of work and ends with its own tests passing in QEMU under
`cargo xtask test`, 0 compiler warnings, STATUS.md updated and a commit.
GUI tests take screenshots through QEMU's QMP interface and compare them
with reference images; user32 and gdi32 are also tested with small Windows
programs whose output is compared byte for byte with Windows, as the C
tests of Phase 4 are.

1. **Display foundation.** The kernel's display device: one
   owner process at a time, a present call that copies rectangles of the
   owner's back buffer to the UEFI GOP framebuffer, a frame clock (a
   virtual 60 Hz vblank on the TSC, ticking only while someone waits),
   the kernel console giving way while a compositor owns the screen.
   `opos-gfx` (no_std, tested on the host): rectangles and regions,
   premultiplied alpha blending (scalar and SSE2, exact to the bit),
   rounded-corner masks, layers with z-order, opacity and damage
   tracking, occlusion of what opaque layers hide. The compositor
   process `opcomp.exe` and `win32u.dll` (the GUI system calls). The
   harness's QMP client, its own PNG reader and writer, reference
   images.
   *Exit:* screenshots of test scenes match the reference images; a scene
   drawn by damage-limited updates matches the same scene drawn whole,
   pixel for pixel, on the real framebuffer; the kernel checks the
   presented pixels and the frame clock; frame-time figures
   (compose, present, tick lateness, missed ticks) are reported.
   *(done)*
2. **PS/2 mouse and the raw input queue.** The i8042's auxiliary port
   (IRQ 12) with the wheel extension; the kernel's raw input queue of
   timestamped keyboard (set 1 scan codes) and pointer events; the
   compositor's cursor layer. The harness injects input with QMP
   `input-send-event`.
   *Exit:* injected keys, moves, clicks and wheel turns arrive in order
   with the right values (kernel test); the cursor follows injected moves
   (screenshots); input-to-present latency reported.
   *(done)* Until the raw input thread of piece 5, the compositor reads
   the queue itself (`OpReadInput`, only for the display's owner) and
   presents pointer moves as they arrive instead of at the next frame
   tick; keys go to the raw input queue alone while a compositor owns
   the display. The pointer moves one pixel per count (no acceleration
   curve yet).
3. **Windows and messages.** The kernel half of the window manager
   (win32k's role): window classes, window objects with global HWNDs,
   parents, owners and styles, per-thread message queues, posted and sent
   messages (also between threads and processes, with Windows's rules for
   when a sent message is handled), timers, `GetMessage`/`PeekMessage`/
   `DispatchMessage`/`SendMessage`/`PostMessage`,
   `MsgWaitForMultipleObjects`, `DefWindowProc`, window properties and
   the `Get`/`SetWindowLongPtr` family, `CreateWindowEx`/`DestroyWindow`
   with Windows's message order, in `user32.dll` over `win32u.dll`.
   *Exit:* C programs print message sequences and return values that
   match Windows byte for byte.
   *(done)* Eight C programs (classes; creation and destruction; the
   window tree, enumeration and FindWindow; longs, text and properties;
   positions; the queue and timers; sends between threads; messages
   between processes) match Windows in all four of their builds. Windows
   stay hidden: `ShowWindow` and `SetWindowPos` set WS_VISIBLE and send
   what Windows sends for a window that is not on the screen, but a
   window that becomes visible on the screen is not activated or painted
   until piece 4. A SendMessage within a thread still makes a system call
   (to find the window's procedure), where Windows reads shared memory.
4. **Surfaces, painting and gdi32 core.** A section per top-level window
   (mapped into its process and into the compositor), the scene the
   kernel publishes to the compositor, `ShowWindow`/`SetWindowPos`/
   z-order and activation, invalid regions and `WM_PAINT`
   (`BeginPaint`/`EndPaint`, `InvalidateRect`, `UpdateWindow`,
   `WM_ERASEBKGND`), and `gdi32.dll` drawing in user mode: DCs, pens,
   brushes, regions, bitmaps and DIB sections, `BitBlt`/`StretchBlt`/
   `PatBlt`, lines, rectangles, ellipses, polygons, `SetPixel`/
   `GetPixel`, clipping; dirty rectangles reported in batches.
   *Exit:* C programs that draw into memory DCs and DIB sections and read
   the pixels back match Windows byte for byte; screenshots of windows
   painted by Windows programs.
   *(done)* A first step made the message path faster (user copies by
   quadwords, arguments in registers, no lock to find a thread's queue):
   a SendMessage to another thread went from 24 to 11-15 µs, a
   PostMessage and its PeekMessage from 3.2 to 1.7-1.9 µs. Six C programs
   match Windows in all four builds: regions (`gdirgn`), objects and DC
   attributes (`gdiobj`), drawing read back pixel by pixel (`gdidraw`),
   bitmaps, DIB sections of every depth and blits (`gdiblt`), painting
   with update regions, window DCs and their pixels (`wndpaint`), and
   showing, moving, sizing and activating windows in Windows's message
   order (`wndshow`). The GUI test's `windows` scene is a Windows program
   (`desktop/tests/programs/winpaint.c`) whose three windows the
   compositor shows from their surfaces, then moves and updates while it
   measures composing. Frames and captions were flat placeholders until
   piece 7; text is piece 6. Measured but not built: ellipses and round
   rectangles exactly (they are close), hatch and dashed patterns
   exactly, wide pens' joins and caps, 8 bpp halftone colours.
5. **Input routing.** Input to windows: the raw input thread, hit
   testing (`WM_NCHITTEST`), `WM_SETCURSOR`, mouse messages with capture
   and hover, activation by click, keyboard focus, `WM_KEYDOWN`/`WM_CHAR`
   through `TranslateMessage` (US layout), `GetKeyState`/
   `GetAsyncKeyState`, `SendInput`, moving and sizing windows by their
   frames.
   *Exit:* C programs that send themselves input with `SendInput` log the
   same messages as on Windows; QMP-driven drags and typing (screenshots
   and logs).
   *(done)* The raw input thread (a kernel thread started at boot) routes
   the drivers' events and `SendInput`'s in order: keys as US-layout
   virtual keys to the foreground thread's focus window, mouse messages to
   the capture or the window under the cursor; it publishes the cursor,
   which the compositor now follows (`OpReadCursor` replaced
   `OpReadInput`). user32 finishes mouse messages when the thread takes
   them (hit test, WM_PARENTNOTIFY, WM_MOUSEACTIVATE, WM_SETCURSOR, client
   or non-client message, double clicks), since the kernel never calls
   into user mode; DefWindowProc moves and sizes windows by their frames
   in a loop of its own. Four C programs: `inhit` (hit tests, window from
   point, DefWindowProc's answers and keys, capture), `inkeys` (the US
   layout) and `insend` (input sent with `SendInput`: mouse, activation,
   capture, hover and leave, keys and repeats) match Windows in all four
   builds; `indrag` (moves and sizes) says NOT-COMPARED on a host that
   drags outlines, as the build PC does (the input tests also do when the
   host is in use or its layout is not US). The GUI test drags, sizes, clicks and types into a Windows
   program over QMP (four screenshots and the program's log). A move
   reaches the screen ~65-125 µs after its interrupt; a SendInput key
   reaches its window in ~28 µs (Windows: ~187 µs). Left out: other
   layouts and dead keys, hooks, `AttachThreadInput`, raw input for
   programs, cursor shapes other than the arrow and programs' own
   cursors, `ClipCursor`, DefWindowProc's own tracking of the mouse
   leaving the frame (WM_NCMOUSELEAVE after a caption click), made-up
   moves when windows move under a still cursor, minimize and maximize
   (piece 7 added them), menus and the system menu (SC_KEYMENU does nothing), outline dragging,
   an acceleration curve; `GetKeyState` is a system call.
6. **Text.** OpOS's own TrueType reader and anti-aliased rasterizer and
   its own fonts, Op Sans and Op Mono (see the design); a glyph cache;
   gdi32's `CreateFont`/font mapping with the substitutes for Windows's
   font names, `TextOut`, `ExtTextOut`, `DrawText`,
   `GetTextExtentPoint32`, `GetTextMetrics`, `AddFontResource`.
   *Exit:* host tests of the rasterizer's coverage against exact areas;
   screenshots of text; C programs for the parts that do not depend on
   the font's shapes (return values, alignment rules, clipping).
   *(done)* Op Sans (regular and bold) and Op Mono, 231 glyphs each
   (ASCII, Latin-1 and the rest of Windows-1252), designed as strokes and
   written as TrueType files by OpOS's generator (`desktop/fontgen`;
   18.1-18.3 KB per font). `opos-font` (`desktop/font`, no_std) reads
   TrueType, fits outlines to the pixel grid by the zones and stems it
   finds in them (no bytecode) and computes each pixel's exact covered
   area, which host tests check against areas computed another way.
   gdi32 maps LOGFONTs (Windows's font names to Op Sans and Op Mono,
   weights, synthetic bold and italic) with the metrics Windows reports
   for the same font files, keeps a glyph cache per process, and draws
   and measures text: `TextOut`, `ExtTextOut` (alignments, the current
   position, opaque and clipped rectangles, caller advances, character
   extra, justification, underline, strikeout), the `GetTextExtent`,
   `GetCharWidth`, `GetCharABCWidths` and `GetTextMetrics` families,
   `GetFontData`, `AddFontResource(Ex)` and `AddFontMemResourceEx`;
   user32 has `DrawText(Ex)`. Three C programs (`textmetrics`,
   `textout`, `drawtext`) load OpOS's font files privately on both
   systems and match Windows in all four builds; the GUI test's `text`
   scene shows a window of text. Under TCG a glyph takes ~0.32 ms to
   rasterize and a 44-character TextOut with cached glyphs ~74 µs.
   Left out: kerning and OpenType layout, font fallback,
   `GetOutlineTextMetrics`, `GetGlyphOutline`, font enumeration,
   escapement, ClearType, DrawText's other control characters and
   right-to-left reading. Captions had no text until piece 7.
7. **Theme, decorations and animations.** The dark glass theme: window
   frames, title bars and caption buttons drawn by the compositor,
   rounded corners, soft shadows, backdrop blur behind glass layers,
   open/close/minimize animations with easing, all timed by the frame
   clock.
   *Exit:* screenshots; frame-time tests of the animations (missed ticks,
   compose time per frame) and of blur.
   *(done)* The compositor draws top-level windows' frames
   (`desktop/compositor/src/theme.rs`): a body layer per window with the
   frame (94 % opaque), a rim, rounded corners, a translucent caption over
   the blurred backdrop with the window's icon, its title in Op Sans and
   the caption buttons (lit under the cursor by the compositor, drawn
   pushed while user32 tracks a press), and a shadow layer below it.
   `opos-gfx` gained a backdrop blur defined for the whole screen (half
   resolution, three box sums each way, so any rectangle of it agrees
   with the rest), exact soft shadows of rounded rectangles, layers drawn
   scaled, and easing curves counted in frames; windows open, close,
   minimize and restore with animations timed by the frame clock. The
   frame sizes are shared by user32 and the compositor
   (`opos_winabi::frame`), so programs keep Windows 11's metrics:
   `ncmetrics` (GetSystemMetrics, SPI_GETNONCLIENTMETRICS in both
   character sets, SPI_GETMINIMIZEDMETRICS, window rectangles of every
   frame style) and `wndminmax` (minimizing, maximizing, restoring,
   `Get`/`SetWindowPlacement`, in Windows's message order) match Windows
   in all four builds. The GUI test's theme scenes show active and
   inactive windows over a busy wallpaper, a hovered and a pressed
   caption button and a maximized window, driven over QMP. Under TCG, on
   a quiet host, composing an animation frame takes 6-9 ms on average for
   minimizing and restoring (no tick missed), 14-16 ms for opening (two
   windows at once) and closing (one tick of 7-10 missed); blurring a
   moving 560x360 glass panel 11-13 ms per frame (no tick missed). The
   theme's look, not Windows's, is listed in ARCHITECTURE among the
   deliberate differences. Left out: caption buttons of child windows
   (MDI) and the system menu. (Snapping, dragging a maximized window back
   to its size and the dock to restore minimized windows from came with
   piece 8.)
8. **Desktop shell.** `opshell.exe`: wallpaper, the centre dock (pinned and
   running programs), the searchable launcher, snap tiling (dragging to
   edges and corners, Win+arrow keys), the notification panel and toasts.
   *Exit:* QMP-driven scenarios with screenshots: launch a program from
   the launcher by typing its name, snap windows, a toast appears and
   goes.
   *(done)* `opshell.exe` (`desktop/shell`) is a user-mode program of
   ordinary Win32 windows drawn with `opos_gfx::paint` and Op Sans: the
   wallpaper, a glass dock in the middle of the bottom edge (the
   launcher's button, pinned programs, running programs and their
   windows, the notifications' bell), a launcher opened by the Win key
   that filters the programs registered under
   `HKLM\SOFTWARE\OpOS\Shell\Programs` as one types and starts the
   chosen one with Enter, toasts raised with WM_COPYDATA (`opshell notify
   TITLE BODY`) and a notifications panel. The compositor shows the
   shell's windows from per-window compose attributes (their own alpha,
   glass, radius, shadow, and how they appear: rising, sliding in,
   popping), flies minimized windows into their dock icons and draws the
   snap preview. Snap tiling is user32's, so it works for every program:
   dragging a caption to an edge or corner (with a preview), dragging a
   maximized or snapped window back out, and Win+arrows (the shell's hot
   keys, forwarded as WM_SYSCOMMAND to the foreground window). The
   kernel gained the topmost z-order band, RegisterHotKey,
   RegisterShellHookWindow, a settable work area and the "last input
   event" foreground rule. ARCHITECTURE has the split and the
   deliberate differences from Windows. The GUI test's 14 shell scenes
   cover launching by name, edge and corner drags, every Win+arrow, a
   toast coming and going, and minimizing to and restoring from the dock
   (each screenshot looked at); `wndtopmost` (topmost band, hot keys)
   matches Windows in all four builds. Under TCG the dock rises at ~2 ms
   per frame, toasts slide at ~3-4.5 ms, minimizing to the dock and
   restoring from it take 6-10 ms per frame (no tick missed); the
   launcher's pop, a 560x358 glass panel scaled and blurred anew each
   frame, takes 20-24 ms per frame opening (2-3 of 10 ticks missed) and
   15-18 ms closing (1-2 of 8). Left out:
   OpOS's own programs in the launcher (its built-in table is empty
   until pieces 12-14), drag and drop on the dock, a test of the
   notifications panel, jump lists, multiple monitors, and Windows 11's
   snap layouts and groups.
9. **xHCI and USB HID.** The xHCI controller (rings, interrupters with
   MSI-X, port reset, device enumeration, hubs), HID keyboards and mice
   in the boot protocol, and the absolute tablet through its report
   descriptor; all feed the raw input queue.
   *Exit:* QEMU with `qemu-xhci`, `usb-kbd`, `usb-mouse` and `usb-tablet`:
   enumeration self-tests; injected input arrives (kernel test and
   screenshots).
   *(done)* The controller with its command, event and transfer rings
   (one page each, linked), MSI-X (MSI as a fallback), the USB 2 and USB
   3 root ports, control transfers and interrupt pipes whose reports are
   decoded in the interrupt handler, stall and timeout recovery, USB 2
   hubs (route strings, transaction translators, the status change
   pipe), hot plug on root and hub ports; HID boot keyboards translated
   to set 1 scan codes as Windows does, mice and tablets through their
   report descriptors (boot protocol as the fallback). Tested with a
   keyboard and a mouse on root ports, a tablet behind a hub and a
   SuperSpeed device; the Desktop step's cursor scenes take some of their
   moves from the USB mouse. Left out: USB 3 hubs, isochronous transfers
   and streams, one interrupter only, keyboard LEDs and software key
   repeat, device reset after errors, real hardware.
10. **USB mass storage** (deferred from Phase 3). Bulk-only transport and
    SCSI commands as a block device; volumes on it.
    *Exit:* the disk self-tests also run on a `usb-storage` disk.
    *(done)* Synchronous bulk transfers in the xHCI driver (one TD each,
    cut at 64 KiB boundaries, ended by a short packet on any of its TRBs;
    halts cleared on the controller's side and the device's), and on them
    the bulk-only transport (CBW, data, CSW; a stalled data stage or CSW
    cleared, the reset recovery for everything else) carrying SCSI
    (INQUIRY, TEST UNIT READY, READ CAPACITY, READ and WRITE (10) and
    (16), SYNCHRONIZE CACHE, REQUEST SENSE after a failed command). Each
    unit is a block device registered when the device is enumerated,
    with its volumes mounted then; unplugged, it fails its requests at
    once and its volumes leave the list; plugged back in, it takes its
    old disk number with a new object. QEMU's `usb-storage`, on a fifth
    USB 3 port the test controller now has, is the fourth test disk:
    every disk self-test runs on it, and three tests of its own check the
    SCSI encoding, refused commands and their sense data, residues, TDs
    ended by short packets and one of 1 MiB, a bad CBW and the reset
    recovery, the same measurements on every disk, and the disk unplugged
    while it is read and plugged back in. In QEMU it writes 4 MiB at
    ~550-880 MiB/s and reads at ~990-1950 (NVMe, virtio-blk and SATA
    470-1060 and 920-3420), and a 4 KiB read takes ~60-130 µs (48-115).
    Left out: USB Attached SCSI (the test machine's UAS adapter stays
    unclaimed: it needs streams), more than one command at a time, media
    changes and write protection, booting from a USB disk, and handles on
    an unplugged volume failing at once (they read what is cached; writes
    fail).
11. **Standard controls, menus and dialogs.** user32's `BUTTON`, `STATIC`,
    `EDIT`, `LISTBOX`, `COMBOBOX`, `SCROLLBAR`, menus and accelerators,
    dialogs from resources (`DialogBox`, `CreateDialog`,
    `IsDialogMessage`), `MessageBox`, the clipboard.
    *Exit:* C programs compared with Windows (notification order, control
    return values); screenshots.
    *(done)* Part 1, the controls: user32's `Button`, `Static`, `Edit`,
    `ListBox`, `ComboBox` (simple, drop-down, drop-down list, with its
    `ComboLBox` list a child of the desktop) and `ScrollBar` classes,
    registered as system classes with an ANSI and a Unicode procedure
    each; windows' own scroll bars (WS_HSCROLL, WS_VSCROLL) and the
    scroll functions; the caret; `GetDialogBaseUnits`; gdi32's
    `EnumFontFamilies(Ex)`; `DrawFocusRect`. Six C programs (`ctlbutton`,
    `ctlstatic`, `ctledit`, `ctllist`, `ctlcombo`, `ctlscroll`) print every
    notification, WM_CTLCOLOR*, owner-draw message and the messages each
    control sends itself, with every return value, and match Windows in
    all four builds, as does `fontenum`; the GUI test's `controls` and
    `controls-dropped` scenes show every control in its main states, drawn
    with the piece 7 theme (ARCHITECTURE lists how the look differs from
    Windows on purpose). Part 2: menus (the data calls, MENU and MENUEX
    templates, the menu bar in the non-client area, `TrackPopupMenu(Ex)`,
    the menu loop with keys and the mouse, Alt, F10 and mnemonics, the
    system menu), accelerators, dialogs from templates (`DialogBox`,
    `CreateDialog`, the `Indirect` forms, `DefDlgProc`, dialog units
    from the template's font), the dialog manager (`IsDialogMessage`:
    Tab, arrows, Return, Escape, mnemonics, the default button, nested
    DS_CONTROL dialogs), `MessageBox(Ex)` and `MessageBoxIndirect`, the
    clipboard (in the kernel's window manager, text formats made from
    one another, delayed rendering, listeners and viewers, between
    processes) with kernel32's moveable memory and the edit control's
    cut, copy and paste. Ten more C programs (`menudata`, `menutrack`,
    `accel`, `dlgcreate`, `dlgkeys`, `dlgmodal`, `msgbox`, `globalmem`,
    `clipbrd`, `ctlclip`) match Windows in all four builds (`menutrack`
    and the dialog keyboard tests only when the host's keyboard and mouse
    are idle, else not compared); the GUI test's `menus`, `menus-system`,
    `dialog`, `msgbox-info`, `msgbox-question` and `msgbox-error` scenes
    show a menu bar with an open popup and submenu, the system menu, a
    dialog from a resource template with the focus in an edit control,
    and three message boxes. Left out (STATUS, Partial): ComboBoxEx and
    the common controls, menu scrolling and drag and drop, the clipboard's
    bitmap and metafile formats.
12. **Terminal and Notepad.** The Terminal hosts consoles (the console
    functions Phase 4 deferred: cursor, colours, scrolling, several
    consoles) and a user-mode command shell; Notepad on the `EDIT`
    control with the common file dialogs.
    *Exit:* scripted sessions (QMP typing, screenshots, files written).
    *(done)* Consoles are kernel
    objects with screen buffers kept by `opos-console` (`win/console`,
    no_std, Windows 11's rules measured with probes); a console of its own
    (CREATE_NEW_CONSOLE, AllocConsole, a console program started by a GUI
    one) is shown by a Terminal (`terminal.exe`, one window per console,
    Op Mono with the box-drawing and block characters U+2500-U+259F added
    to it) that kernel32 starts. The deferred console functions are in:
    the cursor, attributes and colours, fills, buffer sizes and windows,
    ScrollConsoleScreenBuffer, Read/WriteConsoleOutput and their
    character and attribute forms, GetConsoleScreenBufferInfoEx and
    SetConsoleScreenBufferInfoEx, several screen buffers, modes, titles,
    Ctrl+C and Ctrl+Break delivery with process groups, and the VT
    subset (SGR, cursor movement, erasing, scroll margins, the alternate
    screen); five C programs (`conout`, `conscroll`, `convt`, `conbufs`,
    `conctrl`) compare them with Windows byte for byte. `opsh.exe` is
    OpOS's own command shell (cd, dir, type, echo, set, cls, copy, del,
    md, rd, title, exit; programs with arguments, `|`, `<`, `>`, `>>`,
    `2>`, `%ERRORLEVEL%`; its differences from cmd are listed in
    ARCHITECTURE.md). The GUI test opens the Terminal from the launcher,
    types commands (a pipe and redirections writing files, `dir`, a
    console program's colours, cursor moves and scrolling, 300 lines
    scrolled) and compares screenshots. Part 2: `comdlg32.dll`
    (`win/comdlg32`) has GetOpenFileName, GetSaveFileName, GetFileTitle,
    FindText, ReplaceText (A and W) and CommDlgExtendedError on user32's
    dialog manager, with Windows's control ids; `cdlgfile` (over 40 cases
    of the old-style dialog, the one Windows lets a program drive without
    writing the registry: errors, default extensions, offsets, titles,
    filters, the prompts, buffers too small, the current directory) and
    `cdlgfind` (every control of Find and Replace, their flags and
    errors) match Windows byte for byte; the Explorer style's hook
    templates, CDN_* and CDM_* follow the documentation. `notepad.exe`
    (`desktop/notepad`) edits text in user32's EDIT control with Windows
    Notepad's menus and keys (Open, Save, Save As with an Encoding box,
    Undo, Cut, Copy, Paste, Find, Replace, Go To, Word Wrap, a font,
    zoom, a status bar), asks before unsaved changes are lost, reads
    UTF-8 with or without a byte order mark, UTF-16 and the ANSI code
    page with any line endings, and saves new files as UTF-8 with CR LF.
    It is pinned in the dock; opsh starts it with a file
    (`notepad file.txt`) without waiting, as cmd does. The caret blink
    time became the desktop's. The GUI test types into Notepad, saves
    through Save As and checks the file's bytes, opens it through Open,
    finds, cuts and pastes, sees the question on closing, and starts it
    through opsh (eight new screenshots). Left: selecting and copying
    text in the Terminal, re-wrapping lines when a buffer's width
    changes, batch files.
13. **File Manager, Image Viewer, Calculator.** Image decoding of BMP, PNG
    and baseline JPEG (own decoders).
    *Exit:* scripted sessions; decoders tested on the host against images
    with known pixels.
    *(done)* `opos-image` (`desktop/image`,
    no_std) decodes BMP (every header from the 12-byte core one to V5, 1
    to 32 bits, RLE4, RLE8, bit fields, both row orders), PNG (every
    colour type and depth, PLTE, tRNS, the five filters, Adam7) over its
    own inflate with every CRC, the zlib header and Adler-32 checked, and
    baseline JPEG (Huffman, 4:4:4, 4:2:2, 4:2:0 and other sampling
    factors, restart markers, separate scans, greyscale, YCbCr, RGB) into
    straight or premultiplied BGRA; progressive and arithmetic-coded
    JPEGs are refused with an error. Where a format leaves a choice the
    decoders do what Windows's (WIC) does, measured with a probe
    (`desktop/image/tools/wicimg.c`). The 23 host tests check files made
    with known pixels by the tests' own encoders and by Windows's
    encoders: BMP and PNG decode to them exactly, JPEG stays within 4 per
    channel of Windows's decoding of the same 14 files (measured: at most
    3); every truncation and 144,000 mutated files give errors without a
    panic or an allocation beyond the limits (16384 pixels each way, 2^25
    in all by default). A 1920x1080 image decodes natively in 1.4-2.2 ms
    (BMP), 22 ms (PNG) and 13 ms (JPEG 4:2:0). The three apps are no_std
    Rust on `desktop/winapp`, pinned in the dock, with what they decide in
    `opos-applib` (`desktop/applib`), tested on the host: the
    Calculator's exact decimal arithmetic (32 significant digits, 16
    shown; checked against 128-bit integers, long division and known
    roots), its keys and rules, the File Manager's order, sizes, dates,
    names and paths, and the viewer's shrinking (exact area averaging,
    checked against a direct 2-D reference). `files.exe` browses drives
    and folders in a sortable list (a small list view on an owner-drawn
    list box, shared with Task Manager), opens files by a small
    association table (images in the viewer, text in Notepad, programs
    run), makes, renames in place, deletes (asking first) and copies, cuts
    and pastes files through the clipboard as Windows's Explorer does
    (CF_HDROP with "Preferred DropEffect"); `viewer.exe` shows BMP, PNG
    and JPEG fit to the window (never enlarged) or at 100 %, steps through
    its folder, opens files through comdlg32's Open dialog and says in a
    message box why it cannot open a file;
    `calc.exe` is a standard-mode calculator typed into from the keyboard,
    with copy and paste. The GUI test opens the File Manager from the
    launcher, browses into a folder, makes, renames and deletes folders,
    copies and moves files (and the harness reads the disk afterwards),
    opens a text file in Notepad and a JPEG in the viewer from it, steps
    to the next pictures and a broken one, opens another picture through
    the Open dialog, and types sums into the Calculator: 15 screenshots.
    Left: gdi32's `LoadImage` from files (user32 has no `LoadImage` or
    `LoadBitmap` yet, and Windows keeps a file's own bit depth for
    LR_CREATEDIBSECTION, which a decoder to 32 bits does not), drag and
    drop between programs, file icons and thumbnails.
14. **Settings and Task Manager.** The process list and CPU times
    (`NtQuerySystemInformation` classes, `GetProcessTimes`), ending
    programs, display and theme settings kept in the registry.
    *Exit:* scripted sessions.
    *(done)* The kernel times every
    thread exactly, its user-mode part at the user/kernel transitions (a
    TSC read at each); process and thread ids follow Windows's (steps of
    4; 0 idle, 4 System); handles keep the access they were granted, and
    `OpenProcess`, `TerminateProcess` on another process and the query
    services check it. `NtQuerySystemInformation` gives Windows's
    SystemBasicInformation, SystemPerformanceInformation,
    SystemProcessInformation (its entries, thread entries and extension,
    its order) and SystemProcessorPerformanceInformation, with the lengths
    Windows accepts; kernel32 adds `GetProcessTimes`, `GetThreadTimes`,
    `GetSystemTimes`, `K32EnumProcesses`, `K32GetProcessMemoryInfo`,
    `K32GetPerformanceInfo`, `GlobalMemoryStatusEx`,
    `QueryFullProcessImageName` and the image-name functions, and
    `psapi.dll` forwards to them; `procinfo.c` and `cputimes.c` compare
    them with Windows byte for byte (printing relations where ids, times
    and sizes differ). Task Manager (`taskmgr.exe`) lists the processes
    in an owner-drawn list box with CPU, memory and threads, sorted by any
    column and sampled once a second, draws CPU and memory graphs with
    gdi32, finds a process by its typed name and ends it. Settings
    (`settings.exe`) chooses the wallpaper (four), the accent colour (six)
    and whether windows animate, keeps them under
    `HKCU\Software\OpOS\Desktop` and applies them at once (the shell
    redraws, user32's controls in every program take the accent, the
    compositor stops animating), and shows the display's size and the
    system's processors, memory, version and up time. Both are pinned in
    the dock. The GUI test finds a program in Task Manager's list and
    ends it (answering the box that asks first), then chooses a wallpaper, an accent and no animations,
    restarts the shell and sees them kept, and restores the defaults.
    Left: a light theme (the theme has none; built in Phase 6 piece
    10b).
15. **Second display back end and the exit tests.** virtio-gpu in 2D
    mode (scan-out resource, transfers and flushes of damaged rectangles,
    a hardware cursor plane) behind the same display interface; real
    MSVC and MinGW GUI programs (a window with a menu, a dialog program, a
    GDI drawing program) open windows; frame-time tests at 60+ fps; a
    review of the phase.
    *Exit:* Phase 5's exit criteria.
    *(virtio-gpu part done)* The driver (on the modern virtio-pci
    transport, now shared with virtio-blk) sends the control queue's
    commands in batches with the last one fenced and drives the cursor
    queue; error responses come back naming the command and its place in
    the batch. The display device takes virtio-gpu when there is no
    firmware framebuffer or the framebuffer is the virtio-gpu's own
    (`virtio-vga`), in the firmware's mode, else the device's preferred
    one; a virtio-gpu next to another adapter leaves the screen where it
    is. A present copies the damaged rectangles into the scan-out's
    backing, then transfers and flushes each of them; a display thread
    flushes the console's rows; the kernel moves the hardware cursor
    plane where the raw input thread puts the cursor, and the compositor
    uses the plane when the display offers one. Modes are not changed
    (display events are logged, the screen keeps its size), and a device
    that dies is not replaced by the framebuffer while the system runs.
    The desktop step of `cargo xtask test` runs on both back ends against
    the same reference images (the harness draws the plane, which QEMU's
    screendump leaves out, where the kernel reports it); kernel
    self-tests cover the command paths and error responses. In QEMU,
    with both steps under the same host load, presenting the GUI test's
    animation took 0.34 ms a frame on virtio-gpu against 0.18 ms on the
    framebuffer (the device's transfers and flushes 0.17 ms), a whole
    frame 1.21 against 0.92 ms; no tick missed on either.
    *(real programs and frame-time tests done)* Three ordinary Win32 GUI
    programs (`desktop/tests/apps`, nothing of OpOS in them): Orbits, a
    GDI animation; Swatches, a window with a menu, accelerators, an About
    box and a question before closing; Order, a dialog with a message box.
    Drivers in `win/tests/c` (`app*.c`) start each, built four ways, on
    Windows and on OpOS, work it with messages and print what it did and
    drew (Orbits' frames as hashes of rows), byte for byte the same; the
    GUI test starts them from the launcher and opsh, drives them by keys
    and the mouse, and compares six screenshots on both back ends. They
    found: `wsprintfA`/`W` and `IsDBCSLeadByte(Ex)` missing, the `#` flag
    with a width placed wrong, SetWindowText of another process's window
    sending WM_SETTEXT (Windows sets the text), `/MD` GUI programs failing
    to start (`_get_narrow_winmain_command_line` and the wide one missing
    from the CRT), the edit control ignoring the mouse wheel (Notepad
    did not scroll), and ellipses drawn differently from Windows's
    Bézier polygons (outlines a pixel apart: left out of the comparison).
    Frame-time tests (OPOS-METRIC `frame_time`: frames, ticks missed,
    fps, compose times, and how many frames showed something new) cover
    the compositor's and the theme's animations, the dock, toasts and
    the launcher, a real program's GDI animation, a drag and a size of
    60 paced mouse moves, opening, minimizing, restoring and closing real
    programs, and Notepad scrolled by the wheel. On a busy host under
    TCG the animation, the dock, toasts, minimizing and restoring, the
    GDI animation (Orbits at 58-59 fps by its own count), the drag and
    the scroll reach 60.0 fps with no tick missed; sizing 55-58 fps;
    opening and closing windows (16-53 fps) and the launcher's pop
    (24-27 fps) do not, their frames drawing whole windows scaled, faded
    and blurred in 13-45 ms. The slow spots worked on, measured A B C C
    B A on one host load: gdi32 copies and fills rows with SSE2 (TCG runs
    `rep movsb` a byte at a time), which took Orbits from 17.6 to 58-59
    fps and the Terminal's slowest redraw from 56-63 to 7-14 ms; a glass
    layer's blurred backdrop is kept while nothing below it changes,
    which halves composing where a program draws under its own glass
    caption (5.6 to 3.0 ms) but cannot help the launcher's pop, whose own
    shadow under its glass changes every frame.
    *(review done)* A correctness review of the whole phase (the kernel's
    window manager and GUI system calls, the drivers, the compositor,
    graphics, theme, shell and font, the image decoders fuzzed with a
    generator of our own, user32 and its controls, gdi32, comdlg32, the
    console, the apps and the harness) found and fixed 28 faults, each
    with a test that failed first where one could be made: among them a
    message to another process that overran its heap, owner loops and deep
    window trees that hung or overflowed the kernel, surfaces unmapped
    under a spin lock (a TLB shootdown that could never be answered), a
    USB report descriptor that panicked the interrupt path, DIB transfers
    out of their buffers, double frees and panics in the dialogs and
    controls, quadratic and cubic loops on a program's input, hostile
    fonts, and colours of one kind of JPEG; the C tests that varied with
    the host are deterministic or say when they cannot be compared. What
    it found and left is in [STATUS.md](../STATUS.md#review-of-phase-5).
    *Exit criteria:* GUI `.exe` files (ordinary MSVC and MinGW programs)
    open windows and behave as on Windows, compared byte for byte and by
    screenshots. The frame-time tests reach 60 fps under TCG for the
    animations that run while a person works (the compositor's and the
    theme's animations, the dock, toasts, minimizing and restoring into
    the dock, a program's GDI animation, dragging, scrolling); sizing
    reaches 55-60, and opening and closing windows (16-60 across the
    runs), minimizing and restoring a program's window in place (46-60)
    and the launcher's pop (24-51) do not always, their frames composing
    whole windows scaled, faded and blurred in 13-45 ms under emulation. The same pop frame composed
    natively on the build PC (the same `opos-gfx` code, 1280 x 800) takes
    2.4 ms on average (3.1 ms at most), against 34-38 ms under TCG: about
    fifteen times, which puts every frame well inside 16.7 ms at native
    speed. OpOS has not run on hardware, so this rests on that
    measurement, not on a run.

**Change to the original plan:** the GPU compositor moves to Phase 8.
Compositing on a GPU needs a GPU driver and OpOS's own graphics layer,
which are Phase 8's work; Phase 5 keeps the compositor's renderer behind
an interface so that the switch does not touch the window manager or the
programs, and adds virtio-gpu's 2D mode as a second display back end
(piece 15). (That interface was not built in Phase 5: Phase 8's first piece
makes it.)

## Phase 6: networking (done)

virtio-net and Intel Ethernet drivers, TCP/IP (ARP, IPv4/IPv6, TCP, UDP, DHCP,
DNS), Winsock subset, App Store/installer, and what Phase 5 left.

The design these pieces follow (why the stack runs in the kernel, the
network devices, buffers, the network thread, locking and timers, sockets
as AFD file objects behind Winsock, name resolution, the limits that hold
against hostile packets, how the tests reach a network, what is measured)
is in [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6). Each piece is
one session of work and ends with its own tests passing in QEMU under
`cargo xtask test`, 0 compiler warnings, STATUS.md updated and a commit.
The protocols live in no_std crates tested on the host first, as OpFS and
the compositor are: scripted exchanges written out packet by packet, two
stacks joined by a simulated link that loses, duplicates, reorders and
delays (seeded, so every failure can be replayed), and mutated packets that
must give errors without a panic, a loop or an allocation beyond the
limits. In QEMU the stack meets two peers: QEMU's user-mode network
(slirp, an independent TCP/IP implementation that reaches the host's own
sockets) and the harness's own frame-level peer on a `-netdev stream`
socket, which sends exact frames, loses and reorders only where a script
says so, and serves DHCP, DNS and router advertisements deterministically.
Nothing is installed on the host. Winsock is tested as user32 and gdi32
are: C programs, built four ways, whose output is compared byte for byte
with Windows. Throughput and latency are OPOS-METRIC figures; they never
fail the suite.

1. **virtio-net, the network device interface and the test network.**
   *Done.* The kernel's random numbers: an entropy pool fed by RDSEED, RDRAND and
   TSC jitter drives a ChaCha20 generator (RFC 8439) in a new crate,
   `opos-crypto` (`crypto/`, no_std, tested on the host against the RFC's
   vectors); the stack needs it for sequence numbers, ports, DNS ids and
   DHCP transaction ids, and `RtlGenRandom` and `BCryptGenRandom` move to
   it through a system service (today they use RDRAND or, without it, a
   generator that is not secure). `kernel/src/drivers/net.rs`: the network
   device interface (receive and transmit rings of DMA buffers, the MAC
   address, link state, the multicast filter, offloads) and the list of
   interfaces; the `net` kernel thread that drains them. virtio-net on the
   shared virtio 1.x transport: one receive and one transmit split queue,
   MSI-X, the MAC and link status (VIRTIO_NET_F_STATUS), interrupts
   suppressed while the thread drains the queues; no offloads yet. The
   harness: every QEMU run names its network devices (the q35 machine
   otherwise adds an e1000e on slirp to every run: runs that need no
   network get `-nic none`), and `xtask/src/netpeer/` is the frame-level
   peer on `-netdev stream`, with its own encoders and decoders written
   apart from the stack's. The kernel shell's `net` command lists
   interfaces and counters.
   *Exit:* kernel self-tests against the peer: frames of every length from
   14 to 1514 bytes received and from 60 to 1514 sent, byte for byte, a
   burst of 20,000 frames each way (the rings wrap; nothing is lost on a
   stream link), the link taken down and up with QMP `set_link`, a
   device-reported length larger than its buffer (made by a test hook)
   refused and counted; host tests of ChaCha20 and
   of the peer's framing; OPOS-METRIC `net_frames` (frames and MB a
   second each way, interrupts per thousand frames).
   *Built as planned, with these differences:* there was no
   `BCryptGenRandom` to move, so a small `bcrypt.dll` was added (the RNG
   provider only, compared with Windows by `bcryptrng.c`); `OpGenRandom`
   is system service 90. The peer runs on the kernel self-tests' machine
   (and the shell's, for `net`); the network step with slirp and both
   device models comes with pieces 2 and 9. The peer's verdicts go back
   on the serial port with their length, and are asked for again when
   QEMU's serial input cut them short (the kernel's UART now interrupts
   at 14 bytes or on its timeout). Tests also cover frames under 60 bytes
   sent (padded), 13- and 1515-byte frames refused, lengths shorter than
   a header and buffers the device does not hold, and 500 round trips
   through the peer's echo (OPOS-METRIC `net_frame_rtt`). Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6).
2. **IPv4, ARP, ICMP, UDP, DHCP and loopback.** *Done.* The stack's crate
   `opos-net` (`net/stack`, no_std with alloc, `#![forbid(unsafe_code)]`)
   and its kernel side (`kernel/src/net/`): Ethernet II; ARP (RFC 826) with
   a bounded cache, a few packets held per address being resolved,
   announcements and conflict probes (RFC 5227); IPv4 (RFC 791 and 1122:
   every header field checked, TTL 128 as Windows, a routing table by
   longest prefix, fragmentation, reassembly within the limits of the
   design); ICMP (echo, destination unreachable, time exceeded, errors
   rate-limited); UDP (RFC 768); the loopback interface (127.0.0.0/8); and
   the DHCP client (RFC 2131 and 2132: discover, offer, request,
   acknowledge; renewing at T1, rebinding at T2, expiry, NAK, DECLINE after
   a conflict, INIT-REBOOT with the last address), which keeps its results
   where Windows keeps them
   (`HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\{GUID}`),
   as static configuration is read from there. UDP sockets inside the
   kernel for the tests; `ping` in the kernel shell.
   *Exit:* host tests: hand-made packets for every header rule, fragments
   in every order (overlaps drop the datagram), the DHCP client's states on
   simulated time, and a million mutated packets of each protocol; kernel
   tests against the peer (ARP both ways and a conflict, ping both ways,
   UDP echo, fragments, ICMP errors, and DHCP with leases of a few seconds:
   lease, renew, rebind, expiry, NAK) and against slirp (a lease of
   10.0.2.15, UDP to the harness's echo service on the host through
   10.0.2.2); OPOS-METRIC `net_ping` and `net_udp_rr` (round trips),
   `net_dhcp` (link up to lease).
   *Built as planned, with these differences:* the network step
   (`cargo xtask nettest`, also run by `cargo xtask test`) is a machine of
   its own with two devices, one on the peer and one on slirp, and a UDP
   echo service of the harness on 127.0.0.1; it runs twice, virtio-net on
   the peer and the e1000e on slirp, then the other way round. The tests
   of pieces 1 and 9 stay on the self-tests' machine and keep the stack
   off the devices they drive. Each
   interface also gets its LUID, GUID and registry keys (piece 1 left
   them): Windows's values and places, OpOS's own `OpOSMacAddress` to find
   the adapter's key again. Conflict detection uses Windows's values
   (three probes a second apart, the address used a second after the
   last) rather than RFC 5227's random waits, and an address in use is
   defended without ever being given up. Datagrams with the reserved flag
   or a source route are dropped (Windows would deliver a source-routed
   one). ICMP errors: a bucket of ten, one more each 100 ms (Windows's
   figure is not visible). Redirects are ignored. The DHCP client sends
   no RELEASE or INFORM, counts a lease from the REQUEST that got it, and
   gives up INIT-REBOOT after two tries. The socket buffers' memory is
   the stack's own bounded limits, not yet charged to processes (piece
   5). Also tested: the shell's `ping` (Windows's output), a lease's
   values in the registry, an offered address another host answers for
   (declined), INIT-REBOOT after the link goes down and up, two stacks on
   a lossy simulated link, and the loopback interface without a device.
   Details in [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6).
3. **TCP: connections and reliable transfer.** *Done.* RFC 9293's state machine
   (simultaneous open and close, TIME_WAIT, the rules for RST),
   sequence checks with RFC 5961's challenge ACKs, initial sequence
   numbers by RFC 6528, ephemeral ports by RFC 6056 from Windows's range
   49152-65535, the retransmission timer of RFC 6298 with Windows 11's
   values (1 s initial, 300 ms minimum), SYN retransmitted four times as
   Windows does, the flow-control window and persist probes, delayed ACKs
   (every second segment, 40 ms, as Windows 11), Nagle, keep-alives, the
   MSS option, a bounded listen backlog and SYN queue; TCP sockets inside
   the kernel. IPv4 only until piece 8, but every structure takes
   addresses of either family. Congestion control is RFC 5681's slow start
   and congestion avoidance, behind an interface piece 4 extends.
   *Exit:* host tests: two stacks joined by the simulated link (losses,
   duplicates, reordering, delay; thousands of seeded runs) deliver
   byte-exact streams both ways and close cleanly; scripted cases for
   every state and RST rule (the segments sent and expected, written
   out); mutated segments; kernel tests against the peer's scripted TCP
   (losses it chooses, a zero window, RSTs in and out of the window) and
   through slirp to the harness's TCP services on the host (echo, a 64 MiB
   source and sink); OPOS-METRIC `net_tcp` (MB a second each way: loopback
   and through slirp) and `net_tcp_connect` (connections a second on
   loopback).
   *Built as planned, with these differences:* the initial congestion
   window is RFC 5681's two to four segments (Windows's ten comes with
   CUBIC in piece 4), and a timeout sends again from the first
   unacknowledged byte (go-back-N, until SACK). Where `netsh` shows no
   value the documented defaults of the `Tcpip\Parameters` values are
   used, not measured: data retransmitted five times, a SYN-ACK twice,
   TIME-WAIT 120 s, FIN-WAIT-2 120 s, keep-alives after two hours, then
   ten a second apart. A SYN to a full backlog (200 at most) is refused
   with a RST, as Windows is said to (not measured); half-open
   connections are 1,024 for the stack, the oldest dropped first.
   Challenge ACKs: a bucket of ten, one more each 500 ms (RFC 5961's
   example; Windows's figure is not visible). Ephemeral ports by RFC
   6056's first algorithm (random), as UDP's. ICMP unreachable ends a
   connection only in SYN-SENT (RFC 5461); TCP's datagrams go with DF
   clear until path MTU discovery (piece 4). Loopback's MSS is 65,495
   (its MTU of 65,535 less 40), so with a 64 KiB window and
   no window scaling one segment is in flight there. The two-stack test
   allows fifteen retransmissions rather than five, since over 2,000
   seeds one segment lost six times running is expected, and checks that
   every recovery mechanism ran. `net_tcp` is measured on loopback with
   both directions at once and through slirp; the peer's sink as a
   throughput figure and processor time per MB are left for piece 4. The
   shell's `net` lists TCP connections and counters. Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6).
4. **TCP: throughput and recovery.** *Done.* Window scaling and timestamps (RFC
   7323; timestamps answered but not offered, Windows's "allowed"), SACK
   (RFC 2018) with SACK-based loss recovery (RFC 6675) and proportional
   rate reduction (RFC 6937), CUBIC (RFC 9438, Windows's default) in fixed
   point with HyStart++ (RFC 9406) and an initial window of ten segments
   (RFC 6928), RACK-TLP (RFC 8985, which Windows 11 uses), path MTU
   discovery (RFC 1191, checking ICMP against the connection as RFC 5927
   says), receive-window auto-tuning; checksum offload in virtio-net
   (VIRTIO_NET_F_CSUM and F_GUEST_CSUM) and merged receive buffers.
   *Exit:* host tests: the simulated link at several delays and loss rates
   (throughput within stated bounds of the model; CUBIC's window against
   the RFC's equation; SACK blocks and each recovery step scripted); kernel
   tests with the peer (chosen losses, a path MTU of 1280 announced by
   ICMP) and through slirp; OPOS-METRIC throughput before and after,
   measured A B B A, and retransmissions per MB.
   *Built as planned, with these differences:* segments in flight are a
   scoreboard (one record per segment), so a peer without SACK gets
   NewReno on it with PRR instead of the window's inflation, and a
   timeout resends what the scoreboard marks lost (all of it) rather than
   going back by bytes. D-SACK (RFC 2883) is sent as well as read: RACK's
   reordering window widens on it. Tail-loss probes run only with SACK
   agreed (RFC 8985 needs it), and a probe that repaired a loss reduces
   the window. HyStart++ runs in the first slow start only (RFC 9406's
   advice), not after a timeout. A path MTU below 576 is ignored (RFC
   1191 allows 68; ARCHITECTURE's rule for hostile ICMP), an MTU of 0
   picks RFC 1191's next plateau, and path MTUs are kept per destination
   for 10 minutes. Auto-tuning grows buffers up to 16 MiB within a budget
   of 64 MiB for the whole stack; charging buffers to processes comes with
   piece 5's sockets. Loopback computes and checks no TCP checksum.
   virtio-net negotiates VIRTIO_NET_F_CSUM and F_GUEST_CSUM, but QEMU
   offers them only over a backend that carries virtio's header (tap),
   which the harness cannot use without installing a TAP driver: over
   `user` and `stream` the checksum paths are written and checked by
   their parsing rules but not run; merged buffers run in every test and
   are forced by `net_virtio_merged_buffers` (256-byte buffers). TCP's
   checksum is offloaded on the e1000e, which found a fault in piece 9's
   driver: QEMU counts the padding of a frame under 60 bytes as part of
   the segment, so such frames now get their checksum in software
   (`net_checksum_offload` gained the short frames, failing first). The
   kernel tests cover chosen losses with and without SACK, window scaling
   and path MTU against the peer; timestamps, TLP, RACK's timer and the
   recovery steps are covered by the host tests only (the peer does not
   speak timestamps, and slirp speaks neither SACK nor scaling). Several
   host tests were written alongside the code rather than before it. A
   WIP measurement commit (the peer's sink and the per-MB figures) gave
   the A builds. Measured A B B A: loopback 30% faster with a quarter
   less processor time per MB; the QEMU links (no loss, the peer's and
   slirp's windows unscaled) level, except the peer's sink on
   virtio-net, 13% lower with the window always full; connections on
   loopback 14% slower, since opening one scans every socket (piece 3's
   design) and a connection is larger now: indexing sockets by port is
   left for later. Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6).
5. **Sockets and ws2_32's Berkeley calls.** *Done.* AFD endpoints: a socket is a
   file object (`\Device\Afd\Endpoint`), so a SOCKET is an NT handle that
   works with CloseHandle, DuplicateHandle, inheritance, waits,
   ReadFile/WriteFile and completion ports as on Windows; OpOS's own
   control codes in `opos_winabi::afd` through `NtDeviceIoControlFile` (no
   new system calls); requests that wait are `io::Irp`s; socket buffers
   are charged to the process. `ws2_32.dll` (`win/ws2_32`, with Windows's
   ordinals) and `wsock32.dll` forwarding to it: WSAStartup and WSACleanup,
   socket, bind, listen, accept, connect, send, recv, sendto, recvfrom,
   shutdown, closesocket, getsockname, getpeername, the common options
   (SO_REUSEADDR and SO_EXCLUSIVEADDRUSE with Windows's meaning, SO_LINGER,
   SO_RCVBUF, SO_SNDBUF, SO_RCVTIMEO, SO_SNDTIMEO, SO_KEEPALIVE,
   SO_BROADCAST, SO_ERROR, SO_TYPE, TCP_NODELAY), ioctlsocket (FIONBIO,
   FIONREAD, SIOCATMARK), select with Windows's `fd_set`, blocking and
   non-blocking calls with Windows's errors, the byte-order and address
   conversions (`inet_addr`, `inet_ntoa`, `inet_pton`, `inet_ntop`),
   WSAGetLastError.
   *Exit:* C programs (`sock*.c`) on 127.0.0.1 and against the harness's
   services print, in all four builds, what they print on Windows: each
   call's result and error in order, both ends of connections in one
   program and between processes (a socket handle inherited), select's
   sets, graceful and abortive closes, linger; kernel tests of the control
   codes with hostile arguments; OPOS-METRIC `winsock_loopback` (a C
   program's MB a second and round trips, on OpOS and on Windows, reported
   side by side, not compared).
   *Built as planned, with these differences:* the control codes are
   BIND, CONNECT, LISTEN, ACCEPT, RECV, SEND, SHUTDOWN, GET_NAME,
   GET_PEER, GET_OPTION, SET_OPTION, POLL, CLOSE and INFO (event select,
   the address list and the other waiting requests come with piece 6);
   readiness is read from the stack when a poll asks, and the stack lists
   the sockets that changed for the kernel's service to move their
   requests on (`Stack::take_ready`). The stack learnt Windows's
   SO_REUSEADDR and SO_EXCLUSIVEADDRUSE sharing rules for a second bind
   (measured: a second socket with SO_REUSEADDR where the first has not is
   WSAEACCES, both with it share, anything else is WSAEADDRINUSE), one
   ICMP error reported per datagram sent (up to 16 kept), sending to port
   0, peeking and disconnecting a datagram socket. SO_RCVBUF and SO_SNDBUF
   are kept as set and charged (a value above 64 KiB grows the stack's
   buffers, up to 4 MiB; a smaller one leaves them), all sockets together
   at most an eighth of memory. As on Windows, a send is taken whole
   (into the endpoint, beyond what the stack's buffer takes) while less
   than SO_SNDBUF is held, and the sends held still go after a graceful
   close; SO_LINGER's timeout waits for them to reach the stack. OOB data is not kept (SIOCATMARK is always
   1, MSG_OOB sends are refused), SO_DONTROUTE and SO_DEBUG are kept and
   do nothing, as on Windows. wsock32's getsockopt and setsockopt pass
   the call on (Winsock 1.1's IP-level numbers matter once there are
   IP-level options). The kernel tests of hostile arguments are a program,
   `w32afd.exe`, that calls `NtCreateFile` and `NtDeviceIoControlFile`
   itself (kernel test `sockets_refuse_hostile_arguments`); the C tests'
   harness gives OpOS a virtio-net device on slirp and the programs the
   host's UDP echo and TCP service in `netsvc.txt`. Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#sockets-afd-endpoints-piece-5-built-the-endpoints-their-control-codes-and-the-poll-piece-6-event-select-and-the-other-waiting-requests).
6. **Winsock's asynchronous calls and mswsock.** WSASocket, WSASend,
   WSARecv, WSASendTo and WSARecvFrom with events, completion routines and
   completion ports; WSAGetOverlappedResult; CancelIo(Ex) on sockets;
   SetFileCompletionNotificationModes; WSAEventSelect and
   WSAEnumNetworkEvents; WSAAsyncSelect (window messages posted by a
   helper thread of ws2_32); WSAPoll; WSAIoctl (extension function
   pointers, SIO_KEEPALIVE_VALS, FIONBIO, FIONREAD, SIO_ADDRESS_LIST_SORT);
   WSADuplicateSocket; WSAEnumProtocols; `mswsock.dll`: AcceptEx,
   GetAcceptExSockaddrs, ConnectEx, DisconnectEx, TransmitFile,
   WSARecvMsg and WSASendMsg.
   *Exit:* C programs compared with Windows: the order of completions and
   network events, what each call reports while pending, after a cancel
   and after the peer closes; an IOCP echo server on AcceptEx serving many
   clients at once; WSAAsyncSelect's messages in a window's log.
   *Built as planned, with these differences:* the kernel's new control
   codes are EVENT_SELECT, ENUM_EVENTS, ACCEPT_INTO (AcceptEx),
   CONNECT_EX, DISCONNECT (DisconnectEx and TransmitFile's end) and
   KEEPALIVE_VALS; overlapped receives and sends are RECV and SEND with
   a vector of WSABUFs and an "overlapped" flag (a non-blocking socket's
   overlapped request waits instead of failing). WSAEventSelect's record
   is kept in the kernel and follows Windows's measured rules (FD_READ
   again after a read that leaves data, FD_WRITE after a send that would
   block once all that was sent is acknowledged, FD_CLOSE when the
   peer's FIN arrives, data unread or not, accepted sockets inheriting
   the selection). WSAAsyncSelect is not WSAEventSelect plus a thread:
   ws2_32's helper thread waits on the kernel's POLL over every socket
   selected that way and keeps Windows's re-enabling rules itself (an
   event posted once until its re-enabling call). TransmitFile is
   mswsock's own code: it reads the file into a buffer and sends head,
   file and tail as one SEND (at most 64 MiB a call). The extension
   functions WSAIoctl hands out are mswsock's exports without names
   (measured: they are not its named exports, and ConnectEx,
   DisconnectEx, WSARecvMsg and WSASendMsg have no names).
   SIO_ADDRESS_LIST_SORT is WSAEINVAL on an IPv4 socket, as on Windows,
   and sorts an IPv6 socket's list in RFC 6724's order with the
   resolver's code; WSAEnumProtocols lists the TCP/IP
   provider's TCP and UDP entries over IPv4 and IPv6 (Windows also lists
   layered RSVP entries). Built before piece 8 and rebased onto it:
   AcceptEx, ConnectEx and the message calls take IPv6 and dual-stack
   sockets. The stack gained small
   accessors for the endpoints (per-connection keep-alive times for
   SIO_KEEPALIVE_VALS, whether the peer's FIN came, the bytes in a send
   buffer, the loopback queue's length); a receive that would wait, and
   a poll, run the loopback queue first, as Windows delivers on loopback
   within the send. Found, not fixed (the stack's, for a later piece): on loopback a small
   send can wait for the delayed acknowledgment of the one before it
   (Nagle), where Windows delivers at once; two cases of `sockovl.c` wait
   for the data before their receive. Not done: GetAddrInfoExW with an
   OVERLAPPED still finishes before it returns (piece 7). Found and
   fixed outside the plan, as the desktop test failed now and then: user32
   gave a window holding the mouse capture no double clicks (a list box
   holds it from a click's down to its up, and a double click's second
   down can be queued before the up is handled; `insend.c`'s new case
   is not yet compared with Windows, the host being in use). Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#winsock-and-iphlpapi-piece-5-built-ws2_32s-berkeley-calls-and-wsock32-piece-6-the-asynchronous-calls-and-mswsock).
7. **Name resolution.** *Done.* `opos-dns` (`net/dns`, no_std): DNS messages (RFC
   1035, AAAA by RFC 3596, EDNS(0) by RFC 6891) parsed as hostile input,
   and the stub resolver: random ids and source ports (RFC 5452), answers
   accepted only from the server asked and for the question asked, CNAME
   chains, retries across the configured servers, TCP when an answer is
   truncated (RFC 7766), negative answers, a cache per process bounded by
   TTLs; the hosts file (`C:\Windows\System32\drivers\etc\hosts`) and
   `localhost` and the computer's own name answered as Windows answers
   them; the servers from DHCP and router advertisements through a control
   code. `dnsapi.dll` (`DnsQuery_A`, `_W` and `_UTF8`, `DnsRecordListFree`,
   `DnsFree`) holds the resolver; ws2_32 adds getaddrinfo, GetAddrInfoW,
   GetAddrInfoExW, freeaddrinfo, FreeAddrInfoW, getnameinfo,
   GetNameInfoW, gethostbyname, gethostbyaddr and gethostname, with
   results ordered by RFC 6724 as Windows orders them.
   *Exit:* host tests (names, compression, every truncation, mutated
   messages, pointer loops); tests against the peer's DNS server (A, AAAA,
   CNAME, NXDOMAIN, SERVFAIL and the next server, a lost reply retried, a
   truncated answer fetched over TCP, spoofed replies with the wrong id,
   port or question ignored); C programs compared with Windows for what
   does not depend on the host's DNS (numeric names, localhost, the hints
   and flags, errors, getnameinfo); OPOS-METRIC `net_dns`.
   *Built as planned, with these differences:* measured first on Windows
   11 (`dnsquery.c` with its own DNS server on 127.0.0.1 named in
   DnsQuery's pExtra, `dnsgai.c`, and probes of the retry schedule), and
   built to what Windows did where it differs from the plan's words: an
   answer that stops at an alias is returned as the chain, without asking
   for the alias (Windows does not chase it); one id and one source port
   serve all of a query's retries (Windows keeps them; each query still
   gets fresh random ones); Windows's schedule (1 s, 3 s, 7 s, timeout at
   11 s) except its extra send to the second server 25 ms after the first;
   a SERVFAIL leaves the query's error SERVFAIL even when the other server
   only stays silent. With servers on several interfaces a negative answer
   rules out only that interface's servers (Windows's documented
   multi-homed rule; found when the harness put slirp's server first).
   Queries carry EDNS(0) with 1232 bytes although Windows sends none (with
   the FORMERR fallback). The server list comes through a control code
   numbered 64 (`afd::RESOLVER`, apart from piece 6's sequence), on any
   socket's handle; router advertisements' servers came with piece 8 (the
   structure carries IPv6 addresses). dnsapi speaks to AFD itself rather
   than through ws2_32, and ws2_32 resolves through `DnsQuery_UTF8`. The
   cache is per process (no DNS client service yet). Services come from a
   built-in copy of the services file's common entries (no file read).
   GetAddrInfoExW with an OVERLAPPED completes before it returns (the
   result, event and routine as Windows delivers them, then
   WSA_IO_PENDING); FreeAddrInfoExW was added with it (GetHostNameW was
   not). The C programs print
   relations for what depends on the machine (the computer's name and
   addresses, IPv6 addresses until piece 8). The peer's DNS server
   (`xtask/src/netpeer/dns.rs`, script `dns-serve`) is its own code, and
   the guest side is `w32dns.exe` (kernel test `net_dns_peer`), which
   prints the metric. Found and not fixed (outside this piece): the stack
   refused to bind a listener on a port that has a connection in
   TIME_WAIT, which Windows allows (`dnsquery.c`'s server now lets the
   client close first; piece 8 fixed the stack). Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#name-resolution-piece-7-built).
8. **IPv6.** IPv6 (RFC 8200: extension headers, fragments with RFC 5722's
8. **IPv6.** *Done.* IPv6 (RFC 8200: extension headers, fragments with RFC 5722's
   and RFC 7112's rules), ICMPv6 (RFC 4443), neighbour discovery (RFC
   4861: the neighbour cache with unreachability detection, routers,
   prefixes, redirects), stateless address autoconfiguration with
   duplicate address detection (RFC 4862; three attempts, as Windows) and
   stable random interface identifiers, DNS servers from router
   advertisements (RFC 8106), MLDv2 reports for the groups neighbour
   discovery joins, path MTU discovery (RFC 8201), source address
   selection (RFC 6724), `::1`; TCP and UDP over IPv6; dual-stack sockets
   (AF_INET6, IPV6_V6ONLY on by default as on Windows, IPv4-mapped
   addresses).
   *Exit:* host tests as for IPv4 (hostile chains of extension headers,
   every fragment rule); kernel tests against the peer (an advertisement
   gives an address, a duplicate address is detected, an unreachable
   neighbour, a redirect, a smaller path MTU, fragments) and through slirp
   (an address from its advertisement, TCP to the host's services over
   IPv6); C programs on `::1` and on dual-stack sockets compared with
   Windows.
   *Built as planned, with these differences:* IPv6 is turned on per
   interface (`Stack::enable_ipv6`, with the secret of RFC 7217's
   identifiers, kept in the registry as
   `Tcpip6\Parameters\OpOSStableSecret`; `DisabledComponents` bit 0x10
   turns it off as on Windows), so the IPv4 host tests are unchanged. A duplicate address is
   formed again with the next DAD counter up to three more times (RFC
   7217's IDGEN_RETRIES), then the address is left duplicate. IPv6's
   checksums are computed in software (no device offload yet). An
   address's scope id is filled in for link-local addresses given to
   programs and not read from theirs (the link-local route takes the
   interface that knows the neighbour, else the first). QEMU's slirp sends
   no RDNSS option, so the slirp test checks its router instead; RDNSS is
   tested against the peer. RDNSS servers reach piece 7's resolver
   (`afd::RESOLVER`, after each interface's IPv4 servers) with the IPv6
   addresses, and getaddrinfo gives the computer's link-local addresses
   their interface as scope id. Sockets are now indexed by port in the
   stack (the IPv4 connect rate's cost from piece 4). Fixed for piece 7:
   a listener may bind a port whose closed connection waits in TIME-WAIT,
   as on Windows. Default routers on several interfaces: the one on the
   interface whose address is nearest the destination (the network step
   has the peer's router and slirp's). Details in
   [ARCHITECTURE.md](ARCHITECTURE.md#protocols-piece-2-built-ipv4-arp-icmp-udp-and-the-dhcp-client-piece-3-tcps-connections-piece-4-tcps-throughput-and-recovery).
9. **e1000e.** *Done.* Intel's 82574L (QEMU's `e1000e`, the default network
   device of the q35 machine), from Intel's datasheet: reset, the MAC
   address from the receive address registers, receive and transmit
   descriptor rings, MSI-X with interrupt throttling, the link through the
   PHY and the link-change interrupt, checksum offload. Why this model,
   and not QEMU's `e1000` (82540EM), is in the design: the 82540EM
   interrupts only through a PCI interrupt pin, which needs ACPI's routing
   tables and so an AML interpreter OpOS lacks.
   *Exit:* every network kernel test of the earlier pieces runs on both
   devices (as the desktop scenes run on both display back ends); tests of
   its own (a burst larger than the ring, link changes, throttling);
   OPOS-METRIC figures for each device. It can start as soon as piece 1 is
   done.
   *Built as planned, with these differences:* checksum offload needed a
   way to ask for it, so the device interface (`drivers/net.rs`) gained
   `TxChecksum` and `Device::transmit_with`, whose default fills the
   checksums in software (the stack may always ask), the verdict
   `Checksum::Checked`, the filter `OwnAndMulticast` and the hook
   `Fault::RxError`; virtio-net refuses that hook and the shell names the
   filter, the only lines outside the e1000e, the device table and the
   harness. Both devices are on the kernel self-tests' one machine, each on
   a link to a peer of its own (`OPOS-NETPEER@<link>`), rather than the
   device models swapped across two runs; the peer gained `rx-to` and
   `echo-ipv4` (with its own IPv4, TCP and UDP checksum checks). Every
   network test runs on both devices, and four new ones were added:
   checksum offload (and the software fallback on virtio-net), the
   receive filter, a full receive ring (the `net` thread held while three
   rings' worth arrive; the plan's "burst larger than the ring", on both
   devices) and the e1000e's throttling (fixed at 100 interrupts a second
   against a burst unthrottled). The throttling is adaptive (none while
   frames come one or two at a time, 8,000 a second for batches): fixed
   at 8,000, a lone frame's round trip took five times virtio-net's.
   QEMU's e1000e pads received frames under 60 bytes, as
   a real wire does: the tests expect that of it. Under QEMU a throttled
   burst takes up to two interrupts an interval, not one: the test allows
   that. The PHY is read for its identifier and auto-negotiation; the link
   is STATUS's. The network step with slirp still comes with piece 2.
   Details in [ARCHITECTURE.md](ARCHITECTURE.md#networking-phase-6).
10. **What Phase 5 left.** Five parts in five sessions, none touching the
    network's files, so they can run at any time alongside the others
    (none of it is in Phase 5's exit criteria):
    - *a. gdi32 and user32.* Ellipses (and the ellipses of round
      rectangles) as Windows draws them, Bézier curves made into polygons,
      then `apporbits` without its mask; BeginPaint in a CS_PARENTDC child
      whose whole client area is invalid (Windows then clips to the
      parent's whole client area; to the update region otherwise, as OpOS
      does); GetDCEx without DCX_USESTYLE; the user32 and gdi32 findings
      the Phase 5 review left (STATUS.md, "Review of Phase 5"). *Exit:*
      `gdidraw` compares ellipses' pixels exactly; `apporbits` compares
      every pixel; C programs for each finding, failing first. *Done:*
      `gdidraw` (ellipses of every size to 40, large ones, round
      rectangles, Béziers, huge shapes), `gdirgn`, `wndparentdc` and
      `apporbits` (no mask) match Windows; the findings with `wndclass`,
      `wsprint`, `ctlstatic`, `ctledit`, `ctlbounds`, `ctlsuper`,
      `msgsetting`, `gdiblt`, `gdiobj` and `gdisurface`, each failing on
      the base first; a forged WM_DESTROYCLIPBOARD frees on Windows too
      (`clipbrd` records it).
    - *b. A light theme.* The compositor's frames, captions, glass and
      shadows, user32's controls, menus and dialogs, the shell and the
      apps in light colours; Settings chooses light or dark and keeps it
      where Windows does (`AppsUseLightTheme` and `SystemUsesLightTheme`
      under `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize`),
      applied at once with WM_SETTINGCHANGE ("ImmersiveColorSet").
      *Exit:* the theme, controls, menus and shell scenes in the light
      theme too (reference images), and a switch while programs run.
      *Done:* two palettes in `opos_winabi::theme` (the dark one the
      theme's colours as they were: no dark reference image changed),
      two desktop-settings bits (`DS_LIGHT_APPS`, `DS_LIGHT_SYSTEM`) the
      compositor, user32 and the apps read; Settings' Mode (Light, Dark)
      and `opshell mode light|dark` write both values, set the bits and
      broadcast "ImmersiveColorSet"; the shell reads them at start (and
      writes them as dark when missing). The GUI test switches while the
      programs run: `theme-light`, `theme-light-hover`, `controls-light`,
      `menus-light`, `dialog-light`, `shell-light`,
      `shell-light-launcher`, `shell-light-toast`, `viewer-light`,
      `settings-light` (chosen in Settings) and, after a new shell read
      the registry, `shell-light-restarted`. user32's controls, menus and dialogs
      were light already and stay so (the system colours are Windows's
      light ones in both modes, as on Windows); their theme-coloured part
      (a child window's caption) follows the mode. The Terminal keeps its
      console colours.
    - *c. Terminal selection.* Selecting with the mouse (and the
      keyboard's mark mode), copying (Enter, Ctrl+C with a selection,
      Ctrl+Shift+C) and pasting (Ctrl+V, the right button) through the
      clipboard; the console findings of the review (rectangles
      Read/WriteConsoleOutput accept, the alternate screen not resized,
      snapshots of very wide buffers). *Exit:* the GUI test selects text
      in the Terminal, pastes it into Notepad and saves it (the file read
      back); the console C programs extended where Windows refuses.
      *Done:* the Terminal selects with the mouse (along the lines, Alt
      for a block, Shift+click, a double click for a word) and in mark
      mode (Ctrl+Shift+M, as Windows Terminal), shows "Select - " and
      "Mark - " in its caption as Windows's console does, copies (Enter,
      Ctrl+C with a selection, Ctrl+Shift+C, the right button) and pastes
      (Ctrl+V, Ctrl+Shift+V, Shift+Insert, the right button); the GUI
      test selects "title pasted", pastes it into Notepad, saves and
      reads `pasted.txt` back, pastes into the Terminal and runs it, then
      the same through mark mode and a double-clicked word
      (`terminal-select`, `terminal-mark`). Read/WriteConsoleOutput follow
      Windows's rules from 1082 measured cases (`conscroll` extended,
      matching Windows; 8 corners at rows near -32768 left out and
      listed in STATUS); the alternate screen is resized with the window
      and the Terminal's snapshot carries only the columns shown
      (`opos-console` host tests); GetDriveTypeW of subpaths
      (`fileattrs`) and K32GetProcessImageFileName with a small buffer
      (`procinfo`) match Windows; each failed on the base first. A
      program a console program starts comes to the front when its
      Terminal is in front (`notepad` typed in the Terminal), as conhost
      lets it on Windows. The extra Notepad window moves the cascaded
      windows of the later scenes one step (26 pixels, or from the
      eighth step back to the first; their reference images written
      again), and Swatches' resize drag is 60 pixels shorter so that it
      stays on the screen.
    - *d. The common dialogs (built).* Several files at once
      (OFN_ALLOWMULTISELECT, in both styles' result formats), ChooseFont,
      ChooseColor, PrintDlg and PageSetupDlg (with no printers, answered
      as Windows answers then); Notepad's font through ChooseFont and its
      Page Setup; the comdlg32 findings and `lstrcpyn`. *Exit:* C programs
      compared with Windows; screenshots of each dialog. *Done:*
      `cdlgfile.c` (several files, the error orders, GetFileTitle),
      `cdlgfont.c`, `cdlgcolor.c`, `cdlgprint.c` (Windows with its print
      spooler stopped), `cdlgfind.c` and `lstrcpyn.c` match Windows; the
      GUI test shows the Color, Font, several-files Open and no-printer
      dialogs (`comdlg-color`, `comdlg-font`, `comdlg-open-several`,
      `comdlg-print`) and Notepad's Font and Page Setup
      (`notepad-font`, `notepad-font-chosen`, `notepad-pagesetup`).
    - *e. Files and the kernel's findings.* `CopyFile(Ex)` (attributes
      and times copied, the progress routine, cancelling,
      COPY_FILE_FAIL_IF_EXISTS), `MoveFileEx` with MOVEFILE_COPY_ALLOWED,
      `SetFileTime` (the installer needs these), the File Manager keeping
      the times as Explorer does; the kernel's findings (whose clipboard,
      atom or hot key a call touches, NtDuplicateObject's access and
      PROCESS_DUP_HANDLE, the clipboard's rendering count, activation
      waking MsgWaitForMultipleObjects, QS_HOTKEY, limits on
      SendNotifyMessage queues and clipboard data) and the drivers' (a
      USB disk's stalled data stage, the PS/2 mouse getting back in step,
      a stale device handle, memory freed after a command timed out).
      *Exit:* `copyfile.c` and `filetime.c` compared with Windows; a test
      that failed first for each finding where one can be made. *Done:*
      `copyfile.c` (attributes and times, the progress routine's calls,
      cancelling and stopping, every error measured) and `filetime.c`
      (SetFileTime's 0, -1 and -2, writes after an explicit time, access
      rights, pipes) match Windows, and so do `msgwake.c` (QS_HOTKEY, a
      hot key of another thread's window, activation waking
      MsgWaitForMultipleObjects) and `duphandle.c` (PROCESS_DUP_HANDLE,
      the access of copies); `w32own.exe` and the kernel self-tests check
      the rest, each failing first. A stalled data stage and memory kept
      after a timeout were checked by reading: QEMU cannot make either.
11. **iphlpapi and the network tools.** `iphlpapi.dll`:
    GetAdaptersAddresses, GetAdaptersInfo, GetNetworkParams, GetIfTable2
    and GetIfEntry2, GetIpForwardTable2, GetBestRoute2,
    GetExtendedTcpTable and GetExtendedUdpTable, if_nametoindex and
    if_indextoname, the ConvertInterface* functions (LUID, index, name,
    GUID), IcmpCreateFile, IcmpSendEcho(2) and Icmp6SendEcho2,
    NotifyIpInterfaceChange; OpOS's own `ping.exe`, `ipconfig.exe` and
    `netstat.exe` on them, console programs with Windows's main options;
    a Network page in Settings (addresses, DHCP or a static address, DNS
    servers).
    *Exit:* C programs compared with Windows for what does not depend on
    the host's adapters (errors, buffer-size rules, the loopback
    interface's entries, echoes to 127.0.0.1 and `::1`); the GUI test runs
    ping, ipconfig and netstat in the Terminal (screenshots: the test
    network's addresses are fixed); a static address set in Settings takes
    effect and survives a reboot.
    *Built as planned, with these differences:* the kernel's new control
    codes are NET_STATE, NET_SOCKETS, NET_ECHO, NET_WAIT_CHANGE and
    NET_CONFIGURE (80-84), on any AFD socket; iphlpapi's echo handles are
    AFD sockets, and NotifyIpInterfaceChange's thread waits on
    NET_WAIT_CHANGE in steps of 100 ms (to see a cancel). The routes
    iphlpapi reports are drawn in Windows's shape from the stack's
    addresses, gateways and router advertisements, not read from its
    table. Not done: GetAdaptersAddresses lists no multicast or anycast
    addresses and no WINS servers; the module table classes carry no
    module information; IcmpSendEcho's TOS is not sent; `ipconfig` has
    no `/release`, `/renew` or DNS cache options. The static address is
    shown surviving a reboot by the install test (`settings /network
    static`, the Network page's code without its window, then `net`
    before and after the reboot); the GUI test sets one through the page
    itself. The desktop's machine now has a virtio-net adapter on slirp,
    and the kernel takes `opos.ipv6secret=` for the stable IPv6
    addresses' secret, so the screenshots' addresses are fixed. Found and
    fixed: GetExtendedTcpTable listed a connection its program had closed
    (FIN_WAIT_2) under no process, as `tcp_close` gives the socket a new
    generation; the owner is now matched across it
    (`SocketId::is_or_closed`), and the owners are kept one a slot of
    the stack's (a list scanned at each socket made was the first
    version). Settings' first page has a Network button
    (its reference images written again). Details in
    [ARCHITECTURE.md](ARCHITECTURE.md#iphlpapi-the-network-tools-and-the-network-page-piece-11-built).
12. **App Store and installer.** Packages are ZIP files (PKWARE's
    APPNOTE; stored and deflated entries, the inflate moved out of
    `opos-image` into a crate both use) holding a manifest and the app's
    files, signed with Ed25519 (RFC 8032, over SHA-512 of FIPS 180-4,
    both in `opos-crypto`); the catalogue is signed the same way; the keys
    a system trusts are in its registry. `opos-http` (`net/http`, no_std,
    no I/O of its own) is a small HTTP/1.1 client (RFC 9112: GET,
    Content-Length and chunked bodies, redirects on the same host only)
    run over Winsock; repositories can also be folders (`file:`), on a
    disk or a USB stick. `opos-pkg` (`desktop/pkg`) installs into
    `C:\Program Files\<name>` through a staging folder (an interrupted
    install never leaves half an app), registers the app with the launcher
    and under `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall` as
    Windows lists installed programs, updates and removes it;
    `store.exe` (browse, search, install, update, remove, progress) and
    `oppkg.exe` (the same from the command line). Plain HTTP is safe
    enough here because every byte is checked against a signature; HTTPS
    waits for TLS (see the design's "Out of scope").
    *Exit:* host tests (RFC 8032's and NIST's vectors, ZIP's corner cases
    and mutated archives, mutated HTTP responses, signatures over altered
    bytes refused); the GUI test: the harness serves a repository signed
    with the test key over HTTP on the host, the store installs a test
    app, the launcher starts it, an update installs, removing leaves
    nothing behind (the disk read back afterwards); a tampered package and
    a catalogue signed by another key are refused with a message;
    OPOS-METRIC `store_install`.
    *Built as planned, with these differences:* the keys a system trusts
    are the registry's (`HKLM\SOFTWARE\OpOS\Store\TrustedKeys`) and
    also the release key built into `opos-pkg` from
    `desktop/pkg/keys/release.pub`, which holds no key yet: the user makes
    it offline (`cargo xtask store-key new`) and commits its public half;
    the test key's private half is in `desktop/pkg/keys` under a name that
    says it is not secret, trusted only by the images the harness tests.
    Two more crates than planned: `opos-inflate` (`desktop/inflate`, the
    inflate both `opos-image` and `opos-pkg` use) and `opos-pkgsys`
    (`desktop/pkgsys`, the installer's files and registry on kernel32 and
    advapi32 and HTTP over Winsock, shared by `store.exe` and
    `oppkg.exe`). `opos-pkg` writes ZIP files too (its own deflate: LZ77
    and fixed Huffman codes), for `cargo xtask store-pack`, which with
    `store-sign` makes and signs a repository. The ZIP reader takes `\`
    in names as `/`, because Windows PowerShell 5.1's `Compress-Archive`
    writes them. The store installed on its window's thread, painting the
    progress as it went (the window did not answer while a package
    downloaded); since piece 13 a worker thread installs and removes and
    posts its progress to the window. The kernel's default environment gained `ProgramFiles`.
    The test app is a small Rust program, `helloapp.exe`, that shows the
    version its manifest gives. The App Store is in the launcher, not
    pinned.
13. **Exit tests and the review of the phase.** Ordinary Winsock programs
    in `net/tests/apps`, with nothing of OpOS in them: an echo server on a
    completion port, a chat server on select with its clients, and an
    HTTP/1.1 downloader on getaddrinfo and WSAPoll; built four ways, run
    against the harness's services and the peer, their output compared
    with Windows. The figures on both network devices. A correctness
    review of the whole phase (the kernel's side and AFD by hand; the
    stack, the drivers, the Winsock DLLs, the resolver, the store and the
    leftovers by review agents) and a fuzzing campaign of every parser of
    packets and messages with a generator of our own; every finding fixed
    with a test that fails first, or listed in STATUS.md.
    *Exit:* Phase 6's exit criteria.
    *Done.* `echoserv`, `chatsrv` with `chatcli`, and `httpget` match
    Windows in all four builds (`netecho.c`, `netchat.c`, `nethttp.c`);
    the C step's QEMU has the harness's peer on an e1000e beside slirp,
    and the harness serves a small web site (`netsvc::HttpSite`) whose
    name only the peer's DNS server knows. The review fixed about 70
    faults, each with a test that failed first where one could be made
    (the list, and what was left with its reason, is in STATUS.md's
    "Review of Phase 6"); among them a passive TCP connection that
    ignored the path MTU, timestamps that drove the RTT to 0, a
    challenge-ACK side channel (CVE-2016-5696), empty UDP datagrams
    queued without limit, routers dropped after one failed probe,
    fragmented neighbour discovery obeyed, a socket's handle signalled by
    getsockopt (and WSAGetOverlappedResult then reporting pending I/O
    done), shared hostent slots freed by other threads, internal send
    flags obeyed, a store that deleted foreign folders and waited for ever
    on a slow server, and panics in gdi32's curves. The known items were
    settled: refused connects are tried again as on Windows, loopback
    acknowledges at once, the debug-build test failures and the flaky
    tests' causes are fixed, kernel32 has GetTempPathA. `opos-fuzz`
    (`net/fuzz`) is the fuzzing campaign: structure-aware generators and
    mutations for each of the thirteen formats, the inputs that reach new
    drop reasons, counters, events or errors kept, each input checked for
    a panic, a hang and memory beyond its limit; `cargo xtask test` runs
    it briefly with a fixed seed, `cargo xtask fuzz` for as long as asked.

**Order and parallel sessions.** Each arrow is "must be merged first".

```
 1 ──► 2 ──► 3 ──┬──► 4
                 └──► 5 ──┬──► 6
                          ├──► 7 ──┬──► 11 ◄── 8
                          │        └──► 12 ◄── 10e
                          └──► 8
 1 ──► 9
 10a, 10b, 10c, 10d, 10e: from the start, any time
 13: after all the others
```

- At the start, three to six sessions at once: piece 1 and the five parts
  of piece 10. The parts touch different files (gdi32 and user32's
  painting; the compositor's theme, user32's colours, the shell and
  Settings; the Terminal and the console; comdlg32 and Notepad; kernel32's
  files, the kernel's window manager and the storage and input drivers),
  and none touches the network's. The exception is user32's controls,
  where 10a fixes findings and 10b changes colours: run 10b after 10a, or
  both at once and merge those files by hand.
- After piece 1: pieces 2 and 9 together (9 touches only
  `kernel/src/drivers/e1000e.rs`, the device table and the harness's list
  of devices).
- After piece 3: pieces 4 and 5 together (4 stays inside `net/stack`'s TCP
  and the virtio-net driver; 5 is `kernel/src/net/afd.rs`,
  `opos_winabi::afd`, `win/ws2_32` and `win/wsock32`).
- After piece 5: pieces 6, 7 and 8 together (6: ws2_32's asynchronous
  calls, `win/mswsock`, AFD's waiting requests; 7: `net/dns`,
  `win/dnsapi`, ws2_32's resolver file; 8: `net/stack`'s IPv6 and AFD's
  addresses). All three add exports to ws2_32: those lines are merged by
  hand, as with Phase 5's parallel pieces.
- Pieces 11 and 12 together, once their pieces are in.
- Piece 13 alone, last.

The longest chain is 1, 2, 3, 5, then 7 or 8, then 11 or 12, then 13:
seven sessions one after another. With the others run alongside, the
phase's seventeen sessions (piece 10 is five) take seven rounds.

*Exit criteria:*
- Both network devices (virtio-net and e1000e) pass the same frame, IPv4,
  IPv6, UDP and TCP tests in QEMU, against the harness's peer and against
  slirp.
- The stack's host tests pass: byte-exact streams over the simulated link
  for every seed run, every scripted exchange, and the mutated packets of
  every protocol (Ethernet, ARP, IPv4 with fragments, ICMP, UDP, TCP,
  IPv6 with its extension headers, ICMPv6 and NDP, DHCP, DNS, HTTP, ZIP)
  without a panic, a hang or an allocation beyond the limits.
- An address comes from DHCP (slirp's and the peer's, through renewal,
  rebinding and expiry) and from SLAAC with duplicate address detection;
  names resolve through the peer's DNS server, also over TCP.
- Winsock: the C programs of pieces 5-8 and 11 (Berkeley calls, select,
  WSAPoll, WSAEventSelect, WSAAsyncSelect, overlapped I/O with events,
  completion routines and completion ports, AcceptEx, ConnectEx and
  TransmitFile, getaddrinfo and getnameinfo, IPv6 and dual-stack sockets,
  iphlpapi) and the three ordinary programs of piece 13 print in all four
  builds what they print on Windows, except builds the harness reports as
  not compared, each with its reason.
- The App Store installs, starts, updates and removes a signed app from a
  repository served over HTTP, and refuses tampered and wrongly signed
  ones.
- OPOS-METRIC figures are reported for raw frames, ping and UDP round
  trips, TCP on loopback, through slirp and to the peer on each device,
  connections a second, DHCP and DNS times, Winsock on loopback next to
  Windows's, and the store's install time. They have no pass mark: the
  phase records them, and STATUS.md says what they show.
- Everything piece 10 lists from Phase 5 is done, and the review's
  findings are fixed or listed in STATUS.md.

## Phase 7: audio and game input (done)

An Intel HD Audio driver, a mixer, Windows's audio APIs (WASAPI, waveOut,
DirectSound, XAudio2) with the COM they need, game controllers through
XInput, DirectInput and raw input, and sound in the desktop.

The phase is cut for speed: twenty of its twenty-two pieces start on the
same day. What two pieces share (the kernel's audio and controller
interfaces, the mixer's client library, the sample mathematics, the COM
base, XAudio2's engine) is written out to the byte in
[ARCHITECTURE.md](ARCHITECTURE.md#audio-and-game-input-phase-7), which is
also the design they follow; piece 1 puts those definitions into the tree
and the owners of four of them add simple stand-ins at once, so each side
has something to build and test against before the other exists.

Three facts the plan rests on were checked with QEMU 11.1 and Windows 11
before it was written: random samples sent through QEMU's `intel-hda` come
out of its `wav` back end bit for bit; OpOS enumerates a USB gamepad that a
script plays over QEMU's `usb-redir`; and XAudio2's mix can be recorded on
Windows without a sound.

Each piece is one session of work and ends with its own tests passing, 0
compiler warnings and a commit. *Side by side* names the parts its subagents
take. *Exit* is what must pass before it is merged; *with sound* and *with
pads* are checks that need other pieces too: the piece writes them, and they
run once what they need is merged. Nothing is installed on the host, nothing
changes its sound settings, and no test makes a sound: QEMU's sound card
writes a WAV file, and programs run on Windows play only silence.

1. **The ground.** *(built)* The definitions of ARCHITECTURE.md's "The interfaces"
   in files of their own, refusing honestly; the kernel's controller table
   whole, with injected controllers; every new crate and DLL as an empty
   one that builds, with all its dependencies on other crates (so
   `Cargo.lock` changes once); every line in a shared list the other pieces
   would fight over (below). The harness: steps `sound` and `pads` on
   machines of their own, with one file for each piece that adds to them;
   in `ctests.rs` programs of `audio/tests/apps`, `// only: opos`, separate
   library names for Microsoft's and MinGW's linkers, the list of calls no
   program may make on Windows, and no lock for a narrow run without
   windows. No behaviour of the system changes. It takes in the new `xtask`
   (tests side by side) and Phase 6's leftovers when they are merged.
   *Side by side:* the kernel's part; the DLLs, crates and lists; the
   harness.
   *Exit:* the whole suite passes; every new DLL loads; a C program reads an
   injected controller back; the two new steps run, empty.
2. **Thread priorities and avrt.** *(built)* The scheduler has 32 priorities, but
   every user thread runs at 8 and `SetThreadPriority` refuses anything
   else, so no program could keep a sound deadline. Priorities that change
   while a thread runs, waits or is queued; `SetThreadPriority`,
   `SetPriorityClass` and their queries with Windows's table (class and
   level to 1-31, REALTIME_PRIORITY_CLASS becoming HIGH without the
   privilege); priority inheritance for the kernel's sleeping mutexes; a
   boost for threads left ready and not run for seconds, as Windows's
   balance set manager gives. `avrt.dll`, whose threads run above 15 for a
   bounded share of each processor, so a program that never sleeps cannot
   freeze the system.
   *Side by side:* the scheduler; kernel32 and avrt; C programs and
   Windows's answers; the hogs' tests.
   *Exit:* kernel tests: a thread at 24 runs within a bound while hogs at 8
   and 15 fill every processor, inheritance (a low holder, a middle hog and
   a high waiter), the starved thread's boost, the share limit; C programs
   compared with Windows (every class and level read back, errors, avrt's
   results); OPOS-METRIC `wake_latency`.
3. **Timers.** *(built)* High-resolution waitable timers, CreateTimerQueueTimer and
   its family, RegisterWaitForSingleObject and its family, on the thread
   pool that is there. The kernel's timer thread runs above every program,
   or a busy thread of piece 2's would hold all timers up.
   *Side by side:* the kernel's timers; the two families; C programs.
   *Exit:* C programs compared with Windows (order, cancelling from a
   callback, waiting for one to end, errors, thread flags); a 1 ms timer's
   spread on an idle machine as a figure.
4. **The HD Audio driver and the recorder.** *(built)* `opos-hda` (`audio/hda`,
   no_std, `#![forbid(unsafe_code)]`): verbs, stream formats, and the
   codec's graph of widgets, from which it picks the path from a converter
   to each usable output pin. `kernel/src/drivers/hda.rs`, a `Card`: reset,
   CORB and RIRB, stream descriptors, the buffer descriptor list, the DMA
   position buffer, MSI, jack detection, codec power states. The harness
   gives a run a sound card on `-audiodev wav` and reads the file back
   (exact comparison, finding where samples were lost or repeated, tone
   frequency, level and distortion).
   *Side by side:* `opos-hda` with its graphs; the controller; the
   recorder; kernel tests.
   *Exit:* host tests of graphs written by hand from the specification
   (amplifiers in different places, selectors, mixers, several outputs,
   headphones and speakers, digital pins, loops and hostile answers);
   kernel tests that call the `Card` itself on `ich9-intel-hda` and
   `intel-hda`: seeded random samples at 48 and 44.1 kHz found in the WAV
   bit for bit, start, stop and start again, a ring that wraps 1,000 times,
   positions that never go back, silence where nothing was written;
   OPOS-METRIC `hda` (interrupts a second, how late they come).
5. **Audio in the kernel.** *(built)* The devices of interfaces A and B:
   `\Device\Audio\Render` over any `Card`, streams with their shared rings,
   sessions and volumes, the mixer's side, starting `audiodg.exe` and
   starting it again, volumes kept in the registry, and the null card, paced
   by a timer, for machines without a sound card and for tests.
   *Side by side:* the render device and the null card; streams and the
   mixer's calls; volumes, sessions and the registry; tests that play a
   program and a mixer.
   *Exit:* kernel and user-mode tests in which one test program is the
   mixer and others play: every code, its errors and wrong lengths; a
   player killed at each step, a mixer killed and replaced, STOP and RESET
   against a pass in progress, 256 streams and one more, handles closed in
   every order without a leaked page. *With sound:* the same on the HDA
   card.
6. **The mixer and the audio client.** *(built)* `audiodg.exe` (`audio/mixer`): a
   core tested on the host against made-up rings and a made-up device, and
   the two threads around it. It reads the streams, resamples to 48 kHz
   32-bit float stereo, applies the stream, session and master volumes,
   mixes every 10 ms and writes two periods ahead of the device. Loopback,
   peaks, following the jack.
   `opos-audioclient`'s real streams.
   *Side by side:* the core; the two threads; the client; the
   scenarios of the sound step.
   *Exit:* host tests: exact mixes of many streams against a plain
   reference, a ring's page filled with nonsense while it is read, late
   wakings, streams that come and go in each pass, nothing allocated in a
   pass. *With sound:* one 48 kHz 16-bit stream reaches the WAV bit for bit
   and several give the computed sum; a program killed, hung or never
   reading its event harms no other; under hogs on every processor no
   period is missed that the time stamps do not blame on the host; no
   interrupts once nothing has played for ten seconds; OPOS-METRIC
   `audio_latency`, `audio_mix` and `audio_glitches`.
7. **Sample mathematics.** *(built)* `opos-audio` (`audio/dsp`, no_std, used by
   user-mode code only since the kernel has no floating point): conversions
   between 8, 16, 24 and 32-bit integers and float, channel matrices,
   volumes that ramp without clicks, mixing with saturation (scalar and
   SSE2, the same bit for bit), a windowed-sinc polyphase resampler for any
   pair of rates and for rates that change while playing, a WAV reader for
   hostile files, MS ADPCM, and the measuring tools (tones, spectrum,
   signal to noise) the other pieces' tests use.
   *Side by side:* conversions and mixing; the resampler; WAV and ADPCM
   with their fuzz target; the measuring tools.
   *Exit:* 16-bit to float and back is the identity for every value; the
   resampler at 44.1 to 48 kHz is flat within 0.1 dB to 20 kHz with images
   100 dB down, and gives the same samples however its input is cut;
   mutated WAV files give errors and no panic; a figure for streams mixed
   and resampled per millisecond.
8. **COM: ole32.** *(built)* CoInitialize(Ex) and CoUninitialize with apartments
   counted per thread and Windows's errors, CoCreateInstance and
   CoGetClassObject for in-process servers (from `HKCR\CLSID`, HKCU before
   HKLM, then OpOS's own classes), CoRegisterClassObject within the
   process, CoFreeUnusedLibraries, CoTaskMemAlloc and its relatives,
   CoGetMalloc, GUID, CLSID and ProgID strings, PropVariantClear and Copy,
   the free-threaded marshaler, CoInitializeSecurity (accepted),
   CreateStreamOnHGlobal, OleInitialize; the `api-ms-win-core-com-*` names.
   *Side by side:* apartments; classes and unloading; strings, PROPVARIANT
   and streams; C and C++ programs with their test server DLL.
   *Exit:* C and C++ programs compared with Windows (every error and
   reference count, apartments mixed on two threads, a test server DLL
   registered under a class of its own in a key the test removes,
   aggregation, unloading); interfaces between apartments that would need a
   proxy fail as documented.
9. **USB gamepads and the harness's USB devices.** *(built)* `xtask/src/usbpeer/`:
   USB devices the harness plays itself over QEMU's `usb-redir`, as the
   network peer plays a network: descriptors, control and interrupt
   transfers, faults on demand, and injection specs (`pad0:a:down`,
   `pad0:lx:-32768`). `opos-hid` (`input/hid`): a full HID
   report-descriptor parser (every input, output and feature field, report
   IDs, hat switches, collections). The kernel: interrupt OUT pipes in
   xHCI, generic HID gamepads and joysticks mapped to XInput's layout, with
   a table for well-known pads whose layout differs; rumble through output
   reports.
   *Side by side:* the USB peer; the parser with its fuzz target; xHCI's
   OUT pipes; the driver and the mapping.
   *Exit:* host tests of the parser (descriptors written for the tests,
   truncated and mutated ones); kernel tests with scripted pads: every
   button, axis and hat value arrives exactly, four pads at once and more,
   unplugging during a report, a stalled pipe, rumble bytes seen by the
   harness; the keyboard, mouse and tablet tests unchanged; OPOS-METRIC
   `pad_latency`. It merges the USB peer first, by itself, for piece 10.
10. **Xbox controllers on USB.** *(built)* Most PC games mean these. From
    Microsoft's published protocols: Xbox 360 pads (MS-XUSBI) and Xbox One
    and Series pads (MS-GIPUSB), as bytes to states and back in
    `opos-xbox` (`input/xbox`, no_std, tested on the host), and the two
    thin drivers.
    *Side by side:* the 360's protocol; the One's; the drivers; the
    scripted pads.
    *Exit:* host tests of every report in both documents that a gamepad
    uses, malformed ones refused (also in `opos-fuzz`). *With pads:* both
    kinds, scripted, give the same state as a HID pad for the same buttons,
    with rumble, unplugged and plugged back.
11. **XInput.** *(built)* `xinput1_4.dll`, `xinput1_3.dll` and `xinput9_1_0.dll` (one
    library and a thin package for each DLL, as `win/crt` has): XInputGetState
    (and ordinal 100), XInputSetState, XInputGetCapabilities,
    XInputGetKeystroke, XInputGetBatteryInformation, XInputEnable and the
    audio-device calls.
    *Side by side:* states and capabilities; keystrokes with their repeats;
    C programs.
    *Exit:* C programs compared with Windows with no controller connected
    (every error and its order; NOT-COMPARED when the host has one); on
    injected controllers every value, packet numbers that change only with
    the state, keystrokes; a poll's cost as a figure. *With pads:* the same
    from a scripted USB pad.
12. **DirectInput and HID for programs.** *(built)* `dinput8.dll`: DirectInput8Create
    and its class, EnumDevices, the keyboard, the mouse and controllers,
    SetDataFormat (the standard formats and a program's own), cooperative
    levels, immediate and buffered data, properties (ranges, dead zones),
    objects and capabilities, constant and periodic force feedback mapped
    to rumble. `hid.dll`'s HidP_* functions on OpOS's own preparsed data,
    and controllers in raw input (RIM_TYPEHID).
    *Side by side:* keyboard and mouse; controllers and effects; HidP_* and
    `rawhid.rs`; C programs.
    *Exit:* C programs compared with Windows for the system keyboard and
    mouse (objects, formats, errors, state while nothing is pressed);
    injected controllers read exactly. *With pads:* one scripted pad read
    through DirectInput, raw input with HidP_* and XInput at once, all
    agreeing.
13. **Raw input and the captured mouse.** *(built)* RegisterRawInputDevices, WM_INPUT
    and WM_INPUT_DEVICE_CHANGE, GetRawInputData, GetRawInputBuffer, the device
    lists and their information, for mice and keyboards (RIDEV_NOLEGACY,
    RIDEV_INPUTSINK, RIDEV_REMOVE); ClipCursor that confines the cursor, and a
    hidden cursor that stays hidden; the horizontal wheel over USB, the fourth
    and fifth buttons over PS/2 (USB has them), the media keys of both
    keyboards as virtual keys. A 3D game's mouse look needs all of it.
    *Side by side:* raw input in the kernel; user32's side; ClipCursor;
    wheel, buttons and media keys; C programs.
    *Exit:* C programs compared with Windows (registration rules, sizes,
    errors, SendInput seen through WM_INPUT where the host is idle, else
    NOT-COMPARED as `insend` is, whose capture case is run here); kernel
    tests with injected input: counts arrive unaccelerated and in order
    while the cursor stands at the edge of its clip.
14. **WASAPI: mmdevapi and audioses.** *(built)* The device enumerator, collections,
    devices, their properties and change notifications; IAudioClient, 2 and
    3 in shared mode (events or polling, AUTOCONVERTPCM), the render and
    capture clients (capture is loopback only), IAudioClock and Clock2, the
    stream, channel, session and endpoint volumes, the meter, the session
    manager.
    *Side by side:* devices and properties; clients and clocks; volumes,
    sessions and the meter; C programs.
    *Exit:* C programs compared with Windows on silent streams (formats
    accepted and proposed, buffer sizes and periods for each way to
    initialize, the order of calls and errors, padding, events, reference
    counts). *With sound:* a program's samples found in the WAV bit for bit
    and loopback giving them back; a loop that renders for a minute.
15. **winmm.** *(built)* The timers (timeGetTime, timeBeginPeriod, timeGetDevCaps,
    timeSetEvent, timeKillEvent), waveOut with every callback kind and
    volumes, PlaySound and sndPlaySound (files, memory, resources, the
    registry's system sounds, synchronous, looped, stopped), the mmio
    functions (RIFF files), joyGetPosEx and its relatives; waveIn, midi,
    mixer and aux answering that there are no such devices; kernel32's
    Beep.
    *Side by side:* timers and joysticks; waveOut; mmio and PlaySound; C
    programs.
    *Exit:* C programs compared with Windows on silent buffers (the order
    of WOM messages and header flags, errors, positions at the end, mmio on
    files); a 1 ms timer's intervals as a figure. *With sound:* what
    PlaySound and waveOut play found in the WAV.
16. **DirectSound.** *(built)* `dsound.dll`: DirectSoundCreate and 8, enumeration,
    cooperative levels, primary and secondary buffers, Lock and Unlock over
    the wrap, play and write cursors, looping, frequency, pan and volume,
    notifications, duplicate buffers, 3D buffers and the listener
    (distance, pan, Doppler), mixed inside the DLL into one stream; no
    effects, capture reporting no driver.
    *Side by side:* buffers and cursors; the DLL's own mixing; 3D; C
    programs.
    *Exit:* C programs compared with Windows on silent buffers (errors,
    capabilities, statuses, notifications' order, parameters read back);
    host tests: pan and volume within rounding of their documented curves.
    *With sound:* a streaming buffer's samples exact in the WAV.
17. **XAudio2's engine.** *(built)* `opos-xaudio` (`audio/xaudio`, no_std, tested on
    the host): source, submix and mastering voices, routes and output
    matrices, buffer queues with loops, frequency ratios, the
    state-variable filter, effect chains, operation sets, callbacks' order.
    *Side by side:* the graph and its order; queues and loops; filter and
    ratios; the recording program and its results.
    *Exit:* against recordings a C++ program makes on Windows (an effect
    that notes each sample and outputs zeros): the same samples where no
    resampling or filter takes part, within a stated tolerance where one
    does; random graphs against a plain reference mixer.
18. **XAudio2's DLLs.** *(built)* `xaudio2_9.dll` and `xaudio2_8.dll`;
    `xaudio2_7.dll`, an older interface made through COM, which many older
    games still use; X3DAudio, the volume meter and a reverb; ADPCM
    buffers.
    *Side by side:* the two newer DLLs; 2.7; X3DAudio, meter and reverb;
    C++ programs.
    *Exit:* C++ programs compared with Windows for callbacks' order, errors
    and DestroyVoice's rules; X3DAudioCalculate within float rounding; both
    interface layouts called from programs built with their own headers.
    *With sound:* the recording program of piece 17, built four ways, run
    in OpOS itself against Windows's recording; a graph's output found in
    the WAV.
19. **Volume in the desktop.** *(built)* A speaker in the dock with a volume panel
    (master, mute, the output, a slider per program that plays), the volume
    and mute keys with an on-screen level; Settings' Sound page (output
    device and its format, master volume, volumes per program, system
    sounds on or off with a try button for each); toasts and MessageBeep
    handed to piece 20's `play`.
    *Side by side:* the dock and its panel; the keys and the on-screen
    level; the Sound page; the scenes.
    *Exit:* GUI scenes on both display back ends, light and dark (new and
    changed reference images). *With sound:* the harness turns the volume with
    keys and the slider and finds the level in the WAV; a program's volume
    survives its restart and the system's a reboot.
20. **System sounds.** *(built)* OpOS's own, made by a generator in the repository as
    the fonts are, installed as WAV files under Windows's names;
    `opos-sounds` that plays them; MessageBeep and message boxes.
    *Side by side:* the generator and its sounds; `opos-sounds` and the
    registry; user32's part.
    *Exit:* the files are the same on every build, below a stated loudness,
    and told apart from each other by the harness; C programs compared with
    Windows for MessageBeep's results by its import only (it is never
    called there). *With sound:* each one recognised in the WAV, and none
    while they are off.
21. **Ordinary programs and the exit tests.** *(built)* In `audio/tests/apps`, with
    nothing of OpOS in them: a small arcade game (gdi32, XInput with the
    keyboard as fallback, sound effects and music through XAudio2), a WAV
    player on WASAPI, one on waveOut and a DirectSound mixer. Four streams
    for two minutes while the desktop animates; every check that waited for
    another piece, now run.
    *Side by side:* one program each; the long runs.
    *Exit:* the phase's exit criteria, `OPOS-WAITS` nowhere.
22. **The review of the phase.** *(built)* A correctness review (the kernel, the shared
    pages and the mixer by hand; the rest by review agents), a longer campaign
    of the new fuzz targets, the stand-ins taken out, the figures from a quiet
    PC (the scheduler's and system calls' too, before and after, A B B A).
    Every finding fixed with a test that fails first, or listed in STATUS.md.
    *Side by side:* one reviewer for each part of the design.
    *Exit:* every finding closed, STATUS.md and ARCHITECTURE.md as built.

**Order.** Round 1 is pieces 1 to 20, all started at once; round 2 is 21
and 22. An arrow means "merged first":

```
 1 ──► the stand-ins of 6, 7, 8 and 17 ──► every other piece's merge
       (not its start)

 4, 5, 6, 7 ──► "with sound" checks of 5, 6, 14, 15, 16, 18, 19, 20
 9 ──► "with pads" checks of 10, 11, 12           13 ──► WM_INPUT in 12
 17 ──► samples in 18                             20 ──► sounds in 19
 7 ──► tones and levels in 4, ADPCM in 18         13 ──► volume keys in 19
 19 ──► MessageBeep heard in 20

 2 to 20 ──► 21, 22
```

* **Before 1 is merged** the others do what needs nothing from it: read the
  specifications, measure Windows with probes, write their C programs and
  what they print there, write the cores that run on the host. 2, 3 and 13
  need only lines that 1 moves or adds and can write nearly everything.
  When 1 lands, each takes main in and builds on the real files. 1 is kept
  small for that, and is the first one started and the first merged.
* **5 and 6 are merged together** (a kernel with streams and no mixer has no
  sound), with 4 and 7 as soon as they are ready: from then on the checks
  with sound run by themselves in everybody's tree.
* The longest chain is 1, then 5 with 6, then 21 with 22: three sessions
  deep, where Phase 6 was seven.
* If fewer sessions run, start them in this order: 1, 5, 6, 4, 7, 9, 2, 8,
  17, 14, 13, 18, 15, 16, 12, 10, 11, 19, 20, 3.

**One PC for all.** The sessions share 28 threads and one lock for full test
runs, so the plan spends few of them:

* While working: host tests (`cargo test -p <crate>`), `OPOS_KTEST_ONLY=a,b
  cargo xtask ktest`, `OPOS_CTEST_ONLY=a,b cargo xtask ctest`, and the sound
  step for one's own file. These run at any time (a narrow `ctest` must not
  wait for the full run's lock; piece 1 sees to it if the new `xtask` does
  not).
* Pieces 1, 2, 9 and 13 change what everything runs on (the harness, the
  scheduler, xHCI, the input path): one full run each before merging. The
  others need none.
* Whoever merges takes the finished pieces in batches and makes one full run
  for each batch; a failure goes back to the piece whose step it is.
  Expected: 1; then 2, 3, 7, 8, 13, 17; then 4, 5, 6, 9; then the rest in
  two; then 21 and 22: about seven batches, eleven full runs in all, where
  one run and a repeat for each piece would be over forty.
* Figures (`OPOS-METRIC`) taken while others work mean nothing: a piece
  makes sure its metric is printed, and piece 22 takes the figures.
* Subagents read, probe and write files of their own; the session alone
  builds and runs QEMU, as two builds in one worktree wait for each other.

**Whose file is it.** Piece 1 creates every file below that does not exist
yet, so later pieces fill files and add none to the shared lists.

| Piece | Its own files |
| --- | --- |
| 1 | the shared lists below; `win/abi/src/{audio,pads}.rs`, `kernel/src/pads.rs`, `input/client` |
| 2 | `kernel/src/sched/`, `kernel/src/sync.rs`, `kernel/src/proc/mod.rs`, `kernel/src/syscall/{threadinfo,process,system}.rs`, `kernel/src/tests/sched.rs`, `win/kernel32/src/{thread,child}.rs`, `win/avrt` |
| 3 | `kernel/src/proc/sync.rs`, `kernel/src/syscall/sync.rs`, `kernel/src/timer.rs`, `kernel/src/tests/timers.rs`, `win/ntdll/src/tp.rs`, `win/kernel32/src/{objects,pool,timerq}.rs` |
| 4 | `audio/hda`, `kernel/src/drivers/hda.rs`, `kernel/src/tests/hda.rs`, `xtask/src/sound/record.rs`, `run --sound` |
| 5 | `kernel/src/audio/`, `kernel/src/tests/audio.rs`, `win/samples/src/bin/w32audio.rs` |
| 6 | `audio/mixer`, `audio/client`, `xtask/src/sound/mixer.rs` |
| 7 | `audio/dsp` |
| 8 | `win/ole32`, `win/com` |
| 9 | `input/hid`, `kernel/src/drivers/usb/{mod,xhci,gamepad}.rs`, `kernel/src/tests/pads.rs`, `xtask/src/usbpeer/` |
| 10 | `input/xbox`, `kernel/src/drivers/usb/{xusb,gip}.rs`, `kernel/src/tests/xbox.rs`, `xtask/src/usbpeer/xbox.rs` |
| 11 | `win/xinput` and `win/xinput{1_4,1_3,9_1_0}` |
| 12 | `win/dinput8`, `win/hid`, `win/user32/src/rawhid.rs` |
| 13 | `kernel/src/gui/`, `kernel/src/syscall/user.rs`, `kernel/src/drivers/{ps2,usb/hid}.rs`, `kernel/src/tests/{input,usb,rawinput}.rs`, `win/abi/src/kbd.rs`, `win/user32/src/{input,rawinput}.rs` |
| 14 | `win/mmdevapi`, `win/audioses`, `xtask/src/sound/wasapi.rs` |
| 15 | `win/winmm`, `win/kernel32/src/beep.rs`, `xtask/src/sound/winmm.rs` |
| 16 | `win/dsound`, `xtask/src/sound/dsound.rs` |
| 17 | `audio/xaudio` |
| 18 | `win/xaudio2` and `win/xaudio2_{9,8,7}`, `win/x3daudio`, `xtask/src/sound/xaudio2.rs` |
| 19 | `desktop/shell`, `desktop/settings`, `desktop/compositor/src/soundscene.rs`, the reference images its scenes change, `xtask/src/sound/desktop.rs` |
| 20 | `desktop/sounds`, `kernel/src/fs/install.rs`, `kernel/src/registry.rs`, `win/user32/src/msgbox.rs`, `xtask/src/sound/events.rs` |
| 21 | `audio/tests/apps` |
| 22 | whatever a finding touches |

* **Shared lists, all filled in by piece 1:** `Cargo.toml`'s members and
  every new crate's own dependencies, the kernel's too; `opos_winabi::dll`;
  `SYSTEM_DLLS`, the programs of the initrd, the host tests and the steps
  in `xtask`; `win/rtl/src/apiset.rs` (COM's prefix before the general
  one); `mod` lines in the kernel's `main.rs`, `syscall.rs` and
  `drivers/mod.rs`, in `kernel32` and in `user32`; `hda::init()`'s call;
  the `Object` variants, device paths and dispatch lines in
  `proc/handle.rs`, `syscall/file.rs` and `syscall/device.rs`; the calls of
  `gamepad.rs`, `xusb.rs` and `gip.rs` and a consumer-keys driver in
  `usb/mod.rs`; `SH_SOUND`, `IN_CLIP_CURSOR` and the `IN_RAW_*` operations
  between user32 and the kernel, refusing; the statuses the interfaces name
  that `ntstatus.rs` and `win/rtl/src/error.rs` lack; `soundscene.rs`'s call
  and scene names; one file a piece in `net/fuzz`.
* **Kernel tests** are named one by one in `kernel/src/tests.rs`; piece 1
  makes it join a list from each new file of `kernel/src/tests/`.
* **Moved or added for others by piece 1:** the thread information calls out
  of `syscall/sync.rs` into `threadinfo.rs`, with every reader of a
  thread's priority going through `Thread::priority()` (2, 3);
  `proc::spawn_at(name, args, priority)` for the mixer (5); and
  `Segment::memory_below(pages, limit)` for sound cards without 64-bit
  addresses (4, 5).
* **C programs need no list:** the harness takes every file of
  `win/tests/c`.
* **Documents:** no piece of round 1 edits STATUS.md, ROADMAP.md or
  ARCHITECTURE.md, whose merges cost Phase 6 the most hands. Each leaves its
  text in its commit message; the merge of its batch puts it in.
* **Changing a file that is not one's own** is a commit of its own, small,
  sent to the owner first.

**Phase 6's leftovers.** None is taken here. The networking, driver and App
Store items of STATUS.md's "Review of Phase 6" belong to the session "Fix
Phase 6's networking leftovers". Phase 7 takes these older items, because
sound and games need them: thread priorities (2), timer queues (3), COM
(8), the mouse's missing inputs, raw input and ClipCursor (13), a sound page
(19) and MessageBeep (20).

**Decisions for the project's owner.** Work goes on with the defaults.

| Question | Default |
| --- | --- |
| Microphones? QEMU's WAV back end cannot record, so a capture path could not be tested. | No: loopback capture only; waveIn and DirectSoundCapture say there is no device. |
| Xbox 360 and Xbox One pads, besides plain HID ones? Tested with scripted pads only. | Yes: most PC games mean these, and Microsoft publishes both protocols. |
| XAudio2 in this phase (pieces 17 and 18)? | Yes: many games play through it, themselves or through their engine. |
| Latency: Windows's 10 ms periods, or smaller ones? | Windows's: about 30 ms from program to device, no low-latency periods yet. |
| `cargo xtask run`: may it play through the PC's speakers? | Silent unless `--sound` is given. Tests never can. |
| System sounds: on after installing? | On, quiet, OpOS's own; no start-up sound. |
| QEMU's `usb-redir` protocol, whose public description comes from the SPICE project: may the harness speak it? | Yes: it is QEMU's interface, only the test harness speaks it, the code is ours, and nothing of it ships. |
| Trying a real PC's sound card? | Not needed to finish; the driver is written for real codecs and STATUS.md says it was only tried in QEMU. |

*Exit criteria:*
- Samples played by a program through WASAPI, waveOut, DirectSound and
  XAudio2 are found in QEMU's recording bit for bit where the format is
  the device's own, and within the stated tolerance where they were
  resampled, on both controller models. Every gap or repeat in a recording
  is one the system counted itself.
- With hogs on every processor, no period is missed for a reason inside
  OpOS; two minutes of playing four streams while the desktop animates
  passes the same check.
- The host tests pass: the resampler's bounds, the codec graphs, the
  XAudio2 engine against Windows's recordings, and the mutated WAV files,
  HID descriptors and controller packets without a panic, a hang or an
  allocation beyond the limits.
- Scripted HID, Xbox 360 and Xbox One pads work through XInput,
  DirectInput and raw input, unplugged and plugged back, with rumble.
- The C and C++ programs of pieces 2, 3, 8, 11-18 and 20 and the four
  ordinary programs of piece 21 print in all their builds what they print on
  Windows, except builds the harness reports as not compared, each with
  its reason. No test made a sound on the host or changed its settings.
- The arcade game runs from the launcher, played by a scripted pad, with
  its sounds found in the recording; the volume keys, the panel and the
  Sound page change what is recorded.
- OPOS-METRIC figures are reported for wake-up latency, the audio
  interrupt, mixing cost per stream, latency from program to device,
  glitches (the host's and OpOS's own apart), controller latency and
  XInput's cost per poll. They have no pass mark.
- Every review finding is fixed or listed in STATUS.md.

## Phase 8: GPU

OpOS's own graphics layer, a software GPU behind it that is the reference
for every picture, a shader form with its compilers, a driver for Intel's
Xe-LP graphics, and the desktop drawn by the GPU. Phase 9's Direct3D sits
on this layer.

The phase is cut like Phase 7: twenty-four of its twenty-seven pieces start
on the same day. What they share is written out in
[ARCHITECTURE.md](ARCHITECTURE.md#gpu-phase-8), which is also the design
they follow; the definitions there were compiled as they stand, each crate
by itself.

Four facts decided the plan ([measured](ARCHITECTURE.md#what-this-rests-on)
before it was written):

* QEMU's 3D device works on this PC, but only with virgl, whose commands
  are described nowhere but in Mesa's and virglrenderer's code. **OpOS does
  not use it**, and the line "virtio-gpu 3D" of the first roadmap is
  replaced by a software GPU of OpOS's own.
* No GPU that OpOS could drive is reachable from QEMU here. The Intel
  driver is checked by a model written from the manuals, by Intel's own
  assembler and by the software GPU. **It has not run on a chip when the
  phase ends**, unless the owner agrees to piece 27.
* Intel's Xe-LP is the only current family whose public manuals cover
  everything, without firmware. The PC's UHD 770 belongs to it, but has no
  manual of its own.
* Windows's WARP and `iga64.dll` are on this PC and give reference pictures
  and encodings without a GPU.

Each piece is one session of work and ends with its own tests passing, 0
compiler warnings and a commit. *Side by side* names the parts its subagents
take. *Exit* is what must pass before it is merged. *Joined* are checks that
need other pieces too: the piece writes them, they answer `OPOS-WAITS` until
then ([how](ARCHITECTURE.md#what-tests-it)), and run by themselves once
what they need is merged. Nothing is installed on the host, no driver,
device or display setting is changed, and no test opens a window on it.

1. **The ground.** *Done.* The definitions of ARCHITECTURE.md's "The shared
   interfaces" in files of their own, refusing honestly; every new crate as
   an empty one that builds, with all its dependencies (so `Cargo.lock`
   changes once); the shared lists below. The seam in the compositor:
   `render.rs` with today's code as the CPU renderer, and all scenes and the
   desktop drawing through it; what `Scene`, `Layer`, `Windows` and `Display`
   gain. A simple `Crew` and a simple `Fence` that work. `DataSection`'s mark
   (plain, resident, for the screen). The table of checks that wait. The
   steps `gpu-kernel` and `gpu`, empty. `opos.gpu=`. No picture and no
   behaviour changes.
   *Side by side:* crates and lists; the compositor's seam; the harness.
   *Exit:* the whole suite passes; the 127 reference pictures are untouched;
   the definitions in the tree are the document's (a test compares them); a
   check marked as ready that still refuses fails the run.
2. **The GPU in the kernel.** *Done.* `\Device\Gpu`: adapters, devices, memory as
   sections, addresses, queues, jobs held until their waits are over, fences
   with waits and events, figures, recovery; the test engine, which runs
   small programs of its own (fill, copy, wait, write a value, fault, hang)
   through page tables of its own. Its tests take the engine and a table of
   such programs, so that piece 20 runs them over Xe's.
   *Side by side:* memory and addresses; fences; queues and recovery; the
   test engine; hostile programs.
   *Exit:* kernel and user-mode tests: every code, its errors and wrong
   lengths; 64 queues waiting on each other in random graphs end in an order
   the fences allow; a program killed in each state of a job, also with its
   handle duplicated elsewhere; a fault and a hang lose that device alone
   while a second program draws on; one program's three resets shut out that
   program alone. **Hostile calls:** sums that wrap or pass a section or the
   address bits, unaligned values, counts above their limits, writing
   through a read-only section, plain sections, handles that are closed, of
   another type or another process's, the owner's codes from others, memory
   closed under a job that waits, memory without end, CLOSE against SUBMIT
   and WAIT on another thread; then 100,000 random calls from two processes
   on four threads: no panic, no page of the other reachable, none leaked. A
   system call's instructions, counted with `-icount`, unchanged within 1 in
   100.
3. **Memory for devices.** *Done.* BARs of 4 GiB and more (today such a BAR
   vanishes), mapping a part of a BAR, giving a mapping back, cache kinds in
   programs' mappings (SEC_WRITECOMBINE, SEC_NOCACHE, PAGE_WRITECOMBINE), an
   interrupt on a chosen processor.
   *Side by side:* PCI and the kernel's mappings; sections and page tables;
   C programs.
   *Exit:* kernel tests with QEMU's `pci-testdev` at 8 GiB: found and mapped
   (its memory is written and read in a machine of its own with
   `membar-backed=on`, only where 12 GB are free, else "not compared"); an
   interrupt sent to each of four processors arrives there; 10,000 mappings
   made and given back leak nothing and a stale access faults; the page tables
   show the kind asked for in every way of mapping, also after a change of
   protection and a copy on write; C programs compared with Windows for
   flags, errors and what VirtualQuery says.
4. **The graphics layer.** *Done.* `opos-gpu`: devices, memory and resources, heaps,
   lists with their checks, queues, fences, chains; its two systems, OpOS and
   the host; a back end `null` that checks and draws nothing.
   *Side by side:* resources and heaps; lists and their checks; queues,
   fences and lifetime; the two systems.
   *Exit:* host tests: every command's rules, each with a list that breaks
   it; resources live exactly as long as they must, over random schedules,
   with either `Hold`; lists recorded on 16 threads at once. *Joined* (2):
   the same tests in OpOS.
5. **The shader form.** *Done.* `opos-shader`: the builder, the checker, the text
   form, the interpreter.
   *Side by side:* form, checker and text with their fuzz target; the
   interpreter's arithmetic; its memory, textures and barriers; a generator
   of random valid shaders.
   *Exit:* host tests: each operation at its edges against tables from WARP
   (a compute shader run on Windows prints them): the exact ones bit for bit
   (every NaN counts as one), the inexact ones within the functional
   specification's error of the true value, WARP's answers too; text read
   back gives the same shader; mutated text gives errors, no panic; a
   million random shaders run without one.
6. **Shader passes.** *Done.* `opos-shader-passes`: folding, common expressions, dead
   code, variables made values, what varies between lanes, last uses.
   *Side by side:* the simplifications; the analyses.
   *Exit:* each pass keeps the results of random shaders of exact operations
   bit for bit; the analyses are checked against what the interpreter sees; a
   figure for instructions saved on the test scenes' shaders (11's first
   part). *Joined* (13): on the compositor's.
7. **Textures.** *Done.* `opos-texture`: every format's load and store, BC1 to BC7,
   layouts, sampling (filters, anisotropy, wraps, borders, comparison, mip
   choice, gather, cubes across their edges).
   *Side by side:* formats; blocks; sampling; the WARP programs.
   *Exit:* host tests against WARP's recorded results: loads and blocks
   exact, stores exact, filtering within 1 in 255 or the specification's
   bound; every 8 and 16-bit value there and back; mutated blocks decode to
   something and read nothing outside.
8. **The rasterizer.** *Done.* `opos-raster`: fetching vertices, clipping, set-up,
   bins, coverage, interpolation, depth and stencil, blending, 1 to 8
   samples, counting.
   *Side by side:* vertices and clipping; coverage and interpolation; depth,
   stencil and blending; bins and threads.
   *Exit:* host tests: coverage of a million random triangles on the 1/256
   grid equals an exact reference in integers, and WARP's for a recorded
   set; every blend and stencil state against a plain reference; the same
   picture with 1 and 28 threads; no write outside a target (guard pages).
9. **The x86-64 compiler.** *Done.* `opos-jit`: an encoder for AVX2 and FMA, register
   allocation, structured flow under masks, calls out for textures.
   *Side by side:* the encoder; allocation and flow; arithmetic, with the
   functions processors lack; memory and calls.
   *Exit:* host tests: random shaders of exact operations give the
   interpreter's bits; each inexact operation within the specification's
   error; the encoder against `objdump` for every form; at least ten times
   the interpreter's speed on the test scenes' shaders, both timed in turn
   on one thread in one run. A C program's check of generated code
   in OpOS under load on four threads.
10. **The software GPU.** *Done.* `opos-soft`, a back end: views, pipelines,
    translating lists, copies, clears, resolves, queries, indirect draws,
    compute groups with barriers, queue threads. It draws with 5, 7 and 8,
    and with 9 when that is merged.
    *Side by side:* copies, clears and queries; draws; compute; queues.
    *Exit:* host tests, over the first parts of 4, 5, 7 and 8: every command
    against a plain reference; groups of 1,024 threads with barriers; two
    queues that wait for each other in turn. *Joined* (4, 7, 8, 11): every
    scene within its tolerance of WARP; without AVX2 a few of them in OpOS.
11. **Scenes and their references.** *Done.* `opos-gpuscenes`: about sixty scenes
    that together use every state the layer has; `warp.cpp`, which draws
    them on Windows; the comparison; `gpuscenes.exe`; the `gpu` step with
    `cargo xtask gputest` and `cargo xtask warp`.
    *Side by side:* scenes of geometry and states; of textures and formats;
    of shaders and compute; the Windows program; the step.
    *Exit:* each scene is the same twice on WARP; a list says which scene
    covers which state and what its reference is (WARP, or the plain one
    written here where Direct3D 11 lacks the state), and no state is without
    one; in every scene a changed pixel, a shifted triangle and a missing
    draw are each caught; every tolerance above one step says why. *Joined*
    (4, 10).
12. **The compositor on every processor.** *Done.* First measured apart: building
    the windows' layers, composing, presenting. Then `compose_with`: bands
    of damage and glass over a crew, and the copying of windows' pixels;
    `opos-crew` tuned for OpOS (who wakes whom, what a waking costs).
    `cargo xtask frames`.
    *Side by side:* bands and glass; reading the windows; the crew; the
    figures.
    *Exit:* host tests: the same pixels bit for bit as one thread's, for
    random scenes and 1 to 28 threads; the reference pictures untouched;
    `cargo xtask frames`: opening, closing, minimizing and restoring a
    window and the launcher's pop at 60 a second with at most one frame
    missed in each. Sizing, animations that wait for a program to start, and
    all figures with four processors are reported, not judged. An idle
    desktop still sleeps.
13. **The GPU renderer.** *Done.* `opos-render-gpu`: textures for layers, uploads of
    what changed, pipelines for pictures, shadows and blur, damage,
    chains read where they lie; in the compositor, presenting from memory
    and the way back to the CPU renderer.
    *Side by side:* pictures and corners; shadows and blur; damage and
    uploads; falling back.
    *Exit:* host tests: the lists of all 127 pictures' scenes pass the layer's
    checks over `null`; the shaders, run by the interpreter for random layers,
    are within 2 in 255 of the CPU renderer. *Joined* (4, 10, 14): every
    reference picture within 2 in 255 on the software adapter; the device
    lost in the middle of an animation leaves no wrong picture; the option
    and the registry's value choose the renderer.
14. **The screen.** *Done.* `Screen` with the framebuffer and virtio-gpu behind it,
    the scan-out as a list of pages, any size on virtio-gpu;
    `OpPresentMemory`; the console's side of both.
    *Side by side:* the trait and the framebuffer; virtio-gpu;
    presenting from memory.
    *Exit:* kernel tests for each size from 640x480 to 3840x2160, also with
    memory in pieces; every picture as before. *Joined* (2): presents
    whose point comes late or never; the owner killed after a present: the
    console comes back.
15. **Windows that present pictures.** *Done.* Chains in the kernel, their layers
    in the compositor (`chains.rs`), resizing, chains nobody looks at,
    chains whose program hangs or dies.
    *Side by side:* the kernel's chains; the compositor; the test programs.
    *Exit:* kernel tests over piece 1's `Fence` and memory made by the tests:
    `interval`, when a present is due, a fifth present that waits, a new
    chain in the old one's place, presents that go on without a compositor,
    and hostile numbers in NewChain and Present (sizes that wrap or pass
    the section, damage outside, serials that go back, another's window),
    each an error. *Joined* (2, 4): programs that draw with the processor
    into a chain; the compositor hashes each picture before and after it
    reads it, and none changes; a `ready` that never comes leaves the
    old picture and a desktop that answers; a window sized while it presents;
    pictures a second as a figure.
16. **Xe-LP's instructions.** *Done.* `opos-xe-isa`: encoding, decoding, Intel's
    notation; `cargo xtask xe-check`.
    *Side by side:* arithmetic and regions; flow and messages; the check
    against `iga64.dll`.
    *Exit:* every one of `forms()` (each opcode with each number type and
    operand kind the manual allows) encodes as `iga64` does and decodes back,
    both ways, with every dependency mark;
    random bytes give an error or an instruction that encodes to them.
17. **Xe-LP's compiler.** *Done.* `opos-xe-compiler`: payloads, selection, regions,
    register allocation with spilling, flow, messages for textures, memory
    and targets, dependency marks and their checker, 8 and 16 lanes.
    *Side by side:* selection and arithmetic; payloads and messages;
    allocation and spilling; dependency marks and their checker.
    *Exit:* host tests: every scene's shaders (11's first part) compile at 8
    and 16 lanes; the checker accepts all of them and refuses each with one
    needed mark removed. *Joined* (16, 24): they run in the simulator with
    the interpreter's results (exact operations bit for bit, the others
    within their error, no 64-bit floats), and so do random shaders. It is
    written for 8 lanes without spilling first and merged with both.
18. **Xe-LP's state and commands.** *Done.* `opos-xe-user`, a back end: surface and
    sampler states, tiled layouts, pipelines, batches, copies, clears,
    queries, compute.
    *Side by side:* surfaces and layouts; the 3D pipeline's state; draws,
    copies and compute; barriers and flushes.
    *Exit:* host tests: each packet against the bytes piece 19 worked out from
    the manual; layouts against its formulas; the start of a batch as the
    manual asks for it. *Joined* (4, 10, 11, 16, 17, 19, 24): every scene's
    batch, replayed from its bytes alone, gives the software GPU's picture.
19. **The model of the engine.** *Done.* `opos-xe-model`: registers, both page
    tables with their address caches, execution lists, rings, contexts
    interrupted at each new list, the commands decoded to named fields and
    checked against the manual's rules, display registers, hangs and faults;
    a recording of real registers as a start. `no_std`, so that the kernel's
    test build can put it behind the real driver. For one packet of each
    kind it also writes the bytes the manual asks for into a file of its own,
    the one thing piece 18 reads of it.
    Written from the manuals alone: the sessions of 19 and 24 do not read the
    driver, the compiler or the back end, nor their sessions this code,
    until all are done.
    *Side by side:* registers and tables; lists and rings; the command
    decoder; the display.
    *Exit:* host tests written from the manual's own examples and rules; an
    entry taken away without a flush is still used, and noticed; random
    writes and batches give errors, no panic.
20. **Xe-LP's kernel driver.** *Done.* `opos-xe` and `kernel/src/drivers/xe.rs`:
    finding the chip, waking it, memory kinds, workarounds with their places
    in the manual, tables, contexts, submission, interrupts, resets, figures.
    *Side by side:* starting and workarounds; tables; contexts and
    submission; faults and resets.
    *Exit:* host tests with a plain recorder of registers: the exact order of
    writes the manual asks for. *Joined* (2, 19): in host tests, every
    register write is allowed and awake, and 1,000 resets at random moments
    lose no job of another device that had not begun; in QEMU with
    `opos.xe=model`, piece 2's tests pass over this driver with Xe's own
    commands. A machine without the chip behaves as before;
    `opos.gpu=off`, `try` and an unproven chip do what the design says.
21. **Xe-LP's screen.** *Done.* `gpu/xe/engine/src/display.rs`: reading what the
    firmware lit, flips, the vertical blank, the cursor plane where it has
    room, going back to the console, EDID over AUX and GMBUS.
    *Side by side:* planes and flips; the cursor and the vertical blank;
    EDID and the console.
    *Exit:* host tests with recorded registers: only a named list of
    registers is ever written (the plane's control, stride and address, the
    cursor's, the interrupt's, AUX's and GMBUS's); every way out leaves the
    plane as the firmware did. *Joined* (14, 19, 20): piece 14's kernel
    tests with `opos.xe=model`.
22. **Starting from a USB stick, and the probe.** *Done.* OpOS has only started from a
    CD and from disks in QEMU. The ISO as a stick (`usb-storage` with
    `bootindex`); `opos.probe`: a start that mounts nothing, writes to no
    disk, reads the PCI list, the chip's identification and display
    registers (a fixed list, each harmless by the manual), shows them on the
    screen, one page a key, and as a code a phone's camera can photograph;
    on the PC, `cargo xtask probe` turns the text into a recording
    (`Model::recorded` reads it). README's page on starting a real PC, with
    what can go wrong.
    *Side by side:* the stick's image and the start; the probe; the code and
    the reader; the page.
    *Exit:* QEMU starts from the stick, installs from it and runs the
    desktop; the probe's machine has three disks whose every byte is
    unchanged after it; the recording read from a screenshot equals the
    serial log's.
23. **Changing the screen's size.** *Done.* EDID; the size from the host's event,
    from Settings and at the start from the registry; WM_DISPLAYCHANGE and
    what windows, the dock, the wallpaper, the pointer and GDI do then;
    EnumDisplaySettings, ChangeDisplaySettings and EnumDisplayDevices;
    Settings' Display page.
    *Side by side:* the kernel and the compositor; user32, gdi32 and the
    shell; EDID with its fuzz target, and Settings; the harness's VNC client.
    *Exit:* kernel tests of the window manager's side; C programs compared
    with Windows (queries only: nothing changes the host's mode); hostile
    EDID gives errors. *Joined* (14): the VNC client changes the size under
    the desktop with windows open, fifty times, and the picture equals one
    drawn from new.
24. **The simulator of an execution unit.** *Done.* `opos-xe-eu`: runs a compiled
    shader's instructions and notes a value read before it was waited for;
    `replay`, which draws a batch from its bytes: the state's fields, tiled
    surfaces, vertex layouts and the shader in the simulator, over
    `opos-raster`. Written from the manuals alone, like 19.
    *Side by side:* regions and arithmetic; flow and masks; messages for
    textures, memory and targets; the replay.
    *Exit:* host tests from the manual's own examples; each arithmetic
    form against plain Rust. *Joined* (16, 19): over `decode`; random
    instructions give errors, no panic.
25. **Programs and the exit tests.** *Done.* In `gpu/tests/apps`: a scene of 1,000
    lit cubes with textures and shadows, a compute program (particles), a
    window that is sized while it draws; Task Manager's GPU column and page;
    two programs drawing for two minutes while the desktop animates; every
    check that waited for another piece, now run; all scenes in OpOS.
    *Side by side:* one program each; Task Manager; the long runs.
    *Exit:* the phase's exit criteria, `OPOS-WAITS` nowhere.
26. **The review of the phase.** *Done.*
    A correctness review (the kernel, the unsafe code of the software GPU and
    the driver by hand; the rest by review agents), a longer campaign of the new fuzz targets, the figures from a
    quiet PC (system calls' too, before and after, A B B A). The Intel parts
    are read once more against the manuals by someone who wrote neither side.
    Every finding fixed with a test that fails first, or listed in STATUS.md.
    It reads while 25 works, and fixes once 25 is merged.
    *Side by side:* one reviewer for each part of the design.
    *Exit:* every finding closed, STATUS.md and ARCHITECTURE.md as built.
27. **First light on the PC**, *put off by the owner until OpOS is finished*;
    then only with the owner's yes and the owner at the PC:
    the screen's cable in the mainboard's socket, the probe stick,
    then OpOS with `opos.gpu=try` and the disks left alone. Each start is one
    step further: the probe's registers; the screen alone (flips); a job of
    nothing; a clear; a triangle; the scenes; the desktop. Between them the
    session works from the recordings.
    *Exit:* what ran and what did not, in STATUS.md. The phase does not wait
    for it.

**Order.** Round 1 is pieces 1 to 24, all started at once; round 2 is 25 and
26. An arrow means "merged first":

```
 1 ──► the first parts of 2, 4, 5, 7, 8, 11, 16 ──► every other piece's merge
       (not its start)

 2 ──► joined checks of 4, 14, 15, 20      14 ──► those of 13, 21, 23
 5, 7, 8 ──► draws in 10                   9, 6 ──► speed in 10, better code in 17
 4, 10 ──► joined checks of 11, 13         16, 24 ──► those of 17
 4, 10, 11, 16, 17, 19, 24 ──► 18's scenes replayed
 16, 19 ──► joined checks of 24            19 ──► those of 20
 19, 20 ──► joined checks of 21            22 ──► 27

 2 to 24 ──► 25 ──► 26's fixes             26 and the owner's yes ──► 27
```

* **First parts.** The owners of what others call merge something simple and
  whole within their first hour after piece 1: 2 OPEN, MEMORY and fences on
  the software adapter; 4 the layer over `null`, with its host system; 5 the
  builder, the checker and an interpreter of straight arithmetic; 7 the
  layouts and the plain formats; 8 a slow rasterizer without bins; 11 the
  scenes' shaders; 16 the encodings of Mov, Add, Mul, Mad and Send. The
  others build against those.
* **Before 1 is merged** the others do what needs nothing from it: read the
  specifications and manuals, write the WARP programs and record what they
  print, and write their cores. The crates of 5 to 9, 16 to 21 and 24 need
  only the definitions, which the document has.
* **The longest chain** is 1, then 5 with 7 and 8, then 10, then 25, then
  26: five sessions deep.
* **If fewer sessions run**, start them in this order: 1, 5, 4, 2, 8, 7, 10,
  11, 14, 12, 9, 13, 15, 23, 16, 17, 19, 24, 20, 18, 6, 3, 21, 22.
* **If the owner says no to Intel** (below), 16 to 21, 24 and 27 fall away
  and nothing else changes: seventeen pieces start at once.

**One PC for all.**

* **Fifteen of the twenty-four need no QEMU for most of their work** (4 to
  11, 16 to 21 and 24): `cargo test -p <crate>` on small crates. That is why
  this phase can run wider than the last one.
* **Disk.** A session that builds the system takes about 2.5 GB with full
  test runs, one that only tests its crates well under 1 GB: about 40 GB in
  all, of 55 GB free on 2026-12-23. The worktrees of finished sessions hold
  86 GB of build output that can be made again; removing it is the owner's
  or the coordinator's to decide, before round 1.
* **Memory.** `CARGO_BUILD_JOBS=4`; no build or QEMU while less than 3 GB is
  free. Tests that use all threads (8, 9, 12) take at most eight unless they
  run alone.
* While working: host tests, `OPOS_KTEST_ONLY`, `OPOS_CTEST_ONLY`, the `gpu`
  step for one's own scenes.
* Pieces 1, 2, 3, 12 and 14 change what everything runs on: one full run each
  before merging. The others need none.
* Whoever merges makes one full run for each batch: 1; the first parts; then
  2, 3, 5, 7, 8, 14, 16; then 4, 6, 9, 10, 11, 12, 19; then 13, 15, 17, 20,
  23, 24; then 18, 21, 22; then 25; then 26: about eight batches, thirteen
  full runs. The GPU's kernel tests have a start of their own, since the
  others already take 164 of their 300 seconds.
* Figures taken while others work mean nothing. Piece 12's exit is measured by
  the coordinator with the other sessions at rest; piece 26 takes the rest.
* Subagents read, probe and write files of their own; the session alone
  builds and runs QEMU.

**Whose file is it.** Piece 1 creates every file below that does not exist.

| Piece | Its own files |
| --- | --- |
| 1 | the shared lists; `win/abi`, `gpu/types`, `kernel/src/gui/{screen,mod}.rs`, `kernel/src/proc/`, `xtask/src/{main,qemu}.rs`, `xtask/src/gpu/waits.rs`, `desktop/compositor/src/render.rs`, every other file of the compositor not named below |
| 2 | `kernel/src/gpu/{mod,memory,queue,fence,test}.rs`, `kernel/src/syscall/device.rs`, `kernel/src/tests/gpu.rs`, `win/samples/src/bin/w32gpu.rs` |
| 3 | `kernel/src/mm/`, `kernel/src/drivers/pci.rs`, `kernel/src/irq.rs`, `kernel/src/syscall/section.rs`, `kernel/src/tests/devmem.rs`, `win/kernel32/src/memory.rs` |
| 4 | `gpu/layer` |
| 5 | `gpu/shader` |
| 6 | `gpu/shader-passes` |
| 7 | `gpu/texture` |
| 8 | `gpu/raster` |
| 9 | `gpu/jit` |
| 10 | `gpu/soft` |
| 11 | `gpu/scenes` with `gpu/scenes/shaders`, `xtask/src/gpu/{mod,scenes,warp}.rs` |
| 12 | `desktop/gfx`, `desktop/crew`, `desktop/compositor/src/{cpu,windows}.rs`, `xtask/src/gpu/frames.rs` |
| 13 | `desktop/render-gpu`, `desktop/compositor/src/gpu.rs`, `xtask/src/gpu/renderer.rs` |
| 14 | `kernel/src/gui/display.rs`, `kernel/src/console.rs`, `kernel/src/drivers/{virtio,virtio_gpu}.rs`, `kernel/src/syscall/gui.rs`, `kernel/src/tests/{virtio_gpu,display}.rs`, `desktop/compositor/src/display.rs` |
| 15 | `kernel/src/gpu/chain.rs`, `kernel/src/gui/{paint,wm}.rs`, `desktop/compositor/src/chains.rs`, `kernel/src/tests/chain.rs`, `xtask/src/gpu/chains.rs`, `gpu/tests/chains` |
| 16 | `gpu/xe/isa`, `xtask/src/gpu/xecheck.rs` |
| 17 | `gpu/xe/compiler` |
| 18 | `gpu/xe/user` |
| 19 | `gpu/xe/model` |
| 20 | `gpu/xe/engine` but `display.rs`, `kernel/src/drivers/xe.rs`, `kernel/src/tests/xe.rs` |
| 21 | `gpu/xe/engine/src/display.rs`, `kernel/src/drivers/xe_display.rs` |
| 22 | `boot`, `bootinfo`, `kernel/src/hwprobe.rs`, `xtask/src/{iso,fat,image_check,stick,hwprobe}.rs`, README's page |
| 23 | `kernel/src/gui/{resize,router}.rs`, `kernel/src/tests/modes.rs`, `desktop/edid`, `win/win32u`, `win/user32`, `win/gdi32`, `desktop/shell`, `desktop/settings`, `desktop/compositor/src/desktop.rs`, `xtask/src/gpu/{vnc,modes}.rs` |
| 24 | `gpu/xe/eu` |
| 25 | `gpu/tests/apps`, `desktop/taskmgr` |
| 26 | whatever a finding touches |

* **Shared lists, all filled in by piece 1:** `Cargo.toml`'s members and
  every new crate's dependencies, the kernel's and the compositor's too;
  `HOST_TESTS`, the programs of the initrd, the steps and commands of
  `xtask`; `mod` lines and `init()` calls in the kernel's `main.rs`,
  `drivers/mod.rs`, `gui/mod.rs` and `syscall.rs`, in `user32` and in the
  compositor; the `Object` variants (`Gpu`, `Fence`), the path and the
  dispatch lines in `proc/handle.rs`, `syscall/file.rs` and
  `syscall/device.rs`, with chains' codes going to `chain.rs`;
  `gpu::process_ending` in `finish_process`; the call `resize::changed` in
  the window manager, for the work area and the windows; the three calls'
  numbers behind a moved `user::END`, refusing, in the kernel's table and
  win32u, two of them going to `resize.rs`; user32's exports of the display
  functions in a `display.rs`; in `win/abi`, every new field and constant;
  in the harness, `Machine` with a stick, a VNC port, `pci-testdev` and a
  number of processors; the statuses missing from `ntstatus.rs` and
  `error.rs` (STATUS_DEVICE_REMOVED); one list a file in
  `kernel/src/tests.rs`; the kernel's feature `xe-model`; C programs are new
  files in `win/tests/c`, each of one piece; one file a piece in `net/fuzz`
  (shader text, blocks, EDID, Xe instructions, batches).
* **Nobody fixes another's file.** In Phase 7 two sessions sometimes
  repaired the same shared file in their own ways, and the merges paid for
  it. Here, who finds a fault in a file that is not theirs writes a test or
  two lines to its owner (`SendMessage`), goes on with a stand-in, and
  leaves the file alone. When the owner's session has ended, the coordinator
  names one who repairs it. The same holds for flaky tests and for the
  harness, whose owner in this phase is piece 1, then piece 11.
* **Files that several want:** `desktop/gfx/src/scene.rs` and the
  compositor's `windows.rs` are 12's; 13, 15 and 23 need only what piece 1
  adds to them. `kernel/src/gui/display.rs` is 14's; 21 comes to it only
  through `Screen`. `wm.rs` is 15's; 23 works in `resize.rs`.
* **Documents:** no piece of round 1 edits STATUS.md, ROADMAP.md or
  ARCHITECTURE.md. Each leaves its text in its commit message; the merge of
  its batch puts it in.

**Leftovers of Phases 5 to 7** (STATUS.md):

| Leftover | Here? |
| --- | --- |
| Opening and closing windows and the launcher's pop below 60 a second; composing on one thread | Yes: 12, for every machine; 13 for those with a GPU. An animation that waits for a program to start stays listed if it still misses frames |
| No mode setting; Settings without display modes; the display event never tested; virtio-gpu without EDID | 14 and 23 |
| Presents can tear and the frame clock is made up on real hardware | 14 and 21, on Xe |
| Surfaces that present whole pictures (planned in Phase 5) | 15 |
| Never started from USB; never on real hardware | 22 in QEMU; 27 with the owner's yes |
| Task Manager without a GPU column | 25 |
| "virtio-gpu 3D" of the first roadmap | Dropped: not used |
| virtio-gpu's scan-out must be one contiguous block | 14: a new size must not fail for lack of one (a list of pages) |
| The console once unflushed for 5 s on virtio-gpu | 14 owns the driver: looked for once more, else it stays listed |
| Sound over HDMI | Not here: needs mode setting on real hardware |
| Programs' own cursors, GetDC(NULL) with pixels, AlphaBlend and GradientFill, other sizes than 96 DPI, the desktop starting by itself, blur radius above 9 | Not here: the desktop's own list, no GPU needed |
| Microphones, USB headsets, networking's and the store's items | Not here |

**Decisions for the project's owner.** Work goes on with the defaults.

| Question | Default |
| --- | --- |
| virgl, QEMU's 3D commands, known only from Mesa's and virglrenderer's MIT-licensed files? It would show the layer on a real card inside QEMU. | No: it breaks the rule that nothing is derived from Mesa, and its makers say it is no longer maintained. |
| Intel Xe-LP as the first real GPU, although nothing can run on a chip in the tests? | Yes, against Rocket Lake's and Tiger Lake's manuals. The other way is to leave 16 to 21 and 24 out until there is a machine to try them on. |
| The PC's UHD 770: Intel's terms allow software "intended to execute on the Intel product(s) referenced" in a manual, and no public manual names it. (Much of what is written for Rocket Lake comes from Tiger Lake's manual, so the question touches it too.) | Written for Rocket Lake, which is named. The UHD 770 stays marked "unproven" and off unless `opos.gpu=try` is given. Whether that is enough is the owner's to judge; this is no legal advice. |
| Starting OpOS on this PC from a stick (piece 27)? It needs the owner there, the screen's cable moved to the mainboard, perhaps firmware settings (Secure Boot, the internal graphics). | No, until the owner says so. Piece 22 makes the stick and proves in QEMU that the probe writes to no disk. |
| Turning the UHD 770 on in Windows's Device Manager, so that compiled shaders could run on it through Intel's own driver? | No: a device setting of the host. `iga64` and the simulator serve. |
| Turning on the Windows Hypervisor Platform, so that QEMU runs near native speed? | No: a Windows feature. The figures stay TCG's. It would show the desktop at real speed, for the price of a restart. |
| Removing the build folders of finished sessions (86 GB)? | Not done by any piece. Asked for before round 1: 55 GB free is enough, but not by much. |
| How near must pictures be? | Coverage exact for corners on the grid; colours within one step of WARP unless a scene says why; the GPU renderer within 2 in 255 of the CPU's. |
| The desktop drawn by the software GPU where there is no real one? | No: the CPU renderer is faster there. |

*Exit criteria:*
- Every scene drawn by the software GPU agrees with its reference (WARP's
  picture, or the plain one where Direct3D 11 lacks the state) within its
  tolerance, natively and, in a run of all of them, in OpOS; a list shows
  that each state of the layer is used by a scene.
- Random shaders of exact operations give the same bits in the interpreter,
  the x86-64 compiler and, in the simulator, the Xe-LP compiler; each inexact
  operation stays within the specification's error in all three.
- The desktop draws through either renderer: the 128 reference pictures are
  exact with the CPU's and within 2 in 255 with the GPU's.
- `cargo xtask frames` passes on a quiet PC: windows open, close, minimize
  and restore and the launcher pops at 60 frames a second in QEMU with
  eight processors, at most one frame missed in each.
- No hostile call or number reaches another program's memory, stops
  another program's drawing or stops the compositor.
- Three programs draw through the graphics layer in windows, are sized,
  hung and killed, and the desktop and the other programs go on.
- The screen's size changes while the desktop runs, from the host and from
  Settings.
- The Intel driver, its compiler and its back end pass their tests on the
  model, in host tests and in QEMU, every instruction form agrees with
  `iga64`, and every scene's batch, replayed from its bytes, gives the
  picture. STATUS.md says that none of it has run on a chip, or, after
  piece 27, exactly what has.
- OpOS starts from a USB stick in QEMU, and the probe writes to no disk.
- Damaged shader text, blocks, EDID, instructions and batches give errors
  without a panic, a hang or an allocation beyond the limits.
- OPOS-METRIC figures are reported for submission, scenes, fill rate,
  triangles, compiling, both renderers and chains. They have no pass mark.
- Every review finding is fixed or listed in STATUS.md.

## Phase 9: Direct3D and Game Mode

Games draw: Direct3D 11 (with 10), 12 and 9 over the graphics layer, DXGI's
swap chains, translators for Microsoft's shader bytecodes, an HLSL
compiler, geometry shaders and tessellation in the software GPU, the
functions of Windows that games import, and Game Mode.

[ARCHITECTURE.md](ARCHITECTURE.md#direct3d-and-game-mode-phase-9) is the
design the pieces follow; [what they
share](ARCHITECTURE.md#phase-9s-interfaces) was compiled there as it stands.

Four facts decided the plan ([measured](ARCHITECTURE.md#what-this-rests-on-phase-9)
before it was written):

* **None of ten installed games gets past OpOS's loader today**, whatever it
  draws with. Piece 6 is as important as all of Direct3D.
* **OpOS's own DLLs can run natively on the PC**, beside a test program, and
  be compared with Microsoft's on WARP in seconds. Pictures are therefore
  proven on the host first and in QEMU second.
* **The software GPU lacks geometry shaders, tessellation and stream output**,
  which feature levels 10_0 and 11_0 demand. They come early, beside the
  runtimes.
* **The software GPU shows that games draw rightly, not fast.** Old and small
  games are the ones to expect at a playable rate; the real speed waits for
  a real GPU.

Each piece is one session of work and ends with its own tests passing, 0
compiler warnings and a commit. *Side by side* names the parts its subagents
take. *Exit* is what must pass before it is merged. *Joined* are checks that
need other pieces too; they wait in the table as `101` and up (piece 8 is
108) and run by themselves once what they need is merged. *Early* is a first
part that is merged before the piece ends, because others start from it.
Nothing is installed on the host, no setting of it changes, no test opens a
window on it or draws with its graphics card.

1. **The design and the plan.** *Done.* The section in ARCHITECTURE.md, this plan,
   the change to the shader form.
2. **Direct3D 10 and 11's shaders.** *Done.* `opos-dxcontainer`: the
   container, its checksum, its signatures. `opos-dxbc`: shader models 4.0 to
   5.1 with all six stages, into the form.
   *Exit:* host tests: the same bytecode on WARP and in the interpreter, exact
   operations bit for bit; mutated containers give errors, no panic.
   *Joined* (8, 10, 11): what `plain` refuses today.
3. **Direct3D 12's shaders.** *Done.* `opos-dxil`: LLVM's bitcode as DXIL uses
   it, its flow made structured, its operations up to model 6.6.
   *Exit* and *Joined* as 2.
4. **Direct3D 9's shaders and fixed functions.** *Done.* `opos-sm3`: models 1.1
   to 3.0, and shaders written for the fixed functions' states.
   *Exit:* against the reference device's pictures and numbers.
5. **Game Mode and full-screen pictures.** *Done.* The kernel's part, the
   screen reading a program's picture, chains in windows inside windows,
   `gamemode.dll`, Settings' page.
6. **What games ask of Windows.** *Done.* Sixteen DLLs and the functions games
   import, by how many games need them. Of these the Direct3D pieces wait for:
   `EnumDisplayMonitors`, `MonitorFrom*`, `GetMonitorInfo`; a second DLL of
   the same base name from another folder; the eight functions of Microsoft's
   `d3dcompiler_47` and the C++ names of msvcrt for `d3dx*`.
7. **The ground.** *Done.* The definitions of "Phase 9's interfaces" in files of
   their own, refusing honestly; every new crate as an empty one that builds,
   with all its dependencies; the shared lists below. `win/d3d/abi`:
   `interface!`, all interfaces, structures and constants of DXGI and
   Direct3D 9 to 12 that games use (about 900 methods), and `cargo xtask
   d3d-check`. `opd3d.dll`, which refuses, and the DLLs that forward to it.
   The harness: `cargo xtask d3d` with its three runs, `judge.h`, the step
   `d3d`, one program for each API that finds "not supported". The table of
   waits counts from 101.
   *Side by side:* DXGI's and Direct3D 9's tables; 10, 11 and 12's; crates,
   DLLs and lists; the harness.
   *Exit:* every slot, IID and structure agrees with the headers; the
   document's definitions are the tree's (the test reads this section too);
   a program finds our DLLs beside it on Windows and in OpOS; a program that
   picks the PC's card is stopped; the whole suite passes; no behaviour changes.
   *Early* (within the first two hours): crates, lists and definitions,
   before the tables are full.
8. **The form's new words run.** *Done.* The interpreter, the passes, the x86-64 compiler and
   the software GPU's compute and pixel shaders run `Ballot`, `ReadLane`, lane
   numbers, `InputAt`, `Samples`, the least mip, 64-bit atomics, the stencil
   reference, barycentrics, and stop at `Call::stop`. `InputOf`, `PointOf`
   and `Emit` in the interpreter and the compiler, over a harness of their own.
   Each operation that works leaves the refusals that hold it back today:
   `plain`, `interpret`, `optimize` and `opos-soft`'s `program`. Two small
   additions to the form, both for DXIL: `LodOf` with slopes given, in every
   stage, and slot 43 for the second kind of barycentrics.
   *Side by side:* the interpreter and random shaders; the passes; the
   compiler; pixel shaders.
   *Exit:* random shaders with the new words give the same bits in the
   interpreter and compiled; wave operations inside loops that lanes leave
   one by one against WARP; no pass moves a Ballot over a branch (a test
   that fails when it may); an endless shader ends within 3 s, that device
   lost, a second one drawing on.
9. **The layer grows.** *Done.* `prepare` and `Backend::code`; pools; plain heaps, `pack_*`;
   `Checks::Safe`; topology as a command; `ClearStorage`, `ResolveArea`,
   up to 16 pictures in a chain; one crew for a process; draws without
   targets sized by their viewport. The back ends `null`, software and Xe
   follow (Xe refuses what it lacks).
   *Side by side:* codes and pipelines; pool and heaps; safe lists; the
   commands in the software GPU.
   *Exit:* host tests: each new command against a plain reference; 10,000
   textures from less than 500 handles; a pipeline from codes that are there
   in under 20 µs; 100,000 descriptors copied in under 5 ms; random lists with
   `Safe` never write outside memory (guard pages) and never fail; all
   reference pictures of Phase 8 untouched.
10. **Geometry shaders and stream output.** In `opos-raster` and `opos-soft`:
    adjacency, instances, up to four streams, layers and viewports from any
    stage, outputs with their queries, `DrawFilled`, forced sample counts.
    *Side by side:* fetching and gathering; running and assembling; stream
    output; scenes for WARP.
    *Exit:* new scenes agree with WARP; stream output is WARP's bytes; the
    same bytes and pictures with 1 and 28 threads; full buffers cut whole
    primitives. *Joined* (8): with compiled code.
11. **Tessellation.** *`opos-tess` is done.* `opos-tess`, written from the functional specification and
    measured through WARP's stream output (first, alone); then hull and domain
    shaders in `gpu/raster/src/patch.rs`, once 10 is merged.
    *Side by side:* triangles; quads; lines; the stages.
    *Exit:* for every partition, domain and winding, 10,000 sets of factors
    (all special values among them): WARP's points and WARP's order. *Joined*
    (8, 10): scenes with patches agree with WARP.
12. **What the runtimes share.** *Done.* `opos-d3d-common`: the process's GPU, shaders
    from bytes to code on workers, pipelines by key, rings, barriers, the
    table of formats, linking of stages, `blit.rs` (mips, clears, stretched and
    converting copies, resolves), counts, private data.
    *Side by side:* shaders and pipelines; rings and barriers; formats; blits.
    *Exit:* host tests: random uses of random resources give lists that
    `Checks::Full` accepts; two devices share one crew; each blit against a
    plain reference; formats' answers equal WARP's wherever the layer has
    the format.
    *Early:* `gpu()`, `Shaders`, `Ring`, `Tracker`, formats.
13. **DXGI.** *Done* but for what waits for 19 and 23. `opos-d3d-dxgi`: factories, adapters, outputs and modes, swap
    chains of every kind over `Draws`, latency, resizing, full screen, damage,
    statistics.
    *Side by side:* factories and outputs; flip chains; the older kinds; full
    screen and window messages.
    *Exit:* C++ programs: every measured answer of creation, Present and
    ResizeBuffers, over a small `Draws` made for tests; chains made, sized and
    dropped 1,000 times leak nothing. *Joined* (15, 19, 23): the same with real
    devices; frame statistics; a proxy `dxgi.dll` (6).
14. **Direct3D 11: the device and its objects.** *Done.* Creation and feature levels,
    buffers, textures, views, states, shaders, input layouts, queries' objects;
    every check of a description; CheckFeatureSupport and CheckFormatSupport.
    *Side by side:* resources; views and formats; states and shaders;
    creation and capabilities.
    *Exit:* C++ programs print the same as on WARP for every description in
    the measurements' lists; counts, private data and equal states too.
    *Early:* the objects' fields, before their checks.
15. **Direct3D 11: contexts.** *Done* but for the stages of 10 and 11. State with `Get`, hazards, binding, draws, Map,
    copies, clears, queries, predication, deferred contexts, command lists,
    the multithread lock, DeviceContextState.
    *Side by side:* state and hazards; binding and draws; Map, copies and
    renaming; queries and deferred contexts.
    *Exit:* C++ programs with some 150 pictures, one step from WARP's; random
    sequences of state calls print the same `Get`s; three threads that
    record, create and present for a minute. *Joined* (8, 10, 11): shaders of
    every stage.
16. **Direct3D 9: the device and its objects.** Creation, capabilities, formats,
    pools and Lock, surfaces, StretchRect and its kin, Reset, state blocks,
    references, 9Ex, D3DPERF.
    *Side by side:* creation and Reset; textures and pools; buffers and
    copies; states and blocks.
    *Exit:* C++ programs print what the reference device answers, in every
    line of the measurements. *Early:* the objects' fields.
17. **Direct3D 9: drawing.** States into pipelines, shader keys and constants;
    fixed functions; streams and instancing; sprites; depth bias; half a
    pixel; sRGB; Present, lost devices, gamma.
    *Side by side:* states and keys; fixed functions; geometry and streams;
    presenting.
    *Exit:* some 150 pictures against the reference device, or against the
    same picture drawn by Direct3D 11 on WARP where that device cannot judge.
    *Joined* (4, 10, 13): fill mode POINT; full screen lost and found.
18. **Direct3D 12: the device and its objects.** Creation, capabilities, heaps,
    resources, descriptors, root signatures (text and bytes), pipelines and
    their library, queues, fences, query heaps, removal.
    *Side by side:* resources and heaps; descriptors and root signatures;
    pipelines; queues and fences.
    *Exit:* C++ programs print what WARP answers, each of the four kinds of
    error in its place; fences that go down; waits before signals. *Early:*
    the objects' fields.
19. **Direct3D 12: command lists.** Every command, bundles, barriers, render passes,
    ExecuteIndirect, queries, predication; many threads.
    *Side by side:* draws and binding; copies, clears and resolves; barriers and
    bundles; indirect draws and queries.
    *Exit:* some 150 pictures against WARP; lists with wrong and missing
    barriers draw what WARP draws; 16 threads record while a queue runs;
    20,000 draws a second natively through the runtime over `null`, one
    thread. *Joined* (3, 8, 10, 11).
20. **Direct3D 10 and 10.1**, and 11's higher levels: the older tables over 11's
    objects, `D3D10CreateDevice*`, blobs, 11_1's logic operations and forced
    sample counts, 11.1 to 11.4's interfaces.
    *Side by side:* 10's device; 10.1; 11.1 and later.
    *Exit:* 60 pictures and every answer against WARP.
21. **HLSL, the front.** *Done.* `opos-hlsl`: preprocessor, parser, types and overloads,
    intrinsics, inlining, unrolling, the shader form, constant buffers,
    messages.
    *Side by side:* preprocessor and parser; types and overloads; intrinsics;
    flow, inlining and the form.
    *Exit:* some 400 shaders of our own (among them all of the programs') run
    in the interpreter as `fxc`'s bytes do on WARP; the usual hundred mistakes
    give fxc's number and place; mutated sources give errors within the
    limits. *Early:* `Unit`.
22. **HLSL, the writer, and `d3dcompiler_47.dll`.** *Done.* DXBC from the form:
    registers, operations, signatures, reflection data; blobs, parts,
    stripping, `D3DReflect`, disassembly.
    *Side by side:* blobs and reflection (first: they need no compiler);
    registers and allocation; operations; disassembly.
    *Exit:* reflection of the SDK compiler's bytes says what Microsoft's
    says; what `opos-dxbc` reads back from the writer gives the same results
    for random shaders. *Joined* (2, 21): every shader of 21, compiled by us,
    is accepted by WARP and gives fxc's results there.
23. **What DXGI needs of chains.** After 5. In the kernel and the compositor: when
    a picture was shown (CHAIN_STATE), an event for room in the queue, 16
    pictures, formats 24 and 10 shown, no scaling and scaling in proportion.
    *Side by side:* the kernel; the compositor's two renderers.
    *Exit:* kernel tests, hostile numbers too; reference pictures of both
    formats in both renderers; the 128 old ones untouched.
24. **The software GPU, faster.** After 8, 9 and 10. Draws of one pipeline and target binned
    together; views and samplers unpacked once a draw; vertices fetched eight
    at a time; a coarse depth; bilinear samples in compiled code.
    *Side by side:* draws; views and samples; depth.
    *Exit:* the same pictures bit for bit as before, with 1 and 28 threads;
    `soft_fill` with a texture and `soft_draws` at least three times
    today's, measured in turn A B B A; what does not pay is left out.
25. **Level 12_0.** After 19. Tiled resources (tiles of 64 KiB, mapped page by page,
    linear inside), min/max filters, typed loads, `CheckAccessFullyMapped`,
    UpdateTileMappings in Direct3D 11.2 and 12, on the software GPU.
    *Side by side:* memory and mappings; texture layouts and sampling; the runtimes.
    *Exit:* pictures and answers against WARP; a tile that is not mapped
    reads 0 and faults nothing.
26. **Complete programs.** In `gpu/tests/games`, written as games are, each with a
    window, full screen, Alt+Tab, sizing, sound and input, and a mode without a
    window for the host:
    *a dungeon* (Direct3D 9: fixed functions and shader model 2, managed
    textures, sprites, a device lost and reset);
    *a valley* (Direct3D 11: tessellated land, shadows, deferred lights,
    particles by geometry shader and stream output, effects by compute,
    shaders loaded on threads, an overlay that compiles HLSL at the start);
    *a city* (Direct3D 12: lists on eight threads, bindless textures,
    ExecuteIndirect, a compute queue beside, a loading thread with a copy queue).
    Every check that still waits, now run; long runs; Game Mode with all three.
    *Side by side:* one program each; the long runs.
    *Exit:* the phase's exit criteria, `OPOS-WAITS` nowhere.
27. **The review of the phase.** A correctness review by those who did not write
    it, a longer campaign of the fuzz targets, figures from a quiet PC (A B B A,
    system calls' too). Every finding fixed with a test that fails first, or
    listed in STATUS.md. It reads while 26 works and fixes after it.
    *Side by side:* one reviewer for each part of the design.

**Order.** Six sessions at a time. When one ends, the next in this list
starts whose needs are merged ("early" parts count):

| When | Runs | Needs |
| --- | --- | --- |
| now | 2, 3, 4, 5, 6 and **7** | the shader form's change in main |
| first free places | **12, 9, 8** in this order | 7 (its early part) |
| then | **10, 14, 13, 21** | 7; 12's early part for 14 and 13 |
| then | **15, 18, 16, 22, 11** | 14's early part for 15; 12 for 18 and 16; 21's early part for the writer in 22 |
| then | **19, 17, 23** | 18's and 16's early parts; 4; 5 |
| then | **24, 20, 25** | 24: 8 to 10; 20: 15; 25: 19 |
| last | **26**, then **27** beside it | 26: 15, 17, 19, 22 |

The longest chain is 7, 12, 14, 15, 20 or 26: who is on it goes first. 13 is on
no longer chain than 15's joined checks. 8, 9, 10, 11, 21 and 22 depend on no
runtime and fill any gap. **What can be cut first** if the phase must end
early: 25, then 20, then 24; nothing depends on them.

**Whose file it is**

| Piece | Files |
| --- | --- |
| 1 | `docs/ROADMAP.md`, `docs/ARCHITECTURE.md` until this plan is merged, then the coordinator's |
| 2 | `gpu/d3d/container`, `gpu/d3d/dxbc` |
| 3 | `gpu/d3d/dxil` |
| 4 | `gpu/d3d/sm3` |
| 5 | `kernel/src/sched/favour.rs`, `kernel/src/gui/gamemode.rs`, `kernel/src/gpu/{queue,chain}.rs` and `chain/`, `win/abi/src/gpu.rs`, `win/gamemode`, `desktop/gfx/src/scene.rs`, `desktop/compositor/src/chains.rs` |
| 6 | every DLL of `win/` but those of 7, `win/ntdll/src/ldr.rs` |
| 7 | the shared lists, `win/d3d/abi`, `win/d3d/core`, `win/d3d/dll/*`, `xtask/src/d3d/`, `xtask/src/gpu/waits.rs`, `xtask/src/definitions.rs`, `win/tests/d3d/helpers`, `gpu/types` and `gpu/shader/src/run.rs` |
| 8 | `gpu/shader`, `gpu/shader-passes`, `gpu/jit`, `gpu/raster/src/pixel.rs`, `gpu/soft/src/compute.rs` |
| 9 | `gpu/layer`, `gpu/soft` but `compute.rs`, `gpu/texture`, `gpu/xe/user`, `desktop/crew` |
| 10 | `gpu/raster` but `pixel.rs` and `patch.rs`, `gpu/scenes` |
| 11 | `gpu/tess`, `gpu/raster/src/patch.rs` |
| 12 | `win/d3d/common` |
| 13 | `win/d3d/dxgi`, `win/tests/d3d/dxgi` |
| 14 | `win/d3d/d3d11` but `context/` and `ten/`, `win/tests/d3d/d3d11/objects` |
| 15 | `win/d3d/d3d11/src/context/`, `win/tests/d3d/d3d11/draws` |
| 16 | `win/d3d/d3d9` but `draw/`, `win/tests/d3d/d3d9/objects` |
| 17 | `win/d3d/d3d9/src/draw/`, `win/tests/d3d/d3d9/draws` |
| 18 | `win/d3d/d3d12` but `list/`, `win/tests/d3d/d3d12/objects` |
| 19 | `win/d3d/d3d12/src/list/`, `win/tests/d3d/d3d12/draws` |
| 20 | `win/d3d/d3d11/src/ten/`, `win/tests/d3d/d3d10`; `win/d3d/d3d11` once 14 and 15 are merged |
| 21 | `win/d3d/hlsl` but `write/`, `win/tests/d3d/hlsl` |
| 22 | `win/d3d/hlsl/src/write/`, `win/d3d/compiler`, `win/tests/d3d/compiler` |
| 23 | 5's kernel and compositor files, once 5 is merged; `desktop/render-gpu` |
| 24 | `gpu/raster`, `gpu/soft`, `gpu/texture`, `gpu/jit`, once 8 to 11 are merged |
| 25 | `gpu/texture`, `gpu/layer`, and the tiled parts of 11 and 12 in files of their own |
| 26 | `gpu/tests/games` |
| 27 | whatever a finding touches |

* **Shared lists, all filled in by piece 7:** `Cargo.toml`'s members and every
  new crate's dependencies; `SYSTEM_DLLS`, `HOST_TESTS`, the steps and commands
  of `xtask`; `mod dll` in `win/abi` with the bases; `CHECKS` and `MERGED` in
  `waits.rs`; `mod` lines of every crate that two pieces write (`draw`,
  `context`, `list`, `ten`, `write`, `patch`); one file a piece in `net/fuzz`
  (containers, DXBC, DXIL, tokens of 9, root signatures, HLSL).
  5 and 6 add their own lines at the end, as they do now.
* **Nobody fixes another's file**, as in Phase 8: who finds a fault writes two
  lines to its owner or the coordinator and goes on.
* **`gpu/types` and `run.rs`** are 7's until it ends, then the coordinator's:
  the lines wanted, before the change. Who may change a shared definition
  changes exactly its lines in ARCHITECTURE.md in the same commit, since a test
  compares the two.
* **Early parts** are merged by the coordinator as they are; their author
  goes on in the same branch with main merged in.
* **Documents:** no piece edits STATUS.md, ROADMAP.md or ARCHITECTURE.md; the
  text goes into the commit message.

**Leftovers of Phase 8** (STATUS.md):

| Leftover | Here? |
| --- | --- |
| Endless shaders on the software GPU are never stopped | 8 and 9 |
| Chains in windows inside windows; formats 24 and 10 not shown; full-screen pictures composed | 5; 23; 5 |
| `GetMonitorInfo`, `EnumDisplayMonitors`, `MonitorFrom*`; `CreateWindow` ignores WS_MAXIMIZE | 6 |
| No coarse depth, one draw at a time | 24 |
| Alpha to coverage without dither; samples exactly between texels not compared | 17 looks at both, since Direct3D 9 games depend on them |
| Xe-LP: 64-bit floats, rare cases, one mode, nothing run on a chip | Not here |

**Decisions for the project's owner.** Work goes on with the defaults.

| Question | Default |
| --- | --- |
| An HLSL compiler of our own (21, 22)? Programs may bring Microsoft's `d3dcompiler_47.dll`; one of ten games measured imports Windows's own. | Yes. It fills two places that would otherwise wait, and nothing depends on it but the overlay in 26. |
| Direct3D's level 12_0 (25), on the software GPU only? | Yes, late, and the first to be cut. |
| `d3dx9_*`, `d3dx10_*`, `d3dx11_*`? | Not written: they are no part of Windows, and the programs' own copies run. |
| The software GPU shown to games as an ordinary graphics card, so that they start? | Yes, under its own name; `EnumWarpAdapter` says "software". |
| Geometry and tessellation for Xe-LP? | Not before the driver has run on a chip (Phase 8, piece 27). |
| Starting games installed on this PC inside OpOS, as a trial? | No, until the owner says so: their import tables were read, nothing else. They are other people's programs, some with anti-cheat, and QEMU shows a picture in minutes, not seconds. |
| Pausing background programs in Game Mode, as the first roadmap said? | No: they run below the game and are never stopped. A paused download or voice call would be a fault. |
| Real tearing (ALLOW_TEARING)? | No: the newest picture at the next vertical blank. |

*Exit criteria:*
- The programs of `win/tests/d3d` print the same with Microsoft's DLLs and with
  ours, natively and in OpOS, and every picture is within its tolerance.
- The three programs of piece 26 run in OpOS in a window and in full screen,
  are sized, left with Alt+Tab, and end without a leak; the same pictures
  come out natively, with ours and with Microsoft's DLLs.
- Every shader stage of models 1.1 to 6.6 that the capabilities promise runs;
  what they do not promise is refused by name.
- No capability is claimed that a test does not use.
- A program that hangs its GPU, crashes in a shader or gives damaged
  bytecode loses its own device or itself; the desktop and a second drawing
  program go on.
- Game Mode: a program in front keeps its pictures a second while another
  uses every processor (within a tenth of its rate alone), the other one
  still moves on, and everything is as before once the game has left.
- Our compiler's bytes run on WARP and give `fxc`'s results.
- Damaged containers, bitcode, tokens, root signatures and HLSL give errors
  without a panic, a hang or an allocation beyond the limits.
- STATUS.md names which of ten installed games' import tables load completely
  and what each other one still lacks.
- OPOS-METRIC figures are reported, without a pass mark but where a piece
  names one.
- Every review finding is fixed or listed in STATUS.md.

## Phase 10: NT driver model

WDM/KMDF-compatible loading of kernel-mode `.sys` drivers.

## Phase 11 and later: Op Browser

HTML parser, CSS cascade and layout, JavaScript interpreter, then a baseline
JIT, then an optimising JIT. DOM, Canvas, WebAssembly, WebGL. The test262
and Web Platform Tests suites run in CI. Chrome-style UI with tabs, address
bar, extensions menu and dev tools.
