//! Lists with `Checks::Safe`: what breaks a rule of memory is left out, and
//! the rest reaches the back end.

use super::Make;
use super::rig::*;
use super::rules::command;
use crate::{Checks, Hold, List};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::*;
use opos_winabi::gpu::{QUEUE_COMPUTE, QUEUE_COPY, QUEUE_GRAPHICS};

/// A command as the back end got it, in a word or two.
fn word(c: &Command) -> String {
    match c {
        Command::Pipeline(_) => "pipeline".into(),
        Command::Heaps { views, samplers } => format!("heaps {} {}", *views != 0, *samplers != 0),
        Command::Root { first, count, .. } => format!("root {first} {count}"),
        Command::Vertices { slot, address, size, .. } => format!("vertices {slot} {} {size}", *address != 0),
        Command::Indices { address, size, .. } => format!("indices {} {size}", *address != 0),
        Command::Viewports(v) => format!("viewports {}", v.len()),
        Command::Scissors(s) => format!("scissors {}", s.len()),
        Command::Targets { color, depth } => format!("targets {} {}", color.len(), depth.is_some()),
        Command::ClearColor { areas, .. } | Command::ClearDepth { areas, .. } | Command::ClearStorage { areas, .. } => format!("clear {areas:?}"),
        Command::Draw { .. } | Command::DrawIndexed { .. } => "draw".into(),
        Command::Dispatch { .. } => "dispatch".into(),
        Command::Indirect { .. } => "indirect".into(),
        Command::Barrier { .. } => "barrier".into(),
        Command::Topology(_) => "topology".into(),
        Command::Predicate { from, .. } => format!("predicate {}", from.is_some()),
        Command::QueryBegin { .. } => "begin".into(),
        Command::QueryEnd { .. } => "end".into(),
        _ => "work".into(),
    }
}

pub fn left_out(make: Make) {
    let r = &Rig::new(make);
    let (other, _) = watched(make);
    let bad = u64::MAX - 100;
    // What is left of a list on a queue.
    let left = |queue, record: &dyn Fn(&mut List)| {
        *r.watch.given.lock() = Some(Vec::new());
        let mut l = r.device.list_with(queue, Hold::Everything, Checks::Safe);
        record(&mut l);
        l.finish().unwrap();
        let given = r.watch.given.lock().take().unwrap();
        given.iter().map(word).collect::<Vec<_>>()
    };
    let set = left(QUEUE_GRAPHICS, &|l| r.set(l)).len();
    // What follows what a draw needs, with a draw at the end.
    let drawn = |record: &dyn Fn(&mut List), want: &[&str]| {
        let all = left(QUEUE_GRAPHICS, &|l| {
            r.set(l);
            record(l);
            l.push(DRAW);
        });
        assert_eq!(all[set..], *want);
    };
    drawn(&|_| {}, &["draw"]);

    // State: what is broken counts as not set.
    drawn(&|l| l.push(Command::Vertices { slot: 0, address: bad, size: 64, stride: 16 }), &["vertices 0 false 0", "draw"]);
    drawn(&|l| l.push(Command::Vertices { slot: 40, address: 0, size: 0, stride: 16 }), &["draw"]);
    drawn(&|l| l.push(Command::Indices { address: bad, size: 64, wide: true }), &["indices false 0", "draw"]);
    drawn(&|l| l.push(Command::Heaps { views: bad, samplers: r.samplers.address() }), &["heaps false true"]);
    drawn(
        &|l| {
            l.push(Command::Heaps { views: bad, samplers: bad });
            l.push(DRAW);
            l.push(Command::Heaps { views: r.views.address(), samplers: r.samplers.address() });
        },
        &["heaps false false", "heaps true true", "draw"],
    );
    let foreign = other.texture(&r.color.desc).unwrap();
    drawn(&|l| l.push(Command::Targets { color: vec![Some(attachment(&r.color, 0, 0)), Some(attachment(&foreign, 0, 0))], depth: None }), &["targets 0 false", "draw"]);
    drawn(&|l| l.push(Command::Predicate { from: Some(r.cut(65536, 8)), equal_zero: true }), &["predicate false", "draw"]);
    drawn(&|l| l.root(false, 70, &[0; 11]), &["draw"]);
    struct Stranger;
    impl Pipeline for Stranger {
        fn any(&self) -> &dyn core::any::Any {
            self
        }
    }
    let stranger: Arc<dyn Pipeline> = Arc::new(Stranger);
    let theirs = other.graphics(&r.graphics).unwrap();
    for pipeline in [&stranger, &theirs] {
        drawn(&|l| l.push(Command::Pipeline(pipeline.clone())), &[]);
        drawn(
            &|l| {
                l.push(Command::Pipeline(pipeline.clone()));
                l.push(DRAW);
                l.push(Command::Pipeline(r.draw.clone()));
            },
            &["pipeline", "draw"],
        );
    }

    // Draws whose shaders would reach nothing, until that is mended.
    let to_root = |l: &mut List, at| l.root_address(false, 0, at);
    drawn(&|l| to_root(l, 0), &["root 0 2"]);
    drawn(
        &|l| {
            to_root(l, bad);
            (0..3).for_each(|_| l.push(DRAW));
            to_root(l, r.bytes.memory.address);
        },
        &["root 0 2", "root 0 2", "draw"],
    );
    drawn(&|l| l.root(false, 2, &[7]), &["root 2 1"]);
    // Targets of other samples; they are still there for the next pipeline.
    let sampled = r.graphics(|d| d.samples = 4).unwrap();
    drawn(
        &|l| {
            l.push(Command::Targets { color: vec![Some(attachment(&r.samples, 0, 0))], depth: None });
            (0..2).for_each(|_| l.push(DRAW));
            l.push(Command::Pipeline(sampled.clone()));
        },
        &["targets 1 false", "pipeline", "draw"],
    );

    // What is no matter of memory is drawn as it is.
    drawn(&|l| l.push(Command::Indices { address: 0, size: 0, wide: true }), &["indices false 0", "draw"]);
    drawn(&|l| l.push(Command::Viewports(vec![Viewport { x: f32::NAN, y: 1e30, width: -5.0, height: 1.0, near: 9.0, far: -1.0 }; 20])), &["viewports 16", "draw"]);
    drawn(&|l| l.push(Command::Scissors(vec![[5, 5, 0, 0]])), &["scissors 1", "draw"]);
    drawn(&|l| l.push(Command::Scissors(Vec::new())), &["scissors 0", "draw"]);
    let tested = r.graphics(|d| (d.depth_format, d.depth) = (Format::D32Float, Depth { test: Some(Compare::Less), ..NO_DEPTH })).unwrap();
    drawn(&|l| l.push(Command::Pipeline(tested.clone())), &["pipeline", "draw"]);
    drawn(&|l| l.push(Command::Draw { vertices: 9, instances: 9, first: u32::MAX, first_instance: u32::MAX }), &["draw", "draw"]);
    drawn(&|l| l.push(Command::QueryBegin { kind: QueryKind::Samples, to: r.cut(0, 8) }), &["begin", "draw"]);
    // Barriers: missing ones, and any at all.
    drawn(
        &|l| {
            l.push(Command::ClearColor { target: attachment(&r.color, 0, 0), color: [0.0; 4], areas: Vec::new() });
            l.push(Command::CopyTexture { from: part(&r.color, 0, 0), area: area(0, 0, 4, 4), to: part(&r.color, 1, 0), at: [0; 3] });
            l.push(Command::Barrier { buffer: Some(foreign_buffer(&other)), texture: Some(foreign.clone()), before: Use::Screen, after: Use::Vertex });
        },
        &["clear []", "work", "barrier", "draw"],
    );

    // Work.
    let clear = |areas: &[[i32; 4]]| Command::ClearColor { target: attachment(&r.color, 1, 0), color: [0.0; 4], areas: areas.to_vec() };
    drawn(&|l| l.push(clear(&[[-5, 3, 10, 99], [32, 0, 40, 9], [5, 5, 5, 9]])), &["clear [[0, 3, 10, 32]]", "draw"]);
    drawn(&|l| l.push(clear(&[[32, 0, 40, 9]])), &["draw"]);
    let write = |stride| ViewDesc::Buffer { buffer: r.cut(0, 64), stride, format: Format::Unknown, write: true, counter: None };
    let store = |stride, areas: &[[i32; 4]]| Command::ClearStorage { view: write(stride), value: ClearValue::Bits([1; 4]), areas: areas.to_vec() };
    drawn(&|l| l.push(store(8, &[[2, -1, 100, 3]])), &["clear [[2, 0, 8, 1]]", "draw"]);
    drawn(&|l| l.push(store(12, &[])), &["draw"]);
    drawn(&|l| l.push(Command::FillBuffer { to: r.cut(65532, 8), value: 0 }), &["draw"]);
    drawn(&|l| l.push(Command::CopyTexture { from: part(&r.color, 0, 0), area: area(0, 0, 65, 4), to: part(&r.color, 1, 0), at: [0; 3] }), &["draw"]);
    let query = |to: Buffer| [Command::QueryBegin { kind: QueryKind::Samples, to: to.clone() }, Command::QueryEnd { kind: QueryKind::Samples, to }];
    drawn(&|l| query(r.cut(65532, 8)).into_iter().for_each(|c| l.push(c)), &["draw"]);
    let indirect = |args| Command::Indirect { layout: Arc::new([IndirectArg::Vertices { slot: 0 }, IndirectArg::Draw]), args, stride: 32, most: 4, counter: None };
    drawn(&|l| l.push(indirect(r.cut(0, 128))), &["indirect", "vertices 0 false 0", "draw"]);
    drawn(&|l| l.push(indirect(r.cut(0, 127))), &["vertices 0 false 0", "draw"]);

    // On queues that do not run such commands nothing takes their place.
    let state = |l: &mut List| {
        l.push(Command::Targets { color: vec![Some(attachment(&foreign, 0, 0))], depth: None });
        l.push(Command::Vertices { slot: 0, address: bad, size: 64, stride: 16 });
        l.push(Command::Pipeline(r.draw.clone()));
        l.push(DRAW);
        r.set_compute(l);
        l.push(Command::Dispatch { groups: [1; 3] });
        l.push(Command::Dispatch { groups: [65536; 3] });
    };
    assert_eq!(left(QUEUE_COPY, &state), [""; 0]);
    assert_eq!(left(QUEUE_COMPUTE, &state), ["pipeline", "heaps true false", "root 2 4", "dispatch"]);
    drop(foreign);
    r.watch.assert_well();
}

fn foreign_buffer(device: &crate::Device) -> Buffer {
    device.buffer(64).unwrap()
}

/// Commands at random, most of them wrong: always a list, and it runs.
pub fn random(make: Make) {
    let r = &Rig::new(make);
    let mut n = Random(0xD1B5_4A32_D192_ED03);
    let queues = [QUEUE_GRAPHICS, QUEUE_COMPUTE, QUEUE_COPY].map(|kind| (kind, r.device.queue(kind).unwrap()));
    *r.watch.given.lock() = Some(Vec::new());
    let (mut pushed, mut given) = (0, 0);
    for _ in 0..3000 {
        let (kind, queue) = n.one(&queues);
        let hold = *n.one(&[Hold::Everything, Hold::Nothing]);
        let mut l = r.device.list_with(*kind, hold, Checks::Safe);
        if n.below(2) == 0 {
            r.set(&mut l);
        }
        let count = 1 + n.below(12);
        (0..count).for_each(|_| l.push(command(r, &mut n)));
        let list = l.finish().unwrap();
        pushed += count;
        given += r.watch.given.lock().as_ref().map_or(0, Vec::len);
        queue.submit(&[&list], &[], &[]).unwrap();
    }
    assert!(given > pushed / 4, "{given} of {pushed}");
    queues.iter().for_each(|(_, q)| q.idle().unwrap());
    *r.watch.given.lock() = None;
    r.watch.assert_well();
}
