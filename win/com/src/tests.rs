//! An object with two chains of interfaces, by itself and from a factory.

use super::*;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use std::boxed::Box;

const IID_LEFT: Guid = guid("11111111-0000-0000-0000-000000000001");
const IID_LEFT2: Guid = guid("11111111-0000-0000-0000-000000000002");
const IID_RIGHT: Guid = guid("22222222-0000-0000-0000-000000000001");
const CLSID_PAIR: Guid = guid("33333333-0000-0000-0000-000000000001");

/// Both interfaces: IUnknown and one method.
#[repr(C)]
struct Table {
    base: Unknown,
    value: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct Pair {
    head: Head,
    left: Face<Table>,
    right: Face<Table>,
    value: u32,
    destroyed: &'static AtomicU32,
}

static LEFT: Table = Table { base: UNKNOWN, value: left_value };
static RIGHT: Table = Table { base: UNKNOWN, value: right_value };
static KIND: Kind = Kind { faces: &[(IID_LEFT, offset_of!(Pair, left)), (IID_LEFT2, offset_of!(Pair, left)), (IID_RIGHT, offset_of!(Pair, right))], destroy };

unsafe fn pair<'a>(this: *mut c_void) -> &'a Pair {
    // SAFETY: the tests call it on faces of living pairs.
    unsafe { &*((*(this as *const Face<Table>)).object as *const Pair) }
}

unsafe extern "system" fn left_value(this: *mut c_void) -> u32 {
    // SAFETY: as `pair`.
    unsafe { pair(this).value }
}

unsafe extern "system" fn right_value(this: *mut c_void) -> u32 {
    // SAFETY: as `pair`.
    unsafe { pair(this).value + 1 }
}

unsafe fn destroy(head: *mut Head) {
    // SAFETY: a pair from `new`, whose count is 0.
    let pair = unsafe { Box::from_raw(head as *mut Pair) };
    pair.destroyed.fetch_add(1, Ordering::Relaxed);
}

/// A new pair's left face, and how often it was destroyed.
fn new() -> (*mut c_void, &'static AtomicU32) {
    let destroyed: &AtomicU32 = Box::leak(Box::new(AtomicU32::new(0)));
    let p = Box::into_raw(Box::new(Pair {
        head: Head { refs: AtomicU32::new(1), kind: &KIND },
        left: Face { table: &LEFT, object: null() },
        right: Face { table: &RIGHT, object: null() },
        value: 7,
        destroyed,
    }));
    // SAFETY: the pair just made.
    unsafe {
        (*p).left.object = p as *const Head;
        (*p).right.object = p as *const Head;
        (&raw mut (*p).left as *mut c_void, destroyed)
    }
}

fn create(iid: &Guid, out: *mut *mut c_void) -> i32 {
    let (left, _) = new();
    // SAFETY: a new pair; `out` is the factory's.
    unsafe {
        let result = query(left, iid, out);
        release(left);
        result
    }
}

static CLASSES_HERE: &[(Guid, Create)] = &[(CLSID_PAIR, create)];

/// QueryInterface through the interface's own table.
fn ask(this: *mut c_void, iid: &Guid) -> (i32, *mut c_void) {
    let mut out = this;
    // SAFETY: the tests pass faces of living objects.
    let result = unsafe { ((*(this as *const Face<Unknown>)).table.query)(this, iid, &mut out) };
    (result, out)
}

#[test]
fn guids_as_in_memory() {
    let g = guid("BCDE0395-E52F-467C-8E3D-C4579291692E");
    assert!(g == Guid { a: 0xBCDE_0395, b: 0xE52F, c: 0x467C, d: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E] });
    assert!(g == guid("bcde0395-e52f-467c-8e3d-c4579291692e"));
    assert_eq!((size_of::<Guid>(), size_of::<Face<Table>>()), (16, 16));
}

#[test]
fn guids_that_are_none() {
    for text in ["", "BCDE0395-E52F-467C-8E3D-C4579291692", "BCDE0395E-52F-467C-8E3D-C4579291692E", "BCDE0395-E52F-467C-8E3D-C4579291692G", "{CDE0395-E52F-467C-8E3D-C457929169}"] {
        assert!(std::panic::catch_unwind(|| guid(text)).is_err(), "{text}");
    }
}

#[test]
fn one_identity_and_every_face() {
    let (left, destroyed) = new();
    let (ok, right) = ask(left, &IID_RIGHT);
    assert_eq!(ok, S_OK);
    assert_ne!(left, right);
    // Both chains of the left face are the same pointer.
    assert_eq!(ask(left, &IID_LEFT2), (S_OK, left));
    assert_eq!(ask(right, &IID_LEFT), (S_OK, left));
    // IUnknown is the same from either side.
    assert_eq!(ask(left, &IID_IUNKNOWN), (S_OK, left));
    assert_eq!(ask(right, &IID_IUNKNOWN), (S_OK, left));
    // SAFETY: six references are held.
    unsafe {
        assert_eq!(((*(left as *const Face<Table>)).table.value)(left), 7);
        assert_eq!(((*(right as *const Face<Table>)).table.value)(right), 8);
        assert_eq!(add_ref(right), 7);
        for left_over in (1..7).rev() {
            assert_eq!(release(if left_over % 2 == 0 { left } else { right }), left_over);
        }
        assert_eq!(destroyed.load(Ordering::Relaxed), 0);
        assert_eq!(release(right), 0);
    }
    assert_eq!(destroyed.load(Ordering::Relaxed), 1);
}

#[test]
fn refusals_keep_the_count() {
    let (left, destroyed) = new();
    assert_eq!(ask(left, &CLSID_PAIR), (E_NOINTERFACE, null_mut()));
    // SAFETY: a living pair; null is what is tested.
    unsafe {
        assert_eq!(query(left, &IID_LEFT, null_mut()), E_POINTER);
        let mut out = left;
        assert_eq!(query(left, null(), &mut out), E_INVALIDARG);
        assert!(out.is_null());
        assert_eq!(release(left), 0);
    }
    assert_eq!(destroyed.load(Ordering::Relaxed), 1);
}

#[test]
fn counts_from_many_threads() {
    let (left, destroyed) = new();
    let at = left as usize;
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(move || {
                for _ in 0..10_000 {
                    // SAFETY: the test's own reference outlives the threads.
                    unsafe {
                        add_ref(at as *mut c_void);
                        release(at as *mut c_void);
                    }
                }
            });
        }
    });
    assert_eq!(destroyed.load(Ordering::Relaxed), 0);
    // SAFETY: the last reference.
    assert_eq!(unsafe { release(left) }, 0);
    assert_eq!(destroyed.load(Ordering::Relaxed), 1);
}

#[test]
fn factory_makes_objects() {
    let mut factory = null_mut();
    // SAFETY: valid pointers; the interfaces are used while held.
    unsafe {
        assert_eq!(get_class_object(CLASSES_HERE, &CLSID_PAIR, &IID_ICLASSFACTORY, &mut factory), S_OK);
        assert_eq!(ask(factory, &IID_IUNKNOWN), (S_OK, factory));
        assert_eq!(release(factory), 1);
        let table = (*(factory as *const Face<FactoryTable>)).table;
        let mut right = null_mut();
        assert_eq!((table.create_instance)(factory, null_mut(), &IID_RIGHT, &mut right), S_OK);
        assert_eq!(((*(right as *const Face<Table>)).table.value)(right), 8);
        assert_eq!((table.lock_server)(factory, 1), S_OK);
        assert_eq!((table.lock_server)(factory, 0), S_OK);
        // The object does not need its factory.
        assert_eq!(release(factory), 0);
        assert_eq!(release(right), 0);
    }
}

#[test]
fn factory_errors() {
    let mut out = core::ptr::dangling_mut::<c_void>();
    // SAFETY: valid pointers, or the nulls that are tested.
    unsafe {
        assert_eq!(get_class_object(CLASSES_HERE, &CLSID_PAIR, &IID_ICLASSFACTORY, null_mut()), E_POINTER);
        assert_eq!(get_class_object(CLASSES_HERE, &IID_LEFT, &IID_ICLASSFACTORY, &mut out), CLASS_E_CLASSNOTAVAILABLE);
        assert!(out.is_null());
        assert_eq!(get_class_object(CLASSES_HERE, &CLSID_PAIR, &IID_LEFT, &mut out), E_NOINTERFACE);
        assert_eq!(get_class_object(CLASSES_HERE, null(), &IID_LEFT, &mut out), E_INVALIDARG);
        assert_eq!(get_class_object(CLASSES_HERE, &CLSID_PAIR, null(), &mut out), E_INVALIDARG);
        let mut factory = null_mut();
        assert_eq!(get_class_object(CLASSES_HERE, &CLSID_PAIR, &IID_IUNKNOWN, &mut factory), S_OK);
        let table = (*(factory as *const Face<FactoryTable>)).table;
        out = factory;
        assert_eq!((table.create_instance)(factory, factory, &IID_IUNKNOWN, &mut out), CLASS_E_NOAGGREGATION);
        assert!(out.is_null());
        assert_eq!((table.create_instance)(factory, null_mut(), &CLSID_PAIR, &mut out), E_NOINTERFACE);
        assert_eq!((table.create_instance)(factory, null_mut(), null(), &mut out), E_INVALIDARG);
        assert_eq!((table.create_instance)(factory, null_mut(), &IID_LEFT, null_mut()), E_POINTER);
        assert_eq!(release(factory), 0);
    }
}

#[test]
fn memory_comes_and_goes() {
    let p = alloc(100) as *mut u8;
    assert!(!p.is_null() && p.addr().is_multiple_of(16));
    // SAFETY: 100 bytes of our own; null is allowed.
    unsafe {
        p.write_bytes(0xA5, 100);
        assert_eq!(p.add(99).read(), 0xA5);
        free(p as *mut c_void);
        free(null_mut());
    }
    assert!(alloc(usize::MAX).is_null());
}

#[test]
fn every_class_once() {
    for (i, class) in CLASSES.iter().enumerate() {
        assert!(CLASSES[..i].iter().all(|c| c.0 != class.0) && class.1.ends_with(".dll"));
    }
}
