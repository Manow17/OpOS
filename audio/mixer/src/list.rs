//! The streams of a pass, and how a new list of them reaches the mixing
//! thread.
//!
//! The second thread makes a [`List`] and publishes it in the
//! [`Mailbox`]; the mixing thread takes it at the start of a pass and leaves
//! the one it had, which the second thread frees (with the views of streams
//! that ended). Each side only swaps pointers: the mixing thread never
//! waits, allocates or frees.

use crate::voice::Voice;
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use opos_winabi::audio::{Level, MAX_CHANNELS};

pub struct Entry {
    pub voice: Arc<Voice>,
    pub id: u32,
    pub epoch: u32,
    pub running: bool,
    pub volume: [f32; MAX_CHANNELS],
    pub session: Level,
}

pub struct List {
    pub serial: u32,
    pub master: Level,
    /// The output to play on.
    pub output: u32,
    pub entries: Vec<Entry>,
    next: *mut List,
}

// SAFETY: `next` is only used by the mailbox, by whoever owns the list.
unsafe impl Send for List {}

impl List {
    pub fn new(serial: u32, master: Level, output: u32, entries: Vec<Entry>) -> Box<List> {
        Box::new(List { serial, master, output, entries, next: ptr::null_mut() })
    }

    pub fn running(&self) -> bool {
        self.entries.iter().any(|e| e.running)
    }
}

/// Two one-way slots between the second thread and the mixing thread, which
/// starts with a list of its own.
pub struct Mailbox {
    fresh: AtomicPtr<List>,
    /// A chain of the lists the mixing thread is done with.
    used: AtomicPtr<List>,
    /// Lists that exist (only the second thread counts).
    alive: AtomicUsize,
}

impl Mailbox {
    pub const fn new() -> Mailbox {
        Mailbox { fresh: AtomicPtr::new(ptr::null_mut()), used: AtomicPtr::new(ptr::null_mut()), alive: AtomicUsize::new(1) }
    }

    /// Second thread: the list the next pass is to use.
    pub fn publish(&self, list: Box<List>) {
        self.alive.fetch_add(1, Ordering::Relaxed);
        let untaken = self.fresh.swap(Box::into_raw(list), Ordering::AcqRel);
        if !untaken.is_null() {
            // SAFETY: from `publish`, and never taken.
            drop(unsafe { Box::from_raw(untaken) });
            self.alive.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Mixing thread: puts the newest list in `current`; whether there was
    /// one.
    pub fn take(&self, current: &mut Box<List>) -> bool {
        let fresh = self.fresh.swap(ptr::null_mut(), Ordering::AcqRel);
        if fresh.is_null() {
            return false;
        }
        // SAFETY: from `publish`; the swap made it ours alone.
        let old = Box::into_raw(core::mem::replace(current, unsafe { Box::from_raw(fresh) }));
        let mut head = self.used.load(Ordering::Relaxed);
        loop {
            // SAFETY: `old` is ours until the exchange below.
            unsafe { (*old).next = head };
            match self.used.compare_exchange_weak(head, old, Ordering::Release, Ordering::Relaxed) {
                Ok(_) => return true,
                Err(now) => head = now,
            }
        }
    }

    /// Second thread: frees the lists that are done with; whether only the
    /// newest is left (else ask again after the next pass).
    pub fn collect(&self) -> bool {
        let mut p = self.used.swap(ptr::null_mut(), Ordering::Acquire);
        while !p.is_null() {
            // SAFETY: the chain is ours after the swap.
            let list = unsafe { Box::from_raw(p) };
            p = list.next;
            self.alive.fetch_sub(1, Ordering::Relaxed);
        }
        self.alive.load(Ordering::Relaxed) <= 1
    }
}

impl Default for Mailbox {
    fn default() -> Mailbox {
        Mailbox::new()
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        self.collect();
        let p = *self.fresh.get_mut();
        if !p.is_null() {
            // SAFETY: published and never taken.
            drop(unsafe { Box::from_raw(p) });
        }
    }
}
