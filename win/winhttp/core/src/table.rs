//! Handles: numbers that stand for objects until they are closed. A closed
//! one is not given again soon.

use crate::lock::Lock;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// Slots, and the bits of a handle that count how often one was used.
const SLOTS: usize = 1 << 16;
const TIMES: usize = 1 << 12;

type Slot<T> = (usize, Option<Arc<T>>);

pub struct Table<T>(Lock<Vec<Slot<T>>>);

impl<T> Table<T> {
    pub const fn new() -> Table<T> {
        Table(Lock::new(Vec::new()))
    }

    /// A handle for `object`; None when there are too many.
    pub fn insert(&self, object: Arc<T>) -> Option<usize> {
        let mut all = self.0.lock();
        let at = all.iter().position(|s| s.1.is_none()).or_else(|| {
            // One more slot would not fit into a handle.
            (all.len() < SLOTS).then(|| {
                all.push((0, None));
                all.len() - 1
            })
        })?;
        let times = all[at].0 % TIMES + 1;
        all[at] = (times, Some(object));
        Some((times * SLOTS + at) * 4)
    }

    fn find(all: &mut [Slot<T>], handle: usize) -> Option<&mut Option<Arc<T>>> {
        let (times, object) = all.get_mut(handle / 4 % SLOTS)?;
        (handle.is_multiple_of(4) && *times == handle / 4 / SLOTS).then_some(object)
    }

    pub fn get(&self, handle: usize) -> Option<Arc<T>> {
        Self::find(&mut self.0.lock(), handle)?.clone()
    }

    /// Takes the handle back; the object lives on while it is used.
    pub fn remove(&self, handle: usize) -> Option<Arc<T>> {
        Self::find(&mut self.0.lock(), handle)?.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles() {
        let t = Table::new();
        let (a, b) = (t.insert(Arc::new(1)).unwrap(), t.insert(Arc::new(2)).unwrap());
        assert_eq!((t.get(a).as_deref(), t.get(b).as_deref(), t.get(0), t.get(a + 1), t.get(usize::MAX)), (Some(&1), Some(&2), None, None, None));
        assert_eq!((t.remove(a).as_deref(), t.remove(a), t.get(a)), (Some(&1), None, None));
        let c = t.insert(Arc::new(3)).unwrap();
        assert!(c != a && t.get(a).is_none() && t.get(c).as_deref() == Some(&3));
    }

    #[test]
    fn they_run_out() {
        let one = Arc::new(1);
        let mut all: Vec<Slot<i32>> = (1..SLOTS).map(|_| (1, Some(one.clone()))).collect();
        all[0].1 = Some(Arc::new(5));
        let t = Table(Lock::new(all));
        let last = t.insert(Arc::new(2)).unwrap();
        assert_eq!(t.get(last).as_deref(), Some(&2));
        for _ in 0..2 {
            assert_eq!(t.insert(Arc::new(3)), None);
        }
        assert_eq!(t.0.lock().len(), SLOTS);
        assert_eq!(t.get(SLOTS * 4).as_deref(), Some(&5));
        t.remove(last).unwrap();
        assert!(t.insert(Arc::new(4)).is_some());
    }
}
