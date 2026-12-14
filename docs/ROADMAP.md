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
    Left: a light theme (the theme has none).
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
(piece 15).

## Phase 6: networking

virtio-net and Intel Ethernet drivers, TCP/IP (ARP, IPv4/IPv6, TCP, UDP, DHCP,
DNS), Winsock subset, App Store/installer.

Left from Phase 5, to be done alongside (none of it is in Phase 5's exit
criteria):

- `CopyFile` and `SetFileTime` (the installer needs both).
- Ellipses as Windows draws them (Bézier polygons; outlines differ by a
  pixel here and there), then without the mask in `apporbits`.
- BeginPaint in a CS_PARENTDC child whose whole client area is invalid
  (Windows then clips to the parent's whole client area; to the update
  region otherwise, as OpOS does), and GetDCEx without DCX_USESTYLE.
- A light theme.
- Selecting and copying text in the Terminal.
- comdlg32: several files at once (OFN_ALLOWMULTISELECT), `ChooseFont`,
  `ChooseColor`, `PrintDlg` and `PageSetupDlg`.
- What the Phase 5 review found and left (STATUS.md, "Review of Phase
  5").

## Phase 7: audio and game input

HD Audio driver, mixer, Windows audio APIs (WASAPI/DirectSound subset),
XInput over USB HID gamepads.

## Phase 8: GPU

virtio-gpu 3D, then one real GPU family (one with public documentation
first), and OpOS's own graphics layer. The desktop's compositor gets its
GPU renderer here (moved from Phase 5).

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
