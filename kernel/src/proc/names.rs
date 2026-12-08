//! Named synchronisation objects: the `\BaseNamedObjects` directory.
//!
//! Events, mutants, semaphores, timers and sections share one namespace,
//! as on Windows (where `Global\` and `Local\` lead to the same directory
//! when there is one session). The directory holds weak references: a name
//! lasts while its object does. For a section that is while a handle to it
//! is open: as on Windows, a name goes with the last handle even if views
//! of the section remain. Names are compared exactly unless the caller asks
//! for OBJ_CASE_INSENSITIVE (kernel32 does not).

use super::event::Event;
use super::handle::Object;
use super::sync::{Mutant, Semaphore, Timer};
use crate::ntstatus::*;
use crate::syscall::section::{SectionHandle, SectionObject};
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;

enum Entry {
    Event(Weak<Event>),
    Mutant(Weak<Mutant>),
    Semaphore(Weak<Semaphore>),
    Timer(Weak<Timer>),
    /// Held by the section's handles only (views hold its data).
    Section(Weak<SectionObject>),
}

impl Entry {
    fn upgrade(&self) -> Option<Object> {
        Some(match self {
            Entry::Event(w) => Object::Event(w.upgrade()?),
            Entry::Mutant(w) => Object::Mutant(w.upgrade()?),
            Entry::Semaphore(w) => Object::Semaphore(w.upgrade()?),
            Entry::Timer(w) => Object::Timer(w.upgrade()?),
            // A new handle: the caller sets its access.
            Entry::Section(w) => Object::Section(Arc::new(SectionHandle { object: w.upgrade()?, access: 0 })),
        })
    }

    /// Whether the object still exists (without taking a reference, so
    /// nothing is ever released under the directory's lock).
    fn alive(&self) -> bool {
        match self {
            Entry::Event(w) => w.strong_count() > 0,
            Entry::Mutant(w) => w.strong_count() > 0,
            Entry::Semaphore(w) => w.strong_count() > 0,
            Entry::Timer(w) => w.strong_count() > 0,
            Entry::Section(w) => w.strong_count() > 0,
        }
    }

    fn of(o: &Object) -> Option<Entry> {
        Some(match o {
            Object::Event(e) => Entry::Event(Arc::downgrade(e)),
            Object::Mutant(m) => Entry::Mutant(Arc::downgrade(m)),
            Object::Semaphore(s) => Entry::Semaphore(Arc::downgrade(s)),
            Object::Timer(t) => Entry::Timer(Arc::downgrade(t)),
            Object::Section(s) => Entry::Section(Arc::downgrade(&s.object)),
            _ => return None,
        })
    }
}

/// The kinds of named object.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Event,
    Mutant,
    Semaphore,
    Timer,
    Section,
}

fn kind_of(o: &Object) -> Option<Kind> {
    Some(match o {
        Object::Event(_) => Kind::Event,
        Object::Mutant(_) => Kind::Mutant,
        Object::Semaphore(_) => Kind::Semaphore,
        Object::Timer(_) => Kind::Timer,
        Object::Section(_) => Kind::Section,
        _ => return None,
    })
}

static DIRECTORY: SpinLock<Vec<(String, Entry)>> = SpinLock::new(Vec::new());

/// The directory's prefix, the session's own names (`Local\x` is `x`) and
/// the global ones (`Global\x`, a separate namespace on Windows).
const ROOT: &str = "\\BaseNamedObjects\\";
const LOCAL: &str = "Local\\";
const GLOBAL: &str = "Global\\";

/// The key in the directory that the NT path `path` stands for: the name
/// (`x` for `x` and `Local\x`, `Global\x` for `Global\x`).
pub fn parse(path: &str) -> Result<&str, NtStatus> {
    let rest = match path.get(..ROOT.len()) {
        Some(p) if p.eq_ignore_ascii_case(ROOT) => &path[ROOT.len()..],
        _ => return Err(if path.starts_with('\\') { OBJECT_PATH_NOT_FOUND } else { OBJECT_PATH_SYNTAX_BAD }),
    };
    let rest = rest.strip_prefix(LOCAL).unwrap_or(rest);
    let name = rest.strip_prefix(GLOBAL).unwrap_or(rest);
    if name.is_empty() {
        return Err(OBJECT_NAME_INVALID);
    }
    if name.contains('\\') {
        return Err(OBJECT_PATH_NOT_FOUND);
    }
    Ok(rest)
}

fn same_name(a: &str, b: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        a.len() == b.len() && a.chars().zip(b.chars()).all(|(x, y)| x == y || x.to_uppercase().eq(y.to_uppercase()))
    } else {
        a == b
    }
}

/// The live object called `name`, dropping dead entries on the way. Only
/// the object found is upgraded, and it is handed out: no reference is
/// dropped with the lock held (the last one could release a section, which
/// may write to its file).
fn find(dir: &mut Vec<(String, Entry)>, name: &str, case_insensitive: bool) -> Option<Object> {
    dir.retain(|(_, e)| e.alive());
    dir.iter().filter(|(n, _)| same_name(n, name, case_insensitive)).find_map(|(_, e)| e.upgrade())
}

/// Opens the object called `name` of kind `kind`.
pub fn open(name: &str, case_insensitive: bool, kind: Kind) -> Result<Object, NtStatus> {
    let o = find(&mut DIRECTORY.lock(), name, case_insensitive).ok_or(OBJECT_NAME_NOT_FOUND)?;
    if kind_of(&o) != Some(kind) {
        return Err(OBJECT_TYPE_MISMATCH);
    }
    Ok(o)
}

/// Creates an object called `name` with `make`, or with `open_if`
/// (OBJ_OPENIF) opens the existing one of the same kind. Returns the
/// object and true if it already existed. `make` runs under the
/// directory's lock (so two creators cannot both create).
pub fn create(name: &str, case_insensitive: bool, open_if: bool, kind: Kind, make: impl FnOnce() -> Object) -> Result<(Object, bool), NtStatus> {
    let mut dir = DIRECTORY.lock();
    if let Some(o) = find(&mut dir, name, case_insensitive) {
        drop(dir); // `o` may be released below
        if kind_of(&o) != Some(kind) {
            return Err(OBJECT_TYPE_MISMATCH);
        }
        if !open_if {
            return Err(OBJECT_NAME_COLLISION);
        }
        return Ok((o, true));
    }
    let mut owned = String::new();
    if owned.try_reserve_exact(name.len()).is_err() || dir.try_reserve(1).is_err() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    owned.push_str(name);
    let o = make();
    let entry = Entry::of(&o).ok_or(OBJECT_TYPE_MISMATCH)?;
    dir.push((owned, entry));
    Ok((o, false))
}

/// Named objects alive (for the self-tests).
pub fn count() -> usize {
    let mut dir = DIRECTORY.lock();
    dir.retain(|(_, e)| e.alive());
    dir.len()
}
