//! Barriers for contexts that have none.
//!
//! The rules are those of the layer's `access.rs`; two books are kept by them.
//! One says what really happened to each part of a texture and to each byte of
//! a buffer. The other is the layer's own, which does not see what shaders
//! reach through heaps: a barrier has to make sense there too. Both change with
//! every barrier in the same way, and a barrier is written as soon as either
//! book has nobody who may go on without.
//!
//! A layer's barrier is for a whole texture, so it may also carry parts that
//! nobody asked about; the books know, and those get their own barrier when
//! they are used in another way.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gpu::List;
use opos_gputypes::{Buffer, Command, Dimension, Memory, Texture, Use};

const fn bit(u: Use) -> u16 {
    1 << u as u16
}

const USES: [Use; 13] = [Use::Common, Use::Target, Use::DepthWrite, Use::DepthRead, Use::Sampled, Use::Storage, Use::CopyFrom, Use::CopyTo, Use::Vertex, Use::Index, Use::Constant, Use::Indirect, Use::Screen];
const WRITES: u16 = bit(Use::Target) | bit(Use::DepthWrite) | bit(Use::Storage) | bit(Use::CopyTo);
/// Depth can be tested in the use that writes it, before and after.
const TESTS: u16 = bit(Use::DepthRead) | bit(Use::DepthWrite);
/// In [`Access::read`]: it was tested, in one of the two.
const TESTED: u16 = 1 << 15;
/// What the layer sees by itself.
const SEEN: u16 = !(bit(Use::Sampled) | bit(Use::Storage) | bit(Use::Constant));

/// Which of the uses in a set a barrier to `to` names: a write rather than a
/// read, and best one in `sure`. (A use that was announced and then not made,
/// a depth test that was off, has not reached the layer.)
///
/// One from storage has the layer forget who else saw what was written, all
/// over a texture: it comes before what a command reads, and not before what it
/// writes after that, as long as another will do.
fn pick(set: u16, sure: u16, to: Use) -> Option<Use> {
    let storage_last = bit(to) & WRITES != 0;
    let writes = |u| bit(u) & WRITES != 0;
    let worth = |&u: &Use| ((u == Use::Storage) != storage_last, writes(u) && bit(u) & sure != 0, writes(u));
    USES.into_iter().filter(|&u| set & bit(u) != 0).max_by_key(worth)
}

/// The reads that a barrier from `before` waits for.
const fn ended(before: Use) -> u16 {
    if bit(before) & TESTS != 0 { bit(before) | TESTED } else { bit(before) }
}

/// What happened to a part.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Access {
    /// It was written, and these uses see it.
    seen: Option<u16>,
    /// Uses that read it and that no barrier has ended.
    read: u16,
}

impl Access {
    const BLANK: Access = Access { seen: None, read: 0 };

    /// From which use a barrier is missing before `to`; one in `sure`, if there
    /// are several.
    fn lacks(&self, to: Use, sure: u16) -> Option<Use> {
        if to == Use::Common {
            let tested = if self.read & TESTED != 0 { bit(Use::DepthRead) } else { 0 };
            return pick(self.seen.unwrap_or(0) & WRITES, sure, to).or(pick(self.read | tested, sure, to));
        }
        let enough = if to == Use::DepthRead { TESTS } else { bit(to) };
        if let Some(seen) = self.seen.filter(|s| s & enough == 0) {
            return pick(seen, sure, to);
        }
        if bit(to) & WRITES == 0 {
            return None;
        }
        let tested = if self.read & TESTED != 0 && to != Use::DepthWrite { bit(Use::DepthRead) } else { 0 };
        pick(self.read | tested, sure, to)
    }

    fn used(&mut self, by: Use) {
        if bit(by) & WRITES != 0 {
            *self = Access { seen: Some(bit(by)), read: 0 };
        } else if by != Use::Common {
            self.read |= if by == Use::DepthRead { TESTED } else { bit(by) };
        }
    }

    fn meets(&self, before: Use) -> bool {
        let tested = self.read & TESTED != 0 && TESTS & bit(before) != 0;
        tested || (self.seen.unwrap_or(0) | self.read) & bit(before) != 0 || before == Use::Storage && *self == Access::BLANK
    }

    fn barrier(&mut self, before: Use, after: Use) {
        if after == Use::Common {
            *self = Access::BLANK;
            return;
        }
        if before == Use::Storage {
            self.seen = Some(bit(Use::Storage));
        }
        self.read &= !ended(before);
        if after == Use::Storage {
            *self = Access { seen: Some(bit(Use::Storage)), read: 0 };
            return;
        }
        self.seen = self.seen.map(|s| s | bit(after));
        self.read |= bit(after) & !WRITES;
    }
}

/// The two books on one part.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Both {
    real: Access,
    layer: Access,
    /// Depth and stencil are parts of their own to the layer, and a use may be
    /// of one alone; nobody says which. So where there are two, this is all
    /// that the one left out may have been through.
    other: Option<Access>,
}

impl Both {
    fn lacks(&self, to: Use) -> Option<Use> {
        let sure = self.real.seen.unwrap_or(0);
        let left_out = || self.other.and_then(|o| Access { seen: None, ..o }.lacks(to, sure));
        self.layer.lacks(to, sure).or_else(|| self.real.lacks(to, sure)).or_else(left_out)
    }

    fn used(&mut self, by: Use) {
        self.real.used(by);
        if bit(by) & SEEN != 0 {
            self.layer.used(by);
            if let Some(other) = &mut self.other {
                let seen = other.seen;
                other.used(by);
                other.seen = other.seen.map(|s| s | seen.unwrap_or(0));
            }
        }
    }
}

/// A barrier over all parts of a texture, or over some bytes. For the layer it
/// is for all parts that were used so, or for all where it knows of nothing.
///
/// Really too, but the command to come may have used parts that are not
/// `wanted` already, and that is no use before the barrier: what they read
/// stays read, and what they stored is seen by nobody new.
fn barrier(parts: &mut [Both], wanted: impl Fn(usize) -> bool, before: Use, after: Use) {
    let known = parts.iter().any(|p| p.layer != Access::BLANK);
    for (i, Both { real, layer, other }) in parts.iter_mut().enumerate() {
        for book in [Some(&mut *layer), other.as_mut()].into_iter().flatten().filter(|b| !known || b.meets(before)) {
            book.barrier(before, after);
        }
        let wanted = wanted(i);
        let stored = before == Use::Storage && !matches!(after, Use::Storage | Use::Common);
        if real.seen.is_some_and(|seen| seen & bit(before) == 0) {
            // What was written has not got there; a test may still end.
            real.read &= if wanted { !ended(before) } else { u16::MAX };
        } else if real.meets(before) && (wanted || !stored) {
            // Other reads are not waited for, whatever the layer makes of it.
            let reads = if wanted { real.read & !ended(before) } else { real.read };
            real.barrier(before, after);
            real.read = if wanted { real.read | reads } else { reads };
        }
    }
}

/// Of a texture, mip after mip in layer after layer; a single one if all are alike.
struct Parts {
    texture: Texture,
    parts: Vec<Both>,
}

impl Parts {
    fn used(&mut self, list: &mut List, mips: [u32; 2], layers: [u32; 2], to: Use) {
        let d = &self.texture.desc;
        // A volume's slices are one part.
        let (volume, all) = (d.dimension == Dimension::D3, [d.mips, if d.dimension == Dimension::D3 { 1 } else { d.layers }]);
        let range = |[first, count]: [u32; 2], all: u32| first.min(all)..first.saturating_add(count).min(all);
        let (mips, layers) = (range(mips, all[0]), if volume { 0..1 } else { range(layers, all[1]) });
        let whole = mips.len() as u32 == all[0] && layers.len() as u32 == all[1];
        if self.parts.len() == 1 && !whole {
            self.parts = vec![self.parts[0]; (all[0] * all[1]) as usize];
        }
        let one = self.parts.len() == 1;
        let wanted = |i: usize| one || mips.contains(&(i as u32 % all[0])) && layers.contains(&(i as u32 / all[0]));
        for i in (0..self.parts.len()).filter(|&i| wanted(i)) {
            while let Some(before) = self.parts[i].lacks(to) {
                // Another part may be what this command copies from, and one
                // from storage has the layer forget that it can.
                let copies = || self.parts.iter().enumerate().any(|(i, p)| !wanted(i) && p.real.read & bit(Use::CopyFrom) != 0);
                let after = if before == Use::Storage && to == Use::CopyTo && copies() { Use::CopyFrom } else { to };
                list.push(Command::Barrier { buffer: None, texture: Some(self.texture.clone()), before, after });
                barrier(&mut self.parts, wanted, before, after);
            }
        }
        // The layer does not see what a shader stores, and takes every part it
        // knows nothing of for stored to when a barrier says so. That is said
        // now, once, while no use of another part waits for its command.
        if to == Use::Storage && !one && self.parts.iter().any(|p| p.layer == Access::BLANK) {
            list.push(Command::Barrier { buffer: None, texture: Some(self.texture.clone()), before: Use::Storage, after: Use::Storage });
            let blank = self.parts.iter_mut().map(|p| &mut p.layer).filter(|a| a.meets(Use::Storage));
            blank.for_each(|a| a.barrier(Use::Storage, Use::Storage));
        }
        self.parts.iter_mut().enumerate().filter(|(i, _)| wanted(*i)).for_each(|(_, p)| p.used(to));
        if self.parts.len() > 1 && whole && self.parts.iter().all(|p| *p == self.parts[0]) {
            self.parts.truncate(1);
        }
    }
}

/// Of a memory's bytes: where a range starts, and its end.
struct Bytes {
    memory: Arc<Memory>,
    ranges: BTreeMap<u64, (u64, Both)>,
}

impl Bytes {
    /// Has a range start at `at` if one lies there.
    fn cut(&mut self, at: u64) {
        if let Some((_, (end, both))) = self.ranges.range_mut(..at).next_back()
            && *end > at
        {
            let right = (core::mem::replace(end, at), *both);
            self.ranges.insert(at, right);
        }
    }

    fn used(&mut self, list: &mut List, start: u64, end: u64, to: Use) {
        self.cut(start);
        self.cut(end);
        let mut at = start;
        while at < end {
            let next = self.ranges.range(at..end).next().map(|(&s, &(e, both))| (s, e, both));
            // A gap up to the next range, or that range.
            let (until, mut both) = match next {
                Some((s, e, both)) if s == at => (e, both),
                next => (next.map_or(end, |(s, ..)| s), Both::default()),
            };
            while let Some(before) = both.lacks(to) {
                let buffer = Buffer { memory: self.memory.clone(), offset: at, size: until - at };
                list.push(Command::Barrier { buffer: Some(buffer), texture: None, before, after: to });
                barrier(core::slice::from_mut(&mut both), |_| true, before, to);
            }
            both.used(to);
            self.ranges.insert(at, (until, both));
            at = until;
        }
        self.join(start, end);
    }

    /// Makes one of neighbours that are alike, from the one before `start` to
    /// the one at `end`.
    fn join(&mut self, start: u64, end: u64) {
        let mut last = self.ranges.range(..start).next_back().map_or(start, |(&s, _)| s);
        while last < end
            && let Some((&next, &(until, both))) = self.ranges.range(last + 1..=end).next()
        {
            match self.ranges.get_mut(&last) {
                Some((e, b)) if *e == next && *b == both => {
                    *e = until;
                    self.ranges.remove(&next);
                }
                _ => last = next,
            }
        }
    }
}

/// Writes the barriers of a context that has none (Direct3D 9 to 11).
///
/// Tell it every use before the command that makes it, and only what the list
/// then does: `Target` for a draw that has it as a target, `Sampled` and
/// `Storage` for what the shaders may reach. `Common` is for the end of a list.
/// The books are of one list: every list begins with everything visible.
///
/// **Order matters** for a command with several uses. It has one call for each,
/// all of them before the command:
///
/// 1. what is storage,
/// 2. what it reads,
/// 3. what else it writes: targets, depth, where a copy goes.
///
/// A barrier is for a whole texture, and one to storage takes back what others
/// of the same command were just allowed. In another order the layer refuses the
/// list, or a read does not wait for what was stored. Nothing notices it here.
#[derive(Default)]
pub struct Tracker {
    textures: BTreeMap<(usize, u64), Parts>,
    buffers: BTreeMap<usize, Bytes>,
    /// Something was stored to since the last barrier between two such uses.
    stored: bool,
}

impl Tracker {
    /// `mips` and `layers`: the first, and how many.
    pub fn texture(&mut self, list: &mut List, texture: &Texture, mips: [u32; 2], layers: [u32; 2], to: Use) {
        let key = (Arc::as_ptr(&texture.memory) as usize, texture.offset);
        self.stored |= to == Use::Storage;
        let new = || {
            let other = texture.layout.stencil.is_some().then_some(Access::BLANK);
            Parts { texture: texture.clone(), parts: vec![Both { other, ..Both::default() }] }
        };
        let parts = self.textures.entry(key).or_insert_with(new);
        parts.used(list, mips, layers, to);
    }

    pub fn buffer(&mut self, list: &mut List, buffer: &Buffer, to: Use) {
        let Some(end) = buffer.offset.checked_add(buffer.size).filter(|_| buffer.size > 0) else { return };
        self.stored |= to == Use::Storage;
        let bytes = self.buffers.entry(Arc::as_ptr(&buffer.memory) as usize).or_insert_with(|| Bytes { memory: buffer.memory.clone(), ranges: BTreeMap::new() });
        bytes.used(list, buffer.offset, end, to);
    }

    /// Between two uses as storage; a program may ask for none.
    pub fn storage(&mut self, list: &mut List) {
        if !core::mem::take(&mut self.stored) {
            return;
        }
        list.push(Command::Barrier { buffer: None, texture: None, before: Use::Storage, after: Use::Storage });
        // What only read in between still has to be waited for, whatever the
        // layer's book says.
        let textures = self.textures.values_mut().flat_map(|t| &mut t.parts);
        let buffers = self.buffers.values_mut().flat_map(|b| b.ranges.values_mut().map(|(_, both)| both));
        let stored = |a: &Access| (a.seen.unwrap_or(0) | a.read) & bit(Use::Storage) != 0;
        textures.chain(buffers).map(|p| &mut p.layer).filter(|a| stored(a)).for_each(|a| a.barrier(Use::Storage, Use::Storage));
    }

    /// The list is at its end; the next one begins with nothing to wait for.
    pub fn submitted(&mut self) {
        *self = Tracker::default();
    }
}

#[cfg(test)]
mod tests;
