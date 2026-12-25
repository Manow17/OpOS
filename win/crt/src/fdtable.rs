//! The table of file descriptors, laid out as msvcrt.dll's: MinGW's older
//! runtimes read and change it through `__pioinfo` and `__badioinfo`.
//!
//! Measured on Windows 11: 64 pointers to blocks of 32 entries of 56 bytes,
//! a block made with malloc when its first descriptor is needed (programs
//! take the size of an entry from `_msize` of the first block). An entry is
//! the handle (-1 for a closed one), the flags, the bytes read ahead ("\n"
//! for none), a word whose bit 2 says that the lock is made, and the lock.
//! `__badioinfo` is a closed entry in text mode, for descriptor -1.
//!
//! The entries' locks are made for programs that take them; the runtime
//! itself has one lock for the whole table.

use crate::lowio::{FOPEN, FTEXT};
use crate::state::EMFILE;
use crate::sys::{self, CriticalSection, Lock};
use core::ptr::null_mut;

const BLOCK: usize = 32;
const BLOCKS: usize = 64;
pub const MAX_FDS: usize = BLOCK * BLOCKS;

/// No byte is read ahead: a "\n" never is.
const NONE_AHEAD: u8 = b'\n';
const LOCK_MADE: u32 = 4;

#[repr(C)]
pub struct Entry {
    pub handle: usize,
    pub flags: u8,
    ahead: [u8; 3],
    state: u32,
    lock: CriticalSection,
}

const _: () = assert!(size_of::<Entry>() == 56);

impl Entry {
    const CLOSED: Entry = Entry { handle: sys::INVALID_HANDLE_VALUE, flags: 0, ahead: [NONE_AHEAD; 3], state: 0, lock: CriticalSection::new() };

    /// Keeps a byte read after a CR from a pipe or device, which cannot
    /// seek back: the next read starts with it.
    pub fn keep_ahead(&mut self, byte: Option<u8>) {
        self.ahead[0] = byte.unwrap_or(NONE_AHEAD);
    }
}

#[unsafe(no_mangle)]
pub static mut __pioinfo: [*mut Entry; BLOCKS] = [null_mut(); BLOCKS];
#[unsafe(no_mangle)]
pub static mut __badioinfo: Entry = Entry { flags: FTEXT, ahead: [NONE_AHEAD, 0, 0], ..Entry::CLOSED };

static LOCK: Lock = Lock::new();

/// The first block's entries say "none" in all three bytes read ahead, the
/// later ones' only in the first.
fn new_block(first: bool) -> *mut Entry {
    let ahead = if first { [NONE_AHEAD; 3] } else { [NONE_AHEAD, 0, 0] };
    let block = crate::heap::alloc(BLOCK * size_of::<Entry>(), false).cast::<Entry>();
    if !block.is_null() {
        for i in 0..BLOCK {
            // SAFETY: inside the new block.
            unsafe { block.add(i).write(Entry { ahead, ..Entry::CLOSED }) };
        }
    }
    block
}

/// Descriptor `i`'s entry (null for none), its block made if `make`. For
/// holders of LOCK.
fn entry(i: usize, make: bool) -> *mut Entry {
    if i >= MAX_FDS {
        return null_mut();
    }
    // SAFETY: an element of the array, which only holders of LOCK change,
    // and one of its block.
    unsafe {
        let block = &raw mut __pioinfo[i / BLOCK];
        if (*block).is_null() && make {
            *block = new_block(i < BLOCK);
        }
        if (*block).is_null() { null_mut() } else { (*block).add(i % BLOCK) }
    }
}

fn with<R>(fd: i32, make: bool, f: impl FnOnce(&mut Entry) -> R) -> Option<R> {
    let i = usize::try_from(fd).ok()?;
    // SAFETY: serialised by LOCK.
    LOCK.with(|| unsafe { entry(i, make).as_mut() }.map(f))
}

/// What an open descriptor is.
pub struct Fd {
    pub handle: usize,
    pub flags: u8,
    /// See [`Entry::keep_ahead`].
    pub ahead: Option<u8>,
}

/// None for a descriptor that is not open.
pub fn get(fd: i32) -> Option<Fd> {
    with(fd, false, |e| Fd { handle: e.handle, flags: e.flags, ahead: Some(e.ahead[0]).filter(|&b| b != NONE_AHEAD) }).filter(|f| f.flags & FOPEN != 0)
}

/// Changes a descriptor's entry, if it has one.
pub fn update(fd: i32, f: impl FnOnce(&mut Entry)) {
    with(fd, false, f);
}

/// Opens descriptor `fd` with a handle and flags.
pub fn set(fd: i32, handle: usize, flags: u8) {
    with(fd, true, |e| {
        e.handle = handle;
        e.flags = flags | FOPEN;
        e.keep_ahead(None);
        if e.state & LOCK_MADE == 0 {
            // SAFETY: the entry's own, which never moves.
            unsafe { sys::InitializeCriticalSection(&mut e.lock) };
            e.state |= LOCK_MADE;
        }
    });
}

/// Takes the first free descriptor, open from now on.
pub fn reserve() -> Result<i32, i32> {
    let first = LOCK.with(|| {
        (0..MAX_FDS).find(|&i| {
            // SAFETY: serialised by LOCK.
            let free = unsafe { entry(i, true).as_mut() }.filter(|e| e.flags & FOPEN == 0);
            free.map(|e| e.flags = FOPEN).is_some()
        })
    });
    first.map(|i| i as i32).ok_or(EMFILE)
}
