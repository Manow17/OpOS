//! Numbered places of one kind that a program binds things to.

use opos_d3d_abi::{Held, Object};

/// Whether two things are bound alike.
pub trait Same {
    fn same(&self, other: &Self) -> bool;
}

impl<T: Object> Same for Held<T> {
    fn same(&self, other: &Held<T>) -> bool {
        core::ptr::eq(&**self, &**other)
    }
}

impl<T: Same> Same for Option<T> {
    fn same(&self, other: &Option<T>) -> bool {
        match (self, other) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        }
    }
}

/// `N` places, of which mostly the first few are taken.
pub struct Slots<T, const N: usize> {
    all: [Option<T>; N],
    /// Behind the last one that is taken.
    end: usize,
}

impl<T, const N: usize> Default for Slots<T, N> {
    fn default() -> Slots<T, N> {
        Slots { all: [const { None }; N], end: 0 }
    }
}

impl<T: Same, const N: usize> Slots<T, N> {
    pub fn get(&self, at: u32) -> Option<&T> {
        self.all.get(at as usize)?.as_ref()
    }

    /// Whether that changed anything.
    pub fn set(&mut self, at: u32, new: Option<T>) -> bool {
        let at = at as usize;
        if self.all[at].same(&new) {
            return false;
        }
        let taken = new.is_some();
        self.all[at] = new;
        if taken {
            self.end = self.end.max(at + 1);
        } else if at + 1 == self.end {
            self.end = self.all[..at].iter().rposition(Option::is_some).map_or(0, |last| last + 1);
        }
        true
    }

    /// Those that are taken, with their numbers.
    pub fn iter(&self) -> impl Iterator<Item = (u32, &T)> {
        self.all[..self.end].iter().enumerate().filter_map(|(i, t)| Some((i as u32, t.as_ref()?)))
    }

    /// Empties those that `gone` says; whether there were any.
    pub fn clear(&mut self, gone: impl Fn(&T) -> bool) -> bool {
        let mut any = false;
        for at in (0..self.end).rev() {
            if self.all[at].as_ref().is_some_and(&gone) {
                any |= self.set(at as u32, None);
            }
        }
        any
    }
}

impl<T: Clone, const N: usize> Clone for Slots<T, N> {
    fn clone(&self) -> Slots<T, N> {
        let mut new = Slots { end: self.end, ..Slots::default() };
        new.all[..self.end].clone_from_slice(&self.all[..self.end]);
        new
    }
}
