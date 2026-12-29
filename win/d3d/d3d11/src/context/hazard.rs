//! One resource is not read and written by the same draw: what Direct3D 11
//! unbinds when a program asks for it. Measured with WARP, by subresource:
//!
//! * what is an output cannot be bound for reading: the slot becomes empty;
//! * what is bound for reading and becomes an output leaves all its slots;
//! * of two outputs the later one stays;
//! * one call that would make a resource two outputs does nothing;
//! * buffers of vertices and indices that go take their numbers with them.
//!
//! A depth view that only reads a plane is no output there.

use super::slots::Same;
use super::state::{Accesses, Given, State, part};
use crate::resource::{Buffer, Resource};
use crate::view::{AccessView, DepthView, Parts, RenderView};
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;

const WRITES: u32 = D3D11_BIND_RENDER_TARGET | D3D11_BIND_DEPTH_STENCIL | D3D11_BIND_UNORDERED_ACCESS | D3D11_BIND_STREAM_OUTPUT;
const READS: u32 = D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_VERTEX_BUFFER | D3D11_BIND_INDEX_BUFFER;
/// All of a buffer.
const BYTES: Parts = Parts { mips: [0, 1], layers: [0, 1], planes: 1 };

/// Whose storage views they are, in `State::access`.
pub const GRAPHICS: usize = 0;
pub const COMPUTE: usize = 1;

/// Some parts of a resource.
type Seen<'a> = (&'a Resource, Parts);

fn meet(a: Seen, b: Seen) -> bool {
    a.0.is(b.0) && a.1.meet(&b.1)
}

/// What a depth view writes.
fn written(view: &DepthView) -> Seen<'_> {
    let parts = view.parts();
    (&view.resource, Parts { planes: parts.planes & !view.reads_only(), ..parts })
}

fn target(view: &RenderView) -> Seen<'_> {
    (&view.resource, view.look.parts())
}

fn access(view: &AccessView) -> Seen<'_> {
    (&view.resource, view.look.parts())
}

fn is(resource: &Resource, buffer: &Held<Buffer>) -> bool {
    matches!(resource, Resource::Buffer(b) if b.same(buffer))
}

/// Width, height, layers and samples of what is drawn into.
fn shape(resource: &Resource, look: &crate::view::Look) -> [u32; 4] {
    use crate::view::Look;
    match (resource, look) {
        (Resource::Texture(t), Look::Texture { mip, layers, .. }) => {
            let [width, height, _] = t.desc.size(*mip);
            [width, height, *layers, t.desc.samples]
        }
        (_, Look::Buffer { size, .. }) => [*size as u32, 1, 1, 1],
        _ => [0; 4],
    }
}

/// Whether no two of these share a part.
fn apart<'a>(all: impl Iterator<Item = Seen<'a>> + Clone) -> bool {
    all.clone().enumerate().all(|(i, a)| all.clone().skip(i + 1).all(|b| !meet(a, b)))
}

/// What the output merger gets in one call.
pub struct Outputs {
    pub targets: Vec<Option<Held<RenderView>>>,
    pub depth: Option<Held<DepthView>>,
}

impl Outputs {
    /// Whether they go together: targets of one size, depth of that size or
    /// more, as many layers and samples, and no picture twice.
    fn agree(&self) -> bool {
        let targets = || self.targets.iter().flatten();
        let mut shapes = targets().map(|t| shape(&t.resource, &t.look));
        let Some(first) = shapes.next() else { return true };
        let deep = self.depth.as_ref().is_none_or(|d| {
            let [width, height, rest @ ..] = shape(&d.resource, &d.look);
            width >= first[0] && height >= first[1] && rest == first[2..]
        });
        deep && shapes.all(|s| s == first) && apart(targets().map(|t| target(t)))
    }
}

impl State {
    /// Whether something that is bound writes to these parts.
    pub(super) fn writes(&self, resource: &Resource, parts: &Parts) -> bool {
        if resource.bind() & WRITES == 0 {
            return false;
        }
        let seen = (resource, *parts);
        self.targets.iter().any(|(_, v)| meet(target(v), seen))
            || self.target_depth.as_ref().is_some_and(|v| meet(written(v), seen))
            || self.access.iter().any(|a| a.iter().any(|(_, v)| meet(access(v), seen)))
            || self.streams.iter().flatten().any(|b| is(resource, b))
    }

    pub(super) fn writes_buffer(&self, buffer: &Held<Buffer>) -> bool {
        buffer.desc.BindFlags & WRITES != 0 && self.writes(&Resource::Buffer(buffer.clone()), &BYTES)
    }

    /// Takes away whatever reads these parts.
    fn unread(&mut self, new: Seen) {
        if new.0.bind() & READS == 0 {
            return;
        }
        let mut changed = 0;
        for (i, stage) in self.stages_mut().iter_mut().enumerate() {
            if stage.views.clear(|v| meet((&v.resource, v.look.parts()), new)) {
                changed |= part::VIEWS << (4 * i);
            }
        }
        if let Resource::Buffer(b) = new.0 {
            let there = |bound: &Option<Held<Buffer>>| bound.as_ref().is_some_and(|v| v.same(b));
            for at in 0..D3D11_IA_VERTEX_INPUT_RESOURCE_SLOT_COUNT {
                if self.vertices.get(at).is_some_and(|v| there(&v.buffer)) {
                    self.vertices.set(at, None);
                    changed |= part::VERTICES;
                }
            }
            if there(&self.indices.buffer) {
                self.indices = Default::default();
                changed |= part::INDICES;
            }
        }
        self.changed |= changed;
    }

    /// Takes away targets that these parts are.
    fn unaim(&mut self, new: Seen) {
        if self.targets.clear(|v| meet(target(v), new)) {
            self.changed |= part::TARGETS;
        }
        if self.target_depth.as_ref().is_some_and(|v| meet((&v.resource, v.parts()), new)) {
            self.target_depth = None;
            self.changed |= part::TARGETS;
        }
    }

    /// A flip takes a back buffer out of the output merger.
    pub fn unaim_all(&mut self, resource: &Resource) {
        self.unaim((resource, Parts { mips: [0, u32::MAX], layers: [0, u32::MAX], planes: 3 }));
    }

    /// Takes away storage of one kind that these parts are.
    fn unstore(&mut self, which: usize, new: Seen) {
        if self.access[which].clear(|v| meet(access(v), new)) {
            self.changed |= [part::ACCESS, part::COMPUTE_ACCESS][which];
        }
    }

    fn unstream(&mut self, new: &Resource) {
        for stream in self.streams.iter_mut().filter(|s| s.as_ref().is_some_and(|b| is(new, b))) {
            *stream = None;
            self.changed |= part::STREAMS;
        }
    }

    /// The output merger's part of a call; None: all stays. `storage`: from
    /// which slot, and what; all others become empty. Targets and storage have
    /// the same slots: from the first one with storage on there are no targets.
    pub fn set_outputs(&mut self, outputs: Option<Outputs>, storage: Option<(u32, Vec<Option<Held<AccessView>>>)>) {
        let stored = || storage.iter().flat_map(|(_, all)| all.iter().flatten()).map(|v| access(v));
        if let Some(outputs) = &outputs {
            let drawn = outputs.targets.iter().flatten().map(|t| target(t)).chain(outputs.depth.iter().map(|d| (&d.resource, d.parts())));
            if !outputs.agree() || drawn.into_iter().any(|t| stored().any(|s| meet(t, s))) {
                return;
            }
        }
        if !apart(stored()) {
            return;
        }
        let most = storage.as_ref().filter(|(_, new)| !new.is_empty()).map_or(u32::MAX, |(first, _)| *first);
        if let Some((first, new)) = storage {
            let mut all = Accesses::default();
            for (at, view) in (first..).zip(new) {
                all.set(at, view);
            }
            // The old ones go first, or what is new would be taken for bound.
            self.access[GRAPHICS] = Accesses::default();
            for (_, view) in all.iter() {
                self.stored(GRAPHICS, view);
            }
            self.access[GRAPHICS] = all;
            self.changed |= part::ACCESS;
            for at in most..D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT {
                self.targets.set(at, None);
            }
            self.changed |= part::TARGETS;
        }
        let Some(Outputs { targets, depth }) = outputs else { return };
        for view in targets.iter().flatten() {
            let new = target(view);
            self.unread(new);
            self.unstore(GRAPHICS, new);
            self.unstore(COMPUTE, new);
            self.unstream(new.0);
        }
        if let Some(view) = &depth {
            self.unread(written(view));
        }
        let mut targets = targets.into_iter();
        for at in 0..D3D11_SIMULTANEOUS_RENDER_TARGET_COUNT {
            self.targets.set(at, targets.next().flatten().filter(|_| at < most));
        }
        self.target_depth = depth;
        self.changed |= part::TARGETS;
    }

    /// A storage view is about to be bound: what else uses its parts goes.
    fn stored(&mut self, which: usize, view: &Held<AccessView>) {
        let new = access(view);
        self.unread(new);
        self.unaim(new);
        self.unstore(1 - which, new);
        self.unstream(new.0);
    }

    pub fn set_compute_access(&mut self, first: u32, new: Given<Held<AccessView>>) {
        let new: Vec<_> = new.collect();
        if !apart(new.iter().flatten().map(|v| access(v))) {
            return;
        }
        for view in new.iter().flatten() {
            self.stored(COMPUTE, view);
            self.unstore(COMPUTE, access(view));
        }
        for (at, new) in (first..).zip(new) {
            if self.access[COMPUTE].set(at, new) {
                self.changed |= part::COMPUTE_ACCESS;
            }
        }
    }

    pub fn set_streams(&mut self, new: Given<Held<Buffer>>) {
        let new: Vec<_> = new.collect();
        let twice = |(i, b): (usize, &Option<Held<Buffer>>)| b.is_some() && new[..i].iter().any(|a| a.same(b));
        if new.iter().enumerate().any(twice) {
            return;
        }
        self.streams = Default::default();
        for (at, new) in new.into_iter().enumerate() {
            if let Some(buffer) = &new {
                let resource = Resource::Buffer(buffer.clone());
                self.unread((&resource, BYTES));
                self.unstore(GRAPHICS, (&resource, BYTES));
                self.unstore(COMPUTE, (&resource, BYTES));
            }
            self.streams[at] = new;
        }
        self.changed |= part::STREAMS;
    }
}
