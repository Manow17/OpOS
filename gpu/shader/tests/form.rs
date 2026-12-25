//! The builder, the checker and the text.

use opos_gputypes::Error;
use opos_shader::*;

fn wrong(s: Result<Shader, Error>) -> &'static str {
    match s {
        Err(Error::Shader(e)) => e,
        other => panic!("{other:?}"),
    }
}

/// A pixel shader with something of everything the text has to say.
fn sample() -> Shader {
    let mut b = Builder::new(Stage::Pixel);
    b.scratch(16);
    b.early();
    b.per_sample();
    let x = b.input(0, 0, Interpolate::Smooth);
    let y = b.input(2, 3, Interpolate::LinearCentroid);
    let layer = b.input_of(3, 0, Interpolate::Flat, Some(Sys::Layer));
    let sum = b.var(Type::F32);
    let zero = b.i32(0);
    let view = Bound { table: 3, index: zero, varies: false };
    let sampler = Bound { table: 4, index: zero, varies: true };
    let c = b.op(4, Op::Sample { view, sampler, at: [x, y, layer, layer], lod: Lod::Bias(x), least: None, offset: [-8, 7, 0], compare: Some(y) });
    let w = b.op_as(Type::F32, 2, Op::Load { from: Place::View(view), at: zero });
    b.op(0, Op::Store { to: Place::Scratch, at: zero, values: [w[0], w[1], x, x], count: 2 });
    let long = b.one(Op::Const(Type::F64, 0.1f64.to_bits()));
    let one = b.convert(Conv::Narrow, Type::F32, long);
    let big = b.cmp(Cmp::Lt, one, c[3]);
    b.when(big, &mut |b| b.set(sum, x), Some(&mut |b| {
        b.repeat(&mut |b| {
            b.op(0, Op::Break);
        });
        b.op(0, Op::Discard(big));
    }));
    let s = b.get(sum);
    b.output(0, 0, None, s);
    b.output(8, 0, None, y);
    b.finish().unwrap()
}

#[test]
fn a_built_shader_is_what_was_said() {
    let s = sample();
    assert_eq!((s.stage, s.scratch, s.early, s.per_sample), (Stage::Pixel, 16, true, true));
    assert_eq!(s.inputs.iter().map(|i| i.mask).collect::<Vec<_>>(), [1, 0, 8, 1]);
    assert_eq!((s.inputs[2].kind, s.inputs[3].system), (Interpolate::LinearCentroid, Some(Sys::Layer)));
    assert_eq!((s.outputs.len(), s.outputs[0].mask, s.outputs[5].mask, s.outputs[8].mask), (9, 1, 0, 1));
    assert_eq!(s.blocks.len(), 4);
    assert!(matches!(s.blocks[0].iter().find_map(|i| if let Op::If { then, other, .. } = i.op { Some((then, other)) } else { None }), Some((Block(1), Some(Block(2))))));
    assert_eq!(check(&s), Ok(()));
}

#[test]
fn text_comes_back() {
    let s = sample();
    let text = write(&s);
    assert_eq!(read(&text), Ok(s.clone()), "{text}");
    // Neither lines nor comments mean anything.
    let one_line: String = text.lines().map(|l| l.split('#').next().unwrap().to_string() + " ").collect();
    assert_eq!(read(&one_line), Ok(s.clone()));
    // A pass may leave values that nothing makes.
    let mut less = s;
    less.values.extend([Type::Bool, Type::F64]);
    assert_eq!(read(&write(&less)), Ok(less));
}

#[test]
fn every_constant_comes_back() {
    let mut b = Builder::new(Stage::Compute);
    for t in [Type::I32, Type::F32, Type::I64, Type::F64, Type::Bool] {
        for v in [0, 1, 0x8000_0000, 0x7fc0_0000, 0xffa1_2345, 0x7f80_0000, 0xff80_0000, 0x3dcc_cccd, 0x0012_3456, 0xffff_ffff, 1 << 63, 0x7ff0 << 48, 0x7ff8 << 48 | 5, 0x3fb9_9999_9999_999a, u64::MAX] {
            if v < match t { Type::Bool => 2, Type::I32 | Type::F32 => 1 << 32, _ => u64::MAX } {
                b.one(Op::Const(t, v));
            }
        }
    }
    let s = b.finish().unwrap();
    assert_eq!(read(&write(&s)), Ok(s));
}

#[test]
fn the_builder_keeps_the_first_mistake() {
    let mut b = Builder::new(Stage::Pixel);
    let (x, i) = (b.f32(1.0), b.i32(1));
    let v = b.bin(Bin::Add, x, i);
    b.output(0, 0, None, v);
    b.op(0, Op::Discard(x));
    assert_eq!(wrong(b.finish()), "two sides differ in type");
    let mut b = Builder::new(Stage::Vertex);
    b.input(0, 0, Interpolate::Flat);
    b.input(0, 1, Interpolate::Smooth);
    assert_eq!(wrong(b.finish()), "a slot is declared in two ways");
    let mut b = Builder::new(Stage::Vertex);
    b.input(48, 0, Interpolate::Flat);
    assert_eq!(wrong(b.finish()), "no such slot");
    let mut b = Builder::new(Stage::Vertex);
    let mut kept = Value(0);
    let on = b.bool(true);
    b.when(on, &mut |b| kept = b.f32(1.0), None);
    b.un(Un::Neg, kept);
    assert_eq!(wrong(b.finish()), "a value is used where it is not made");
}

/// Each line, in a shader of its kind, breaks one rule.
#[test]
fn the_checker_refuses() {
    let cases = [
        ("compute", "0 { v0 i32 = const 1 v0 i32 = const 1 }", "a value is made twice"),
        ("compute", "0 { v1 i32 = neg v0 v0 i32 = const 1 }", "a value is used where it is not made"),
        ("compute", "unused v0 i32 0 { v1 i32 = neg v0 }", "a value is used where it is not made"),
        ("compute", "0 { v0 i32 = neg v0 }", "a value is used where it is not made"),
        ("compute", "0 { loop 1 { v0 i32 = const 1 break } v1 i32 = neg v0 }", "a value is used where it is not made"),
        ("compute", "0 { v0 i32 = neg v7 }", "no such value"),
        ("compute", "0 { v0 f32 = const 1.0 v1 i32 = neg v0 }", "a value is declared with another type"),
        ("compute", "0 { v0 f32 = const 1.0 v1 f32 = not v0 }", "the operation does not take this type"),
        ("compute", "0 { v0 i32 = const 1 v1 i32 = sqrt v0 }", "the operation does not take this type"),
        ("compute", "0 { v0 f32 = const 1.0 v1 bool = lt_u v0 v0 }", "the operation does not take this type"),
        ("compute", "0 { v0 f32 = const 1.0 v1 f32 = rem v0 v0 }", "the operation does not take this type"),
        ("compute", "0 { v0 f32 = const 1.0 v1 f32 = select v0 v0 v0 }", "an operand must be bool"),
        ("compute", "0 { v0 f32 = const 1.0 v1 i64 = convert bits v0 }", "no such conversion"),
        ("compute", "0 { v0 i32 i32 = const 1 }", "an instruction makes another number of values"),
        ("compute", "0 { v0 i32 = const 1 v1 bool = load shared v0 }", "a value is declared with another type"),
        ("compute", "0 { const 1 }", "an instruction makes another number of values"),
        ("compute", "0 { break }", "Break and Continue belong into a loop"),
        ("compute", "0 { return v0 i32 = const 1 }", "nothing may follow Break, Continue or Return in a block"),
        ("compute", "0 { loop 2 { break } }", "a block is missing"),
        ("compute", "0 { loop 1 { break } loop 1 { break } }", "a block has two texts"),
        ("compute", "var i32 0 { v0 f32 = const 1.0 set x0 v0 }", "a variable has another type"),
        ("compute", "0 { v0 i32 = get x0 }", "no such variable"),
        ("compute", "0 { v0 i32 = root 80 }", "no such root word"),
        ("compute", "0 { v0 i32 = const 0 v1 i32 = load root79 v0 }", "no such root word"),
        ("compute", "0 { v0 i32 = const 0 v1 i32 = load t80[v0] v0 }", "a table is no root word"),
        ("compute", "0 { v0 i32 = const 0 store shared v0 5 v0 v0 v0 v0 }", "one to four values are stored"),
        ("compute", "0 { v0 i32 = const 0 v1 i32 = atomic add scratch v0 v0 }", "a lane's scratch needs no atomics"),
        ("compute", "0 { v0 i32 = system vertex_id }", "this kind of shader has no such system value"),
        ("compute", "0 { v0 bool = const true discard v0 }", "only a pixel shader discards"),
        ("compute", "0 { v0 f32 = const 1.0 v1 f32 = slope x fine v0 }", "only a pixel shader has slopes"),
        ("compute", "in 0 x flat 0 { }", "a compute shader has no slots"),
        ("compute", "group 32 33 1 0 { }", "a group has 1 to 1024 threads"),
        ("compute", "group 4294967295 4294967295 2 0 { }", "a group has 1 to 1024 threads"),
        ("compute", "shared 32772 0 { }", "shared memory is too large, or no whole words"),
        ("compute", "scratch 6 0 { }", "scratch is too large, or no whole words"),
        ("compute", "early 0 { }", "only a pixel shader is early or runs per sample"),
        ("vertex", "shared 4 0 { }", "only a compute shader shares memory"),
        ("vertex", "0 { barrier group memory }", "only a compute shader waits for its group"),
        ("vertex", "0 { v0 i32 = const 0 v1 i32 = load shared v0 }", "only a compute shader shares memory"),
        ("vertex", "0 { v0 f32 = input 0 x }", "a slot is not declared"),
        ("vertex", "in 0 xz flat 0 { v0 f32 = input 0 y }", "a component is not declared"),
        ("vertex", "in 0 x flat layer 0 { }", "only what follows a vertex shader reads what the rasterizer is told"),
        ("vertex", "out 0 x flat position out 1 x flat position 0 { }", "two slots have the same meaning"),
        ("vertex", "0 { v0 i32 = const 0 v1 f32 = const 0.0 v2 f32 f32 f32 f32 = sample t0[v0] t0[v0] v1 v1 v1 v1 auto }", "only a pixel shader finds its mip by itself"),
        ("pixel", "out 0 x flat position 0 { }", "only what comes before the rasterizer tells it"),
        ("pixel", "out 0 x flat out 1 - flat out 2 - flat out 3 - flat out 4 - flat out 5 - flat out 6 - flat out 7 - flat out 8 xy flat 0 { }", "depth, coverage and stencil are one number"),
        ("pixel", "0 { v0 i32 = const 0 v1 f32 = const 0.0 v2 f32 f32 f32 f32 = sample t0[v0] t0[v0] v1 v1 v1 v1 auto offset 8 0 0 }", "an offset is too large"),
        ("pixel", "0 { v0 i32 = const 0 v1 f32 = const 0.0 v2 f32 f32 f32 f32 = gather t0[v0] t0[v0] v1 v1 v1 v1 4 }", "no such channel"),
    ];
    for (stage, text, error) in cases {
        assert_eq!(wrong(read(&format!("shader {stage} {text}"))), error, "{text}");
    }
    assert_eq!(wrong(read("shader hull 0 { }")), "the shape is of another kind of shader");
}

/// What no text can say.
#[test]
fn the_checker_refuses_broken_forms() {
    let base = Builder::new(Stage::Compute).finish().unwrap();
    let with = |change: &dyn Fn(&mut Shader)| {
        let mut s = base.clone();
        change(&mut s);
        wrong(check(&s).map(|()| s))
    };
    let inst = |op| Inst { first: Value(0), count: 0, op };
    assert_eq!(with(&|s| s.blocks.clear()), "no block, or too many");
    assert_eq!(with(&|s| s.blocks[0].push(inst(Op::Loop(Block(9))))), "no such block");
    assert_eq!(with(&|s| s.blocks[0].push(inst(Op::Loop(Block(0))))), "a block is used twice");
    assert_eq!(with(&|s| s.blocks.push(Vec::new())), "a block is not used");
    assert_eq!(with(&|s| s.blocks[0].push(Inst { first: Value(3), count: 0, op: Op::Return })), "an instruction without values has a first one");
    assert_eq!(with(&|s| s.blocks[0].push(Inst { first: Value(u32::MAX), count: 4, op: Op::Load { from: Place::Scratch, at: Value(0) } })), "no such value");
    assert_eq!(with(&|s| s.blocks[0].push(Inst { first: Value(0), count: 1, op: Op::Const(Type::Bool, 2) })), "a constant is too wide");
    assert_eq!(with(&|s| s.values = vec![Type::I32; (1 << 20) + 1]), "too many values");
    // 65 deep.
    assert_eq!(with(&|s| for i in 0..65 { s.blocks[i].push(inst(Op::Loop(Block(i as u32 + 1)))); s.blocks.push(Vec::new()); }), "blocks nest too deep");
    let mut s = base.clone();
    for i in 0..64 { s.blocks[i].push(inst(Op::Loop(Block(i as u32 + 1)))); s.blocks.push(Vec::new()); }
    assert_eq!(read(&write(&s)), Ok(s));
}

#[test]
fn uses_finds_and_replaces_all() {
    let s = sample();
    let mut n = 0;
    for inst in s.blocks.iter().flatten() {
        let mut op = inst.op.clone();
        uses_mut(&mut op, &mut |v| v.0 += 1000);
        let mut list = Vec::new();
        uses(&op, &mut |v| list.push(v.0));
        assert!(list.iter().all(|&v| v >= 1000));
        let shown = format!("{op:?}");
        let unread = if let Op::Store { count, .. } = op { 4 - usize::from(count) } else { 0 };
        assert_eq!(shown.matches("Value(").count(), list.len() + unread, "{shown}");
        n += list.len();
    }
    assert!(n > 20);
    assert_eq!(s.blocks[0].iter().flat_map(|i| blocks(&i.op)).collect::<Vec<_>>(), [Block(1), Block(2)]);
}

/// One shader of each kind that Phase 9 adds, together with all its operations.
fn later() -> Vec<Shader> {
    let mut all = Vec::new();
    let mut b = Builder::new(Stage::Geometry);
    b.shape(Shape::Geometry { input: Primitive::TriangleAdjacent, output: opos_gputypes::Topology::Points, most: 4, instances: 2 });
    b.declare(32, 15, Interpolate::Flat, Some(Sys::Position));
    let run = b.one(Op::System(SysValue::InvocationId));
    let x = b.one(Op::InputOf { vertex: run, slot: 32, component: 0 });
    b.output(32, 0, Some(Sys::Position), x);
    b.output(48 + 2, 1, None, x);
    b.op(0, Op::Emit(1));
    b.op(0, Op::Cut(0));
    all.push(b.finish().unwrap());

    let tess = Tess { domain: Domain::Quad, partition: Partition::Odd, output: TessOutput::Clockwise, most: 15.5 };
    let mut b = Builder::new(Stage::Hull);
    b.shape(Shape::Hull { input: 4, output: 16, tess });
    b.declare(1, 3, Interpolate::Flat, None);
    let point = b.one(Op::System(SysValue::InvocationId));
    let v = b.one(Op::InputOf { vertex: point, slot: 1, component: 1 });
    b.output(1, 0, None, v);
    all.push(b.finish().unwrap());

    let points = vec![Io { mask: 0, kind: Interpolate::Flat, system: None }, Io { mask: 1, kind: Interpolate::Flat, system: None }];
    let mut b = Builder::new(Stage::Hull);
    b.shape(Shape::Patch { input: 4, output: 16, points: points.clone() });
    let zero = b.i32(0);
    let v = b.one(Op::PointOf { point: zero, slot: 1, component: 0 });
    b.output(40, 3, Some(Sys::EdgeFactor), v);
    b.output(41, 1, Some(Sys::InsideFactor), v);
    all.push(b.finish().unwrap());

    let mut b = Builder::new(Stage::Domain);
    b.shape(Shape::Domain { domain: Domain::Quad, count: 16, points });
    let (zero, u) = (b.i32(0), b.one(Op::System(SysValue::DomainY)));
    let edge = b.input_of(40, 3, Interpolate::Flat, Some(Sys::EdgeFactor));
    let v = b.one(Op::PointOf { point: zero, slot: 1, component: 0 });
    let v = b.tri(Tri::Mad, v, u, edge);
    b.output(32, 0, Some(Sys::Position), v);
    all.push(b.finish().unwrap());

    let mut b = Builder::new(Stage::Pixel);
    b.declare(42, 7, Interpolate::Linear, Some(Sys::Barycentric));
    let mut sum = b.input(0, 0, Interpolate::Smooth);
    let lane = b.one(Op::System(SysValue::LaneIndex));
    let ats = [At::Centroid, At::Sample(lane), At::Offset(lane, lane), At::Vertex(2)];
    for at in ats {
        let v = b.one(Op::InputAt { slot: 0, component: 0, at });
        sum = b.bin(Bin::Add, sum, v);
    }
    let alive = b.one(Op::System(SysValue::LaneAlive));
    let ballot = b.one(Op::Ballot(alive));
    let v = b.one(Op::ReadLane { value: sum, lane: ballot });
    let view = Bound { table: 0, index: lane, varies: true };
    let of = [None, Some(view)].map(|view| b.one(Op::Samples { view }));
    let c = b.op(4, Op::Sample { view, sampler: view, at: [v; 4], lod: Lod::Auto, least: Some(sum), offset: [0; 3], compare: None });
    b.output(0, 0, None, c[0]);
    b.output(10, 0, None, of[1]);
    let long = b.convert(Conv::WidenU, Type::I64, of[0]);
    b.one(Op::Atomic { op: AtomicOp::CompareSwap, on: Place::Root(4), at: lane, value: long, compare: Some(long) });
    all.push(b.finish().unwrap());
    all
}

#[test]
fn the_later_stages_are_valid_and_come_back_as_text() {
    for s in later() {
        let text = write(&s);
        assert_eq!(read(&text), Ok(s.clone()), "{text}");
        assert_eq!(plain(&s), Err(Error::Unsupported));
    }
    assert_eq!(plain(&sample()), Ok(()));
    let mut b = Builder::new(Stage::Pixel);
    b.declare(3, 7, Interpolate::Linear, Some(Sys::Barycentric));
    assert_eq!(plain(&b.finish().unwrap()), Err(Error::Unsupported), "also in a slot of the rasterizer's");
}

#[test]
fn the_later_stages_refuse_what_is_not_theirs() {
    let change = |n: usize, f: &dyn Fn(&mut Shader)| {
        let mut s = later().swap_remove(n);
        f(&mut s);
        wrong(check(&s).map(|()| s))
    };
    assert_eq!(change(0, &|s| s.shape = Shape::None), "the shape is of another kind of shader");
    assert_eq!(change(0, &|s| s.shape = Shape::Geometry { input: Primitive::Patch(33), output: opos_gputypes::Topology::Points, most: 1, instances: 1 }), "a patch has 1 to 32 control points");
    assert_eq!(change(0, &|s| s.shape = Shape::Geometry { input: Primitive::Point, output: opos_gputypes::Topology::LineStrip, most: 1, instances: 1 }), "several streams hold points");
    assert_eq!(change(1, &|s| s.outputs[1].system = Some(Sys::EdgeFactor)), "only a patch has tessellation factors");
    assert_eq!(change(3, &|s| s.stage = Stage::Hull), "the shape is of another kind of shader");
    assert_eq!(change(4, &|s| s.stage = Stage::Vertex), "only what follows a vertex shader reads what the rasterizer is told");
}
