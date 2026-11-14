//! Heaps: `RtlCreateHeap`, `RtlAllocateHeap` and friends, on the
//! allocator of `opos_rtl::heap`, plus the global allocator ntdll's own
//! Rust code uses (the process heap).
//!
//! A heap handle points at a descriptor in pages of its own: the lock, the
//! creation flags and the allocator state. Heaps are serialised by their
//! lock unless created with HEAP_NO_SERIALIZE (then a call may still ask
//! for it per operation, as on Windows, by leaving the flag out).

use crate::nt::{NtAllocateVirtualMemory, NtFreeVirtualMemory, NtTerminateProcess};
use crate::sync::Lock;
use crate::teb;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr;
use opos_rtl::heap::{Heap, HeapError, Pages};

pub const HEAP_NO_SERIALIZE: u32 = 0x0001;
pub const HEAP_GROWABLE: u32 = 0x0002;
pub const HEAP_GENERATE_EXCEPTIONS: u32 = 0x0004;
pub const HEAP_ZERO_MEMORY: u32 = 0x0008;
pub const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x0010;

/// STATUS_HEAP_CORRUPTION: what Windows ends a process with when it frees
/// memory that is not a live block.
const STATUS_HEAP_CORRUPTION: i32 = 0xC000_0374u32 as i32;
const STATUS_NO_MEMORY: i32 = 0xC000_0017u32 as i32;
const CURRENT_PROCESS: usize = usize::MAX;
const MEM_COMMIT: usize = 0x1000;
const MEM_RESERVE: usize = 0x2000;
const MEM_RELEASE: usize = 0x8000;
const PAGE_READWRITE: usize = 0x04;
const PAGE_EXECUTE_READWRITE: usize = 0x40;

/// Address space from the kernel.
pub struct NtPages {
    protect: usize,
}

impl Pages for NtPages {
    fn reserve(&mut self, size: usize) -> Option<*mut u8> {
        let mut base = 0usize;
        let mut len = size;
        // SAFETY: plain reservation in our own process.
        let s = unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, 0, &raw mut len as usize, MEM_RESERVE, self.protect) };
        (s >= 0).then_some(base as *mut u8)
    }

    fn commit(&mut self, addr: *mut u8, size: usize) -> bool {
        let mut base = addr as usize;
        let mut len = size;
        // SAFETY: inside one of our reservations.
        unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, 0, &raw mut len as usize, MEM_COMMIT, self.protect) >= 0 }
    }

    fn release(&mut self, addr: *mut u8, _size: usize) {
        let mut base = addr as usize;
        let mut len = 0usize;
        // SAFETY: a whole reservation of ours.
        unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, &raw mut len as usize, MEM_RELEASE) };
    }
}

/// What a heap handle points at.
#[repr(C)]
pub struct HeapDesc {
    /// Windows programs sometimes read `Flags` at this offset of a heap
    /// handle (0x70 on x64) to look for debug heaps; kept zero-ish there.
    _windows: [u8; 0x70],
    flags: u32,
    force_flags: u32,
    lock: Lock,
    heap: Heap<NtPages>,
}

/// Bytes reserved for a descriptor.
const DESC: usize = 0x1000;

/// Creates a heap: `max` != 0 makes it fixed-size.
pub fn create(flags: u32, max: usize) -> *mut HeapDesc {
    let mut base = 0usize;
    let mut len = DESC;
    // SAFETY: plain allocation in our own process.
    if unsafe { NtAllocateVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, 0, &raw mut len as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } < 0 {
        return ptr::null_mut();
    }
    let protect = if flags & 0x0004_0000 != 0 { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
    // The cookie tags this heap's blocks so frees into the wrong heap are
    // caught; the descriptor address is unique enough.
    let cookie = (base >> 12) as u64 ^ 0xA5;
    let d = base as *mut HeapDesc;
    // SAFETY: freshly committed, large enough for the descriptor.
    unsafe {
        d.write(HeapDesc {
            _windows: [0; 0x70],
            flags: flags | HEAP_GROWABLE * u32::from(max == 0),
            force_flags: flags & HEAP_NO_SERIALIZE,
            lock: Lock::new(),
            heap: Heap::new(NtPages { protect }, cookie, max),
        });
    }
    d
}

/// Looks up a heap handle.
fn desc(h: usize) -> Option<&'static mut HeapDesc> {
    // SAFETY: heap handles are descriptor addresses we handed out. A bad
    // handle is the caller's bug, as on Windows.
    (h != 0).then(|| unsafe { &mut *(h as *mut HeapDesc) })
}

fn serialized<R>(d: &mut HeapDesc, flags: u32, f: impl FnOnce(&mut Heap<NtPages>) -> R) -> R {
    if (flags | d.force_flags) & HEAP_NO_SERIALIZE != 0 {
        f(&mut d.heap)
    } else {
        d.lock.enter();
        let r = f(&mut d.heap);
        d.lock.leave();
        r
    }
}

fn corrupt(what: &str, p: usize) -> ! {
    opos_dllrt::log(format_args!("heap: {what} of {p:#x}, which is not a live block: ending the process"));
    loop {
        // SAFETY: terminating ourselves.
        unsafe { NtTerminateProcess(CURRENT_PROCESS, STATUS_HEAP_CORRUPTION as usize) };
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlCreateHeap(flags: u32, base: usize, reserve: usize, _commit: usize, _lock: usize, _params: usize) -> usize {
    if base != 0 {
        // Heaps in caller-supplied memory are not supported.
        return 0;
    }
    let max = if flags & HEAP_GROWABLE != 0 { 0 } else { reserve };
    create(flags, max) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlDestroyHeap(h: usize) -> usize {
    let Some(d) = desc(h) else { return h };
    if h == teb::process_heap() {
        return h; // the process heap cannot be destroyed
    }
    // SAFETY: the caller gives up the heap; nothing uses it afterwards.
    let heap = unsafe { ptr::read(&d.heap) };
    heap.destroy();
    let mut base = h;
    let mut len = 0usize;
    // SAFETY: the descriptor's own pages.
    unsafe { NtFreeVirtualMemory(CURRENT_PROCESS, &raw mut base as usize, &raw mut len as usize, MEM_RELEASE) };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlAllocateHeap(h: usize, flags: u32, size: usize) -> *mut u8 {
    let Some(d) = desc(h) else { return ptr::null_mut() };
    let flags = flags | d.flags;
    // SAFETY: serialised access to the heap.
    match serialized(d, flags, |heap| unsafe { heap.alloc(size, flags & HEAP_ZERO_MEMORY != 0) }) {
        Ok(p) => p,
        Err(_) => {
            if flags & HEAP_GENERATE_EXCEPTIONS != 0 {
                crate::except::raise_status(STATUS_NO_MEMORY);
            }
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlFreeHeap(h: usize, flags: u32, p: *mut u8) -> u8 {
    if p.is_null() {
        return 1;
    }
    let Some(d) = desc(h) else { return 0 };
    let flags = flags | d.flags;
    // SAFETY: serialised access to the heap.
    match serialized(d, flags, |heap| unsafe { heap.free(p) }) {
        Ok(()) => 1,
        Err(_) => corrupt("free", p as usize),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlReAllocateHeap(h: usize, flags: u32, p: *mut u8, size: usize) -> *mut u8 {
    let Some(d) = desc(h) else { return ptr::null_mut() };
    if p.is_null() {
        return ptr::null_mut();
    }
    let flags = flags | d.flags;
    // SAFETY: serialised access to the heap.
    let r = serialized(d, flags, |heap| unsafe { heap.realloc(p, size, flags & HEAP_ZERO_MEMORY != 0, flags & HEAP_REALLOC_IN_PLACE_ONLY != 0) });
    match r {
        Ok(q) => q,
        Err(HeapError::Corrupt) => corrupt("reallocation", p as usize),
        Err(_) => {
            if flags & HEAP_GENERATE_EXCEPTIONS != 0 {
                crate::except::raise_status(STATUS_NO_MEMORY);
            }
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlSizeHeap(h: usize, flags: u32, p: *mut u8) -> usize {
    let Some(d) = desc(h) else { return usize::MAX };
    let flags = flags | d.flags;
    // SAFETY: serialised access to the heap.
    serialized(d, flags, |heap| unsafe { heap.size(p) }).unwrap_or(usize::MAX)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlValidateHeap(h: usize, flags: u32, p: *mut u8) -> u8 {
    let Some(d) = desc(h) else { return 0 };
    let flags = flags | d.flags;
    // SAFETY: serialised access to the heap.
    let ok = serialized(d, flags, |heap| unsafe { if p.is_null() { heap.validate() } else { heap.size(p).is_ok() } });
    u8::from(ok)
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlLockHeap(h: usize) -> u8 {
    let Some(d) = desc(h) else { return 0 };
    d.lock.enter();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlUnlockHeap(h: usize) -> u8 {
    let Some(d) = desc(h) else { return 0 };
    d.lock.leave();
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn RtlGetProcessHeaps(count: u32, heaps: *mut usize) -> u32 {
    if count >= 1 && !heaps.is_null() {
        // SAFETY: the caller's array of `count` handles.
        unsafe { heaps.write(teb::process_heap()) };
    }
    1
}

/// Creates the process heap (sizes from the exe's headers, in the PEB).
pub fn init_process_heap() -> bool {
    let h = create(HEAP_GROWABLE, 0);
    if h.is_null() {
        return false;
    }
    // SAFETY: the PEB field.
    unsafe { teb::set(teb::peb(), opos_winabi::peb::PROCESS_HEAP, h as usize) };
    true
}

/// The global allocator of ntdll's Rust code: the process heap.
pub struct ProcessHeap;

/// Header kept in front of over-aligned allocations: the real block.
const ALIGN: usize = 16;

// SAFETY: blocks come from the process heap, which is thread-safe.
unsafe impl GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if l.align() <= ALIGN {
            return RtlAllocateHeap(teb::process_heap(), 0, l.size());
        }
        let raw = RtlAllocateHeap(teb::process_heap(), 0, l.size() + l.align());
        if raw.is_null() {
            return raw;
        }
        let p = (raw as usize + l.align()) & !(l.align() - 1);
        // SAFETY: at least 16 bytes lie between `raw` and `p`.
        unsafe { ((p - 8) as *mut usize).write(raw as usize) };
        p as *mut u8
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let raw = if l.align() <= ALIGN {
            p
        } else {
            // SAFETY: written by `alloc`.
            unsafe { ((p as usize - 8) as *const usize).read() as *mut u8 }
        };
        RtlFreeHeap(teb::process_heap(), 0, raw);
    }

    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if l.align() <= ALIGN {
            return RtlAllocateHeap(teb::process_heap(), HEAP_ZERO_MEMORY, l.size());
        }
        // SAFETY: forwarded.
        let p = unsafe { self.alloc(l) };
        if !p.is_null() {
            // SAFETY: a fresh block of `size` bytes.
            unsafe { ptr::write_bytes(p, 0, l.size()) };
        }
        p
    }
}
