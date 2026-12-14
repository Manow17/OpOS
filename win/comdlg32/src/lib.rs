//! OpOS's comdlg32.dll: the common dialogs.
//!
//! * [`file`]: `GetOpenFileName(A/W)` and `GetSaveFileName(A/W)`, OpOS's
//!   own file dialog (a folder's list, the "Look in" box of drives and
//!   folders, the file name, the type filter, OK and Cancel) built on
//!   user32's dialog manager and standard controls, with the results,
//!   flags, hooks and errors of Windows's; `GetFileTitle(A/W)`.
//! * [`find`]: `FindText(A/W)` and `ReplaceText(A/W)`, the modeless Find
//!   and Replace dialogs that send FINDMSGSTRING to their owner.
//! * [`font`]: `ChooseFont(A/W)`, the Font dialog of the installed faces.
//! * [`color`]: `ChooseColor(A/W)`, the basic colours, the custom ones
//!   and, opened fully, the spectrum and the HSL and RGB boxes.
//! * [`print`]: `PrintDlg(A/W)` and `PageSetupDlg(A/W)`, which answer as
//!   Windows answers when no printer is installed.
//! * `CommDlgExtendedError`: the error of the last call that failed (0
//!   after Cancel).
//!
//! Each file starts with what was measured on Windows 11.

#![no_std]

extern crate alloc;

mod color;
mod file;
mod find;
mod font;
mod print;
mod sys;
mod tpl;

use core::arch::asm;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::{peb as P, teb as T};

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
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// The heap comdlg32's own Rust code allocates from (the process heap).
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

/// comdlg32's own module handle (the instance its dialogs are made with).
static MODULE: AtomicUsize = AtomicUsize::new(0);

/// The error CommDlgExtendedError reports.
static ERROR: AtomicU32 = AtomicU32::new(0);

pub fn module() -> usize {
    MODULE.load(Ordering::Relaxed)
}

pub fn set_error(e: u32) {
    ERROR.store(e, Ordering::Relaxed);
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: usize, reason: u32, _reserved: usize) -> i32 {
    if reason == 1 {
        MODULE.store(module, Ordering::Relaxed);
    }
    1
}

/// The error of the last common dialog call (CDERR_*, FNERR_*, FRERR_*),
/// 0 when it succeeded or the user cancelled.
#[unsafe(no_mangle)]
pub extern "system" fn CommDlgExtendedError() -> u32 {
    ERROR.load(Ordering::Relaxed)
}

/// The personality routine the prebuilt `compiler_builtins` names in the
/// unwind data of its 128-bit division (it was built for unwinding).
/// comdlg32 is built with panic=abort, so this is never called (as in
/// gdi32).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
