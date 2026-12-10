//! OpOS's gdi32.dll: device contexts, GDI objects and drawing, in the
//! program's own process (the rasterization rules are `opos_gdi`'s, measured
//! on Windows).
//!
//! * [`obj`]: pens, brushes, regions, palettes, fonts; GetObject,
//!   GetObjectType, DeleteObject, GetStockObject.
//! * [`dc`]: memory DCs, the screen DC, window DCs (made by user32 on a
//!   window's surface), attributes, coordinates, clipping, SaveDC.
//! * [`draw`]: lines, rectangles, polygons, ellipses, regions filled and
//!   framed, pixels.
//! * [`blit`]: bitmaps and DIB sections, BitBlt and friends, DIB
//!   conversion.
//! * [`font`]: the faces (OpOS's own fonts, built in, and added ones),
//!   font mapping, realized fonts and their metrics, the glyph cache.
//! * [`text`]: TextOut and ExtTextOut, text extents and widths, font
//!   queries, AddFontResource.
//!
//! All objects live in one handle table behind one lock ([`state`]).
//! Drawing into a window surface records the changed rectangles; they go
//! to the kernel (and on to the compositor) in batches, when the DC is
//! released, at GdiFlush, and when the thread looks at its messages.

#![no_std]

extern crate alloc;

pub mod blit;
pub mod dc;
pub mod draw;
pub mod enumfont;
pub mod font;
pub mod obj;
pub mod state;
pub mod sys;
pub mod text;

use opos_dllmem as _;
use opos_dllrt as _;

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

/// gdi32's own allocations come from the process heap.
struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is requested by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { sys::RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn alloc_zeroed(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls (HEAP_ZERO_MEMORY).
        unsafe { sys::RtlAllocateHeap(process_heap(), 8, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { sys::RtlFreeHeap(process_heap(), 0, p) };
    }
}

#[global_allocator]
static ALLOC: ProcessHeap = ProcessHeap;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, reason: u32, _reserved: usize) -> i32 {
    if reason == 1 {
        state::init();
    }
    1
}

/// GdiFlush: reports the damage of every window DC to the kernel.
#[unsafe(no_mangle)]
pub extern "system" fn GdiFlush() -> i32 {
    dc::flush_all();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiSetBatchLimit(_limit: u32) -> u32 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn GdiGetBatchLimit() -> u32 {
    1
}

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// gdi32 is built with panic=abort, so nothing ever unwinds and this is
/// never called.
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}
