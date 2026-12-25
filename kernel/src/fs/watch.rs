//! Change notifications (NtNotifyChangeDirectoryFile): telling programs what
//! happens in a directory.
//!
//! Measured on Windows 11:
//!
//! * The first request on a file object decides what is watched, and how much
//!   is remembered between requests, for as long as the object lives. What
//!   later ones ask for is ignored.
//! * A request gets everything remembered at once, a rename always whole. If
//!   it is more than was to be remembered, or than the request has room for,
//!   the request ends with STATUS_NOTIFY_ENUM_DIR and all of it is forgotten:
//!   the program must look for itself.
//! * Requests end in the order they came: with STATUS_DELETE_PENDING when the
//!   directory is marked for deletion, with STATUS_NOTIFY_CLEANUP when its
//!   handle closes.
//! * What is written through a handle is told when it is flushed or closed.
//!   Names are told as they are stored.
//!
//! Changes are noted with the volume locked, in their order, and told once it
//! is not: telling writes to the memory of programs, which may be a view of a
//! file of that very volume. What is written through a view is not told, nor
//! that a directory's own times change with its contents.

use super::{DETACHED, File, FsKind, Node, components, fat_walk, join_path, opfs};
use crate::io::{Irp, MOST_WAITING, Owner};
use crate::mm::room;
use crate::ntstatus::*;
use crate::sched::Mutex;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

// The FILE_NOTIFY_CHANGE_ bits of what can be told here.
const FILE_NAME: u32 = 0x1;
const DIR_NAME: u32 = 0x2;
pub const ATTRIBUTES: u32 = 0x4;
pub const SIZE: u32 = 0x8;
pub const LAST_WRITE: u32 = 0x10;
pub const LAST_ACCESS: u32 = 0x20;
pub const CREATION: u32 = 0x40;

/// The most that is remembered between two requests.
const MOST: usize = 1 << 20;

/// A FILE_ACTION_.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Added = 1,
    Removed = 2,
    Modified = 3,
    RenamedFrom = 4,
    RenamedTo = 5,
}

/// The bit for the name of a file or a directory.
pub fn name_bit(dir: bool) -> u32 {
    if dir { DIR_NAME } else { FILE_NAME }
}

/// What is left of `path` below directory `dir`.
fn below<'a>(dir: &str, path: &'a str) -> Option<&'a str> {
    let mut rest = path;
    for name in dir.split('\\').filter(|n| !n.is_empty()) {
        let (first, tail) = rest.split_once('\\')?;
        if !opfs::names_equal(first, name) {
            return None;
        }
        rest = tail;
    }
    (!rest.is_empty()).then_some(rest)
}

/// Whether both paths are of the same directory.
fn same_parent(a: &str, b: &str) -> bool {
    let parent = a.rsplit_once('\\').map_or("", |(dir, _)| dir);
    below(parent, b).is_some_and(|name| !name.contains('\\'))
}

struct State {
    /// FILE_NOTIFY_INFORMATION records, and where the last one starts.
    records: Vec<u8>,
    last: usize,
    /// There were too many.
    lost: bool,
    /// In the order they came.
    waiting: Vec<Arc<Irp>>,
}

impl State {
    /// Adds a record, or tells that it does not fit in `capacity`.
    fn add(&mut self, action: Action, name: &str, capacity: usize) -> bool {
        const HEADER: usize = 12;
        let start = self.records.len().next_multiple_of(4);
        let length = name.encode_utf16().count() * 2;
        let end = start + HEADER + length;
        if end > capacity || !room(&mut self.records, end) {
            return false;
        }
        if start != 0 {
            let next = (start - self.last) as u32;
            self.records[self.last..self.last + 4].copy_from_slice(&next.to_le_bytes());
        }
        self.records.resize(start, 0);
        for word in [0, action as u32, length as u32] {
            self.records.extend_from_slice(&word.to_le_bytes());
        }
        self.records.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        self.last = start;
        true
    }
}

/// What a file object watches.
pub struct Watch {
    node: Arc<Node>,
    filter: u32,
    tree: bool,
    capacity: usize,
    state: Mutex<State>,
}

impl Watch {
    /// The name `path` has in what is told here, if it is watched.
    fn name_of<'a>(&self, path: &'a str) -> Option<&'a str> {
        let dir = self.node.path.lock().clone();
        below(&dir, path).filter(|name| self.tree || !name.contains('\\'))
    }

    fn note(&self, changes: &[(Action, &str)]) {
        for &(action, path) in changes {
            let Some(name) = self.name_of(path) else { continue };
            let mut s = self.state.lock();
            if self.capacity == 0 && s.waiting.is_empty() {
                continue; // nothing is to be remembered
            }
            if s.lost || !s.add(action, name, self.capacity) {
                s.lost = true;
                s.records = Vec::new();
            }
        }
    }

    /// The first request that can end now, with its status and records.
    fn due(&self) -> Option<(Arc<Irp>, NtStatus, Vec<u8>)> {
        let mut s = self.state.lock();
        if s.waiting.is_empty() {
            return None;
        }
        if self.node.delete_pending.load(Ordering::Acquire) {
            return Some((s.waiting.remove(0), DELETE_PENDING, Vec::new()));
        }
        if !s.lost && s.records.is_empty() {
            return None;
        }
        let irp = s.waiting.remove(0);
        let records = core::mem::take(&mut s.records);
        if core::mem::take(&mut s.lost) || records.len() > irp.length {
            return Some((irp, NOTIFY_ENUM_DIR, Vec::new()));
        }
        Some((irp, SUCCESS, records))
    }
}

impl Owner for Watch {
    fn withdraw(&self, irp: &Arc<Irp>) -> bool {
        let mut s = self.state.lock();
        let i = s.waiting.iter().position(|w| Arc::ptr_eq(w, irp));
        i.map(|i| s.waiting.remove(i)).is_some()
    }
}

/// The watches on a volume.
pub struct Watches {
    list: Mutex<Vec<Arc<Watch>>>,
    /// How many there are, to be asked without the lock.
    count: AtomicUsize,
}

impl Watches {
    pub(super) fn new() -> Self {
        Self { list: Mutex::new(Vec::new()), count: AtomicUsize::new(0) }
    }

    /// Whether anything is watched.
    pub fn any(&self) -> bool {
        self.count.load(Ordering::Acquire) != 0
    }

    /// Whether a watch would tell of `path`.
    fn sees(&self, path: &str) -> bool {
        self.any() && self.list.lock().iter().any(|w| w.name_of(path).is_some())
    }

    /// Notes changes of kind `bits` (FILE_NOTIFY_CHANGE_) that belong
    /// together. Called with the volume locked.
    fn note(&self, changes: &[(Action, &str)], bits: u32) {
        for w in self.list.lock().iter().filter(|w| w.filter & bits != 0) {
            w.note(changes);
        }
    }

    /// Tells what was noted to the requests that wait for it. Called without
    /// any lock.
    pub fn tell(&self) {
        while self.any() {
            let due = self.list.lock().iter().find_map(|w| w.due());
            let Some((irp, status, records)) = due else { return };
            irp.complete(status, &records, records.len() as u64);
        }
    }
}

/// `path` with its names as they are stored; None if nothing is there.
pub(super) fn stored_path(fs: &mut FsKind, path: &str) -> Option<String> {
    let names = components(path);
    let mut stored = Vec::new();
    match fs {
        FsKind::Opfs(f) => {
            let mut dir = opfs::ROOT;
            for name in &names {
                let (ino, name) = f.lookup_stored(dir, name).ok()??;
                stored.push(name);
                dir = ino;
            }
        }
        FsKind::Fat(f) => {
            let (last, up) = names.split_last()?;
            let root = f.root();
            let dir = fat_walk(f, root, up, &mut stored, &mut 0).ok()?;
            stored.push(f.lookup(&dir, last).ok()??.name);
        }
        FsKind::System => return None,
    }
    join_path("", &stored).ok()
}

impl File {
    /// This file's path as it is stored, if a watch would tell of it.
    pub(super) fn seen_as(&self, fs: &mut FsKind) -> Option<String> {
        let path = self.path();
        if self.node.key.load(Ordering::Acquire) == DETACHED || !self.volume.watches.sees(&path) {
            return None;
        }
        stored_path(fs, &path)
    }

    /// Notes that something happened to this file. Called with the volume
    /// locked (`fs`).
    pub(super) fn note(&self, fs: &mut FsKind, action: Action, bits: u32) {
        if bits != 0 && let Some(path) = self.seen_as(fs) {
            self.volume.watches.note(&[(action, path.as_str())], bits);
        }
    }

    /// Notes what was written through this handle and not told yet.
    pub(super) fn note_written(&self, fs: &mut FsKind) {
        let bits = self.untold.swap(0, Ordering::AcqRel);
        self.note(fs, Action::Modified, bits);
    }

    /// Notes that this file, which was stored at `path`, is gone.
    pub(super) fn note_removed(&self, path: &str) {
        self.volume.watches.note(&[(Action::Removed, path)], name_bit(self.dir));
    }

    /// Notes that this file was renamed `from` its old (stored) path, and
    /// that `replaced` had its new one.
    pub(super) fn note_renamed(&self, fs: &mut FsKind, from: &str, replaced: Option<&str>) {
        let to = self.path();
        let to = stored_path(fs, &to).unwrap_or_else(|| String::from(&*to));
        let to = to.as_str();
        let watches = &self.volume.watches;
        // (No directory is replaced but by itself, with other case.)
        let bits = name_bit(self.dir);
        if let Some(replaced) = replaced {
            watches.note(&[(Action::Removed, replaced)], bits);
        }
        if same_parent(from, to) {
            watches.note(&[(Action::RenamedFrom, from), (Action::RenamedTo, to)], bits);
        } else {
            watches.note(&[(Action::Removed, from)], bits);
            watches.note(&[(Action::Added, to)], bits);
        }
    }

    /// Lets `irp` wait for a change in this directory. The first request says
    /// what is watched: changes of kind `filter`, also below its directories
    /// if `tree`.
    pub fn watch(&self, filter: u32, tree: bool, irp: &Arc<Irp>) -> Result<(), NtStatus> {
        let watch = {
            let mut list = self.volume.watches.list.lock();
            let mut mine = self.watch.lock();
            match &*mine {
                Some(w) => w.clone(),
                None => {
                    let len = list.len() + 1;
                    if !room(&mut list, len) {
                        return Err(INSUFFICIENT_RESOURCES);
                    }
                    let state = State { records: Vec::new(), last: 0, lost: false, waiting: Vec::new() };
                    let w = Arc::new(Watch { node: self.node.clone(), filter, tree, capacity: irp.length.min(MOST), state: Mutex::new(state) });
                    list.push(w.clone());
                    self.volume.watches.count.store(list.len(), Ordering::Release);
                    *mine = Some(w.clone());
                    w
                }
            }
        };
        {
            let mut s = watch.state.lock();
            let len = s.waiting.len() + 1;
            if len > MOST_WAITING || !room(&mut s.waiting, len) {
                return Err(INSUFFICIENT_RESOURCES);
            }
            let owner: Weak<Watch> = Arc::downgrade(&watch);
            irp.set_owner(owner);
            s.waiting.push(irp.clone());
        }
        self.volume.watches.tell();
        Ok(())
    }

    /// The file object goes, and its watch with it.
    pub(super) fn drop_watch(&self) {
        let Some(watch) = self.watch.lock().take() else { return };
        {
            let mut list = self.volume.watches.list.lock();
            list.retain(|w| !Arc::ptr_eq(w, &watch));
            self.volume.watches.count.store(list.len(), Ordering::Release);
        }
        // (Taken first: the state is not locked while a request ends.)
        let waiting = core::mem::take(&mut watch.state.lock().waiting);
        for irp in waiting {
            irp.complete(NOTIFY_CLEANUP, &[], 0);
        }
    }
}
