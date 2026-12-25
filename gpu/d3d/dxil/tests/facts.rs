//! What a shader says of itself, and what becomes of one whose caller has no
//! place for what it needs.

mod common;

use common::{bindings, entries, places};
use opos_dxil::{Program, parse};
use opos_gputypes::Topology;
use opos_gputypes::front::{Class, Facts, Kind, Places, Refused, Where, needs, slot};
use opos_gputypes::shader::{Domain, Partition, Primitive, Shape, Stage, TessOutput};

fn program(name: &str, stage: usize) -> Program {
    parse(&entries().iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).shaders[stage]).unwrap()
}

fn shape(name: &str) -> (Shape, Option<Shape>) {
    let front = program(name, 0).translate(&places(&bindings(), true)).unwrap();
    (front.shader.shape, front.patch.map(|p| p.shape))
}

/// Name, index, register, mask, slot.
fn elements(list: &[opos_gputypes::front::Semantic]) -> Vec<(&str, u32, u32, u8, u32)> {
    list.iter().map(|s| (&*s.name, s.index, s.register, s.mask, s.slot)).collect()
}

#[test]
fn a_geometry_shader() {
    let p = program("only/geometry", 0);
    let f: &Facts = p.facts();
    assert_eq!((f.stage, f.model), (Stage::Geometry, [6, 0]));
    assert_eq!(elements(&f.inputs)[..2], [("SV_Position", 0, 0, 15, slot::POSITION), ("U", 0, 1, 3, 1)]);
    let streams: Vec<(&str, u8, u32)> = f.outputs.iter().map(|s| (&*s.name, s.stream, s.slot)).collect();
    assert_eq!(streams, [("SV_Position", 0, slot::POSITION), ("U", 0, 1), ("SV_Position", 1, slot::STREAM + slot::POSITION), ("N", 1, slot::STREAM + 1)]);
    assert_eq!(shape("only/geometry"), (Shape::Geometry { input: Primitive::Triangle, output: Topology::Points, most: 8, instances: 2 }, None));
}

#[test]
fn hull_and_domain() {
    let p = program("only/hull", 0);
    assert_eq!(p.facts().stage, Stage::Hull);
    let factors: Vec<(&str, u32)> = p.facts().patch.iter().map(|s| (&*s.name, s.slot)).collect();
    assert_eq!(factors[..4], [("SV_TessFactor", slot::EDGES), ("SV_TessFactor", slot::EDGES), ("SV_TessFactor", slot::EDGES), ("SV_InsideTessFactor", slot::INSIDE)]);
    let (Shape::Hull { input: 3, output: 3, tess }, Some(Shape::Patch { input: 3, output: 3, points })) = shape("only/hull") else { panic!("another shape") };
    assert_eq!((tess.domain, tess.partition, tess.output, tess.most), (Domain::Triangle, Partition::Odd, TessOutput::Clockwise, 16.0));
    // Its patch function reads x and y.
    assert_eq!(points[slot::POSITION as usize].mask, 3);

    let p = program("only/domain", 0);
    assert_eq!(p.facts().stage, Stage::Domain);
    assert_eq!(p.facts().patch.last().map(|s| &*s.name), Some("X"));
    let (Shape::Domain { domain: Domain::Triangle, count: 3, points }, None) = shape("only/domain") else { panic!("another shape") };
    assert_eq!((points[1].mask, points[slot::POSITION as usize].mask), (3, 15));
}

#[test]
fn resources_and_needs() {
    let find = |name: &str, class, first| program(name, 0).facts().resources.iter().find(|r| (r.class, r.first) == (class, first)).unwrap_or_else(|| panic!("{name}: no {class:?} {first}")).kind;
    assert_eq!(find("buffer/status", Class::View, 0), Kind::Raw);
    assert_eq!(find("buffer/status", Class::View, 1), Kind::Structured { stride: 32 });
    assert_eq!(find("buffer/status", Class::View, 3), Kind::Buffer);
    assert_eq!(find("texture/compare", Class::Sampler, 2), Kind::Sampler { compare: true });
    assert_eq!(find("texture/squares", Class::Sampler, 0), Kind::Sampler { compare: false });
}

#[test]
fn needs_of_shaders() {
    for (name, need) in [
        ("math/double", needs::DOUBLES),
        ("int/wide", needs::INT64),
        ("wave/all", needs::WAVES),
        ("buffer/atomic64", needs::INT64_ATOMICS),
        ("texture/heap", needs::HEAP),
        ("buffer/status", needs::TILED),
    ] {
        assert_eq!(program(name, 0).facts().needs & need, need, "{name}");
    }
    for (name, need) in [("draw/ordered", needs::ORDERED), ("draw/stencil", needs::STENCIL), ("draw/corners", needs::BARYCENTRICS), ("draw/depth_above", needs::DEPTH_MORE), ("draw/depth_below", needs::DEPTH_LESS)] {
        assert_eq!(program(name, 1).facts().needs & need, need, "{name}");
    }
    let denormals: Vec<bool> = entries().iter().filter(|e| e.name == "math/denormal").map(|e| parse(&e.shaders[0]).unwrap().facts().needs & needs::DENORMALS != 0).collect();
    assert_eq!(denormals, [false, true, false]);
}

#[test]
fn what_has_no_place_is_refused() {
    let all = bindings();
    let whole = places(&all, true);
    let refused = |name: &str, places: &Places| program(name, 0).translate(places).map(|_| ()).unwrap_err();
    assert_eq!(refused("math/double", &Places { bindings: &[], ..whole }), Refused::Unbound(Class::Access, 0, 0));
    assert_eq!(refused("math/double", &Places { bindings: &all[2..], ..whole }), Refused::Unbound(Class::View, 0, 0));
    assert_eq!(refused("memory/tables", &Places { data: None, ..whole }), Refused::Unsupported("a table of constants without a place for it"));
    assert_eq!(refused("texture/heap", &Places { zero: None, ..whole }), Refused::Unsupported("the heaps by number without a place for them"));
    // A texture cannot be a buffer's address.
    let mut wrong = all.clone();
    wrong[1].to = Where::Address { word: 12, bytes: 0 };
    assert_eq!(refused("texture/load", &Places { bindings: &wrong, ..whole }), Refused::Unsupported("a texture or typed buffer as a root descriptor"));
}

#[test]
fn bytes_that_are_no_shader() {
    assert_eq!(parse(b"").err(), Some(Refused::Broken("not a container")));
    let shader = entries().swap_remove(0).shaders.swap_remove(0);
    assert_eq!(parse(&shader[..shader.len() / 2]).err(), Some(Refused::Broken("the container ends too soon")));
    assert_eq!(parse(&vec![0; (16 << 20) + 1]).err(), Some(Refused::Large("a shader's bytes")));
}
