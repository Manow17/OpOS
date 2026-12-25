//! What the shell needs from the system: kernel32 (output, the heap,
//! processes), user32 (windows, messages, hot keys, the shell hook),
//! gdi32 (copying its pixels to a window), advapi32 (the registry) and
//! win32u (how the compositor shows its windows).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn GetCommandLineW() -> *const u16;
    fn ExitProcess(code: u32) -> !;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: usize, flags: u32, p: *mut u8) -> i32;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
    pub fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, param: usize, flags: u32, tid: usize) -> usize;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn GetModuleHandleW(name: usize) -> usize;
    fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

/// WNDCLASSW.
#[repr(C)]
pub struct WndClass {
    pub style: u32,
    pub wndproc: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    pub cls_extra: i32,
    pub wnd_extra: i32,
    pub instance: usize,
    pub icon: usize,
    pub cursor: usize,
    pub background: usize,
    pub menu_name: usize,
    pub class_name: *const u16,
}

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

/// TRACKMOUSEEVENT.
#[repr(C)]
pub struct TrackMouse {
    pub size: u32,
    pub flags: u32,
    pub hwnd: usize,
    pub hover_time: u32,
}

/// COPYDATASTRUCT.
#[repr(C)]
pub struct CopyData {
    pub data: usize,
    pub len: u32,
    pub ptr: *const u8,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RegisterClassW(c: *const WndClass) -> u16;
    pub fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    pub fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn DestroyWindow(h: usize) -> i32;
    pub fn ShowWindow(h: usize, cmd: i32) -> i32;
    pub fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    pub fn GetMessageW(m: *mut Msg, h: usize, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(m: *const Msg) -> i32;
    pub fn DispatchMessageW(m: *const Msg) -> isize;
    pub fn PostMessageW(h: usize, m: u32, wp: usize, lp: isize) -> i32;
    pub fn SendMessageW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    pub fn SendMessageTimeoutW(h: usize, m: u32, wp: usize, lp: isize, flags: u32, ms: u32, result: *mut usize) -> isize;
    pub fn PostQuitMessage(code: i32);
    pub fn BeginPaint(h: usize, ps: *mut PaintStruct) -> usize;
    pub fn EndPaint(h: usize, ps: *const PaintStruct) -> i32;
    pub fn InvalidateRect(h: usize, r: *const [i32; 4], erase: i32) -> i32;
    pub fn GetForegroundWindow() -> usize;
    pub fn SetForegroundWindow(h: usize) -> i32;
    pub fn GetSystemMetrics(i: i32) -> i32;
    pub fn SystemParametersInfoW(action: u32, param: u32, pv: *mut u8, win_ini: u32) -> i32;
    fn EnumDisplaySettingsW(device: usize, mode: u32, out: *mut [u16; 110]) -> i32;
    fn ChangeDisplaySettingsW(mode: *const [u16; 110], flags: u32) -> i32;
    pub fn GetAsyncKeyState(vk: i32) -> i16;
    pub fn RegisterHotKey(h: usize, id: i32, mods: u32, vk: u32) -> i32;
    pub fn RegisterShellHookWindow(h: usize) -> i32;
    pub fn DeregisterShellHookWindow(h: usize) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn SetTimer(h: usize, id: usize, ms: u32, f: usize) -> usize;
    pub fn KillTimer(h: usize, id: usize) -> i32;
    pub fn FindWindowW(class: *const u16, name: *const u16) -> usize;
    pub fn GetWindowThreadProcessId(h: usize, pid: *mut u32) -> u32;
    pub fn GetWindowTextW(h: usize, buf: *mut u16, n: i32) -> i32;
    pub fn GetClassNameW(h: usize, buf: *mut u16, n: i32) -> i32;
    pub fn IsWindow(h: usize) -> i32;
    pub fn IsIconic(h: usize) -> i32;
    pub fn TrackMouseEvent(t: *mut TrackMouse) -> i32;
    pub fn EnumWindows(f: unsafe extern "system" fn(usize, isize) -> i32, lp: isize) -> i32;
    pub fn GetWindowLongPtrW(h: usize, i: i32) -> isize;
    pub fn GetWindow(h: usize, cmd: u32) -> usize;
    pub fn LoadCursorW(instance: usize, name: usize) -> usize;
    pub fn SetWindowTextW(h: usize, text: *const u16) -> i32;
    pub fn SetCapture(h: usize) -> usize;
    pub fn ReleaseCapture() -> i32;
    pub fn ScreenToClient(h: usize, point: *mut i32) -> i32;
    pub fn GetKeyState(vk: i32) -> i16;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetDIBitsToDevice(hdc: usize, x: i32, y: i32, w: u32, h: u32, sx: i32, sy: i32, start: u32, lines: u32, bits: *const u8, bmi: *const u8, usage: u32) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: usize, sub: *const u16, options: u32, access: u32, out: *mut usize) -> i32;
    fn RegEnumKeyExW(key: usize, index: u32, name: *mut u16, len: *mut u32, reserved: usize, class: usize, class_len: usize, time: usize) -> i32;
    fn RegQueryValueExW(key: usize, name: *const u16, reserved: usize, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    fn RegCloseKey(key: usize) -> i32;
    fn RegCreateKeyExW(key: usize, sub: *const u16, reserved: u32, class: usize, options: u32, access: u32, sa: usize, out: *mut usize, disposition: *mut u32) -> i32;
    fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u8, len: u32) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserShell(op: usize, hwnd: usize, a: usize, b: usize, out: usize) -> i32;
}

/// Sets the screen's mode that was chosen for good (in Settings, or by a
/// program with CDS_UPDATEREGISTRY), if it is not the one in use. Whether
/// that worked; None: there was nothing to do.
pub fn restore_mode() -> Option<bool> {
    const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
    const ENUM_REGISTRY_SETTINGS: u32 = u32::MAX - 1;
    // DEVMODEW, in halves of its numbers: the width and the height.
    const SIZE: core::ops::Range<usize> = 86..90;
    let (mut now, mut kept) = ([0u16; 110], [0u16; 110]);
    // SAFETY: structures of DEVMODEW's size.
    unsafe {
        if EnumDisplaySettingsW(0, ENUM_CURRENT_SETTINGS, &mut now) == 0 || EnumDisplaySettingsW(0, ENUM_REGISTRY_SETTINGS, &mut kept) == 0 || now[SIZE] == kept[SIZE] {
            return None;
        }
        Some(ChangeDisplaySettingsW(&kept, 0) == 0)
    }
}

const STD_OUTPUT: u32 = -11i32 as u32;

/// Allocations come from the process heap.
struct ProcessHeap;

// SAFETY: HeapAlloc returns blocks aligned to 16 bytes, more than this
// program asks for.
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

/// Writes a line to standard output in one write (the test harness reads
/// the console other programs write to as well).
pub fn say_line(args: fmt::Arguments) {
    use fmt::Write as _;
    let mut s = String::new();
    let _ = s.write_fmt(args);
    s.push('\n');
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(STD_OUTPUT), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

#[macro_export]
macro_rules! say {
    ($($t:tt)*) => {
        $crate::sys::say_line(format_args!($($t)*))
    };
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

/// The performance counter in microseconds.
pub fn now_us() -> u64 {
    let (mut c, mut f) = (0i64, 0i64);
    // SAFETY: valid out pointers.
    unsafe {
        QueryPerformanceCounter(&mut c);
        QueryPerformanceFrequency(&mut f);
    }
    (c as u128 * 1_000_000 / (f.max(1) as u128)) as u64
}

/// `s` as a terminated UTF-16 string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

/// Starts `command` (a program and its arguments): its process id, or
/// None.
pub fn spawn(command: &str) -> Option<u32> {
    let mut cmd = wide(command);
    let mut si = [0u8; 104]; // STARTUPINFOW
    si[0] = 104;
    let mut pi = [0usize; 3]; // PROCESS_INFORMATION: handles, then ids
    // SAFETY: a writable command line, a STARTUPINFOW and room for the
    // PROCESS_INFORMATION.
    let ok = unsafe { CreateProcessW(core::ptr::null(), cmd.as_mut_ptr(), 0, 0, 1, 0, 0, core::ptr::null(), si.as_mut_ptr(), pi.as_mut_ptr()) };
    if ok == 0 {
        return None;
    }
    // SAFETY: the handles CreateProcessW gave.
    unsafe {
        CloseHandle(pi[0]);
        CloseHandle(pi[1]);
    }
    Some(pi[2] as u32)
}

/// The text of window `h`.
pub fn window_text(h: usize) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a buffer of 256 units.
    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// The class name of window `h`.
pub fn window_class(h: usize) -> String {
    let mut buf = [0u16; 256];
    // SAFETY: a buffer of 256 units.
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..(n.max(0) as usize).min(buf.len())])
}

/// The process of window `h`.
pub fn window_pid(h: usize) -> u32 {
    let mut pid = 0u32;
    // SAFETY: a valid out pointer.
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

/// NtUserShell: Ok(out) or the status.
pub fn shell(op: u32, hwnd: usize, a: usize, b: usize) -> Result<u64, i32> {
    let mut out = 0u64;
    // SAFETY: the kernel checks the arguments; `out` is a valid u64.
    let s = unsafe { NtUserShell(op as usize, hwnd, a, b, &mut out as *mut u64 as usize) };
    if s < 0 { Err(s) } else { Ok(out) }
}

// ------------------------------------------------------------ registry ----

pub const HKEY_CURRENT_USER: usize = 0x8000_0001;
pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
const KEY_READ: u32 = 0x2_0019;
const KEY_ALL_ACCESS: u32 = 0xF_003F;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;

/// An open registry key, closed when dropped.
pub struct Key(usize);

impl Key {
    pub fn open(root: usize, path: &str) -> Option<Key> {
        let p = wide(path);
        let mut k = 0usize;
        // SAFETY: a terminated path and an out handle.
        let s = unsafe { RegOpenKeyExW(root, p.as_ptr(), 0, KEY_READ, &mut k) };
        (s == 0).then_some(Key(k))
    }

    /// Opens `path` under `root` to change it, making it (and the keys
    /// above it) if need be.
    pub fn create(root: usize, path: &str) -> Option<Key> {
        let p = wide(path);
        let (mut k, mut disposition) = (0usize, 0u32);
        // SAFETY: a terminated path and out values.
        let s = unsafe { RegCreateKeyExW(root, p.as_ptr(), 0, 0, 0, KEY_ALL_ACCESS, 0, &mut k, &mut disposition) };
        (s == 0).then_some(Key(k))
    }

    /// Sets a REG_DWORD value; whether it was set.
    pub fn set_dword(&self, name: &str, v: u32) -> bool {
        let n = wide(name);
        // SAFETY: a terminated name, 4 bytes of data.
        unsafe { RegSetValueExW(self.0, n.as_ptr(), 0, REG_DWORD, (&raw const v).cast(), 4) == 0 }
    }

    pub fn sub(&self, path: &str) -> Option<Key> {
        Key::open(self.0, path)
    }

    /// The name of subkey `i` (None past the last).
    pub fn subkey(&self, i: u32) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: a buffer of `len` units.
        let s = unsafe { RegEnumKeyExW(self.0, i, buf.as_mut_ptr(), &mut len, 0, 0, 0, 0) };
        (s == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
    }

    /// A value as text: REG_SZ and REG_EXPAND_SZ as they are, REG_DWORD
    /// as its number.
    pub fn text(&self, name: &str) -> Option<String> {
        let n = wide(name);
        let mut buf = [0u8; 1024];
        let (mut kind, mut len) = (0u32, buf.len() as u32);
        // SAFETY: a terminated name, a buffer of `len` bytes.
        let s = unsafe { RegQueryValueExW(self.0, n.as_ptr(), 0, &mut kind, buf.as_mut_ptr(), &mut len) };
        if s != 0 {
            return None;
        }
        let data = &buf[..(len as usize).min(buf.len())];
        match kind {
            REG_SZ | REG_EXPAND_SZ => {
                let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                Some(String::from_utf16_lossy(&units))
            }
            REG_DWORD if data.len() >= 4 => Some(alloc::format!("{}", u32::from_le_bytes([data[0], data[1], data[2], data[3]]))),
            _ => None,
        }
    }

    /// A REG_DWORD value.
    pub fn dword(&self, name: &str) -> Option<u32> {
        let n = wide(name);
        let mut v = 0u32;
        let (mut kind, mut len) = (0u32, 4u32);
        // SAFETY: a terminated name, 4 bytes for the value.
        let s = unsafe { RegQueryValueExW(self.0, n.as_ptr(), 0, &mut kind, (&raw mut v).cast(), &mut len) };
        (s == 0 && kind == REG_DWORD && len == 4).then_some(v)
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of ours.
        unsafe { RegCloseKey(self.0) };
    }
}
