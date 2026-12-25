//! What an operation reads, gives and nests, for whoever walks a shader.

use opos_gputypes::shader::*;

/// Calls `f` for each value `op` reads. Of a Store the first `count` values
/// are read; the others mean nothing.
pub fn uses(op: &Op, f: &mut dyn FnMut(Value)) {
    uses_mut(&mut op.clone(), &mut |v| f(*v));
}

/// The same, to put others in their place.
pub fn uses_mut(op: &mut Op, f: &mut dyn FnMut(&mut Value)) {
    match op {
        Op::Const(..) | Op::Emit(_) | Op::Cut(_) | Op::InputAt { at: At::Centroid | At::Vertex(_), .. } | Op::Input { .. } | Op::System(_) | Op::RootWord(_) | Op::Get(_) | Op::Barrier { .. } | Op::Loop(_) | Op::Break | Op::Continue | Op::Return => {}
        Op::Unary(_, a) | Op::Convert(_, _, a) | Op::Output { value: a, .. } | Op::Set(_, a) | Op::Slope { value: a, .. } | Op::Discard(a) | Op::Ballot(a) | Op::If { on: a, .. } | Op::InputOf { vertex: a, .. } | Op::PointOf { point: a, .. } | Op::InputAt { at: At::Sample(a), .. } => f(a),
        Op::Binary(_, a, b) | Op::Compare(_, a, b) | Op::InputAt { at: At::Offset(a, b), .. } | Op::ReadLane { value: a, lane: b } => [a, b].into_iter().for_each(f),
        Op::Ternary(_, a, b, c) | Op::Select(a, b, c) => [a, b, c].into_iter().for_each(f),
        Op::Load { from, at } => {
            place(from, f);
            f(at);
        }
        Op::Store { to, at, values, count } => {
            place(to, f);
            f(at);
            values.iter_mut().take(usize::from(*count)).for_each(f);
        }
        Op::Atomic { on, at, value, compare, .. } => {
            place(on, f);
            f(at);
            f(value);
            compare.iter_mut().for_each(f);
        }
        Op::Sample { view, sampler, at, lod, least, compare, .. } => {
            f(&mut view.index);
            f(&mut sampler.index);
            at.iter_mut().for_each(&mut *f);
            match lod {
                Lod::Auto => {}
                Lod::Bias(v) | Lod::Exact(v) => f(v),
                Lod::Gradient(x, y) => x.iter_mut().chain(y).for_each(&mut *f),
            }
            least.iter_mut().for_each(&mut *f);
            compare.iter_mut().for_each(f);
        }
        Op::Gather { view, sampler, at, compare, .. } => {
            f(&mut view.index);
            f(&mut sampler.index);
            at.iter_mut().chain(compare).for_each(f);
        }
        Op::Fetch { view, at, lod, sample } => {
            f(&mut view.index);
            at.iter_mut().chain([lod, sample]).for_each(f);
        }
        Op::Write { view, at, values } => {
            f(&mut view.index);
            at.iter_mut().chain(values).for_each(f);
        }
        Op::AtomicTexel { view, at, value, compare, .. } => {
            f(&mut view.index);
            at.iter_mut().chain([value]).chain(compare).for_each(f);
        }
        Op::Samples { view } => view.iter_mut().for_each(|b| f(&mut b.index)),
        Op::Counter { view, .. } => f(&mut view.index),
        Op::Size { view, lod } => {
            f(&mut view.index);
            f(lod);
        }
        Op::LodOf { view, sampler, at, slopes } => {
            f(&mut view.index);
            f(&mut sampler.index);
            at.iter_mut().chain(slopes.iter_mut().flatten().flatten()).for_each(f);
        }
    }
}

fn place(p: &mut Place, f: &mut dyn FnMut(&mut Value)) {
    if let Place::View(b) = p {
        f(&mut b.index);
    }
}

/// The blocks inside `op`, in the order they are written.
pub fn blocks(op: &Op) -> impl Iterator<Item = Block> + use<> {
    let (a, b) = match *op {
        Op::If { then, other, .. } => (Some(then), other),
        Op::Loop(b) => (Some(b), None),
        _ => (None, None),
    };
    a.into_iter().chain(b)
}
