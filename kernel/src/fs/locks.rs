//! Byte-range locks (NtLockFile), which hold up the reads and writes made
//! through handles.
//!
//! A lock belongs to a file object, a process and a key; two handles from one
//! open share theirs, two opens of one file do not. Measured on Windows 11:
//!
//! * An exclusive lock is refused where any other lock is, its own holder's
//!   too. A shared one is refused only where somebody else's exclusive one is.
//! * Ranges are half open: one of no bytes meets those that begin before it
//!   and end behind it, but not one that begins or ends there.
//! * A read is refused where somebody else's exclusive lock is. A write is
//!   refused there and wherever a shared lock is, also its own.
//! * Unlocking names the very range that was locked, and takes an exclusive
//!   lock before a shared one. Waiting requests get their locks in the order
//!   they came, but a request that need not wait is not held up by them.
//! * Views of a mapped file and changes of its size are not held up.
//!
//! A process's locks go when it closes its last handle to the file object,
//! though others may still have one, or when it ends (lockshare.c).
//!
//! OpOS keeps at most [`MOST`] locks of one file, held and waiting: every
//! look at them is one walk with the interrupts off.

use super::File;
use crate::io::{Irp, Owner};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

/// The most locks of one file, held and waiting.
pub const MOST: usize = 4096;

/// Whose a lock is.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Holder {
    /// The file object ([`File::object_id`]).
    file: usize,
    process: u64,
    key: u32,
}

#[derive(Clone, Copy)]
struct Lock {
    start: u64,
    length: u64,
    exclusive: bool,
    holder: Holder,
}

impl Lock {
    fn touches(&self, start: u64, length: u64) -> bool {
        let end = |start: u64, length: u64| u128::from(start) + u128::from(length);
        u128::from(self.start) < end(start, length) && u128::from(start) < end(self.start, self.length)
    }
}

/// A request that waits for its lock. The numbers go up in the order in
/// which the requests came.
struct Waiting {
    number: u64,
    want: Lock,
    irp: Arc<Irp>,
}

struct Table {
    /// Always has room for the waiting ones too.
    held: Vec<Lock>,
    waiting: Vec<Waiting>,
    next: u64,
}

/// Makes `list` hold `len` entries without growing again; false without the
/// memory, of which the kernel's reserve is no part.
fn room<T>(list: &mut Vec<T>, len: usize) -> bool {
    if len <= list.capacity() {
        return true;
    }
    let len = len.max(list.capacity() * 2).max(8);
    pmm::user_headroom((len * size_of::<T>()).div_ceil(PAGE_SIZE as usize) + 1) && list.try_reserve_exact(len - list.len()).is_ok()
}

impl Table {
    fn grants(&self, want: &Lock) -> bool {
        !self.held.iter().any(|l| l.touches(want.start, want.length) && (want.exclusive || (l.exclusive && l.holder != want.holder)))
    }

    /// Makes room for one more lock, held or waiting.
    fn reserve(&mut self) -> Result<(), NtStatus> {
        let (held, waiting) = (self.held.len(), self.waiting.len());
        let fits = held + waiting < MOST && room(&mut self.held, held + waiting + 1) && room(&mut self.waiting, waiting + 1);
        if fits { Ok(()) } else { Err(INSUFFICIENT_RESOURCES) }
    }
}

/// The locks of one file.
pub struct Locks(SpinLock<Table>);

impl Locks {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(SpinLock::new(Table { held: Vec::new(), waiting: Vec::new(), next: 0 })))
    }

    /// Takes a lock. Where it is refused, `irp` waits for it (false); without
    /// one the call fails.
    fn take(self: &Arc<Self>, want: Lock, irp: Option<&Arc<Irp>>) -> Result<bool, NtStatus> {
        let mut t = self.0.lock();
        t.reserve()?;
        if t.grants(&want) {
            t.held.push(want);
            return Ok(true);
        }
        let irp = irp.ok_or(LOCK_NOT_GRANTED)?;
        let owner: Weak<Self> = Arc::downgrade(self);
        irp.set_owner(owner);
        let number = t.next;
        t.next += 1;
        t.waiting.push(Waiting { number, want, irp: irp.clone() });
        Ok(false)
    }

    /// Gives waiting requests the locks that are free now. One walk is
    /// enough: a lock given to a later request frees none for an earlier
    /// one. The table is let go after each request, so that no look at it
    /// takes longer than one walk through its locks.
    fn settle(&self) {
        let mut from = 0;
        loop {
            let ready = {
                let mut t = self.0.lock();
                let i = t.waiting.partition_point(|w| w.number < from);
                let Some(w) = t.waiting.get(i) else { return };
                from = w.number + 1;
                if !t.grants(&w.want) {
                    continue;
                }
                let w = t.waiting.remove(i);
                t.held.push(w.want);
                w.irp
            };
            ready.complete(SUCCESS, &[], 0);
        }
    }

    fn drop_one(&self, start: u64, length: u64, holder: Holder) -> Result<(), NtStatus> {
        {
            let mut t = self.0.lock();
            let find = |exclusive| t.held.iter().position(|l| (l.start, l.length, l.exclusive) == (start, length, exclusive) && l.holder == holder);
            let i = find(true).or_else(|| find(false)).ok_or(RANGE_NOT_LOCKED)?;
            t.held.remove(i);
        }
        self.settle();
        Ok(())
    }

    /// Drops the locks that `gone` picks; requests waiting for such a lock
    /// end with STATUS_RANGE_NOT_LOCKED.
    fn drop_all(&self, gone: impl Fn(&Holder) -> bool) {
        let next = || {
            let mut t = self.0.lock();
            let i = t.waiting.iter().position(|w| gone(&w.want.holder))?;
            Some(t.waiting.remove(i).irp)
        };
        while let Some(irp) = next() {
            irp.complete(RANGE_NOT_LOCKED, &[], 0);
        }
        self.0.lock().held.retain(|l| !gone(&l.holder));
        self.settle();
    }
}

impl Owner for Locks {
    fn withdraw(&self, irp: &Arc<Irp>) -> bool {
        let mut t = self.0.lock();
        let i = t.waiting.iter().position(|w| Arc::ptr_eq(&w.irp, irp));
        i.map(|i| t.waiting.remove(i)).is_some()
    }
}

impl File {
    fn locks(&self) -> &Arc<Locks> {
        &self.node.locks
    }

    /// Identifies the file object among those of its file.
    fn object_id(&self) -> usize {
        self as *const Self as usize
    }

    /// Locks `length` bytes from `start` for `process` and `key`. Where that
    /// is refused, `irp` waits for it (false); without one the call fails with
    /// STATUS_LOCK_NOT_GRANTED.
    pub fn lock_range(&self, (process, key): (u64, u32), start: u64, length: u64, exclusive: bool, irp: Option<&Arc<Irp>>) -> Result<bool, NtStatus> {
        if length != 0 && start.checked_add(length - 1).is_none() {
            return Err(INVALID_LOCK_RANGE);
        }
        self.locks().take(Lock { start, length, exclusive, holder: Holder { file: self.object_id(), process, key } }, irp)
    }

    /// Takes a lock back.
    pub fn unlock_range(&self, (process, key): (u64, u32), start: u64, length: u64) -> Result<(), NtStatus> {
        self.locks().drop_one(start, length, Holder { file: self.object_id(), process, key })
    }

    /// Whether `process` may read, or `write`, `length` bytes from `start`
    /// through this handle now: STATUS_FILE_LOCK_CONFLICT if a lock is there.
    pub fn check_locks(&self, (process, key): (u64, u32), start: u64, length: usize, write: bool) -> Result<(), NtStatus> {
        let me = Holder { file: self.object_id(), process, key };
        let t = self.locks().0.lock();
        let held_up = length != 0 && t.held.iter().any(|l| l.touches(start, length as u64) && if l.exclusive { l.holder != me } else { write });
        if held_up { Err(FILE_LOCK_CONFLICT) } else { Ok(()) }
    }

    /// The file object goes, and its locks with it.
    pub(super) fn drop_locks(&self) {
        let id = self.object_id();
        self.locks().drop_all(|h| h.file == id);
    }

    /// Whether `process` holds a lock, or waits for one, through this file
    /// object.
    pub fn has_locks_of(&self, process: u64) -> bool {
        let id = self.object_id();
        let t = self.locks().0.lock();
        t.held.iter().chain(t.waiting.iter().map(|w| &w.want)).any(|l| l.holder.file == id && l.holder.process == process)
    }

    /// `process` ended or closed its last handle: its locks go, though other
    /// processes may still have handles to the file object.
    pub fn drop_locks_of(&self, process: u64) {
        let id = self.object_id();
        self.locks().drop_all(|h| h.file == id && h.process == process);
    }
}
