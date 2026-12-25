//! Shaders that never end: two seconds later their device is lost, and nobody
//! else notices.

mod common;

use common::*;
use opos_gpu::{Hold, List};
use opos_gputypes::*;
use opos_shader::{AtomicOp, Bin, Builder, Cmp, Interpolate, Op, Place, Stage, Sys, SysValue, Type};
use opos_winabi::gpu::{DEVICE_HUNG, QUEUE_COMPUTE};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIZE: [u32; 2] = [64, 48];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

/// A loop that lanes leave only where `system` is 0; each turn adds 1 to the
/// word the root names.
fn endless(b: &mut Builder, system: SysValue, inside: Option<Op>) {
    let (zero, one, number) = (b.i32(0), b.i32(1), b.one(Op::System(system)));
    let leaves = b.cmp(Cmp::Eq, number, zero);
    b.repeat(&mut |b| {
        b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
        if let Some(op) = &inside {
            b.op(0, op.clone());
        }
        b.when(leaves, &mut |b| _ = b.op(0, Op::Break), None);
    });
}

/// A dispatch of 16 groups.
fn dispatch(rig: &Rig, list: &mut List, b: Builder, word: &Buffer) {
    list.push(Command::Pipeline(rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap()));
    list.root(true, 0, &halves(word));
    list.push(Command::Dispatch { groups: [4, 4, 1] });
}

/// A rectangle over the whole of a new target; its corners must live as long
/// as the list is written.
fn draw(rig: &Rig, list: &mut List, desc: &GraphicsDesc, word: &Buffer) -> (Texture, Buffer) {
    let target = rig.texture(flat(Format::Rgba8Unorm, SIZE[0], SIZE[1], usage::TARGET));
    let corners = rig.floats(&rectangle(SIZE, [0, 0, SIZE[0], SIZE[1]], 0.0, RED));
    list.targets(&[&target], None);
    list.push(Command::Pipeline(rig.device.graphics(desc).unwrap()));
    list.root(false, 0, &halves(word));
    list.push(vertices(&corners));
    list.push(Command::Draw { vertices: 6, instances: 1, first: 0, first_instance: 0 });
    (target, corners)
}

/// What `record` writes never ends: within three seconds everybody who waits
/// goes on, and the device is lost. Another one draws, before and after.
fn is_lost<T>(record: impl FnOnce(&Rig, &mut List, &Buffer) -> T) {
    let (rig, second) = (Rig::new(), Rig::new());
    let word = rig.device.buffer(4096).unwrap();
    let mut list = rig.device.list(GRAPHICS, Hold::Everything);
    let _kept = record(&rig, &mut list, &word);
    let list = list.finish().unwrap();
    // What another queue of this device would do afterwards.
    let mark = rig.device.buffer(4).unwrap();
    let mut after = rig.device.list(QUEUE_COMPUTE, Hold::Everything);
    after.push(Command::FillBuffer { to: mark.clone(), value: 7 });
    let after = after.finish().unwrap();
    let other = rig.device.queue(QUEUE_COMPUTE).unwrap();
    let (hung, behind) = (rig.fence(), rig.fence());

    let start = Instant::now();
    rig.queue.submit(&[&list], &[], &[(&hung, 1)]).unwrap();
    other.submit(&[&after], &[(&hung, 1)], &[(&behind, 1)]).unwrap();
    while read_words(&word)[0] == 0 {
        assert!(start.elapsed() < Duration::from_secs(3), "it never began");
        std::thread::yield_now();
    }
    assert!(rig.device.lost().is_none());
    let red = |rig: &Rig| {
        let mut target = None;
        let none = rig.words(&[0; 4]);
        let mut desc = graphics(Format::Rgba8Unorm);
        desc.pixel = Some(red_pixel());
        rig.run(|list| target = Some(draw(rig, list, &desc, &none)));
        assert_eq!(texel(&target.unwrap().0, 40, 30), [255, 0, 0, 255]);
    };
    red(&second);

    assert!(behind.wait(1, 300_000_000).unwrap(), "it never ended");
    let took = start.elapsed();
    assert!(took < Duration::from_secs(3), "it took {took:?}");
    assert_eq!(rig.device.lost().map(|s| s.state), Some(DEVICE_HUNG));
    assert_eq!(read_words(&mark), [0], "a lost device goes on");
    assert_eq!(rig.queue.submit(&[&list], &[], &[]).err(), Some(Error::Lost));
    assert_eq!(rig.device.buffer(4).err(), Some(Error::Lost));
    red(&second);
    assert!(second.device.lost().is_none());
}

fn red_pixel() -> Arc<opos_shader::Shader> {
    let mut b = Builder::new(Stage::Pixel);
    for component in 0..4 {
        let v = b.input(1, component, Interpolate::Flat);
        b.output(0, component, None, v);
    }
    Arc::new(b.finish().unwrap())
}

#[test]
fn a_compute_shader() {
    is_lost(|rig, list, word| {
        let mut b = compute([16, 1, 1], 0);
        endless(&mut b, SysValue::LocalX, None);
        dispatch(rig, list, b, word);
    });
}

/// Bundles that wait for each other, and one lane that has left them.
#[test]
fn a_group_at_its_barriers() {
    is_lost(|rig, list, word| {
        let mut b = compute([32, 1, 1], 16);
        endless(&mut b, SysValue::LocalX, Some(Op::Barrier { group: true, memory: true }));
        dispatch(rig, list, b, word);
    });
}

#[test]
fn a_vertex_shader() {
    is_lost(|rig, list, word| {
        let mut b = Builder::new(Stage::Vertex);
        endless(&mut b, SysValue::VertexId, None);
        for component in 0..4 {
            let v = b.input(component / 3, component % 3, Interpolate::Smooth);
            b.output(0, component, Some(Sys::Position), v);
            b.output(1, component, None, v);
        }
        let desc = GraphicsDesc { vertex: Arc::new(b.finish().unwrap()), ..graphics(Format::Rgba8Unorm) };
        draw(rig, list, &desc, word)
    });
}

#[test]
fn a_pixel_shader() {
    is_lost(|rig, list, word| {
        let mut b = Builder::new(Stage::Pixel);
        endless(&mut b, SysValue::LaneIndex, None);
        for component in 0..4 {
            let v = b.input(1, component, Interpolate::Flat);
            b.output(0, component, None, v);
        }
        let desc = GraphicsDesc { pixel: Some(Arc::new(b.finish().unwrap())), ..graphics(Format::Rgba8Unorm) };
        draw(rig, list, &desc, word)
    });
}

/// A group that adds 8 * `turns` to the word the root names, one by one.
fn counts(rig: &Rig, turns: i32) -> Arc<dyn Pipeline> {
    let mut b = compute([8, 1, 1], 0);
    let (zero, one, turns) = (b.i32(0), b.i32(1), b.i32(turns));
    let count = b.var(Type::I32);
    b.repeat(&mut |b| {
        let v = b.get(count);
        let v = b.bin(Bin::Add, v, one);
        b.set(count, v);
        let done = b.cmp(Cmp::Eq, v, turns);
        b.when(done, &mut |b| _ = b.op(0, Op::Break), None);
    });
    let v = b.get(count);
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: v, compare: None });
    rig.device.compute(&ComputeDesc { shader: b.finish().unwrap().into() }).unwrap()
}

/// Lists that `record` makes twice as long until one alone takes well over two
/// seconds: none is stopped, and everything in them is done.
fn is_let_be(turns: i32, record: impl Fn(&mut List, u32)) {
    let rig = Rig::new();
    let word = rig.words(&[0]);
    let pipeline = counts(&rig, turns);
    let (mut groups, mut all, mut took) = (64, 0_u32, Duration::ZERO);
    while took < Duration::from_millis(2500) {
        let begun = Instant::now();
        rig.run(|list| {
            list.push(Command::Pipeline(pipeline.clone()));
            list.root(true, 0, &halves(&word));
            record(list, groups);
        });
        took = begun.elapsed();
        assert!(rig.device.lost().is_none(), "stopped after {took:?}");
        all = all.wrapping_add(groups);
        groups *= 2;
    }
    assert_eq!(read_words(&word)[0], all.wrapping_mul(8 * turns as u32));
}

/// One dispatch, some milliseconds a group.
#[test]
fn a_long_dispatch_is_let_be() {
    is_let_be(1 << 20, |list, groups| list.push(Command::Dispatch { groups: [groups, 1, 1] }));
}

/// Many short ones in one list.
#[test]
fn a_long_list_is_let_be() {
    is_let_be(1 << 14, |list, groups| (0..groups).for_each(|_| list.push(Command::Dispatch { groups: [1, 1, 1] })));
}
