//! Handles: the address of a block that starts with a mark of its kind.
//! The mark goes when the handle is closed, so using a closed handle or
//! one of another kind is an error, as on Windows. (A made-up address is
//! followed, as there too, but for ones that can be no block's.)

use crate::secret::wipe;
use alloc::boxed::Box;
use core::mem::MaybeUninit;

/// What can be behind a handle.
pub trait Object {
    /// Says of which kind a block is.
    const MARK: u32;
}

#[repr(C)]
struct Block<T> {
    mark: u32,
    object: T,
}

/// A handle for `object`.
pub fn open<T: Object>(object: T) -> usize {
    Box::into_raw(Box::new(Block { mark: T::MARK, object })) as usize
}

fn block<T: Object>(handle: usize) -> Option<*mut Block<T>> {
    /// Nothing is ever mapped below, and no block is above user space.
    const ADDRESSES: core::ops::Range<usize> = 0x1_0000..0x7FFF_FFFF_0000;
    let block = handle as *mut Block<T>;
    if !ADDRESSES.contains(&handle) || !block.is_aligned() {
        return None;
    }
    // SAFETY: a block of `open`, or memory of the program (see the module
    // comment).
    (unsafe { (&raw const (*block).mark).read() } == T::MARK).then_some(block)
}

/// The object of an open handle. Windows lets a program use one handle in
/// one thread at a time only, which makes the reference the only one.
pub fn get<'a, T: Object>(handle: usize) -> Option<&'a mut T> {
    // SAFETY: an open block, which lives until `close`.
    block(handle).map(|b| unsafe { &mut (*b).object })
}

/// Closes a handle; false if it is none of this kind. Its memory is wiped, for
/// what the object kept in itself may be a key.
pub fn close<T: Object>(handle: usize) -> bool {
    let Some(block) = block::<T>(handle) else { return false };
    // SAFETY: an open block, which came from `open`. Nothing uses the object
    // between its end and that of its memory.
    unsafe {
        (&raw mut (*block).mark).write_volatile(0);
        (&raw mut (*block).object).drop_in_place();
        wipe(block, 1);
        drop(Box::from_raw(block.cast::<MaybeUninit<Block<T>>>()));
    }
    true
}
