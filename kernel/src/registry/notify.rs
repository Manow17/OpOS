//! NtNotifyChangeKey: telling programs that a key changed.
//!
//! Measured on Windows 11 (k32keychg.c):
//!
//! * The first request on a key object decides what is watched, for as long
//!   as the object lives. What later ones ask for is ignored.
//! * A change ends every request that waits. If none does, the next one ends
//!   at once. What changed is not told: the status is
//!   STATUS_NOTIFY_ENUM_DIR.
//! * REG_NOTIFY_CHANGE_NAME tells of subkeys made and deleted,
//!   REG_NOTIFY_CHANGE_LAST_SET of values set and deleted; a value set to
//!   what it is already is no change.
//! * Requests end with STATUS_NOTIFY_CLEANUP when the key is deleted, its
//!   last handle closes, or the thread that made them ends.
//!
//! A key's class, attributes and security cannot be changed here, so nobody
//! is told of those.

use super::{KeyObject, MASTER, MOUNTS, with_hive};
use crate::io::{FileIo, Irp, MOST_WAITING, Owner};
use crate::mm::room;
use crate::ntstatus::*;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_hive::{Hive, KeyId};

/// REG_NOTIFY_CHANGE_NAME and REG_NOTIFY_CHANGE_LAST_SET.
pub const NAME: u32 = 0x1;
pub const VALUE: u32 = 0x4;
/// Those, _ATTRIBUTES and _SECURITY.
const FILTERS: u32 = 0xF;
/// REG_NOTIFY_THREAD_AGNOSTIC: the request outlives its thread.
pub const THREAD_AGNOSTIC: u32 = 0x1000_0000;

/// A key: its hive and its place there.
type Place = (usize, KeyId);

struct State {
    /// Something changed while no request waited.
    changed: bool,
    waiting: Vec<Arc<Irp>>,
}

/// What a key object watches.
pub struct Watch {
    key: Place,
    filter: u32,
    tree: bool,
    /// What its requests are listed under.
    pub fio: FileIo,
    state: SpinLock<State>,
}

/// Every watch there is, and how many, to be asked without the lock.
static WATCHES: Mutex<Vec<Arc<Watch>>> = Mutex::new(Vec::new());
static COUNT: AtomicUsize = AtomicUsize::new(0);

impl Watch {
    /// Lets `irp` wait for a change. True if there was one already: `irp`
    /// has ended.
    pub fn wait(self: &Arc<Self>, irp: &Arc<Irp>) -> Result<bool, NtStatus> {
        let owner: Weak<Watch> = Arc::downgrade(self);
        {
            let mut s = self.state.lock();
            if !core::mem::take(&mut s.changed) {
                let len = s.waiting.len() + 1;
                if len > MOST_WAITING || !room(&mut s.waiting, len) {
                    return Err(INSUFFICIENT_RESOURCES);
                }
                irp.set_owner(owner);
                s.waiting.push(irp.clone());
                return Ok(false);
            }
        }
        irp.complete(NOTIFY_ENUM_DIR, &[], 0);
        Ok(true)
    }

    /// Ends the requests that wait. Called without any lock: it writes to
    /// the memory of programs.
    fn end(&self, status: NtStatus) {
        let waiting = {
            let mut s = self.state.lock();
            s.changed = s.waiting.is_empty();
            core::mem::take(&mut s.waiting)
        };
        for irp in waiting {
            irp.complete(status, &[], 0);
        }
    }
}

impl Owner for Watch {
    /// The thread of a request ends. That counts as a change, and the
    /// request ends in its own way, so there is nothing left to cancel.
    fn withdraw(&self, irp: &Arc<Irp>) -> bool {
        let found = {
            let mut s = self.state.lock();
            let i = s.waiting.iter().position(|w| Arc::ptr_eq(w, irp));
            s.changed |= i.is_some();
            i.map(|i| s.waiting.remove(i))
        };
        if let Some(irp) = found {
            irp.complete(NOTIFY_CLEANUP, &[], 0);
        }
        false
    }
}

impl KeyObject {
    /// This object's watch, made for changes of kind `filter`, also below
    /// the key if `tree`, unless there is one.
    pub fn watch(&self, filter: u32, tree: bool) -> Result<Arc<Watch>, NtStatus> {
        if filter & !FILTERS != 0 {
            return Err(INVALID_PARAMETER);
        }
        if with_hive(self.hive, |h| h.key(self.id).is_none()) {
            return Err(KEY_DELETED);
        }
        let mut list = WATCHES.lock();
        if let Some(w) = &*self.watch.lock() {
            return Ok(w.clone());
        }
        let len = list.len() + 1;
        if !room(&mut list, len) {
            return Err(INSUFFICIENT_RESOURCES);
        }
        let state = State { changed: false, waiting: Vec::new() };
        let w = Arc::new(Watch { key: (self.hive, self.id), filter, tree, fio: FileIo::new(false), state: SpinLock::new(state) });
        list.push(w.clone());
        COUNT.store(list.len(), Ordering::Release);
        *self.watch.lock() = Some(w.clone());
        drop(list);
        // Deleted before the watch was listed: nobody would tell it.
        if with_hive(self.hive, |h| h.key(self.id).is_none()) {
            return Err(KEY_DELETED);
        }
        Ok(w)
    }
}

impl Drop for KeyObject {
    /// The last handle is closed, and the watch goes with it.
    fn drop(&mut self) {
        let Some(watch) = self.watch.lock().take() else { return };
        {
            let mut list = WATCHES.lock();
            list.retain(|w| !Arc::ptr_eq(w, &watch));
            COUNT.store(list.len(), Ordering::Release);
        }
        watch.end(NOTIFY_CLEANUP);
    }
}

/// Key `id` of hive `hive` and those above it in the hive, for [`told`] and
/// [`gone`]; nothing if nobody watches.
pub(super) fn path_of(hive: usize, h: &Hive, id: KeyId) -> Vec<Place> {
    let mut path = Vec::new();
    if COUNT.load(Ordering::Acquire) != 0 {
        let mut next = Some(id);
        while let Some(id) = next {
            path.push((hive, id));
            next = h.key(id).and_then(|k| k.parent());
        }
    }
    path
}

/// The keys above hive `hive`, in the master hive (which never changes).
fn above(hive: usize) -> Vec<Place> {
    let mount = MOUNTS.lock()[hive];
    mount.map_or_else(Vec::new, |id| with_hive(MASTER, |m| path_of(MASTER, m, id)))
}

/// The watches `select` picks. (They are looked at after the lock is given
/// back.)
fn watches(select: impl Fn(&Watch) -> bool) -> Vec<Arc<Watch>> {
    WATCHES.lock().iter().filter(|w| select(w)).cloned().collect()
}

/// Tells that the first key of `path` changed in the way `bit` (`NAME` or
/// `VALUE`). Called without any lock.
pub(super) fn told(path: &[Place], bit: u32) {
    let Some(&key) = path.first() else { return };
    let above = above(key.0);
    let sees = |w: &Watch| w.key == key || w.tree && (path.contains(&w.key) || above.contains(&w.key));
    for w in watches(|w| w.filter & bit != 0 && sees(w)) {
        w.end(NOTIFY_ENUM_DIR);
    }
}

/// Tells that the first key of `path` is gone. Called without any lock.
pub(super) fn gone(path: &[Place]) {
    let Some(&key) = path.first() else { return };
    for w in watches(|w| w.key == key) {
        w.end(NOTIFY_CLEANUP);
    }
    told(&path[1..], NAME);
}
