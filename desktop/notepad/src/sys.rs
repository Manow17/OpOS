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
    pub fn FindTextW(fr: *mut FindReplace) -> usize;
    pub fn ReplaceTextW(fr: *mut FindReplace) -> usize;
    fn ChooseFontW(cf: *mut ChooseFont) -> i32;
    fn PageSetupDlgW(p: *mut PageSetup) -> i32;
    fn PrintDlgW(p: *mut PrintDlg) -> i32;
}

#[link(name = "gdi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn CreateFontIndirectW(lf: *const LogFont) -> usize;
}

/// LOGFONTW.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LogFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strikeout: u8,
    pub charset: u8,
    pub out_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_and_family: u8,
    pub face: [u16; 32],
}

impl LogFont {
    /// `face` at `height` (a LOGFONT's lfHeight), regular.
    pub fn new(face: &str, height: i32) -> LogFont {
        let mut f = [0u16; 32];
        for (d, c) in f.iter_mut().zip(face.encode_utf16().take(31)) {
            *d = c;
        }
        LogFont {
            height,
            width: 0,
            escapement: 0,
            orientation: 0,
            weight: 400,
            italic: 0,
            underline: 0,
            strikeout: 0,
            charset: 1, // DEFAULT_CHARSET
            out_precision: 0,
            clip_precision: 0,
            quality: 0,
            pitch_and_family: 0,
            face: f,
        }
    }
}

/// CHOOSEFONTW.
#[repr(C)]
struct ChooseFont {
    size: u32,
    owner: usize,
    dc: usize,
    log_font: *mut LogFont,
    point_size: i32,
    flags: u32,
    colors: u32,
    cust_data: isize,
    hook: usize,
    template_name: usize,
    instance: usize,
    style: usize,
    font_type: u16,
    missing: u16,
    size_min: i32,
    size_max: i32,
}

const CF_SCREENFONTS: u32 = 0x1;
const CF_INITTOLOGFONTSTRUCT: u32 = 0x40;
const CF_NOVERTFONTS: u32 = 0x100_0000;

/// Format > Font: comdlg32's Font dialog, starting from `lf`; the font
/// chosen, or None.
pub fn choose_font(owner: usize, lf: &LogFont) -> Option<LogFont> {
    let mut l = *lf;
    let mut c = ChooseFont {
        size: size_of::<ChooseFont>() as u32,
        owner,
        dc: 0,
        log_font: &mut l,
        point_size: 0,
        flags: CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOVERTFONTS,
        colors: 0,
        cust_data: 0,
        hook: 0,
        template_name: 0,
        instance: 0,
        style: 0,
        font_type: 0,
        missing: 0,
        size_min: 0,
        size_max: 0,
    };
    // SAFETY: a CHOOSEFONTW and its LOGFONT, which outlive the call.
    (unsafe { ChooseFontW(&mut c) } != 0).then_some(l)
}

/// PAGESETUPDLGW.
#[repr(C)]
struct PageSetup {
    size: u32,
    owner: usize,
    dev_mode: usize,
    dev_names: usize,
    flags: u32,
    paper: [i32; 2],
    min_margin: [i32; 4],
    margin: [i32; 4],
    instance: usize,
    cust_data: isize,
    setup_hook: usize,
    paint_hook: usize,
    template_name: usize,
    template: usize,
}

/// PRINTDLGW.
#[repr(C)]
struct PrintDlg {
    size: u32,
    owner: usize,
    dev_mode: usize,
    dev_names: usize,
    dc: usize,
    flags: u32,
    from_page: u16,
    to_page: u16,
    min_page: u16,
    max_page: u16,
    copies: u16,
    instance: usize,
    cust_data: isize,
    print_hook: usize,
    setup_hook: usize,
    print_template_name: usize,
    setup_template_name: usize,
    print_template: usize,
    setup_template: usize,
}

/// File > Page Setup: comdlg32's dialog, margins of 20 mm. With no
/// printer (OpOS has none yet) it says so and nothing is set.
pub fn page_setup(owner: usize) {
    const PSD_MARGINS: u32 = 0x2;
    const PSD_INHUNDREDTHSOFMILLIMETERS: u32 = 0x8;
    let mut p = PageSetup {
        size: size_of::<PageSetup>() as u32,
        owner,
        dev_mode: 0,
        dev_names: 0,
        flags: PSD_MARGINS | PSD_INHUNDREDTHSOFMILLIMETERS,
        paper: [0; 2],
        min_margin: [0; 4],
        margin: [2000; 4],
        instance: 0,
        cust_data: 0,
        setup_hook: 0,
        paint_hook: 0,
        template_name: 0,
        template: 0,
    };
    // SAFETY: a PAGESETUPDLGW.
    unsafe { PageSetupDlgW(&mut p) };
}

/// File > Print: comdlg32's dialog. With no printer it says so, and
/// nothing is printed.
pub fn print(owner: usize) {
    const PD_NOSELECTION: u32 = 0x4;
    const PD_NOPAGENUMS: u32 = 0x8;
    let mut p = PrintDlg {
        size: size_of::<PrintDlg>() as u32,
        owner,
        dev_mode: 0,
        dev_names: 0,
        dc: 0,
        flags: PD_NOSELECTION | PD_NOPAGENUMS,
        from_page: 0,
        to_page: 0,
        min_page: 0,
        max_page: 0,
        copies: 1,
        instance: 0,
        cust_data: 0,
        print_hook: 0,
        setup_hook: 0,
        print_template_name: 0,
        setup_template_name: 0,
        print_template: 0,
        setup_template: 0,
    };
    // SAFETY: a PRINTDLGW. (Printing would follow, to the printer
    // chosen; OpOS has none.)
    unsafe { PrintDlgW(&mut p) };
}

/// ACCEL.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Accel {
    pub virt: u8,
    pub key: u16,
    pub cmd: u16,
}

// OPENFILENAMEW, GetOpenFileNameW, GetSaveFileNameW and the OFN_ flags:
// winapp's, which the Image Viewer uses too.
pub use opos_winapp::comdlg::{GetOpenFileNameW, GetSaveFileNameW, OFN_ENABLEHOOK, OFN_ENABLETEMPLATEHANDLE, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, Ofn};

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
