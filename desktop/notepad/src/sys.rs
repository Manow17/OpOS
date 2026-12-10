//! What Notepad calls besides winapp's functions: files, code pages and
//! the time (kernel32), menus, accelerator tables and window text
//! (user32), and the common dialogs (comdlg32).

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winapp::sys::{CloseHandle, GetLastError, wide};

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, disp: u32, flags: u32, template: usize) -> usize;
    fn ReadFile(h: usize, buf: *mut u8, n: u32, read: *mut u32, ov: usize) -> i32;
    fn WriteFile(h: usize, buf: *const u8, n: u32, written: *mut u32, ov: usize) -> i32;
    fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    fn GetFullPathNameW(name: *const u16, n: u32, buf: *mut u16, part: usize) -> u32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn MultiByteToWideChar(cp: u32, flags: u32, s: *const u8, n: i32, out: *mut u16, cap: i32) -> i32;
    fn WideCharToMultiByte(cp: u32, flags: u32, s: *const u16, n: i32, out: *mut u8, cap: i32, default: usize, used: *mut i32) -> i32;
    fn GetLocalTime(t: *mut [u16; 8]);
    fn GetModuleFileNameW(module: usize, buf: *mut u16, n: u32) -> u32;
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: usize, ta: usize, inherit: i32, flags: u32, env: usize, dir: *const u16, si: *mut u8, pi: *mut usize) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateMenu() -> usize;
    pub fn CreatePopupMenu() -> usize;
    pub fn AppendMenuW(menu: usize, flags: u32, id: usize, text: *const u16) -> i32;
    pub fn EnableMenuItem(menu: usize, id: u32, flags: u32) -> i32;
    pub fn CheckMenuItem(menu: usize, id: u32, flags: u32) -> u32;
    pub fn CreateAcceleratorTableW(a: *const Accel, n: i32) -> usize;
    pub fn TranslateAcceleratorW(h: usize, table: usize, m: *const opos_winapp::sys::Msg) -> i32;
    pub fn IsDialogMessageW(h: usize, m: *const opos_winapp::sys::Msg) -> i32;
    pub fn IsClipboardFormatAvailable(format: u32) -> i32;
    pub fn GetWindowTextLengthW(h: usize) -> i32;
    pub fn GetWindowTextW(h: usize, buf: *mut u16, n: i32) -> i32;
    pub fn RegisterWindowMessageW(name: *const u16) -> u32;
    pub fn IsWindow(h: usize) -> i32;
}

#[link(name = "comdlg32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetOpenFileNameW(ofn: *mut Ofn) -> i32;
    pub fn GetSaveFileNameW(ofn: *mut Ofn) -> i32;
    pub fn FindTextW(fr: *mut FindReplace) -> usize;
    pub fn ReplaceTextW(fr: *mut FindReplace) -> usize;
}

/// ACCEL.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Accel {
    pub virt: u8,
    pub key: u16,
    pub cmd: u16,
}

/// OPENFILENAMEW.
#[repr(C)]
pub struct Ofn {
    pub size: u32,
    pub owner: usize,
    pub instance: usize,
    pub filter: *const u16,
    pub custom_filter: *mut u16,
    pub max_cust_filter: u32,
    pub filter_index: u32,
    pub file: *mut u16,
    pub max_file: u32,
    pub file_title: *mut u16,
    pub max_file_title: u32,
    pub initial_dir: *const u16,
    pub title: *const u16,
    pub flags: u32,
    pub file_offset: u16,
    pub file_extension: u16,
    pub def_ext: *const u16,
    pub cust_data: isize,
    pub hook: Option<opos_winapp::dlg::DlgProc>,
    pub template_name: *const u16,
    pub reserved_ptr: usize,
    pub reserved: u32,
    pub flags_ex: u32,
}

/// FINDREPLACEW.
#[repr(C)]
pub struct FindReplace {
    pub size: u32,
    pub owner: usize,
    pub instance: usize,
    pub flags: u32,
    pub find_what: *mut u16,
    pub replace_with: *mut u16,
    pub find_len: u16,
    pub replace_len: u16,
    pub cust_data: isize,
    pub hook: usize,
    pub template_name: *const u16,
}

pub const OFN_OVERWRITEPROMPT: u32 = 0x2;
pub const OFN_HIDEREADONLY: u32 = 0x4;
pub const OFN_NOCHANGEDIR: u32 = 0x8;
pub const OFN_ENABLEHOOK: u32 = 0x20;
pub const OFN_ENABLETEMPLATEHANDLE: u32 = 0x80;
pub const OFN_PATHMUSTEXIST: u32 = 0x800;
pub const OFN_FILEMUSTEXIST: u32 = 0x1000;
pub const OFN_EXPLORER: u32 = 0x80000;

pub const FR_DOWN: u32 = 0x1;
pub const FR_MATCHCASE: u32 = 0x4;
pub const FR_FINDNEXT: u32 = 0x8;
pub const FR_REPLACE: u32 = 0x10;
pub const FR_REPLACEALL: u32 = 0x20;
pub const FR_DIALOGTERM: u32 = 0x40;
pub const FR_HIDEWHOLEWORD: u32 = 0x10000;

/// A file's bytes, or the error.
pub fn read_file(path: &str) -> Result<Vec<u8>, u32> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const OPEN_EXISTING: u32 = 3;
    let n = wide(path);
    // SAFETY: a terminated name.
    let h = unsafe { CreateFileW(n.as_ptr(), GENERIC_READ, 3, 0, OPEN_EXISTING, 0, 0) };
    if h == usize::MAX || h == 0 {
        // SAFETY: a plain call.
        return Err(unsafe { GetLastError() });
    }
    let mut size = 0i64;
    // SAFETY: our handle and a valid out value.
    unsafe { GetFileSizeEx(h, &mut size) };
    let mut b = vec![0u8; size.max(0) as usize];
    let mut at = 0;
    while at < b.len() {
        let mut got = 0u32;
        let want = (b.len() - at).min(1 << 20) as u32;
        // SAFETY: room for `want` bytes at `at`.
        let ok = unsafe { ReadFile(h, b.as_mut_ptr().add(at), want, &mut got, 0) };
        if ok == 0 {
            // SAFETY: plain calls.
            let e = unsafe { GetLastError() };
            unsafe { CloseHandle(h) };
            return Err(e);
        }
        if got == 0 {
            break;
        }
        at += got as usize;
    }
    b.truncate(at);
    // SAFETY: our handle.
    unsafe { CloseHandle(h) };
    Ok(b)
}

/// Writes `bytes` as the whole of file `path` (made if it is not there).
pub fn write_file(path: &str, bytes: &[u8]) -> Result<(), u32> {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    let n = wide(path);
    // SAFETY: a terminated name.
    let h = unsafe { CreateFileW(n.as_ptr(), GENERIC_WRITE, 1, 0, CREATE_ALWAYS, 0, 0) };
    if h == usize::MAX || h == 0 {
        // SAFETY: a plain call.
        return Err(unsafe { GetLastError() });
    }
    let mut at = 0;
    let mut r = Ok(());
    while at < bytes.len() {
        let mut put = 0u32;
        let n = (bytes.len() - at).min(1 << 20) as u32;
        // SAFETY: `n` bytes at `at`.
        if unsafe { WriteFile(h, bytes.as_ptr().add(at), n, &mut put, 0) } == 0 || put == 0 {
            // SAFETY: a plain call.
            r = Err(unsafe { GetLastError() });
            break;
        }
        at += put as usize;
    }
    // SAFETY: our handle.
    unsafe { CloseHandle(h) };
    r
}

/// `path` made full (against the current directory).
pub fn full_path(path: &str) -> String {
    let n = wide(path);
    let mut b = vec![0u16; 1024];
    // SAFETY: a terminated name and a buffer of the length given.
    let len = unsafe { GetFullPathNameW(n.as_ptr(), b.len() as u32, b.as_mut_ptr(), 0) } as usize;
    if len == 0 || len >= b.len() {
        return String::from(path);
    }
    String::from_utf16_lossy(&b[..len])
}

/// Whether `path` is a file (not a directory).
pub fn is_file(path: &str) -> bool {
    let n = wide(path);
    // SAFETY: a terminated name.
    let a = unsafe { GetFileAttributesW(n.as_ptr()) };
    a != u32::MAX && a & 0x10 == 0
}

/// ANSI code page bytes as UTF-16.
pub fn ansi_to_wide(b: &[u8]) -> Vec<u16> {
    if b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u16; b.len()];
    // SAFETY: buffers of the lengths given.
    let n = unsafe { MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    out.truncate(n.max(0) as usize);
    out
}

/// UTF-16 in the ANSI code page, and whether characters had no place in
/// it (written as '?').
pub fn wide_to_ansi(t: &[u16]) -> (Vec<u8>, bool) {
    if t.is_empty() {
        return (Vec::new(), false);
    }
    let mut out = vec![0u8; t.len() * 2];
    let mut used = 0i32;
    // SAFETY: buffers of the lengths given and a valid out value.
    let n = unsafe { WideCharToMultiByte(0, 0, t.as_ptr(), t.len() as i32, out.as_mut_ptr(), out.len() as i32, 0, &mut used) };
    out.truncate(n.max(0) as usize);
    (out, used != 0)
}

/// The local time as Windows's Notepad inserts it (F5): "h:mm AM/PM
/// M/d/yyyy", the en-US short time and date.
pub fn time_date() -> String {
    let mut t = [0u16; 8];
    // SAFETY: a SYSTEMTIME.
    unsafe { GetLocalTime(&mut t) };
    let (year, month, day, hour, minute) = (t[0], t[1], t[3], t[4], t[5]);
    let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
    alloc::format!("{h12}:{minute:02} {} {month}/{day}/{year}", if hour < 12 { "AM" } else { "PM" })
}

/// Starts another Notepad (File > New Window).
pub fn start_another() {
    let mut me = vec![0u16; 1024];
    // SAFETY: a buffer of the length given.
    let n = unsafe { GetModuleFileNameW(0, me.as_mut_ptr(), me.len() as u32) } as usize;
    if n == 0 || n >= me.len() {
        return;
    }
    me.truncate(n);
    let mut cmd: Vec<u16> = Vec::new();
    cmd.push(u16::from(b'"'));
    cmd.extend_from_slice(&me);
    cmd.push(u16::from(b'"'));
    cmd.push(0);
    me.push(0);
    let mut si = [0u8; 104];
    si[0] = 104;
    let mut pi = [0usize; 3];
    // SAFETY: a terminated name, a writable command line, a STARTUPINFOW
    // and room for the PROCESS_INFORMATION.
    if unsafe { CreateProcessW(me.as_ptr(), cmd.as_mut_ptr(), 0, 0, 0, 0, 0, core::ptr::null(), si.as_mut_ptr(), pi.as_mut_ptr()) } != 0 {
        // SAFETY: the handles just made.
        unsafe {
            CloseHandle(pi[0]);
            CloseHandle(pi[1]);
        }
    }
}

/// What an error code means, for a message box.
pub fn error_text(e: u32) -> String {
    match e {
        2 => String::from("The system cannot find the file specified."),
        3 => String::from("The system cannot find the path specified."),
        5 => String::from("Access is denied."),
        32 => String::from("The process cannot access the file because it is being used by another process."),
        112 => String::from("There is not enough space on the disk."),
        _ => alloc::format!("Error {e}."),
    }
}

/// Window `h`'s text.
pub fn window_text(h: usize) -> Vec<u16> {
    // SAFETY: plain calls with a buffer of the length given.
    unsafe {
        let n = GetWindowTextLengthW(h).max(0) as usize;
        let mut b = vec![0u16; n + 1];
        let got = GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32).max(0) as usize;
        b.truncate(got.min(n));
        b
    }
}
