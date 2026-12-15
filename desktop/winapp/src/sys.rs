//! The system's functions OpOS's desktop programs call, and what goes with
//! them.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;
/// WIN32_FIND_DATAW, as kernel32 fills it (one declaration for all).
pub use opos_winabi::find::FindDataW;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtQuerySystemInformation(class: u32, buf: *mut u8, len: u32, out: *mut u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn OutputDebugStringA(s: *const u8);
    pub fn GetModuleHandleW(name: usize) -> usize;
    pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> usize;
    pub fn TerminateProcess(h: usize, code: u32) -> i32;
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn GetLastError() -> u32;
    pub fn GlobalMemoryStatusEx(m: *mut MemoryStatus) -> i32;
    pub fn GetTickCount64() -> u64;
    pub fn GetSystemInfo(si: *mut u8);
    pub fn GetCurrentProcessId() -> u32;
}

/// WNDCLASSW.
#[repr(C)]
pub struct WndClass {
    pub style: u32,
    pub wndproc: WndProc,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu_name: usize,
    pub class_name: *const u16,
}

pub type WndProc = unsafe extern "system" fn(usize, u32, usize, isize) -> isize;

/// MSG.
#[repr(C)]
#[derive(Default)]
pub struct Msg {
    pub hwnd: usize,
    pub message: u32,
    pub wparam: usize,
    pub lparam: isize,
    pub time: u32,
    pub pt: [i32; 2],
    pub private: u32,
}

/// PAINTSTRUCT.
#[repr(C)]
pub struct PaintStruct {
    pub hdc: usize,
    pub erase: i32,
    pub rect: [i32; 4],
    pub restore: i32,
    pub inc_update: i32,
    pub reserved: [u8; 32],
}

impl Default for PaintStruct {
    fn default() -> Self {
        PaintStruct { hdc: 0, erase: 0, rect: [0; 4], restore: 0, inc_update: 0, reserved: [0; 32] }
    }
}

/// DRAWITEMSTRUCT (WM_DRAWITEM).
#[repr(C)]
pub struct DrawItem {
    pub ctl_type: u32,
    pub ctl_id: u32,
    /// The item (u32::MAX: none, for an empty list's focus).
    pub item: u32,
    pub action: u32,
    /// `ODS_*`.
    pub state: u32,
    pub hwnd: usize,
    pub hdc: usize,
    pub rect: [i32; 4],
    pub data: usize,
}

pub const ODS_SELECTED: u32 = 0x1;
pub const ODS_DISABLED: u32 = 0x4;
pub const ODS_FOCUS: u32 = 0x10;

/// MEMORYSTATUSEX.
#[repr(C)]
#[derive(Default)]
pub struct MemoryStatus {
    pub length: u32,
    pub load: u32,
    pub total_phys: u64,
    pub avail_phys: u64,
    pub total_page_file: u64,
    pub avail_page_file: u64,
    pub total_virtual: u64,
    pub avail_virtual: u64,
    pub avail_extended: u64,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegisterClassW(c: *const WndClass) -> u16;
    pub fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    pub fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn DestroyWindow(h: usize) -> i32;
    pub fn ShowWindow(h: usize, cmd: i32) -> i32;
    pub fn UpdateWindow(h: usize) -> i32;
    pub fn GetMessageW(m: *mut Msg, h: usize, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(m: *const Msg) -> i32;
    pub fn DispatchMessageW(m: *const Msg) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn PostMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
    pub fn SendMessageW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn SendMessageTimeoutW(h: usize, m: u32, wp: usize, lp: isize, flags: u32, ms: u32, result: *mut usize) -> isize;
    pub fn BeginPaint(h: usize, ps: *mut PaintStruct) -> usize;
    pub fn EndPaint(h: usize, ps: *const PaintStruct) -> i32;
    pub fn InvalidateRect(h: usize, r: *const [i32; 4], erase: i32) -> i32;
    pub fn GetClientRect(h: usize, r: *mut [i32; 4]) -> i32;
    pub fn AdjustWindowRectEx(r: *mut [i32; 4], style: u32, menu: i32, ex: u32) -> i32;
    pub fn LoadCursorW(instance: usize, name: usize) -> usize;
    pub fn SetTimer(h: usize, id: usize, ms: u32, f: usize) -> usize;
    pub fn KillTimer(h: usize, id: usize) -> i32;
    pub fn MoveWindow(h: usize, x: i32, y: i32, w: i32, cy: i32, repaint: i32) -> i32;
    pub fn SetFocus(h: usize) -> usize;
    pub fn MessageBoxW(owner: usize, text: *const u16, caption: *const u16, kind: u32) -> i32;
    pub fn FillRect(hdc: usize, r: *const [i32; 4], brush: usize) -> i32;
    pub fn FrameRect(hdc: usize, r: *const [i32; 4], brush: usize) -> i32;
    pub fn DrawTextW(hdc: usize, text: *const u16, n: i32, r: *mut [i32; 4], format: u32) -> i32;
    pub fn SetWindowTextW(h: usize, text: *const u16) -> i32;
    pub fn GetSysColor(i: i32) -> u32;
    pub fn GetSysColorBrush(i: i32) -> usize;
    pub fn EnableWindow(h: usize, enable: i32) -> i32;
    pub fn GetSystemMetrics(i: i32) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetStockObject(i: i32) -> usize;
    pub fn SelectObject(hdc: usize, obj: usize) -> usize;
    pub fn CreatePen(style: i32, width: i32, color: u32) -> usize;
    pub fn CreateSolidBrush(color: u32) -> usize;
    pub fn DeleteObject(obj: usize) -> i32;
    pub fn Polyline(hdc: usize, pts: *const [i32; 2], n: i32) -> i32;
    pub fn Polygon(hdc: usize, pts: *const [i32; 2], n: i32) -> i32;
    pub fn RoundRect(hdc: usize, l: i32, t: i32, r: i32, b: i32, w: i32, h: i32) -> i32;
    pub fn Ellipse(hdc: usize, l: i32, t: i32, r: i32, b: i32) -> i32;
    pub fn MoveToEx(hdc: usize, x: i32, y: i32, old: *mut [i32; 2]) -> i32;
    pub fn LineTo(hdc: usize, x: i32, y: i32) -> i32;
    pub fn SetTextColor(hdc: usize, color: u32) -> u32;
    pub fn SetBkMode(hdc: usize, mode: i32) -> i32;
    pub fn CreateCompatibleDC(hdc: usize) -> usize;
    pub fn CreateCompatibleBitmap(hdc: usize, w: i32, h: i32) -> usize;
    pub fn BitBlt(dst: usize, x: i32, y: i32, w: i32, h: i32, src: usize, sx: i32, sy: i32, rop: u32) -> i32;
    pub fn DeleteDC(hdc: usize) -> i32;
    pub fn SetDIBitsToDevice(hdc: usize, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32) -> i32;
    pub fn CreateFontW(
        h: i32,
        w: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        precision: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> usize;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegCreateKeyExW(key: usize, sub: *const u16, reserved: u32, class: usize, options: u32, access: u32, sa: usize, out: *mut usize, disposition: *mut u32) -> i32;
    pub fn RegOpenKeyExW(key: usize, sub: *const u16, options: u32, access: u32, out: *mut usize) -> i32;
    pub fn RegQueryValueExW(key: usize, name: *const u16, reserved: usize, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    pub fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> i32;
    pub fn RegCloseKey(key: usize) -> i32;
    pub fn RegFlushKey(key: usize) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, hwnd: usize, a: usize, b: usize, out: usize) -> i32;
}

// Messages, styles and other numbers the programs use.
pub const WM_CREATE: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_SETFOCUS: u32 = 0x0007;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_SETTINGCHANGE: u32 = 0x001A;
pub const WM_GETMINMAXINFO: u32 = 0x0024;
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_MEASUREITEM: u32 = 0x002C;
pub const WM_VKEYTOITEM: u32 = 0x002E;
pub const WM_CHARTOITEM: u32 = 0x002F;
pub const WM_SETFONT: u32 = 0x0030;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_CTLCOLORSTATIC: u32 = 0x0138;
pub const WM_CTLCOLORBTN: u32 = 0x0135;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const HWND_BROADCAST: usize = 0xFFFF;

pub const WS_CHILD: u32 = 0x4000_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const WS_VSCROLL: u32 = 0x0020_0000;
pub const WS_BORDER: u32 = 0x0080_0000;
pub const WS_TABSTOP: u32 = 0x0001_0000;
pub const WS_GROUP: u32 = 0x0002_0000;
pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const WS_EX_CLIENTEDGE: u32 = 0x200;
pub const CW_USEDEFAULT: i32 = 0x8000_0000_u32 as i32;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const IDC_ARROW: usize = 32512;
pub const COLOR_WINDOW: i32 = 5;
pub const COLOR_WINDOWTEXT: i32 = 8;
pub const COLOR_BTNFACE: i32 = 15;
pub const DEFAULT_GUI_FONT: i32 = 17;
pub const NULL_PEN: i32 = 8;
pub const WHITE_BRUSH: i32 = 0;
pub const NULL_BRUSH: i32 = 5;
pub const TRANSPARENT: i32 = 1;
pub const SRCCOPY: u32 = 0x00CC_0020;

pub const BS_PUSHBUTTON: u32 = 0x0;
pub const BS_AUTOCHECKBOX: u32 = 0x3;
pub const BS_RADIOBUTTON: u32 = 0x4;
pub const BS_GROUPBOX: u32 = 0x7;
pub const BS_OWNERDRAW: u32 = 0xB;
pub const BN_CLICKED: u32 = 0;
pub const MB_YESNO: u32 = 0x4;
pub const MB_ICONEXCLAMATION: u32 = 0x30;
pub const MB_DEFBUTTON2: u32 = 0x100;
pub const IDYES: i32 = 6;
pub const BM_GETCHECK: u32 = 0x00F0;
pub const BM_SETCHECK: u32 = 0x00F1;

pub const LBS_NOTIFY: u32 = 0x1;
pub const LBS_OWNERDRAWFIXED: u32 = 0x10;
pub const LBS_NOINTEGRALHEIGHT: u32 = 0x100;
pub const LBS_WANTKEYBOARDINPUT: u32 = 0x400;
pub const LBN_SELCHANGE: u32 = 1;
pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_DELETESTRING: u32 = 0x0182;
pub const LB_SETCURSEL: u32 = 0x0186;
pub const LB_GETCURSEL: u32 = 0x0188;
pub const LB_GETCOUNT: u32 = 0x018B;
pub const LB_GETTOPINDEX: u32 = 0x018E;
pub const LB_SETTOPINDEX: u32 = 0x0197;

pub const DT_LEFT: u32 = 0x0;
pub const DT_CENTER: u32 = 0x1;
pub const DT_RIGHT: u32 = 0x2;
pub const DT_VCENTER: u32 = 0x4;
pub const DT_SINGLELINE: u32 = 0x20;
pub const DT_NOPREFIX: u32 = 0x800;
pub const DT_END_ELLIPSIS: u32 = 0x8000;

/// Allocations come from the process heap.
struct ProcessHeap;

// SAFETY: HeapAlloc returns blocks aligned to 16 bytes, more than these
// programs ask for.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { HeapAlloc(GetProcessHeap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

/// Writes a line to the kernel's log (these programs are GUI programs,
/// with no console).
pub fn say_line(args: fmt::Arguments) {
    use fmt::Write as _;
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push('\0');
    // SAFETY: a NUL-terminated string.
    unsafe { OutputDebugStringA(s.as_ptr()) };
}

#[macro_export]
macro_rules! say {
    ($($t:tt)*) => {
        $crate::sys::say_line(format_args!($($t)*))
    };
}

/// `s` as a terminated UTF-16 string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// The command line after the program's name.
pub fn arguments() -> String {
    // SAFETY: kernel32 keeps the command line for the process's lifetime.
    let line = unsafe {
        let p = GetCommandLineW();
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(core::slice::from_raw_parts(p, n))
    };
    let line = line.trim_start();
    let rest = if let Some(q) = line.strip_prefix('"') {
        q.split_once('"').map_or("", |x| x.1)
    } else {
        line.split_once(' ').map_or("", |x| x.1)
    };
    String::from(rest.trim())
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

/// NtUserShell: Ok(out) or the status.
pub fn shell(op: u32, hwnd: usize, a: usize, b: usize) -> Result<u64, i32> {
    let mut out = 0u64;
    // SAFETY: the kernel checks the arguments; `out` is a valid u64.
    let s = unsafe { NtUserShell(op as usize, hwnd, a, b, &mut out as *mut u64 as usize) };
    if s < 0 { Err(s) } else { Ok(out) }
}

/// The desktop's settings (`user::DS_*`) as the kernel has them.
pub fn desktop_settings() -> u32 {
    shell(opos_winabi::user::SH_DESKTOP, 0, 0, 0).map_or(0, |v| v as u32)
}

/// The number of processors.
pub fn processors() -> u32 {
    let mut si = [0u8; 48]; // SYSTEM_INFO
    // SAFETY: room for a SYSTEM_INFO.
    unsafe { GetSystemInfo(si.as_mut_ptr()) };
    u32::from_le_bytes([si[32], si[33], si[34], si[35]]).max(1)
}

/// The physical memory: (total, available) in bytes.
pub fn memory() -> (u64, u64) {
    let mut m = MemoryStatus { length: size_of::<MemoryStatus>() as u32, ..Default::default() };
    // SAFETY: a MEMORYSTATUSEX with its length set.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (0, 0);
    }
    (m.total_phys, m.avail_phys)
}

/// LOWORD and HIWORD.
pub fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

pub fn hiword(v: usize) -> u32 {
    ((v >> 16) & 0xFFFF) as u32
}

/// A number with thousands separated by commas.
pub fn grouped(n: u64) -> String {
    let digits = alloc::format!("{n}");
    let mut s = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            s.push(',');
        }
        s.push(c);
    }
    s
}

// What the File Manager, the Image Viewer and the Calculator call besides.

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GlobalAlloc(flags: u32, bytes: usize) -> usize;
    pub fn GlobalLock(h: usize) -> *mut u8;
    pub fn GlobalUnlock(h: usize) -> i32;
    pub fn GlobalSize(h: usize) -> usize;
    pub fn GlobalFree(h: usize) -> usize;
    pub fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, disposition: u32, flags: u32, template: usize) -> usize;
    pub fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, overlapped: usize) -> i32;
    pub fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    pub fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    pub fn GetFileAttributesW(name: *const u16) -> u32;
    pub fn GetLogicalDrives() -> u32;
    pub fn FindFirstFileW(pattern: *const u16, data: *mut FindDataW) -> usize;
    pub fn FindNextFileW(h: usize, data: *mut FindDataW) -> i32;
    pub fn FindClose(h: usize) -> i32;
    pub fn CreateDirectoryW(name: *const u16, sa: usize) -> i32;
    pub fn RemoveDirectoryW(name: *const u16) -> i32;
    pub fn DeleteFileW(name: *const u16) -> i32;
    pub fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    pub fn CopyFileW(from: *const u16, to: *const u16, fail_if_exists: i32) -> i32;
    pub fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn TrackMouseEvent(t: *mut TrackMouse) -> i32;
    pub fn SetCapture(h: usize) -> usize;
    pub fn ReleaseCapture() -> i32;
    pub fn GetCapture() -> usize;
    pub fn GetFocus() -> usize;
    pub fn GetKeyState(vk: i32) -> i16;
    pub fn OpenClipboard(owner: usize) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn EmptyClipboard() -> i32;
    pub fn SetClipboardData(format: u32, h: usize) -> usize;
    pub fn GetClipboardData(format: u32) -> usize;
    pub fn IsClipboardFormatAvailable(format: u32) -> i32;
    pub fn RegisterClipboardFormatW(name: *const u16) -> u32;
    pub fn CreateMenu() -> usize;
    pub fn CreatePopupMenu() -> usize;
    pub fn AppendMenuW(menu: usize, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn SetMenu(h: usize, menu: usize) -> i32;
    pub fn GetMenu(h: usize) -> usize;
    pub fn DestroyMenu(menu: usize) -> i32;
    pub fn EnableMenuItem(menu: usize, id: u32, flags: u32) -> i32;
    pub fn CheckMenuRadioItem(menu: usize, first: u32, last: u32, check: u32, flags: u32) -> i32;
    pub fn TrackPopupMenu(menu: usize, flags: u32, x: i32, y: i32, reserved: i32, owner: usize, r: *const [i32; 4]) -> i32;
    pub fn CreateAcceleratorTableW(accel: *const Accel, n: i32) -> usize;
    pub fn TranslateAcceleratorW(h: usize, accel: usize, m: *const Msg) -> i32;
    pub fn SetWindowLongPtrW(h: usize, index: i32, value: isize) -> isize;
    pub fn CallWindowProcW(proc_: isize, h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn SetScrollInfo(h: usize, bar: i32, si: *const ScrollInfo, redraw: i32) -> i32;
    pub fn GetScrollInfo(h: usize, bar: i32, si: *mut ScrollInfo) -> i32;
    pub fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    pub fn ClientToScreen(h: usize, p: *mut [i32; 2]) -> i32;
    pub fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub fn GetWindowTextW(h: usize, text: *mut u16, n: i32) -> i32;
    pub fn GetWindowTextLengthW(h: usize) -> i32;
    pub fn IsWindow(h: usize) -> i32;
    pub fn MessageBeep(kind: u32) -> i32;
    pub fn GetParent(h: usize) -> usize;
    pub fn GetDlgCtrlID(h: usize) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateDIBSection(hdc: usize, bmi: *const u8, usage: u32, bits: *mut *mut u8, section: usize, offset: u32) -> usize;
    pub fn GetTextExtentPoint32W(hdc: usize, s: *const u16, n: i32, size: *mut [i32; 2]) -> i32;
    pub fn GdiFlush() -> i32;
}

/// TRACKMOUSEEVENT.
#[repr(C)]
pub struct TrackMouse {
    pub size: u32,
    pub flags: u32,
    pub hwnd: usize,
    pub hover_time: u32,
}

/// ACCEL.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Accel {
    pub virt: u8,
    pub key: u16,
    pub cmd: u16,
}

/// SCROLLINFO.
#[repr(C)]
#[derive(Default)]
pub struct ScrollInfo {
    pub size: u32,
    pub mask: u32,
    pub min: i32,
    pub max: i32,
    pub page: u32,
    pub pos: i32,
    pub track: i32,
}

pub const WM_MOVE: u32 = 0x0003;
pub const WM_KILLFOCUS: u32 = 0x0008;
pub const WM_CONTEXTMENU: u32 = 0x007B;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_SYSKEYDOWN: u32 = 0x0104;
pub const WM_INITMENUPOPUP: u32 = 0x0117;
pub const WM_HSCROLL: u32 = 0x0114;
pub const WM_VSCROLL: u32 = 0x0115;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_CAPTURECHANGED: u32 = 0x0215;
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_APP: u32 = 0x8000;
pub const WM_GETDLGCODE: u32 = 0x0087;
pub const DLGC_WANTALLKEYS: isize = 0x4;

pub const TME_LEAVE: u32 = 0x2;
pub const WS_HSCROLL: u32 = 0x0010_0000;
pub const WS_CLIPSIBLINGS: u32 = 0x0400_0000;
pub const WS_THICKFRAME: u32 = 0x0004_0000;
pub const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
pub const ES_AUTOHSCROLL: u32 = 0x80;
pub const EM_SETSEL: u32 = 0x00B1;
pub const LBS_EXTENDEDSEL: u32 = 0x800;
pub const LBS_NODATA: u32 = 0x2000;
pub const LBN_DBLCLK: u32 = 2;
pub const LB_SETSEL: u32 = 0x0185;
pub const LB_GETSEL: u32 = 0x0187;
pub const LB_GETSELCOUNT: u32 = 0x0190;
pub const LB_GETSELITEMS: u32 = 0x0191;
pub const LB_SETCARETINDEX: u32 = 0x019E;
pub const LB_GETCARETINDEX: u32 = 0x019F;
pub const LB_GETITEMRECT: u32 = 0x0198;
pub const LB_RESETCONTENT: u32 = 0x0184;
pub const LB_SETCOUNT: u32 = 0x01A7;
pub const LB_ITEMFROMPOINT: u32 = 0x01A9;
pub const LB_SELITEMRANGEEX: u32 = 0x0183;
pub const GWLP_WNDPROC: i32 = -4;
pub const HWND_TOP: usize = 0;
pub const SWP_NOSIZE: u32 = 0x1;
pub const SWP_NOMOVE: u32 = 0x2;
pub const SWP_SHOWWINDOW: u32 = 0x40;
pub const MF_STRING: u32 = 0x0;
pub const MF_GRAYED: u32 = 0x1;
pub const MF_POPUP: u32 = 0x10;
pub const MF_SEPARATOR: u32 = 0x800;
pub const MF_BYCOMMAND: u32 = 0x0;
pub const MF_ENABLED: u32 = 0x0;
pub const TPM_RETURNCMD: u32 = 0x100;
pub const TPM_RIGHTBUTTON: u32 = 0x2;
pub const FVIRTKEY: u8 = 0x1;
pub const FSHIFT: u8 = 0x4;
pub const FCONTROL: u8 = 0x8;
pub const FALT: u8 = 0x10;
pub const SB_HORZ: i32 = 0;
pub const SB_VERT: i32 = 1;
pub const SIF_RANGE: u32 = 0x1;
pub const SIF_PAGE: u32 = 0x2;
pub const SIF_POS: u32 = 0x4;
pub const SIF_TRACKPOS: u32 = 0x10;
pub const SIF_ALL: u32 = 0x17;
pub const SB_LINEUP: u32 = 0;
pub const SB_LINEDOWN: u32 = 1;
pub const SB_PAGEUP: u32 = 2;
pub const SB_PAGEDOWN: u32 = 3;
pub const SB_THUMBPOSITION: u32 = 4;
pub const SB_THUMBTRACK: u32 = 5;
pub const SB_TOP: u32 = 6;
pub const SB_BOTTOM: u32 = 7;
pub const MB_OK: u32 = 0x0;
pub const MB_ICONERROR: u32 = 0x10;
pub const MB_ICONWARNING: u32 = 0x30;
pub const VK_BACK: u32 = 0x08;
pub const VK_TAB: u32 = 0x09;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
pub const VK_ESCAPE: u32 = 0x1B;
pub const VK_SPACE: u32 = 0x20;
pub const VK_PRIOR: u32 = 0x21;
pub const VK_NEXT: u32 = 0x22;
pub const VK_END: u32 = 0x23;
pub const VK_HOME: u32 = 0x24;
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_F2: u32 = 0x71;
pub const VK_F4: u32 = 0x73;
pub const VK_F5: u32 = 0x74;
pub const VK_F9: u32 = 0x78;
pub const INVALID_HANDLE: usize = usize::MAX;
pub const INVALID_ATTRIBUTES: u32 = u32::MAX;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 0x1;
pub const CREATE_NEW: u32 = 1;
pub const OPEN_EXISTING: u32 = 3;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_FILE_EXISTS: u32 = 80;

/// The mouse position in a mouse message's lParam (client coordinates).
pub fn point(lp: isize) -> (i32, i32) {
    (lp as i16 as i32, (lp >> 16) as i16 as i32)
}

/// Whether a key (VK_SHIFT, VK_CONTROL, VK_MENU) is down.
pub fn key_down(vk: i32) -> bool {
    // SAFETY: a plain call.
    unsafe { GetKeyState(vk) < 0 }
}

/// The text of window `h`.
pub fn window_text(h: usize) -> String {
    // SAFETY: plain calls with a buffer of the length asked for.
    unsafe {
        let n = GetWindowTextLengthW(h).max(0) as usize;
        let mut buf = alloc::vec![0u16; n + 1];
        let got = GetWindowTextW(h, buf.as_mut_ptr(), (n + 1) as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..got.min(n)])
    }
}

/// Shows a message box over `owner`; the button chosen (IDYES...).
pub fn message_box(owner: usize, text: &str, caption: &str, kind: u32) -> i32 {
    let (t, c) = (wide(text), wide(caption));
    // SAFETY: terminated strings.
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), kind) }
}

/// Starts `command` (a program and its arguments) in folder `dir` (None:
/// this process's); Ok, or the error.
pub fn start(command: &str, dir: Option<&str>) -> Result<(), u32> {
    let mut cmd = wide(command);
    let d = dir.map(wide);
    let mut si = [0u8; 104]; // STARTUPINFOW
    si[0] = 104;
    let mut pi = [0usize; 3];
    // SAFETY: a writable command line, a STARTUPINFOW, room for the
    // PROCESS_INFORMATION.
    let ok = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(), 0, 0, 0, 0, 0, d.as_ref().map_or(core::ptr::null(), |d| d.as_ptr()), si.as_mut_ptr(), pi.as_mut_ptr()) };
    if ok == 0 {
        // SAFETY: a plain call.
        return Err(unsafe { GetLastError() });
    }
    // SAFETY: the handles CreateProcess gave.
    unsafe {
        CloseHandle(pi[0]);
        CloseHandle(pi[1]);
    }
    Ok(())
}
