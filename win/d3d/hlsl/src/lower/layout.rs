//! Where the numbers of a value lie in memory, leaf by leaf.

use crate::check::bind;
use crate::types::{Scalar, Shape, Ty, Type, Types};
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Of constant buffers.
    Constant,
    /// Of structured and raw buffers and of what a group shares.
    Tight,
    /// Of the shader's own memory: each vector, each row of a matrix has
    /// sixteen bytes of its own (32 with three or four doubles).
    Rows,
}

fn rows(bytes: u32) -> u32 {
    bytes.div_ceil(16) * 16
}

/// From one row of a matrix to the next, and from one column to the next;
/// None: their place cannot be worked out for a row that is not known.
pub fn steps(layout: Layout, s: Scalar, shape: Shape) -> (Option<u32>, u32) {
    let Shape::Matrix { rows: r, columns: c, row } = shape else { return (None, s.bytes()) };
    match layout {
        Layout::Rows => (Some(rows(u32::from(c) * s.bytes())), s.bytes()),
        Layout::Constant if row => (Some(bind::line_stride(s, c.into())), s.bytes()),
        Layout::Constant => (None, bind::line_stride(s, r.into())),
        Layout::Tight if row => (Some(u32::from(c) * s.bytes()), s.bytes()),
        Layout::Tight => (Some(s.bytes()), u32::from(r) * s.bytes()),
    }
}

/// From one element of an array to the next.
pub fn stride(types: &Types, layout: Layout, of: Ty) -> u32 {
    match layout {
        Layout::Constant => bind::stride(types, of),
        Layout::Tight => bind::tight(types, of).0,
        Layout::Rows => size(types, of),
    }
}

/// Bytes in the shader's own memory.
pub fn size(types: &Types, t: Ty) -> u32 {
    match types.get(t) {
        Type::Number(s, Shape::Matrix { rows: r, columns: c, .. }) => u32::from(r) * rows(u32::from(c) * s.bytes()),
        Type::Number(s, shape) => rows(shape.count() as u32 * s.bytes()),
        Type::Array(of, n) => size(types, of).saturating_mul(n),
        Type::Struct(_) => types.members(t).iter().fold(0, |sum, m| sum + size(types, m.ty)),
        _ => 16,
    }
}

/// Where the members of a struct begin.
pub fn members(types: &Types, layout: Layout, t: Ty) -> Vec<u32> {
    match layout {
        Layout::Constant => bind::members(types, t),
        Layout::Tight => bind::tight_members(types, t),
        Layout::Rows => {
            let mut at = 0;
            let place = |m: &crate::types::Member| {
                let here = at;
                at += size(types, m.ty);
                here
            };
            types.members(t).iter().map(place).collect()
        }
    }
}

/// The byte of one leaf in a constant buffer.
pub fn byte(types: &Types, t: Ty, leaf: u32) -> u32 {
    match types.get(t) {
        Type::Array(of, _) => {
            let each = types.leaves(of).max(1);
            leaf / each * stride(types, Layout::Constant, of) + byte(types, of, leaf % each)
        }
        Type::Struct(_) => {
            let mut left = leaf;
            for (m, first) in types.members(t).iter().zip(members(types, Layout::Constant, t)) {
                let leaves = types.leaves(m.ty);
                if left < leaves {
                    return first + byte(types, m.ty, left);
                }
                left -= leaves;
            }
            0
        }
        _ => {
            let mut all = Vec::new();
            leaves(types, Layout::Constant, t, 0, &mut all);
            all.get(leaf as usize).copied().unwrap_or(0)
        }
    }
}

/// The byte of each leaf.
pub fn leaves(types: &Types, layout: Layout, t: Ty, at: u32, to: &mut Vec<u32>) {
    match types.get(t) {
        Type::Number(s, shape @ Shape::Matrix { rows: r, columns: c, .. }) => {
            let (down, right) = match steps(layout, s, shape) {
                (Some(down), right) => (down, right),
                (None, right) => (s.bytes(), right),
            };
            for y in 0..u32::from(r) {
                to.extend((0..u32::from(c)).map(|x| at + y * down + x * right));
            }
        }
        Type::Number(s, shape) => to.extend((0..shape.count() as u32).map(|k| at + k * s.bytes())),
        Type::Array(of, n) => {
            let step = stride(types, layout, of);
            (0..n).for_each(|k| leaves(types, layout, of, at + k * step, to));
        }
        Type::Struct(_) => {
            for (m, first) in types.members(t).iter().zip(members(types, layout, t)) {
                leaves(types, layout, m.ty, at + first, to);
            }
        }
        Type::Object(_) => to.push(at),
        _ => {}
    }
}
