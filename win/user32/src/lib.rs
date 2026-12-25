//! OpOS's user32.dll: window classes, windows and messages over the
//! kernel's window manager (reached through win32u.dll), and the string
//! tables of programs and DLLs ([`LoadStringW`], [`LoadStringA`]).
//!
//! * [`class`]: RegisterClass(Ex), GetClassInfo(Ex), the class longs.
//! * [`window`]: CreateWindowEx, DestroyWindow, the window longs,
//!   relationships, text, properties, rectangles, DefWindowProc.
//! * [`message`]: SendMessage and its kin, PostMessage, GetMessage,
//!   PeekMessage, DispatchMessage, timers, MsgWaitForMultipleObjects.
//! * [`procs`]: calling window procedures, ANSI and Unicode.
//! * [`paint`]: window DCs, update regions, BeginPaint/EndPaint, system
//!   colours, FillRect and the rectangle helpers; [`ncpaint`]: frames;
//!   [`print`]: WM_PRINT and PrintWindow.
//! * [`focus`]: activation and keyboard focus.
//! * [`rawinput`]: raw input; [`rawhid`]: the controllers in it.
//! * [`cursor`]: the cursor; [`icon`], [`iconfile`]: icons and pictures.
//! * [`attributes`]: layered windows, regions, GetWindowInfo; [`defer`]:
//!   DeferWindowPos; [`hooks`]: SetWindowsHookEx; [`notify`]: devices that
//!   come and go; [`pointer`]: touch; [`station`]: the desktop.
//! * [`edge`]: DrawEdge and DrawState.
//! * [`text`]: DrawText and DrawTextEx; [`chars`]: CharUpper and its kin.
//! * [`controls`]: the standard controls (BUTTON, STATIC, EDIT, LISTBOX,
//!   COMBOBOX, SCROLLBAR).
//! * [`display`]: the screen's modes; [`monitor`]: the monitor;
//!   [`dispconfig`]: the display configuration; [`dpi`]: DPI awareness.
//! * [`params`]: SystemParametersInfo.
//! * [`dialog`]: dialog boxes, the dialog manager; [`msgbox`]: MessageBox.
//! * [`menu`]: menus, the menu bar, popup menus, accelerators;
//!   [`clipboard`]: the clipboard.
//! * [`wsprintf`]: `wsprintfA`/`W` and `wvsprintfA`/`W` (the variadic
//!   two are assembly trampolines below, exported by name in build.rs).
//!
//! A string table is kept in blocks of 16 strings: string `id` is number
//! `id % 16` of RT_STRING resource `id / 16 + 1` (of the low 16 bits of
//! `id`). Each string is a count of UTF-16 units and the units, with no
//! terminator; an empty string and a missing one are the same.

#![no_std]

extern crate alloc;

pub mod attributes;
pub mod caret;
pub mod chars;
pub mod class;
pub mod clipboard;
pub mod controls;
pub mod cursor;
pub mod defer;
pub mod dialog;
pub mod dispconfig;
pub mod display;
pub mod dpi;
pub mod edge;
pub mod focus;
pub mod hooks;
pub mod icon;
pub mod iconfile;
pub mod input;
pub mod keyboard;
pub mod menu;
pub mod message;
pub mod minmax;
pub mod monitor;
pub mod movesize;
pub mod msgbox;
pub mod ncpaint;
pub mod notify;
pub mod paint;
pub mod params;
pub mod pointer;
pub mod print;
pub mod procs;
pub mod rawhid;
pub mod rawinput;
pub mod shell;
pub mod station;
pub mod sys;
pub mod text;
pub mod window;
pub mod wsprintf;

use opos_dllmem as _;
use opos_dllrt as _;
use opos_rtl::pe::res::block_string;

const RT_STRING: usize = 6;
const ERROR_INVALID_PARAMETER: u32 = 87;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB pointer and the
    // process heap are fields there.
    unsafe {
        core::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(opos_winabi::teb::PEB) as *const *const u8).read();
        (peb.add(opos_winabi::peb::PROCESS_HEAP) as *const usize).read()
    }
}

/// The heap that user32's own Rust code allocates from (the process heap;
/// the shared Windows code it uses may allocate).
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is requested by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

opos_dllmem::no_unwinding!();

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FindResourceExW(module: usize, ty: usize, name: usize, lang: u16) -> usize;
    fn LoadResource(module: usize, entry: usize) -> usize;
    fn SizeofResource(module: usize, entry: usize) -> u32;
}

use sys::SetLastError;

static MODULE: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

/// user32's own module handle.
pub fn module() -> usize {
    MODULE.load(core::sync::atomic::Ordering::Relaxed)
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: usize, reason: u32, _reserved: usize) -> i32 {
    match reason {
        1 => {
            MODULE.store(module, core::sync::atomic::Ordering::Relaxed);
            message::process_attach();
            controls::register();
            menu::track::register();
            dialog::register();
        }
        3 => {
            hooks::thread_detach();
            message::thread_detach();
        }
        _ => {}
    }
    1
}

/// The bytes of a resource by number (in the language FindResource
/// chooses), in the module: None, with the last error, if it is not there.
pub fn resource(module: usize, kind: usize, id: usize) -> Option<&'static [u8]> {
    // SAFETY: plain calls; type and name are numbers.
    let entry = unsafe { FindResourceExW(module, kind, id, 0) };
    if entry == 0 {
        return None;
    }
    // SAFETY: as above, with the entry FindResource gave.
    let (data, size) = unsafe { (LoadResource(module, entry), SizeofResource(module, entry)) };
    // SAFETY: the resource's data, in the module, `size` bytes.
    (data != 0).then(|| unsafe { core::slice::from_raw_parts(data as *const u8, size as usize) })
}

/// String `id` of `module`'s string table (in the language FindResource
/// chooses): None if its block is missing (the last error says why), else
/// the units, in the module.
fn string(module: usize, id: u32) -> Option<&'static [u16]> {
    let id = id as u16;
    let block = resource(module, RT_STRING, usize::from(id >> 4) + 1)?;
    let (at, len) = block_string(block, usize::from(id & 15)).unwrap_or((block.len() & !1, 0));
    // SAFETY: `len` units inside the block (resource data is 2-aligned).
    Some(unsafe { core::slice::from_raw_parts(block.as_ptr().add(at).cast(), len) })
}

/// LoadStringW(module, id, buffer, size): copies string `id` into
/// `buffer` (at most `size - 1` units and a NUL) and returns its length.
/// With `size` 0, `buffer` receives a pointer to the string itself, which
/// is read-only and not terminated, and the string's length is returned.
/// A missing string gives 0 (and an empty buffer); a missing block also
/// sets the last error (ERROR_RESOURCE_NAME_NOT_FOUND and friends).
///
/// # Safety
/// `buffer` has room for `size` units (a pointer when `size` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringW(module: usize, id: u32, buffer: *mut u16, size: i32) -> i32 {
    if buffer.is_null() {
        // SAFETY: a plain call.
        unsafe { SetLastError(ERROR_INVALID_PARAMETER) };
        return 0;
    }
    let Some(s) = string(module, id) else {
        if size > 0 {
            // SAFETY: the caller's buffer.
            unsafe { buffer.write(0) };
        }
        return 0;
    };
    if size <= 0 {
        if size == 0 {
            // SAFETY: the caller's buffer holds a pointer.
            unsafe { (buffer as *mut *const u16).write_unaligned(s.as_ptr()) };
            return s.len() as i32;
        }
        return 0;
    }
    let n = s.len().min(size as usize - 1);
    // SAFETY: `size` units in the caller's buffer.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), buffer, n);
        buffer.add(n).write(0);
    }
    n as i32
}

/// LoadStringA(module, id, buffer, size): the string in the ANSI code
/// page, at most `size - 1` bytes and a NUL; its length in bytes. With
/// `size` 0 Windows returns -1 for a string that is not empty and leaves
/// the buffer alone; so does OpOS.
///
/// # Safety
/// `buffer` has room for `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadStringA(module: usize, id: u32, buffer: *mut u8, size: i32) -> i32 {
    if buffer.is_null() {
        return 0;
    }
    let s = string(module, id).unwrap_or(&[]);
    if s.is_empty() || size <= 0 {
        if size > 0 {
            // SAFETY: the caller's buffer.
            unsafe { buffer.write(0) };
        }
        return if s.is_empty() || size < 0 { 0 } else { -1 };
    }
    let room = size as usize - 1;
    let mut n = 0usize;
    let _ = opos_rtl::nls::encode(opos_rtl::nls::ANSI, s, 0, None, |b| {
        if n < room {
            // SAFETY: inside the caller's buffer.
            unsafe { buffer.add(n).write(b) };
            n += 1;
        }
    });
    // SAFETY: `n` < `size`.
    unsafe { buffer.add(n).write(0) };
    n as i32
}

// `wsprintfA(buffer, format, ...)` and `wsprintfW`: the variadic register
// arguments go to their home slots, which makes all the variadic arguments
// consecutive on the stack, and `wvsprintf` gets a pointer to the first
// (as msvcrt's printf does; see win/msvcrt/src/lib.rs).
macro_rules! wsprintf_entry {
    ($name:literal, $target:path) => {
        core::arch::global_asm!(
            ".text",
            concat!(".globl ", $name),
            concat!(".def ", $name, "; .scl 2; .type 32; .endef"),
            concat!(".seh_proc ", $name),
            concat!($name, ":"),
            "mov [rsp + 24], r8",
            "mov [rsp + 32], r9",
            "sub rsp, 40",
            ".seh_stackalloc 40",
            ".seh_endprologue",
            "lea r8, [rsp + 64]",
            "call {target}",
            "add rsp, 40",
            "ret",
            ".seh_endproc",
            target = sym $target,
        );
    };
}

wsprintf_entry!("wsprintfA", wsprintf::wvsprintfA);
wsprintf_entry!("wsprintfW", wsprintf::wvsprintfW);
