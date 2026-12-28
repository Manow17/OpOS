//! Batches as the manual asks for them: how one begins and ends, what stands
//! around a change between drawing and computing, what the commands that flush
//! may say together; and what the engine's front makes of conditions, numbers
//! from memory and queries. Pages are of volume (2a, 9, 14), then page.

mod common;

use common::stream::{PIPE_CONTROL, PRIMITIVE, Told, WALKER};
use common::{device, recorder};
use opos_gpu::{Device, Hold, List};
use opos_gpuscenes::{Case, cases, run};
use opos_gputypes::*;
use opos_winabi::gpu::{QUEUE_COPY, QUEUE_GRAPHICS};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

/// PIPE_CONTROL's bits: of word 1, and one of word 0.
const DEPTH: u32 = 1;
const DATA: u32 = 1 << 5;
const COLOR: u32 = 1 << 12;
const DEPTH_STALL: u32 = 1 << 13;
const MEDIA: u32 = 1 << 16;
const STALL: u32 = 1 << 20;
const TILES: u32 = 1 << 28;
/// States, vertices, textures, code, commands.
const INVALID: u32 = 1 << 2 | 1 << 4 | 1 << 10 | 1 << 11 | 1 << 29;
const HDC: u32 = 1 << 9;

const SELECT: u32 = 0x6904;
const BASE: u32 = 0x6101;
const COMPUTE_MODE: u32 = 0x6105;
const POOL: u32 = 0x7919;
const THREADS: u32 = 0x7000;

fn has(t: &Told, bits: u32) -> bool {
    t.code() == PIPE_CONTROL && t.words[1] & bits == bits
}

/// The lists among what an engine was given: each is a batch that another
/// calls.
fn lists(told: &[Told]) -> Vec<&[Told]> {
    let mut all = Vec::new();
    let mut start = None;
    for (i, t) in told.iter().enumerate() {
        match (t.words[0] >> 23, start) {
            (0x31, None) if t.words[0] >> 22 & 1 != 0 => start = Some(i + 1),
            (0x0a, Some(from)) => {
                all.push(&told[from..i]);
                start = None;
            }
            _ => {}
        }
    }
    all
}

/// The first and last commands of a list.
fn ends(list: &[Told]) {
    // At rest and written back, whatever ran before (2a:1131).
    assert!(has(&list[0], STALL | COLOR), "{:x?}", list[0]);
    assert!(has(&list[1], STALL | COLOR | DEPTH | DEPTH_STALL | TILES | DATA) && list[1].words[0] & HDC != 0, "{:x?}", list[1]);
    // The 3D pipeline, with the bits that let these two be written.
    assert_eq!((list[2].code(), list[2].words[0] & 0x303), (SELECT, 0x300));
    // Binding tables at multiples of 256 bytes: with a pool, only then are
    // their entries 32 bits, as wide as the surface states' region (9:522).
    assert_eq!(list[3].words, [0x1100_0001, 0x7008, 1 << 26 | 1 << 10]);
    // Bases and the mode are only taken in there (14:5).
    let base = &list[4].words;
    assert_eq!((list[4].code(), base.len()), (BASE, 22), "2a:1256");
    for at in [1, 4, 6, 8, 10, 12, 13, 14, 15, 16, 19] {
        assert_eq!(base[at] & 1, 1, "word {at} is not taken in");
    }
    assert_eq!(list[5].code(), COMPUTE_MODE);
    // What was read by the old bases is forgotten, once all is done (9:41).
    assert!(has(&list[6], STALL) && list[6].words[1] & INVALID == 0);
    assert!(has(&list[7], STALL | INVALID));
    assert!(list.iter().rev().any(|t| has(t, STALL | COLOR | DEPTH | TILES | DATA) && t.words[1] >> 14 & 3 == 1), "it does not end written back");
}

/// What a command may say, by what came before.
fn rules(list: &[Told]) {
    let (mut computes, mut threads, mut draws) = (false, false, 0);
    for (i, t) in list.iter().enumerate() {
        let before = &list[i.saturating_sub(1)];
        // Whether the engine came to rest in this way since the last work.
        let rested = |bits, data: bool| {
            let since = list[..i].iter().rev().take_while(|t| !matches!(t.code(), PRIMITIVE | WALKER));
            since.into_iter().any(|t| has(t, STALL | bits) && (!data || t.words[0] & HDC != 0))
        };
        match t.code() {
            PIPE_CONTROL => {
                let w = t.words[1];
                assert!(w & DEPTH == 0 || w & DEPTH_STALL != 0, "14:4: {t:x?}");
                assert!(w & TILES == 0 || has(t, STALL | COLOR | DEPTH), "2a:1123: {t:x?}");
                assert!(w & MEDIA == 0 || w & STALL != 0, "2a:1124: {t:x?}");
                assert!(w & INVALID == 0 || w & (COLOR | DEPTH | DATA | TILES) == 0 && t.words[0] & HDC == 0 && w & STALL != 0, "9:41: {t:x?}");
                assert_eq!(w & 1 << 3, 0, "14:19: {t:x?}");
                // Counted samples: after one with nothing but the stall
                // (2a:1126).
                if w >> 14 & 3 == 2 {
                    assert!(w & DEPTH_STALL != 0 && before.code() == PIPE_CONTROL && before.words[1] == DEPTH_STALL, "{before:x?} {t:x?}");
                }
                if w & STALL != 0 {
                    draws = 0;
                }
            }
            SELECT => {
                let to = t.words[0] & 3 == 2;
                if to {
                    assert!(rested(COLOR | DEPTH, true), "2a:1131: {t:x?}");
                } else if i > 2 {
                    assert!(rested(MEDIA, true), "2a:1131: {t:x?}");
                }
                (computes, threads) = (to, false);
            }
            BASE | COMPUTE_MODE | POOL => assert!(!computes, "14:5: {t:x?}"),
            THREADS => {
                assert!(computes && rested(0, false), "2a:695: {t:x?}");
                threads = true;
            }
            WALKER => assert!(computes && threads, "{t:x?}"),
            PRIMITIVE => {
                draws += 1;
                assert!(!computes && draws <= 10, "14:28: {draws} draws");
            }
            _ => {}
        }
    }
}

#[test]
fn every_scene_keeps_the_rules() {
    let cases: Vec<Case> = cases();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let (device, told) = recorder();
                    match run(&device, case) {
                        Err(Error::Unsupported) if case.name == "wide" => continue,
                        done => _ = done.unwrap_or_else(|e| panic!("{}: {e:?}", case.name)),
                    }
                    let told = told.lock().unwrap();
                    let lists = lists(&told);
                    assert_eq!(lists.len(), 2, "{}: the scene and the one that reads it", case.name);
                    for list in lists {
                        ends(list);
                        rules(list);
                    }
                }
            });
        }
    });
}

/// Runs a list of `queue`'s kind; what its engine was given.
fn given(queue: u32, fill: impl FnOnce(&Device, &mut List)) -> Vec<Told> {
    let (device, told) = recorder();
    let mut list = device.list(queue, Hold::Everything);
    let (views, samplers) = (device.views(1).unwrap(), device.samplers(1).unwrap());
    if queue != QUEUE_COPY {
        list.push(Command::Heaps { views: views.address(), samplers: samplers.address() });
    }
    fill(&device, &mut list);
    let list = list.finish().unwrap();
    let queue = device.queue(queue).unwrap();
    queue.submit(&[&list], &[], &[]).unwrap();
    queue.idle().unwrap();
    std::mem::take(&mut *told.lock().unwrap())
}

fn compute(device: &Device, list: &mut List) {
    let shader = Arc::new(opos_scene_shaders::shader("c_fill").unwrap());
    list.push(Command::Pipeline(device.compute(&ComputeDesc { shader }).unwrap()));
}

fn buffer(device: &Device, words: &[u32]) -> Buffer {
    let b = device.buffer(4 * words.len() as u64).unwrap();
    for (i, w) in words.iter().enumerate() {
        // SAFETY: inside the buffer, which nothing uses yet.
        unsafe { b.memory.cpu.add(b.offset as usize + 4 * i).cast::<u32>().write_unaligned(*w) };
    }
    b
}

fn read(b: &Buffer, at: u64) -> u64 {
    // SAFETY: inside the buffer, whose work is over.
    unsafe { b.memory.cpu.add((b.offset + at) as usize).cast::<u64>().read_unaligned() }
}

fn some(b: &Buffer, offset: u64, size: u64) -> Buffer {
    Buffer { memory: b.memory.clone(), offset: b.offset + offset, size }
}

/// The dispatches that run, each with its numbers.
fn walks(told: &[Told]) -> Vec<[u32; 3]> {
    let walks = told.iter().filter(|t| t.code() == WALKER && t.runs);
    walks
        .map(|t| {
            let known = t.words[0] >> 10 & 1 == 0;
            if known { [7, 10, 12].map(|i| t.words[i]) } else { [0x2500, 0x2504, 0x2508].map(|r| t.registers[&r]) }
        })
        .collect()
}

#[test]
fn a_condition_holds_back() {
    let told = given(QUEUE_GRAPHICS, |device, list| {
        compute(device, list);
        // Zero, and what is not zero only beyond 32 bits.
        let known = buffer(device, &[0, 0, 0, 7]);
        for (n, (at, equal_zero)) in [(0, true), (0, false), (8, true), (8, false)].into_iter().enumerate() {
            list.push(Command::Predicate { from: Some(some(&known, at, 8)), equal_zero });
            list.push(Command::Dispatch { groups: [n as u32 + 1, 1, 1] });
        }
        list.push(Command::Predicate { from: None, equal_zero: false });
        list.push(Command::Dispatch { groups: [9, 1, 1] });
    });
    // It holds back when the number is (not) zero.
    assert_eq!(walks(&told), [[2, 1, 1], [3, 1, 1], [9, 1, 1]]);
}

#[test]
fn numbers_come_from_memory() {
    let args = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0];
    for (count, most, runs) in [(None, 3, 3), (Some(2), 3, 2), (Some(0), 3, 0), (Some(70_000), 2, 2)] {
        let told = given(QUEUE_GRAPHICS, |device, list| {
            compute(device, list);
            let counter = count.map(|c| buffer(device, &[c]));
            list.push(Command::Indirect { layout: Arc::from([IndirectArg::Dispatch]), args: buffer(device, &args), stride: 16, most, counter });
        });
        let want: Vec<[u32; 3]> = args.chunks(4).take(runs).map(|a| [a[0], a[1], a[2]]).collect();
        assert_eq!(walks(&told), want, "{count:?} of {most}");
    }
}

/// The front's sample counter and clock go on by one each time they are asked.
#[test]
fn queries_end_in_memory() {
    let (device, _) = recorder();
    let to = buffer(&device, &[0xeeee_eeee; 64]);
    let mut list = device.list(QUEUE_GRAPHICS, Hold::Everything);
    let all = [(QueryKind::Samples, 0, 8), (QueryKind::AnySample, 8, 8), (QueryKind::Statistics, 16, 88)];
    for (kind, at, size) in all {
        list.push(Command::QueryBegin { kind, to: some(&to, at, size) });
    }
    for (kind, at, size) in all {
        list.push(Command::QueryEnd { kind, to: some(&to, at, size) });
    }
    list.push(Command::QueryEnd { kind: QueryKind::Time, to: some(&to, 104, 8) });
    let list = list.finish().unwrap();
    let queue = device.queue(QUEUE_GRAPHICS).unwrap();
    queue.submit(&[&list], &[], &[]).unwrap();
    queue.idle().unwrap();
    // Asked by the other before it ended.
    assert_eq!([read(&to, 0), read(&to, 8)], [2, 1]);
    assert_eq!([0; 11], std::array::from_fn(|i| read(&to, 16 + 8 * i as u64)));
    assert_eq!(read(&to, 104), 1005);
    assert_eq!(read(&to, 112), 0xeeee_eeee_eeee_eeee);
}

/// The copy engine jumps over what a condition holds back: it has no other way.
#[test]
fn a_condition_holds_copies_back() {
    let told = given(QUEUE_COPY, |device, list| {
        let known = buffer(device, &[0, 0]);
        let (from, to) = (buffer(device, &[1; 64]), buffer(device, &[2; 64]));
        for (equal_zero, size) in [(true, 64), (false, 128)] {
            list.push(Command::Predicate { from: Some(some(&known, 0, 8)), equal_zero });
            list.push(Command::CopyBuffer { from: some(&from, 0, size), to: some(&to, 0, size) });
        }
    });
    // How wide, in elements of so many bytes (2a:1360).
    let wide = |w: &[u32]| ((w[3] & 0xffff) - (w[2] & 0xffff)) * [1, 2, 4, 8, 12, 16][w[0] as usize >> 19 & 7];
    let copies: Vec<u32> = told.iter().filter(|t| t.words[0] >> 29 == 2).map(|t| wide(&t.words)).collect();
    assert_eq!(copies, [128]);
}

/// Vertices are fetched past their buffer's end (14:20): something is there.
#[test]
fn a_page_lies_behind_memory() {
    let end = Arc::new(AtomicU64::new(0));
    let past = end.clone();
    let device = device(Box::new(move |space, _, _, _| {
        let end = past.load(Ordering::Relaxed);
        assert!(space.read::<4>(end).is_some() && space.read::<4>(end + 4092).is_some());
    }));
    let b = buffer(&device, &[1; 4]);
    end.store(b.memory.address + b.memory.size, Ordering::Relaxed);
    let list = device.list(QUEUE_GRAPHICS, Hold::Everything).finish().unwrap();
    let queue = device.queue(QUEUE_GRAPHICS).unwrap();
    queue.submit(&[&list], &[], &[]).unwrap();
    queue.idle().unwrap();
}

/// Work goes in all at once, or not at all.
#[test]
fn a_list_of_another_kind_is_refused() {
    let device = device(Box::new(|_, _, _, _| panic!("nothing is to run")));
    let copy = device.list(QUEUE_COPY, Hold::Everything).finish().unwrap();
    let queue = device.queue(QUEUE_GRAPHICS).unwrap();
    assert!(queue.submit(&[&copy], &[], &[]).is_err());
}

/// What `Checks::Safe` lets through: states of any numbers, and draws that
/// lack this or that. It becomes a batch like any other.
#[test]
fn safe_lists_of_any_numbers() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 8) % n
    };
    let (device, told) = recorder();
    let queue = device.queue(QUEUE_GRAPHICS).unwrap();
    let texture = |format, usage| device.texture(&TextureDesc { dimension: Dimension::D2, format, width: 64, height: 32, depth: 1, layers: 1, mips: 1, samples: 1, usage }).unwrap();
    let (color, depth) = (texture(Format::Rgba8Unorm, usage::TARGET), texture(Format::D32Float, usage::DEPTH));
    let bytes = device.buffer(4096).unwrap();
    let keep = StencilFace { fail: StencilOp::Keep, depth_fail: StencilOp::Keep, pass: StencilOp::Keep, test: Compare::Always };
    let vertex = Arc::new(opos_shader::read("shader vertex in 0 xy flat out 0 xyzw flat position 0 {
        v0 f32 = input 0 x v1 f32 = input 0 y v2 f32 = const 0.0 v3 f32 = const 1.0
        output 0 x v0 output 0 y v1 output 0 z v2 output 0 w v3
    }").unwrap());
    let pixel = Arc::new(opos_shader::read("shader pixel out 0 xyzw flat 0 { v0 f32 = const 1.0 output 0 x v0 output 0 y v0 output 0 z v0 output 0 w v0 }").unwrap());
    let pipelines = [None, Some(Compare::Less)].map(|test| {
        let desc = GraphicsDesc {
            vertex: vertex.clone(),
            middle: None,
            pixel: Some(pixel.clone()),
            elements: vec![Element { slot: 0, format: Format::Rg32Float, offset: 0, instances: 0, input: 0 }],
            topology: Topology::Triangles,
            strip_cut: false,
            raster: Raster { wire: false, cull: Cull::None, front_ccw: false, bias: 0, bias_clamp: 0.0, bias_slope: 0.0, clip_depth: true },
            depth: Depth { test, write: test.is_some(), stencil: false, read_mask: 255, write_mask: 255, front: keep, back: keep },
            depth_format: if test.is_some() { Format::D32Float } else { Format::Unknown },
            targets: vec![Target { format: Format::Rgba8Unorm, blend: None, logic: None, mask: 15 }],
            alpha_to_coverage: false,
            samples: 1,
            sample_mask: !0,
        };
        device.graphics(&desc).unwrap()
    });
    let (at, mut draws) = (bytes.memory.address + bytes.offset, 0);
    for turn in 0..500 {
        let mut list = device.list_with(QUEUE_GRAPHICS, Hold::Everything, opos_gpu::Checks::Safe);
        if turn % 4 != 0 {
            // All that a draw needs, for what follows to change.
            list.push(Command::Pipeline(pipelines[0].clone()));
            list.targets(&[&color], None);
            list.push(Command::Vertices { slot: 0, address: at, size: 4096, stride: 8 });
        }
        for _ in 0..=below(16) {
            let kind = below(12);
            let any = [0, 1, 7, 0x7FFF_FFFF, 0x8000_0000, u32::MAX, 0x7FC0_0000, 0x7F80_0000, 0x4280_0000, below(1 << 32) as u32];
            let mut number = || any[below(10) as usize];
            list.push(match kind {
                0 => Command::Pipeline(pipelines[number() as usize % 2].clone()),
                1 => Command::Targets { color: vec![(number() % 4 != 0).then(|| attached(&color))], depth: (number() % 2 == 0).then(|| attached(&depth)) },
                2 => Command::Viewports((0..number() % 20).map(|_| [0; 6].map(|_: u32| f32::from_bits(number()))).map(|[x, y, width, height, near, far]| Viewport { x, y, width, height, near, far }).collect()),
                3 => Command::Scissors((0..number() % 20).map(|_| [0; 4].map(|_: u32| number() as i32)).collect()),
                4 => Command::Vertices { slot: number() % 40, address: at + u64::from(number()), size: number(), stride: number() },
                5 => Command::Indices { address: at + u64::from(number()), size: number(), wide: number() % 2 == 0 },
                6 => Command::Topology([Topology::TriangleStrip, Topology::Lines, Topology::TriangleFan][number() as usize % 3]),
                7 => Command::ClearColor { target: attached(&color), color: [f32::from_bits(number()); 4], areas: vec![[0; 4].map(|_: u32| number() as i32)] },
                8 => Command::DrawIndexed { indices: number(), instances: number(), first: number(), base: number() as i32, first_instance: number() },
                9 => Command::ClearDepth { target: attached(&depth), depth: Some(f32::from_bits(number())), stencil: None, areas: vec![] },
                10 => Command::StencilRef(number() as u8),
                _ => Command::Draw { vertices: number(), instances: number(), first: number(), first_instance: number() },
            });
            if turn % 2 == 0 {
                list.push(Command::Draw { vertices: 3, instances: 1, first: 0, first_instance: 0 });
            }
        }
        let list = list.finish().unwrap_or_else(|e| panic!("list {turn}: {e:?}"));
        queue.submit(&[&list], &[], &[]).unwrap();
        queue.idle().unwrap();
        let told = std::mem::take(&mut *told.lock().unwrap());
        // One list alone is the batch itself.
        ends(&told);
        rules(&told);
        draws += told.iter().filter(|t| t.code() == PRIMITIVE).count();
    }
    assert!(draws > 100, "only {draws} draws");
}

fn attached(t: &Texture) -> Attachment {
    Attachment { part: Part { texture: t.clone(), mip: 0, layer: 0, plane: 0 }, format: t.desc.format, layers: 1 }
}
