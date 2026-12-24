//! Who read and wrote what in a list, so that a missing barrier is found.
//!
//! The rule is about data, not about "the state" of a resource, because a
//! barrier names whole textures while a list may read one mip and draw the
//! next:
//!
//! * a write is seen by the use that made it, and by the uses that barriers
//!   carried it to; any other use needs a barrier first;
//! * a write waits for earlier reads only through a barrier;
//! * shaders reach resources through heaps, where the layer does not see
//!   them. So after a barrier to a use, that use is taken as having
//!   happened, and storage as having been written;
//! * depth that is only tested may be so in the use that writes it, as in
//!   Direct3D 12: such a draw needs no barrier before one that writes, or
//!   after it. So may what is read through the root be read as storage;
//! * a barrier from a write that did not happen is a mistake, but one from
//!   storage where the list named nothing yet: a shader may have written
//!   there. One from a read
//!   that did not is none, and does nothing: a state of Direct3D 12 can be
//!   several reads at once;
//! * a list begins with everything visible: back ends drop their caches
//!   between lists.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_gputypes::{Error, Use};

/// (There are fewer than 14.)
const fn bit(u: Use) -> u16 {
    1 << u as u16
}

const WRITES: u16 = bit(Use::Target) | bit(Use::DepthWrite) | bit(Use::Storage) | bit(Use::CopyTo);

/// Whether a use writes.
pub fn writes(by: Use) -> bool {
    bit(by) & WRITES != 0
}

/// The uses a shader can read an address in the root through.
const ROOT_READS: u16 = bit(Use::Constant) | bit(Use::Sampled) | bit(Use::Storage);
/// The uses depth can be tested in.
const TESTS: u16 = bit(Use::DepthRead) | bit(Use::DepthWrite);

/// A read in one of several uses, nobody knows which: a bit of its own in
/// [`Access::read`].
const EITHER: [(u16, u16); 2] = [(1 << 14, ROOT_READS), (1 << 15, TESTS)];

/// What happened to one part of a texture, or to some bytes of a buffer.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Access {
    /// It was written, and these uses see it.
    seen: Option<u16>,
    /// Uses that read it and that no barrier has ended.
    read: u16,
}

impl Access {
    const BLANK: Access = Access { seen: None, read: 0 };

    fn blank(&self) -> bool {
        *self == Access::BLANK
    }

    /// One of the uses in `any` reads it.
    fn reads(&mut self, any: u16) -> Result<(), Error> {
        if self.seen.is_some_and(|s| s & any == 0) {
            return Err(Error::Invalid("reads what was written without a barrier between"));
        }
        self.read |= match EITHER.iter().find(|(_, uses)| *uses == any) {
            Some((mark, _)) => *mark,
            None => any & !WRITES,
        };
        Ok(())
    }

    fn writes(&mut self, by: Use) -> Result<(), Error> {
        if self.seen.is_some_and(|s| s & bit(by) == 0) {
            return Err(Error::Invalid("writes what was written in another way without a barrier between"));
        }
        // What may have been read in the use that writes needs none.
        let may_be = EITHER.iter().filter(|(_, uses)| uses & bit(by) != 0).fold(0, |all, (mark, _)| all | mark);
        if self.read & !may_be != 0 {
            return Err(Error::Invalid("writes what was read without a barrier between"));
        }
        self.read = 0;
        self.seen = Some(bit(by));
        Ok(())
    }

    fn used(&mut self, by: Use) -> Result<(), Error> {
        match by {
            Use::DepthRead => self.reads(TESTS),
            _ if writes(by) => self.writes(by),
            _ => self.reads(bit(by)),
        }
    }

    /// Whether a barrier from `before` speaks of what happened here.
    fn matches(&self, before: Use) -> bool {
        let either = EITHER.iter().any(|(mark, uses)| self.read & mark != 0 && uses & bit(before) != 0);
        either || (self.seen.unwrap_or(0) | self.read) & bit(before) != 0
    }

    /// Whether a barrier from `before` changes something here: also where
    /// only a shader can have been.
    fn meets(&self, before: Use) -> bool {
        self.matches(before) || before == Use::Storage && self.blank()
    }

    fn barrier(&mut self, before: Use, after: Use) {
        if after == Use::Common {
            *self = Access::BLANK;
            return;
        }
        if before == Use::Storage {
            self.seen = Some(bit(Use::Storage));
        }
        let ended = EITHER.iter().filter(|(_, uses)| uses & bit(before) != 0).fold(bit(before), |all, (mark, _)| all | mark);
        self.read &= !ended;
        match after {
            Use::Storage => *self = Access { seen: Some(bit(Use::Storage)), read: 0 },
            _ => {
                self.seen = self.seen.map(|s| s | bit(after));
                self.read |= bit(after) & !WRITES;
            }
        }
    }
}

const WRONG: Error = Error::Invalid("a barrier's `before` is not how the resource was used");

/// A part of a texture: plane, mip, layer.
pub type PartKey = (u8, u32, u32);

/// A texture: where it lies.
pub type TextureKey = (usize, u64);

#[derive(Default)]
struct Parts {
    /// Of the parts not named below.
    rest: Access,
    named: BTreeMap<PartKey, Access>,
}

/// Bytes of one `Memory`, by where they start; the ranges do not overlap.
#[derive(Default)]
struct Bytes(BTreeMap<u64, (u64, Access)>);

impl Bytes {
    /// Cuts a range at `at`, so that one starts there.
    fn cut(&mut self, at: u64) {
        if let Some((&start, &mut (ref mut end, access))) = self.0.range_mut(..at).next_back()
            && *end > at
        {
            let old = core::mem::replace(end, at);
            debug_assert!(start < at);
            self.0.insert(at, (old, access));
        }
    }

    /// Calls `f` for what is known within a range, then for the gaps if
    /// `gaps` says so; then joins neighbours that are the same.
    fn each(&mut self, start: u64, end: u64, gaps: bool, f: &mut dyn FnMut(&mut Access) -> Result<(), Error>) -> Result<(), Error> {
        self.cut(start);
        self.cut(end);
        let mut holes = Vec::new();
        let mut at = start;
        for (&from, (to, access)) in self.0.range_mut(start..end) {
            if from > at {
                holes.push((at, from));
            }
            at = *to;
            f(access)?;
        }
        if at < end {
            holes.push((at, end));
        }
        if gaps {
            for (from, to) in holes {
                let mut access = Access::BLANK;
                f(&mut access)?;
                if !access.blank() {
                    self.0.insert(from, (to, access));
                }
            }
        }
        self.join(start, end);
        Ok(())
    }

    fn join(&mut self, start: u64, end: u64) {
        let mut last = self.0.range(..start).next_back().map(|(&s, &(e, a))| (s, e, a));
        let mut at = start;
        while at <= end
            && let Some((&s, &(e, a))) = self.0.range(at..=end).next()
        {
            at = s + 1;
            match last {
                Some((ls, le, la)) if le == s && la == a => {
                    self.0.remove(&s);
                    self.0.insert(ls, (e, a));
                    last = Some((ls, e, a));
                }
                _ => last = Some((s, e, a)),
            }
        }
    }

    fn any(&self, start: u64, end: u64) -> impl Iterator<Item = &Access> {
        let first = self.0.range(..start).next_back().filter(move |(_, (e, _))| *e > start);
        first.into_iter().chain(self.0.range(start..end)).map(|(_, (_, a))| a)
    }
}

/// All that a list did so far. Memory is named by its place in the program.
#[derive(Default)]
pub struct Accesses {
    textures: BTreeMap<TextureKey, Parts>,
    buffers: BTreeMap<usize, Bytes>,
}

impl Accesses {
    pub fn part(&mut self, texture: TextureKey, part: PartKey, by: Use) -> Result<(), Error> {
        let parts = self.textures.entry(texture).or_default();
        let rest = parts.rest;
        parts.named.entry(part).or_insert(rest).used(by)
    }

    pub fn bytes(&mut self, memory: usize, start: u64, size: u64, by: Use) -> Result<(), Error> {
        self.buffers.entry(memory).or_default().each(start, start + size, true, &mut |a| a.used(by))
    }

    /// A shader may read these bytes through its root; how is not known. (One
    /// that writes them uses them as storage.)
    pub fn root(&mut self, memory: usize, start: u64, size: u64) -> Result<(), Error> {
        self.buffers.entry(memory).or_default().each(start, start + size, true, &mut |a| a.reads(ROOT_READS))
    }

    pub fn texture_barrier(&mut self, texture: TextureKey, before: Use, after: Use) -> Result<(), Error> {
        let parts = self.textures.entry(texture).or_default();
        let known = !parts.rest.blank() || parts.named.values().any(|a| !a.blank());
        let mut met = !known;
        for access in parts.named.values_mut().chain([&mut parts.rest]) {
            if !known || access.meets(before) {
                access.barrier(before, after);
                met = true;
            }
        }
        if met || !writes(before) { Ok(()) } else { Err(WRONG) }
    }

    pub fn buffer_barrier(&mut self, memory: usize, start: u64, size: u64, before: Use, after: Use) -> Result<(), Error> {
        let bytes = self.buffers.entry(memory).or_default();
        let end = start + size;
        let known = bytes.any(start, end).any(|a| !a.blank());
        let mut met = !known;
        bytes.each(start, end, !known || before == Use::Storage, &mut |a| {
            if !known || a.meets(before) {
                a.barrier(before, after);
                met = true;
            }
            Ok(())
        })?;
        if met || !writes(before) { Ok(()) } else { Err(WRONG) }
    }

    /// A barrier for everything the list touched.
    pub fn barrier(&mut self, before: Use, after: Use) {
        let textures = self.textures.values_mut().flat_map(|p| p.named.values_mut().chain([&mut p.rest]));
        let buffers = self.buffers.values_mut().flat_map(|b| b.0.values_mut().map(|(_, a)| a));
        textures.chain(buffers).filter(|a| a.matches(before)).for_each(|a| a.barrier(before, after));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ranges against one `Access` for each byte, over steps at random.
    #[test]
    fn ranges_are_as_single_bytes() {
        const USES: [Use; 6] = [Use::CopyTo, Use::CopyFrom, Use::Storage, Use::Vertex, Use::Constant, Use::Common];
        let mut n = crate::suite::Random(77);
        let mut errors = 0;
        for _ in 0..400 {
            let mut accesses = Accesses::default();
            let mut plain = [Access::BLANK; 64];
            for _ in 0..40 {
                let start = n.below(63);
                let size = 1 + n.below(64 - start);
                let some = &mut plain[start..start + size];
                let (one, other) = (*n.one(&USES), *n.one(&USES));
                let (result, expected) = if n.below(2) == 0 {
                    let known = some.iter().any(|a| !a.blank());
                    let expected = !known || !writes(one) || some.iter().any(|a| a.meets(one));
                    some.iter_mut().filter(|a| !known || a.meets(one)).for_each(|a| a.barrier(one, other));
                    (accesses.buffer_barrier(1, start as u64, size as u64, one, other), expected)
                } else {
                    let by = if one == Use::Common { Use::Index } else { one };
                    (accesses.bytes(1, start as u64, size as u64, by), some.iter_mut().all(|a| a.used(by).is_ok()))
                };
                assert_eq!(result.is_ok(), expected);
                if !expected {
                    errors += 1;
                    break; // a list ends at its first mistake
                }
                for (i, a) in plain.iter().enumerate() {
                    let bytes = accesses.buffers.get(&1);
                    let got = bytes.and_then(|b| b.any(i as u64, i as u64 + 1).next().copied()).unwrap_or(Access::BLANK);
                    assert_eq!(got, *a, "byte {i}");
                }
                // Neighbours that are the same are one.
                let ranges = accesses.buffers.values().flat_map(|b| b.0.iter()).collect::<Vec<_>>();
                assert!(ranges.windows(2).all(|w| w[0].1.0 < *w[1].0 || w[0].1.1 != w[1].1.1));
            }
        }
        assert!(errors > 100, "{errors}");
    }
}
