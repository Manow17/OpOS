//! Differential tests of `qsort` and `bsearch` against the host's
//! `msvcrt.dll` and `ucrtbase.dll`: the same final order (including equal
//! elements) and the same comparator calls in the same order.

use super::*;
use crate::host::func;
use std::cell::RefCell;
use std::ffi::c_void;

/// An element: the sort key and where it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Item {
    key: u32,
    id: u32,
}

thread_local! {
    /// (id, id) of each comparator call.
    static CALLS: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
}

fn compare(a: &Item, b: &Item) -> i32 {
    CALLS.with(|c| c.borrow_mut().push((a.id, b.id)));
    (a.key > b.key) as i32 - (a.key < b.key) as i32
}

extern "C" fn host_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: the runtime passes pointers to elements.
    unsafe { compare(&*(a as *const Item), &*(b as *const Item)) }
}

extern "C" fn host_cmp_s(context: *mut c_void, a: *const c_void, b: *const c_void) -> i32 {
    assert_eq!(context as usize, 0x1234);
    host_cmp(a, b)
}

type Qsort = unsafe extern "C" fn(*mut c_void, usize, usize, extern "C" fn(*const c_void, *const c_void) -> i32);
type QsortS = unsafe extern "C" fn(*mut c_void, usize, usize, extern "C" fn(*mut c_void, *const c_void, *const c_void) -> i32, *mut c_void);
type Bsearch = unsafe extern "C" fn(*const c_void, *const c_void, usize, usize, extern "C" fn(*const c_void, *const c_void) -> i32) -> *mut c_void;

const DLLS: [&str; 2] = ["msvcrt.dll", "ucrtbase.dll"];

fn take_calls() -> Vec<(u32, u32)> {
    CALLS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

fn ours_sorted(items: &[Item]) -> (Vec<Item>, Vec<(u32, u32)>) {
    let mut v = items.to_vec();
    take_calls();
    // SAFETY: the vector's elements.
    unsafe {
        qsort(v.as_mut_ptr().cast(), v.len(), size_of::<Item>(), &mut |a, b| compare(&*(a as *const Item), &*(b as *const Item)));
    }
    (v, take_calls())
}

fn theirs_sorted(dll: &str, items: &[Item], with_context: bool) -> (Vec<Item>, Vec<(u32, u32)>) {
    let mut v = items.to_vec();
    take_calls();
    // SAFETY: the real signatures; the vector's elements.
    unsafe {
        if with_context {
            let f: QsortS = func(dll, "qsort_s");
            f(v.as_mut_ptr().cast(), v.len(), size_of::<Item>(), host_cmp_s, 0x1234 as *mut c_void);
        } else {
            let f: Qsort = func(dll, "qsort");
            f(v.as_mut_ptr().cast(), v.len(), size_of::<Item>(), host_cmp);
        }
    }
    (v, take_calls())
}

/// A small deterministic generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

/// Arrays of many shapes: random with few or many distinct keys, sorted,
/// reversed, constant, organ pipe, sawtooth.
fn cases() -> Vec<Vec<Item>> {
    let mut rng = Rng(7);
    let mut out = Vec::new();
    let sizes: Vec<usize> = (0..=40).chain([63, 64, 65, 100, 127, 128, 129, 255, 500, 1000, 3001]).collect();
    for &n in &sizes {
        for shape in 0..8 {
            let keys: Vec<u32> = (0..n as u32)
                .map(|i| match shape {
                    0 => rng.next() % 4,
                    1 => rng.next() % (n as u32 + 1),
                    2 => i,
                    3 => n as u32 - i,
                    4 => 5,
                    5 => i.min(n as u32 - i),
                    6 => i % 7,
                    _ => rng.next(),
                })
                .collect();
            out.push(keys.iter().enumerate().map(|(id, &key)| Item { key, id: id as u32 }).collect());
        }
    }
    out
}

#[test]
fn qsort_matches_the_runtimes() {
    for case in cases() {
        let (mine, my_calls) = ours_sorted(&case);
        assert!(mine.windows(2).all(|w| w[0].key <= w[1].key), "not sorted: {mine:?}");
        for dll in DLLS {
            let (theirs, their_calls) = theirs_sorted(dll, &case, false);
            assert_eq!(mine, theirs, "{dll}: order differs for {} elements", case.len());
            assert_eq!(my_calls, their_calls, "{dll}: comparator calls differ for {} elements", case.len());
        }
        // qsort_s (ucrtbase) is the same algorithm with a context.
        let (theirs, their_calls) = theirs_sorted("ucrtbase.dll", &case, true);
        assert_eq!((mine, my_calls), (theirs, their_calls), "qsort_s differs for {} elements", case.len());
    }
}

#[test]
fn qsort_odd_widths() {
    // Elements of 3 bytes: the first byte is the key.
    let mut rng = Rng(99);
    for n in [0usize, 1, 2, 9, 50, 333] {
        let mut a: Vec<u8> = (0..n * 3).map(|_| rng.next() as u8).collect();
        let mut b = a.clone();
        // SAFETY: n elements of 3 bytes.
        unsafe {
            qsort(a.as_mut_ptr(), n, 3, &mut |x, y| i32::from(*x) - i32::from(*y));
            extern "C" fn by_first(x: *const c_void, y: *const c_void) -> i32 {
                // SAFETY: elements of the array.
                unsafe { i32::from(*(x as *const u8)) - i32::from(*(y as *const u8)) }
            }
            let f: Qsort = func("msvcrt.dll", "qsort");
            f(b.as_mut_ptr().cast(), n, 3, by_first);
        }
        assert_eq!(a, b, "{n} elements of 3 bytes");
    }
}

#[test]
fn bsearch_matches_the_runtimes() {
    for case in cases() {
        let (sorted, _) = ours_sorted(&case);
        let max = sorted.last().map_or(0, |i| i.key);
        for key in (0..=max.min(200) + 1).chain(sorted.iter().map(|i| i.key).take(50)) {
            let k = Item { key, id: u32::MAX };
            take_calls();
            // SAFETY: the sorted vector.
            let mine = unsafe {
                bsearch((&raw const k).cast(), sorted.as_ptr().cast(), sorted.len(), size_of::<Item>(), &mut |a, b| {
                    compare(&*(a as *const Item), &*(b as *const Item))
                })
            };
            let my_calls = take_calls();
            let mine = (!mine.is_null()).then(|| (mine as usize - sorted.as_ptr() as usize) / size_of::<Item>());
            for dll in DLLS {
                // SAFETY: the real signature; the sorted vector.
                let theirs = unsafe {
                    let f: Bsearch = func(dll, "bsearch");
                    f((&raw const k).cast(), sorted.as_ptr().cast(), sorted.len(), size_of::<Item>(), host_cmp)
                };
                let their_calls = take_calls();
                let theirs = (!theirs.is_null()).then(|| (theirs as usize - sorted.as_ptr() as usize) / size_of::<Item>());
                assert_eq!(mine, theirs, "{dll}: key {key} in {} elements", sorted.len());
                assert_eq!(my_calls, their_calls, "{dll}: comparator calls for key {key} in {} elements", sorted.len());
            }
        }
    }
}
