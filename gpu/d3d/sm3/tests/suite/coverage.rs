//! Which of all there is in bytecode the cases held against Windows reach.

use crate::common::noted;
use crate::{arith, flow, old, stage, texture};
use opos_gputypes::shader::Stage;
use opos_sm3::{Comparison, File, Modifier, Op, Shape, decode};
use std::collections::BTreeSet;

/// Those whose cases have bytecode.
pub const TESTS: &[fn()] = &[
    arith::pixels_calculate,
    arith::vertices_calculate,
    flow::open_questions,
    flow::vertices_flow,
    flow::pixels_flow,
    old::vertices_calculate,
    old::vertices_give,
    old::pixels_calculate,
    stage::fog,
    stage::points_have_sizes,
    stage::pixels_know_their_place,
    stage::depths_are_written,
    stage::outputs_are_addressed,
    stage::stages_are_joined,
    texture::pixels_read,
    texture::vertices_read,
    texture::old_pixels_read,
];

/// Models that do an instruction their own way: vertex shaders 1 and later
/// ones, pixel shaders 1.1 to 1.3, 1.4, 2 and 3.
fn group(pixel: bool, model: u8) -> &'static str {
    match (pixel, model) {
        (false, 0x11) => "vs 1",
        (false, _) => "vs 2 and 3",
        (true, ..0x14) => "ps 1.1 to 1.3",
        (true, 0x14) => "ps 1.4",
        _ => "ps 2 and 3",
    }
}

#[test]
fn nothing_is_left_out() {
    let mut open: BTreeSet<(&str, String)> = BTreeSet::new();
    for (pixel, models) in [(false, &[0x11, 0x20, 0x21, 0x30][..]), (true, &[0x11, 0x12, 0x13, 0x14, 0x20, 0x21, 0x30])] {
        for &model in models {
            open.extend(Op::ALL.iter().filter(|op| op.exists(pixel, model)).map(|op| (group(pixel, model), format!("{op:?}"))));
        }
    }
    let all = |list: &mut dyn Iterator<Item = String>| list.collect::<Vec<_>>();
    open.extend(all(&mut Modifier::ALL.iter().map(|m| format!("{m:?}"))).into_iter().map(|m| ("modifier", m)));
    open.extend(all(&mut Comparison::ALL.iter().map(|c| format!("{c:?}"))).into_iter().map(|c| ("comparison", c)));
    open.extend(all(&mut Shape::ALL.iter().map(|s| format!("{s:?}"))).into_iter().map(|s| ("texture", s)));
    open.extend((-3..=3).map(|n: i8| ("times two to the", n.to_string())));
    open.extend([File::Const, File::Input, File::Output].map(|f| ("addressed", format!("{f:?}"))));
    open.extend([File::Address, File::Loop].map(|f| ("address in", format!("{f:?}"))));
    open.extend(["saturated", "in part", "together", "predicated", "projected", "biased"].map(|w| ("result", w.to_string())));

    for case in noted(TESTS) {
        for words in [&case.vertex, &case.pixel].into_iter().flatten() {
            let listing = decode(words).unwrap();
            let kind = group(listing.stage == Stage::Pixel, listing.model);
            for i in &listing.code {
                let mut seen = |what: &'static str, which: String| {
                    open.remove(&(what, which));
                };
                seen(kind, format!("{:?}", i.op));
                let relative = i.src.iter().map(|s| (s.file, s.relative)).chain(i.dst.iter().map(|d| (d.file, d.relative)));
                for (file, by) in relative.filter_map(|(f, r)| Some((f, r?))) {
                    seen("addressed", format!("{file:?}"));
                    seen("address in", format!("{:?}", by.file));
                }
                for s in i.src.iter().chain(&i.predicate) {
                    seen("modifier", format!("{:?}", s.modifier));
                }
                if let opos_sm3::Extra::Texture(shape) = i.extra {
                    seen("texture", format!("{shape:?}"));
                }
                if matches!(i.op, Op::IfC | Op::BreakC | Op::SetP) {
                    seen("comparison", Comparison::from_code(i.control.into()).map_or(String::new(), |c| format!("{c:?}")));
                }
                if let Some(d) = i.dst {
                    seen("times two to the", d.shift.to_string());
                    for (on, what) in [(d.saturate, "saturated"), (d.mask != 15, "in part")] {
                        if on {
                            seen("result", what.into());
                        }
                    }
                }
                for (on, what) in [(i.together, "together"), (i.predicate.is_some(), "predicated"), (i.op == Op::Tex && i.control == 1, "projected"), (i.op == Op::Tex && i.control == 2, "biased")] {
                    if on {
                        seen("result", what.into());
                    }
                }
            }
        }
    }
    assert!(open.is_empty(), "no case has {open:#?}");
}
