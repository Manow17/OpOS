//! What gdi32 calls: ntdll (heap, locks), kernel32 (memory, last error,
//! files, code pages) and win32u (the desktop's size, surface damage).

#[repr(C)]
pub struct CriticalSection(pub [usize; 5]);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
    pub fn RtlInitializeCriticalSection(cs: *mut CriticalSection) -> i32;
    pub fn RtlEnterCriticalSection(cs: *mut CriticalSection) -> i32;
    pub fn RtlLeaveCriticalSection(cs: *mut CriticalSection) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetLastError(e: u32);
    fn VirtualAlloc(addr: usize, size: usize, kind: u32, protect: u32) -> usize;
    fn VirtualFree(addr: usize, size: usize, kind: u32) -> i32;
    fn MapViewOfFile(h: usize, access: u32, high: u32, low: u32, size: usize) -> usize;
    fn UnmapViewOfFile(base: usize) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, sa: usize, disp: u32, flags: u32, template: usize) -> usize;
    fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, ov: usize) -> i32;
    fn CloseHandle(h: usize) -> i32;
    fn MultiByteToWideChar(cp: u32, flags: u32, src: *const u8, len: i32, dst: *mut u16, size: i32) -> i32;
    fn GetLocaleInfoW(locale: u32, kind: u32, buf: *mut u16, size: i32) -> i32;
    fn GlobalLock(h: usize) -> usize;
    fn GlobalUnlock(h: usize) -> i32;
    fn WideCharToMultiByte(cp: u32, flags: u32, src: *const u16, len: i32, dst: *mut u8, size: i32, def: *const u8, used: *mut i32) -> i32;
}

#[link(name = "win32u", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtUserQueryWindow(hwnd: usize, out: usize, len: usize) -> i32;
    fn NtUserSurfaceDamage(hwnd: usize, rects: usize, count: usize) -> i32;
}

pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_CAN_NOT_COMPLETE: u32 = 1003;

pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

/// Zeroed, page-aligned memory (DIB sections).
pub fn alloc_pages(size: usize) -> Option<usize> {
    // SAFETY: a plain call; MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE.
    let p = unsafe { VirtualAlloc(0, size.max(1), 0x3000, 4) };
    (p != 0).then_some(p)
}

pub fn free_pages(base: usize) {
    // SAFETY: memory from alloc_pages; MEM_RELEASE.
    unsafe { VirtualFree(base, 0, 0x8000) };
}

/// Maps `size` bytes of file mapping `h` from `offset`, read-write.
pub fn map_view(h: usize, offset: u32, size: usize) -> Option<usize> {
    // SAFETY: a plain call; FILE_MAP_WRITE | FILE_MAP_READ.
    let p = unsafe { MapViewOfFile(h, 6, 0, offset, size) };
    (p != 0).then_some(p)
}

pub fn unmap_view(base: usize) {
    // SAFETY: a view from map_view.
    unsafe { UnmapViewOfFile(base) };
}

/// The desktop window's size (the screen).
pub fn screen_size() -> (i32, i32) {
    let mut info = opos_winabi::user::WindowInfo::default();
    // SAFETY: a valid out structure of the size given.
    let s = unsafe { NtUserQueryWindow(0x0001_0001, &mut info as *mut _ as usize, size_of_val(&info)) };
    if s < 0 { (1024, 768) } else { (info.window[2] - info.window[0], info.window[3] - info.window[1]) }
}

/// Tells the kernel which rectangles of a window's surface changed.
pub fn damage(hwnd: usize, rects: &[[i32; 4]]) {
    // SAFETY: `rects` holds `len` rectangles of four i32s.
    unsafe { NtUserSurfaceDamage(hwnd, rects.as_ptr() as usize, rects.len()) };
}

/// A whole file's bytes (None, with the last error set, if it cannot be
/// read). `name` is NUL-terminated.
pub fn read_file(name: &[u16]) -> Option<alloc::vec::Vec<u8>> {
    // SAFETY: plain calls; GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING.
    unsafe {
        let h = CreateFileW(name.as_ptr(), 0x8000_0000, 1, 0, 3, 0, 0);
        if h == usize::MAX {
            return None;
        }
        let mut size = 0i64;
        let mut out = None;
        if GetFileSizeEx(h, &mut size) != 0 && (0..=64 << 20).contains(&size) {
            let mut v = alloc::vec![0u8; size as usize];
            let mut got = 0u32;
            if ReadFile(h, v.as_mut_ptr(), size as u32, &mut got, 0) != 0 && got as i64 == size {
                out = Some(v);
            }
        }
        CloseHandle(h);
        out
    }
}

/// The ANSI code page of a locale (0 for none of its own).
pub fn locale_code_page(locale: u32) -> Option<u32> {
    let mut page = 0u32;
    // SAFETY: LOCALE_IDEFAULTANSICODEPAGE as a number fills a u32, two
    // characters large.
    let n = unsafe { GetLocaleInfoW(locale, 0x2000_1004, &raw mut page as *mut u16, 2) };
    (n != 0).then_some(page)
}

/// Runs `f` with the address of a movable memory block.
pub fn with_global<R>(h: usize, f: impl FnOnce(usize) -> R) -> Option<R> {
    // SAFETY: a plain call; not a block gives 0.
    let p = unsafe { GlobalLock(h) };
    if p == 0 {
        return None;
    }
    let r = f(p);
    // SAFETY: locked above.
    unsafe { GlobalUnlock(h) };
    Some(r)
}

/// ANSI code page bytes to UTF-16 (one character per byte in the
/// single-byte code pages OpOS uses).
pub fn to_wide(b: &[u8]) -> alloc::vec::Vec<u16> {
    if b.is_empty() {
        return alloc::vec::Vec::new();
    }
    let mut v = alloc::vec![0u16; b.len()];
    // SAFETY: buffers of the lengths given.
    let n = unsafe { MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, v.as_mut_ptr(), v.len() as i32) };
    v.truncate(n.max(0) as usize);
    v
}

/// UTF-16 to the ANSI code page.
pub fn to_ansi(w: &[u16]) -> alloc::vec::Vec<u8> {
    if w.is_empty() {
        return alloc::vec::Vec::new();
    }
    let mut v = alloc::vec![0u8; w.len() * 2];
    // SAFETY: buffers of the lengths given.
    let n = unsafe { WideCharToMultiByte(0, 0, w.as_ptr(), w.len() as i32, v.as_mut_ptr(), v.len() as i32, core::ptr::null(), core::ptr::null_mut()) };
    v.truncate(n.max(0) as usize);
    v
}
