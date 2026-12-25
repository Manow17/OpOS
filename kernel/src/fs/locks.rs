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
//! Locks go when the last handle to their file object closes, or when the
//! process that took them ends.

use super::File;
use crate::io::{Irp, Owner};
use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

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

struct Table {
    /// Always has room for the waiting ones too.
    held: Vec<Lock>,
    waiting: Vec<(Lock, Arc<Irp>)>,
}

impl Table {
    fn grants(&self, want: &Lock) -> bool {
        !self.held.iter().any(|l| l.touches(want.start, want.length) && (want.exclusive || (l.exclusive && l.holder != want.holder)))
    }

    /// Makes room for one more lock, held or waiting.
    fn reserve(&mut self) -> Result<(), NtStatus> {
        let room = crate::mm::pmm::user_headroom(1) && self.held.try_reserve(self.waiting.len() + 1).is_ok() && self.waiting.try_reserve(1).is_ok();
        if room { Ok(()) } else { Err(INSUFFICIENT_RESOURCES) }
    }
}

/// The locks of one file.
pub struct Locks(SpinLock<Table>);

impl Locks {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(SpinLock::new(Table { held: Vec::new(), waiting: Vec::new() })))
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
        t.waiting.push((want, irp.clone()));
        Ok(false)
    }

    /// Gives waiting requests the locks that are free now.
    fn settle(&self) {
        let next = || {
            let mut t = self.0.lock();
            let i = t.waiting.iter().position(|(want, _)| t.grants(want))?;
            let (lock, irp) = t.waiting.remove(i);
            t.held.push(lock);
            Some(irp)
        };
        while let Some(irp) = next() {
            irp.complete(SUCCESS, &[], 0);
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
            let i = t.waiting.iter().position(|(want, _)| gone(&want.holder))?;
            Some(t.waiting.remove(i).1)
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
        let i = t.waiting.iter().position(|(_, w)| Arc::ptr_eq(w, irp));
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

    /// `process` ended: its locks go, though other processes may still have
    /// handles to the file object.
    pub fn drop_locks_of(&self, process: u64) {
        let id = self.object_id();
        self.locks().drop_all(|h| h.file == id && h.process == process);
    }
}
