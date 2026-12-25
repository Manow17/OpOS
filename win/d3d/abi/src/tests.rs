//! Objects called as programs call them: through their tables.

use crate::*;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::string::String;
use std::vec::Vec;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Size {
    pub x: u32,
}

/// The log of a [`Thing`]: how often it was taken, plus these.
const RELEASED: u64 = 1 << 20;
const FREED: u64 = 1 << 40;

interface! { IFirst: IUnknown = guid("11111111-0000-0000-0000-000000000001"); {
    fn Add(a: u32, b: u32) -> i32;
    fn Lost() -> i32;
    fn Nothing(a: *mut u32);
} }
interface! { ISecond: IFirst = guid("11111111-0000-0000-0000-000000000002"); {
    fn GetSize() => Size;
    fn GetOther(scale: u32) => Size;
    fn Count() -> u32;
    fn Name() -> *const u8;
} }
interface! { IBeside: IUnknown = guid("11111111-0000-0000-0000-000000000003"); {
    fn Ratio() -> f32;
} }

struct Thing {
    counts: Counts,
    second: Face<ISecond::Table>,
    beside: Face<IBeside::Table>,
    log: &'static AtomicU64,
}

impl Thing {
    fn new(log: &'static AtomicU64) -> Held<Thing> {
        Held::new(|at| Thing { counts: Counts::new(), second: Face::new(&ISecond::Of::<Thing>::TABLE, at), beside: Face::new(&IBeside::Of::<Thing>::TABLE, at), log })
    }
}

impl Object for Thing {
    fn counts(&self) -> &Counts {
        &self.counts
    }
    fn query(&self, iid: &Guid) -> Option<*mut c_void> {
        self.second.answers(iid, ISecond::IIDS).or_else(|| self.beside.answers(iid, IBeside::IIDS))
    }
    fn released(&self) {
        self.log.fetch_add(1, Relaxed);
    }
    fn taken(&self) {
        self.log.fetch_add(RELEASED, Relaxed);
    }
}
impl Drop for Thing {
    fn drop(&mut self) {
        self.log.fetch_add(FREED, Relaxed);
    }
}
impl IFirst::Methods for Thing {
    unsafe fn Add(&self, a: u32, b: u32) -> i32 {
        (a + b) as i32
    }
}
impl ISecond::Methods for Thing {
    unsafe fn GetSize(&self) -> Size {
        Size { x: 640 }
    }
}
impl IBeside::Methods for Thing {}

fn table<'a, T>(p: *mut c_void) -> &'a T {
    // SAFETY: a face of a living object of these tests.
    unsafe { *(p as *const &T) }
}

#[test]
fn methods_have_their_slots() {
    let names = |s: &[Slot]| s.iter().map(|s| (String::from(s.name), s.slot)).collect::<Vec<_>>();
    assert_eq!(names(IFirst::SLOTS), [("Add".into(), 3), ("Lost".into(), 4), ("Nothing".into(), 5)]);
    assert_eq!(names(ISecond::SLOTS), [("GetSize".into(), 6), ("GetOther".into(), 7), ("Count".into(), 8), ("Name".into(), 9)]);
    assert_eq!(names(IBeside::SLOTS), [("Ratio".into(), 3)]);
    assert_eq!(ISecond::IIDS.len(), 3);
    assert!(ISecond::IIDS[0].a == 0x1111_1111 && ISecond::IIDS[0].d[7] == 2 && ISecond::IIDS[1].d[7] == 1 && ISecond::IIDS[2] == IID_IUNKNOWN);
}

#[test]
fn a_program_calls_what_is_written_and_what_is_not() {
    static LOG: AtomicU64 = AtomicU64::new(0);
    let thing = Thing::new(&LOG);
    let p = thing.give(&ISecond::IIDS[0]).unwrap();
    let t: &ISecond::Table = table(p);
    // SAFETY: as a program calls them.
    unsafe {
        assert_eq!((t.base.Add)(p, 40, 2), 42);
        assert_eq!((t.base.Lost)(p), E_NOTIMPL);
        (t.base.Nothing)(p, null_mut());
        // A structure comes through a pointer, even one of four bytes.
        let mut size = Size { x: 7 };
        assert_eq!((t.GetSize)(p, &mut size), &raw mut size);
        assert_eq!(size, Size { x: 640 });
        assert_eq!((t.GetOther)(p, &mut size, 3), &raw mut size);
        assert_eq!(size, Size { x: 0 });
        assert_eq!((t.Count)(p), 0);
        assert!((t.Name)(p).is_null());
        let q = &t.base.base;
        let mut other = null_mut();
        assert_eq!((q.QueryInterface)(p, &IBeside::IIDS[0], &mut other), S_OK);
        assert_ne!(other, p);
        let b: &IBeside::Table = table(other);
        assert_eq!((b.Ratio)(other), 0.0);
        // One identity, whichever face is asked.
        let mut own = null_mut();
        assert_eq!((b.base.QueryInterface)(other, &IID_IUNKNOWN, &mut own), S_OK);
        assert_eq!(own, p);
        assert_eq!((b.base.QueryInterface)(other, &guid("11111111-0000-0000-0000-000000000009"), &mut own), E_NOINTERFACE);
        assert!(own.is_null());
        assert_eq!((b.base.QueryInterface)(other, &IID_IUNKNOWN, null_mut()), E_POINTER);
        assert_eq!([(q.Release)(p), (b.base.Release)(other), (q.Release)(p)], [2, 1, 0]);
    }
    assert_eq!(LOG.load(Relaxed), RELEASED + 1);
    drop(thing);
    assert_eq!(LOG.load(Relaxed), FREED + RELEASED + 1);
}

/// Released by the program and still bound: it lives, and comes back with a
/// count of 1.
#[test]
fn a_hold_outlives_the_last_release() {
    static LOG: AtomicU64 = AtomicU64::new(0);
    let made = Thing::new(&LOG);
    let bound = made.clone();
    let p = made.give(&IID_IUNKNOWN).unwrap();
    drop(made);
    let t: &IUnknown::Table = table(p);
    // SAFETY: as a program calls them; `bound` keeps the object alive.
    unsafe {
        assert_eq!((t.Release)(p), 0);
        assert_eq!((t.Release)(p), 0); // once too often
        assert_eq!(LOG.load(Relaxed), RELEASED + 1);
        assert_eq!(bound.give(&IID_IUNKNOWN), Some(p));
        assert_eq!((t.AddRef)(p), 2);
        drop(bound);
        assert_eq!(LOG.load(Relaxed), 2 * RELEASED + 1);
        assert_eq!([(t.Release)(p), (t.Release)(p)], [1, 0]);
    }
    assert_eq!(LOG.load(Relaxed), FREED + 2 * RELEASED + 2);
}

#[test]
fn counts_hold_on_many_threads() {
    static LOG: AtomicU64 = AtomicU64::new(0);
    let thing = Thing::new(&LOG);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..20_000 {
                    let held = thing.clone();
                    let p = held.give(&IID_IUNKNOWN).unwrap();
                    drop(held);
                    // SAFETY: a count of our own.
                    unsafe { (table::<IUnknown::Table>(p).Release)(p) };
                }
            });
        }
    });
    assert_eq!((thing.counts.refs.load(Relaxed), thing.counts.holds.load(Relaxed)), (0, 1));
    drop(thing);
    assert_eq!(LOG.load(Relaxed) / FREED, 1);
}
