//! The little of Windows the program needs.

use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

#[repr(C)]
struct WndClassW {
    style: u32,
    wndproc: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu_name: usize,
    class_name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: usize,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegisterClassW(c: *const WndClassW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, cx: i32, cy: i32, parent: usize, menu: usize, instance: usize, param: usize) -> usize;
    fn DestroyWindow(h: usize) -> i32;
    fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
    fn PeekMessageW(m: *mut Msg, h: usize, min: u32, max: u32, flags: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn FindWindowW(class: *const u16, name: *const u16) -> usize;
    fn SetForegroundWindow(h: usize) -> i32;
    fn SetWindowPos(h: usize, after: usize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn GetClientRect(h: usize, r: *mut [i32; 4]) -> i32;
    fn ChangeDisplaySettingsW(mode: *const [u32; 55], flags: u32) -> i32;
    fn ShowWindow(h: usize, how: i32) -> i32;
    fn GetSystemMetrics(which: i32) -> i32;
    fn SetCursor(cursor: usize) -> usize;
    fn LoadCursorW(instance: usize, name: usize) -> usize;
    fn ClientToScreen(h: usize, p: *mut [i32; 2]) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateSolidBrush(color: u32) -> usize;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineA() -> *const u8;
    fn ExitProcess(code: u32) -> !;
    fn GetModuleHandleW(name: usize) -> usize;
    fn CreateEventW(attributes: usize, manual: i32, initial: i32, name: *const u16) -> usize;
    fn SetEvent(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CreateProcessW(app: usize, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: usize, si: *mut [u64; 13], pi: *mut [usize; 3]) -> i32;
    fn TerminateProcess(h: usize, code: u32) -> i32;
    fn CreateThread(attributes: usize, stack: usize, start: extern "system" fn(usize) -> u32, param: usize, flags: u32, id: usize) -> usize;
    fn Sleep(ms: u32);
    fn GetTickCount64() -> u64;
    fn QueryPerformanceCounter(t: *mut u64) -> i32;
    fn QueryPerformanceFrequency(f: *mut u64) -> i32;
    fn GetSystemInfo(info: *mut [u32; 12]);
    fn GetCurrentProcess() -> usize;
    fn SetPriorityClass(process: usize, class: u32) -> i32;
    fn SetThreadPriority(thread: usize, priority: i32) -> i32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegCreateKeyExW(key: usize, sub: *const u16, reserved: u32, class: *const u16, options: u32, access: u32, security: usize, out: *mut usize, how: *mut u32) -> i32;
    fn RegSetValueExW(key: usize, name: *const u16, reserved: u32, kind: u32, data: *const u32, size: u32) -> i32;
    fn RegDeleteValueW(key: usize, name: *const u16) -> i32;
    fn RegCloseKey(key: usize) -> i32;
}

const HKEY_CURRENT_USER: usize = 0xFFFF_FFFF_8000_0001;
const KEY_SET_VALUE: u32 = 2;
const REG_DWORD: u32 = 4;
const REALTIME_PRIORITY_CLASS: u32 = 0x100;
const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_POPUP: u32 = 0x8000_0000;
const WS_CHILD: u32 = 0x4000_0000;
/// WS_CLIPSIBLINGS | WS_CLIPCHILDREN.
const WS_CLIPS: u32 = 0x0600_0000;
/// WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE.
const EX_MENU: u32 = 0x0800_0088;
const WM_SETCURSOR: u32 = 0x20;
const WM_KEYDOWN: u32 = 0x100;
/// What GDI fills the windows with (0x00BBGGRR): orange, as no picture is.
const BACKGROUND: u32 = 0x0000_80F0;
const VK_SPACE: usize = 0x20;
const SWP_NOMOVE_NOZORDER_NOACTIVATE: u32 = 0x16;
const SWP_NOZORDER_NOACTIVATE: u32 = 0x14;
const SWP_NOSIZE_NOMOVE_NOACTIVATE: u32 = 0x13;
const IDC_ARROW: usize = 32512;

/// Presses of the space bar in any of the program's windows.
static KEYS: AtomicU32 = AtomicU32::new(0);
/// The key pressed last, until somebody asks.
static KEY: AtomicU32 = AtomicU32::new(0);
/// The pointer over the program's windows; 1: the class's own.
static POINTER: AtomicUsize = AtomicUsize::new(1);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// What follows the program's name on the command line.
pub fn arguments() -> &'static str {
    // SAFETY: the process's command line, which stays.
    let all = unsafe { core::ffi::CStr::from_ptr(GetCommandLineA().cast()) }.to_str().unwrap_or("");
    all.split_once(' ').map_or("", |x| x.1.trim())
}

pub fn exit(code: u32) -> ! {
    // SAFETY: a plain call.
    unsafe { ExitProcess(code) }
}

pub fn ms() -> u64 {
    // SAFETY: a plain call.
    unsafe { GetTickCount64() }
}

pub fn ticks() -> u64 {
    let mut t = 0;
    // SAFETY: a valid out pointer.
    unsafe { QueryPerformanceCounter(&mut t) };
    t
}

pub fn us(ticks: u64) -> u64 {
    let mut f = 1;
    // SAFETY: a valid out pointer.
    unsafe { QueryPerformanceFrequency(&mut f) };
    ticks * 1_000_000 / f
}

pub fn processors() -> u32 {
    // SYSTEM_INFO, 48 bytes: dwNumberOfProcessors is at 32.
    let mut info = [0; 12];
    // SAFETY: a valid out pointer.
    unsafe { GetSystemInfo(&mut info) };
    info[8].max(1)
}

/// Computes until somebody ends the process.
pub fn burn() -> ! {
    loop {
        core::hint::spin_loop();
    }
}

extern "system" fn burning(_: usize) -> u32 {
    burn()
}

/// Has `n` threads burn, of the highest priority the program gets.
pub fn greedy(n: u32) {
    // SAFETY: plain calls, and a thread of our own.
    unsafe {
        SetPriorityClass(GetCurrentProcess(), REALTIME_PRIORITY_CLASS);
        for _ in 0..n {
            SetThreadPriority(thread(burning, 0), THREAD_PRIORITY_TIME_CRITICAL);
        }
    }
}

/// The user's switch for Game Mode; None: as it is when nobody set it.
pub fn set_game_mode(on: Option<bool>) -> Result<(), String> {
    let (key, name) = (wide("Software\\Microsoft\\GameBar"), wide("AutoGameModeEnabled"));
    let mut opened = 0;
    // SAFETY: terminated names, a DWORD and a valid out pointer.
    let r = unsafe {
        match RegCreateKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, ptr::null(), 0, KEY_SET_VALUE, 0, &mut opened, ptr::null_mut()) {
            0 => {
                let r = match on {
                    Some(on) => RegSetValueExW(opened, name.as_ptr(), 0, REG_DWORD, &u32::from(on), 4),
                    None => RegDeleteValueW(opened, name.as_ptr()),
                };
                RegCloseKey(opened);
                r
            }
            r => r,
        }
    };
    if r == 0 { Ok(()) } else { Err(alloc::format!("the switch of Game Mode: {r}")) }
}

/// Starts the desktop and waits until it is there; its compositor's process.
pub fn start_desktop(command: &str) -> Result<usize, String> {
    let compositor = spawn(command).ok_or("opcomp.exe does not start")?;
    let up = ms() + 60_000;
    while !has_window("OpShell") {
        if ms() > up {
            return Err("the desktop did not start".into());
        }
        sleep(50);
    }
    Ok(compositor)
}

pub fn end_desktop(compositor: usize) -> Result<(), String> {
    // The closing windows' last pictures.
    sleep(600);
    spawn("opshell exit").ok_or("opshell.exe does not start")?;
    if wait_for(compositor, 30_000) { Ok(()) } else { Err("the desktop did not end".into()) }
}

pub fn sleep(ms: u32) {
    // SAFETY: a plain call.
    unsafe { Sleep(ms) }
}

/// The named event, made or opened.
pub fn event(name: &str) -> usize {
    // SAFETY: a terminated name.
    unsafe { CreateEventW(0, 1, 0, wide(name).as_ptr()) }
}

/// One that resets itself.
pub fn unnamed_event() -> usize {
    // SAFETY: a plain call.
    unsafe { CreateEventW(0, 0, 0, ptr::null()) }
}

pub fn set(event: usize) {
    // SAFETY: a plain call.
    unsafe { SetEvent(event) };
}

pub fn is_set(event: usize) -> bool {
    wait_for(event, 0)
}

pub fn wait(h: usize) {
    wait_for(h, u32::MAX);
}

pub fn wait_for(h: usize, ms: u32) -> bool {
    // SAFETY: a plain call.
    unsafe { WaitForSingleObject(h, ms) == 0 }
}

/// Starts a program; its process.
pub fn spawn(command: &str) -> Option<usize> {
    let mut command = wide(command);
    let (mut si, mut pi) = ([0u64; 13], [0usize; 3]);
    si[0] = 104; // STARTUPINFOW's size
    // SAFETY: a terminated command line, which may be written, and our
    // structures.
    let ok = unsafe { CreateProcessW(0, command.as_mut_ptr(), 0, 0, 0, 0, 0, 0, &mut si, &mut pi) };
    (ok != 0).then_some(pi[0])
}

pub fn kill(process: usize) {
    // SAFETY: a plain call.
    unsafe { TerminateProcess(process, 1) };
}

pub fn thread(start: extern "system" fn(usize) -> u32, param: u32) -> usize {
    // SAFETY: a function of this program.
    unsafe { CreateThread(0, 0, start, param as usize, 0, 0) }
}

pub fn has_window(class: &str) -> bool {
    // SAFETY: a terminated class name.
    unsafe { FindWindowW(wide(class).as_ptr(), ptr::null()) != 0 }
}

/// How often the space bar was pressed since the last call.
pub fn keys() -> u32 {
    KEYS.swap(0, Ordering::AcqRel)
}

/// The key pressed since the last call, if any was.
pub fn key() -> Option<u32> {
    Some(KEY.swap(0, Ordering::AcqRel)).filter(|k| *k != 0)
}

/// Shows an arrow over the program's windows, or nothing.
pub fn pointer(on: bool) {
    // SAFETY: plain calls.
    let cursor = if on { unsafe { LoadCursorW(0, IDC_ARROW) } } else { 0 };
    POINTER.store(cursor, Ordering::Release);
    // SAFETY: as above.
    unsafe { SetCursor(cursor) };
}

pub fn screen() -> [i32; 2] {
    // SAFETY: plain calls (SM_CXSCREEN, SM_CYSCREEN).
    unsafe { [GetSystemMetrics(0), GetSystemMetrics(1)] }
}

/// Changes the screen's size as long as the process lives; None: back.
pub fn set_screen(size: Option<[u32; 2]>) -> Result<(), String> {
    // DEVMODEW, 220 bytes: dmSize, dmFields (DM_PELSWIDTH | DM_PELSHEIGHT),
    // dmPelsWidth, dmPelsHeight.
    let mut mode = [0u32; 55];
    let [w, h] = size.unwrap_or_default();
    (mode[17], mode[18], mode[43], mode[44]) = (220, 0x18_0000, w, h);
    // SAFETY: a valid structure or none (CDS_FULLSCREEN).
    let r = unsafe { if size.is_some() { ChangeDisplaySettingsW(&mode, 4) } else { ChangeDisplaySettingsW(ptr::null(), 0) } };
    if r == 0 { Ok(()) } else { Err(alloc::format!("ChangeDisplaySettings: {r}")) }
}

unsafe extern "system" fn procedure(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if m == WM_KEYDOWN {
        KEY.store(wp as u32, Ordering::Release);
    }
    let pointer = POINTER.load(Ordering::Acquire);
    if m == WM_SETCURSOR && pointer != 1 {
        // SAFETY: a plain call.
        unsafe { SetCursor(pointer) };
        return 1;
    }
    if m == WM_KEYDOWN && wp == VK_SPACE {
        KEYS.fetch_add(1, Ordering::AcqRel);
    }
    // SAFETY: the message's own arguments.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// A window of this thread; it goes with this.
pub struct Window {
    pub handle: usize,
}

impl Window {
    /// `place`: left, top, width, height.
    pub fn new(title: &str, place: [i32; 4]) -> Window {
        Window::make(title, 0, WS_OVERLAPPEDWINDOW, place, 0)
    }

    /// One without a frame, as large as the screen.
    pub fn over_the_screen(title: &str) -> Window {
        let [w, h] = screen();
        Window::make(title, 0, WS_POPUP, [0, 0, w, h], 0)
    }

    /// One without a frame above all others, which does not take the focus.
    pub fn menu(title: &str, place: [i32; 4]) -> Window {
        let w = Window::make(title, EX_MENU, WS_POPUP, place, 0);
        w.show(true);
        w
    }

    pub fn inside(parent: &Window, place: [i32; 4]) -> Window {
        Window::make("", 0, WS_CHILD | WS_CLIPS, place, parent.handle)
    }

    fn make(title: &str, ex: u32, style: u32, place: [i32; 4], parent: usize) -> Window {
        let (class, title) = (wide("GpuChain"), wide(title));
        // SAFETY: terminated names that live during the calls. (The class is
        // there from the second window on.)
        let handle = unsafe {
            let instance = GetModuleHandleW(0);
            RegisterClassW(&WndClassW { style: 0, wndproc: procedure, cls_extra: 0, wnd_extra: 0, instance, icon: 0, cursor: 0, background: CreateSolidBrush(BACKGROUND), menu_name: 0, class_name: class.as_ptr() });
            // (One that is seen from the start takes the front.)
            let style = if ex == EX_MENU { style } else { style | WS_VISIBLE };
            CreateWindowExW(ex, class.as_ptr(), title.as_ptr(), style, place[0], place[1], place[2], place[3], parent, 0, instance, 0)
        };
        Window { handle }
    }

    /// Handles the messages there are.
    pub fn pump(&self) {
        let mut m = Msg::default();
        // SAFETY: a valid message structure.
        unsafe {
            while PeekMessageW(&mut m, 0, 0, 0, 1) != 0 {
                DispatchMessageW(&m);
            }
        }
    }

    pub fn front(&self) {
        // SAFETY: a plain call.
        unsafe { SetForegroundWindow(self.handle) };
    }

    /// Above its siblings.
    pub fn raise(&self) {
        // SAFETY: a plain call (HWND_TOP).
        unsafe { SetWindowPos(self.handle, 0, 0, 0, 0, 0, SWP_NOSIZE_NOMOVE_NOACTIVATE) };
    }

    pub fn minimize(&self, on: bool) {
        // SAFETY: a plain call (SW_MINIMIZE, SW_RESTORE).
        unsafe { ShowWindow(self.handle, if on { 6 } else { 9 }) };
    }

    pub fn show(&self, on: bool) {
        // SAFETY: a plain call (SW_SHOWNA, SW_HIDE).
        unsafe { ShowWindow(self.handle, if on { 8 } else { 0 }) };
    }

    /// `place`: left, top, width, height, in the parent.
    pub fn put(&self, [x, y, cx, cy]: [i32; 4]) {
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.handle, 0, x, y, cx, cy, SWP_NOZORDER_NOACTIVATE) };
    }

    pub fn size(&self, cx: i32, cy: i32) {
        // SAFETY: a plain call.
        unsafe { SetWindowPos(self.handle, 0, 0, 0, cx, cy, SWP_NOMOVE_NOZORDER_NOACTIVATE) };
    }

    /// The client area's width and height.
    pub fn client(&self) -> (u32, u32) {
        let mut r = [0; 4];
        // SAFETY: a valid out pointer.
        unsafe { GetClientRect(self.handle, &mut r) };
        (r[2].max(1) as u32, r[3].max(1) as u32)
    }

    /// The client area on the screen, for the harness.
    pub fn place(&self) -> String {
        let (mut p, (w, h)) = ([0; 2], self.client());
        // SAFETY: a valid point.
        unsafe { ClientToScreen(self.handle, &mut p) };
        alloc::format!("client={},{},{},{}", p[0], p[1], p[0] + w as i32, p[1] + h as i32)
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a window of this thread.
        unsafe { DestroyWindow(self.handle) };
    }
}
