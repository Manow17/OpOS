//! Random uses of random resources: the layer's full checks take every list,
//! and a second judge, which knows nothing of the tracker's books, finds an
//! order between any two uses that need one. It also sees what shaders do
//! through heaps, which the layer does not.

use super::*;
use crate::tests::{Random, Spy};
use opos_gpu::{Device, Hold};
use opos_gputypes::{Area, Attachment, Format, Part, TextureDesc, usage};
use std::format;
use std::string::String;
use std::vec::Vec;

/// A use of some parts: `mip`, `layer` and how many; or of bytes.
#[derive(Clone, Debug)]
struct Used {
    /// The resource's number, and whether it is a texture.
    texture: bool,
    which: usize,
    from: [u64; 2],
    to: [u64; 2],
    by: Use,
}

impl Used {
    fn meets(&self, other: &Used) -> bool {
        (self.texture, self.which) == (other.texture, other.which) && (0..2).all(|i| self.from[i] < other.to[i] && other.from[i] < self.to[i])
    }
}

/// What a list says, in order.
enum Said {
    /// The uses of one command.
    Command(usize),
    Barrier { of: Option<(bool, usize, [u64; 2])>, before: Use, after: Use },
}

/// Whether `later` may follow `first`, by the barriers for them between alone.
fn ordered(first: Use, later: Use, between: &[(Use, Use)]) -> bool {
    let writes = |u: Use| bit(u) & WRITES != 0;
    // Uses that have seen it, or waited for it. A test ends with either use.
    let mut seen = if first == Use::DepthRead { TESTS } else { bit(first) };
    for &(before, after) in between.iter().filter(|(before, _)| *before != Use::Common) {
        if seen & bit(before) != 0 {
            seen |= if after == Use::Common { u16::MAX } else { bit(after) };
        }
    }
    // Depth is tested in the use that writes it as well.
    let enough = match later {
        Use::DepthRead => TESTS,
        Use::DepthWrite if !writes(first) => TESTS,
        by => bit(by),
    };
    seen & enough != 0
}

struct World {
    device: Device,
    spy: Arc<Spy>,
    textures: Vec<Texture>,
    buffers: Vec<Buffer>,
}

fn world(r: &mut Random) -> World {
    let (device, spy) = Spy::device();
    let mut textures = Vec::new();
    for i in 0..5 {
        let depth = i == 4;
        let format = if depth { Format::D24UnormS8 } else { Format::Rgba8Unorm };
        let usage = if depth { usage::DEPTH } else { usage::TARGET | usage::STORAGE } | usage::SAMPLED;
        let (dimension, deep) = if i == 3 { (Dimension::D3, 4) } else { (Dimension::D2, 1) };
        let layers = if i == 3 { 1 } else { 1 + r.below(3) };
        textures.push(device.texture(&TextureDesc { dimension, format, width: 16, height: 16, depth: deep, layers, mips: 1 + r.below(4), samples: 1, usage }).unwrap());
    }
    let memory = device.memory(8192).unwrap();
    // Two of them share a memory, and overlap.
    let buffers = std::vec![Buffer { memory: memory.clone(), offset: 0, size: 4096 }, Buffer { memory, offset: 2048, size: 4096 }, device.buffer(4096).unwrap()];
    World { device, spy, textures, buffers }
}

/// A list under way: what its commands use, and what they are.
struct Run<'a> {
    world: &'a World,
    list: List,
    tracker: Tracker,
    commands: Vec<Vec<Used>>,
}

impl Run<'_> {
    fn texture(&mut self, which: usize, mips: [u32; 2], layers: [u32; 2], by: Use) {
        self.tracker.texture(&mut self.list, &self.world.textures[which], mips, layers, by);
        let layers = if self.world.textures[which].desc.dimension == Dimension::D3 { [0, 1] } else { layers };
        let used = Used { texture: true, which, from: [mips[0].into(), layers[0].into()], to: [(mips[0] + mips[1]).into(), (layers[0] + layers[1]).into()], by };
        self.commands.last_mut().unwrap().push(used);
    }

    /// Bytes of a memory: buffers 0 and 1 lie in one.
    fn buffer(&mut self, which: usize, from: u64, size: u64, by: Use) -> Buffer {
        let b = &self.world.buffers[which];
        let some = Buffer { memory: b.memory.clone(), offset: b.offset + from, size };
        self.tracker.buffer(&mut self.list, &some, by);
        let used = Used { texture: false, which: which.max(1), from: [some.offset, 0], to: [some.offset + size, 1], by };
        self.commands.last_mut().unwrap().push(used);
        some
    }

    /// The command that all that was tracked since the last one is for.
    fn command(&mut self, command: Option<Command>) {
        self.list.push(Command::Marker(format!("{}", self.commands.len() - 1)));
        command.into_iter().for_each(|c| self.list.push(c));
        self.commands.push(Vec::new());
    }

    fn step(&mut self, r: &mut Random) {
        let textures = &self.world.textures;
        let which = r.below(4) as usize;
        let d = textures[which].desc;
        let (mip, layer) = (r.below(d.mips), r.below(d.layers));
        let part = |t: &Texture, mip: u32, layer: u32, plane: u8| Part { texture: t.clone(), mip, layer, plane };
        let word = |r: &mut Random, most: u32| u64::from(r.below(most)) * 4;
        match r.below(10) {
            0 => {
                let layers = if d.dimension == Dimension::D3 { 1 } else { 1 + r.below(d.layers - layer) };
                self.texture(which, [mip, 1], [layer, layers], Use::Target);
                let target = Attachment { part: part(&textures[which], mip, layer, 0), format: d.format, layers };
                self.command(Some(Command::ClearColor { target, color: [0.0; 4], areas: Vec::new() }));
            }
            1 => {
                let d = textures[4].desc;
                let (mip, layer) = (r.below(d.mips), r.below(d.layers));
                let what = 1 + r.below(3);
                self.texture(4, [mip, 1], [layer, 1], Use::DepthWrite);
                let target = Attachment { part: part(&textures[4], mip, layer, 0), format: d.format, layers: 1 };
                self.command(Some(Command::ClearDepth { target, depth: (what & 1 != 0).then_some(1.0), stencil: (what & 2 != 0).then_some(0), areas: Vec::new() }));
            }
            2 => {
                let which = r.below(5) as usize;
                let d = textures[which].desc;
                let (mip, layer) = (r.below(d.mips), r.below(d.layers));
                let plane = if which == 4 { r.below(2) as u8 } else { 0 };
                let area = Area { x0: 0, y0: 0, z0: 0, x1: 16 >> mip, y1: 16 >> mip, z1: 1 };
                let up = r.below(2) == 0;
                let at = word(r, 512);
                let buffer = self.world.buffers.len();
                let from = r.below(buffer as u32) as usize;
                let to = part(&textures[which], mip, layer, plane);
                if up {
                    let from = self.buffer(from, at, 2048, Use::CopyFrom);
                    self.texture(which, [mip, 1], [layer, 1], Use::CopyTo);
                    self.command(Some(Command::Upload { from, row: 64, slice: 1024, to, area }));
                } else {
                    self.texture(which, [mip, 1], [layer, 1], Use::CopyFrom);
                    let to_buffer = self.buffer(from, at, 2048, Use::CopyTo);
                    self.command(Some(Command::Download { from: to, area, to: to_buffer, row: 64, slice: 1024 }));
                }
            }
            3 => {
                // From one part to another of the same size, perhaps of the same texture.
                let other = r.below(4) as usize;
                let e = textures[other].desc;
                let (to_mip, to_layer) = (mip.min(e.mips - 1), r.below(e.layers));
                if to_mip != mip || (other, to_layer) == (which, layer) || (d.dimension == Dimension::D3) != (e.dimension == Dimension::D3) {
                    return;
                }
                self.texture(which, [mip, 1], [layer, 1], Use::CopyFrom);
                self.texture(other, [mip, 1], [to_layer, 1], Use::CopyTo);
                let area = Area { x0: 0, y0: 0, z0: 0, x1: 16 >> mip, y1: 16 >> mip, z1: 1 };
                let (from, to) = (part(&textures[which], mip, layer, 0), part(&textures[other], mip, to_layer, 0));
                self.command(Some(Command::CopyTexture { from, area, to, at: [0; 3] }));
            }
            4 => {
                let (at, size) = (word(r, 512), 4 + word(r, 500));
                let to = self.buffer(r.below(3) as usize, at, size, Use::CopyTo);
                self.command(Some(Command::FillBuffer { to, value: 1 }));
            }
            5 => {
                // Buffer 2 has a memory of its own.
                let (at, to, size) = (word(r, 512), word(r, 512), 4 + word(r, 500));
                let from = self.buffer(2, at, size, Use::CopyFrom);
                let to = self.buffer(r.below(2) as usize, to, size, Use::CopyTo);
                self.command(Some(Command::CopyBuffer { from, to }));
            }
            // Draws and dispatches: storage first, then what they read, then targets.
            _ => {
                let mut uses: Vec<Use> = (0..1 + r.below(4)).map(|_| *r.one(&[Use::Storage, Use::Sampled, Use::Sampled, Use::DepthRead, Use::Target, Use::DepthWrite, Use::Vertex, Use::Constant, Use::Index, Use::Indirect])).collect();
                uses.sort_by_key(|&u| if u == Use::Storage { 0 } else { 1 + u8::from(bit(u) & WRITES != 0) });
                if uses.contains(&Use::Storage) && r.below(2) == 0 {
                    self.tracker.storage(&mut self.list);
                }
                let mut parts: Vec<Used> = Vec::new();
                let mut attached = Vec::new();
                for by in uses {
                    let which = match by {
                        Use::DepthRead | Use::DepthWrite => 4,
                        Use::Sampled => r.below(5) as usize,
                        _ => r.below(4) as usize,
                    };
                    let whole = matches!(by, Use::Sampled) && r.below(3) == 0;
                    let d = textures[which].desc;
                    let (mips, layers) = if whole { ([0, d.mips], [0, d.layers]) } else { ([r.below(d.mips), 1], [r.below(d.layers), 1]) };
                    match by {
                        Use::Vertex | Use::Index | Use::Constant | Use::Indirect => {
                            let new = Used { texture: false, which: 1, from: [0; 2], to: [4096, 1], by };
                            if !parts.iter().any(|p| p.meets(&new)) {
                                self.buffer(0, 0, 4096, by);
                                parts.push(new);
                            }
                        }
                        _ => {
                            let to = [(mips[0] + mips[1]).into(), (layers[0] + layers[1]).into()];
                            let new = Used { texture: true, which, from: [mips[0].into(), layers[0].into()], to, by };
                            // Direct3D takes nothing that is read and written at once.
                            if parts.iter().any(|p| p.meets(&new)) {
                                continue;
                            }
                            self.texture(which, mips, layers, by);
                            parts.push(new);
                            if matches!(by, Use::Target | Use::DepthWrite) {
                                attached.push(Attachment { part: part(&textures[which], mips[0], layers[0], 0), format: d.format, layers: 1 });
                            }
                        }
                    }
                }
                // The layer sees the targets, as it would those of a draw.
                self.command(None);
                for target in attached {
                    self.list.push(match target.format {
                        Format::D24UnormS8 => Command::ClearDepth { target, depth: Some(0.0), stencil: Some(0), areas: Vec::new() },
                        _ => Command::ClearColor { target, color: [0.0; 4], areas: Vec::new() },
                    });
                }
            }
        }
    }
}

/// Everything that has to be in order and is not.
fn mistakes(world: &World, uses: &[Vec<Used>], commands: &[Command]) -> Vec<String> {
    let mut said = Vec::new();
    for command in commands {
        match command {
            Command::Marker(n) => said.push(Said::Command(n.parse().unwrap())),
            Command::Barrier { buffer, texture, before, after } => {
                let of = match (buffer, texture) {
                    (Some(b), _) => Some((false, if Arc::ptr_eq(&b.memory, &world.buffers[2].memory) { 2 } else { 1 }, [b.offset, b.offset + b.size])),
                    (_, Some(t)) => Some((true, world.textures.iter().position(|w| Arc::ptr_eq(&w.memory, &t.memory)).unwrap(), [0; 2])),
                    _ => None,
                };
                said.push(Said::Barrier { of, before: *before, after: *after });
            }
            _ => {}
        }
    }
    // Each part of a texture, and each stretch of bytes between two edges, has
    // a story of its own: every use comes after the last write, and a write
    // after the reads since then as well.
    let all = || uses.iter().flatten();
    let edges = |kind: (bool, usize), side: usize| {
        let mut edges: Vec<u64> = all().filter(|u| (u.texture, u.which) == kind).map(|u| u.from[side]).collect();
        edges.sort_unstable();
        edges.dedup();
        edges
    };
    // Mips and layers may be used many at once: every one of them.
    let cells = |kind: (bool, usize)| if kind.0 { [(0..4).collect(), (0..3).collect()] } else { [edges(kind, 0), std::vec![0]] };
    let mut wrong = Vec::new();
    for kind in [(false, 1), (false, 2), (true, 0), (true, 1), (true, 2), (true, 3), (true, 4)] {
        let [a, b] = cells(kind);
        for cell in a.iter().flat_map(|&x| b.iter().map(move |&y| [x, y])) {
            let mut write: Option<(Use, Vec<(Use, Use)>)> = None;
            let mut reads: Vec<(Use, Vec<(Use, Use)>)> = Vec::new();
            for said in &said {
                let n = match said {
                    Said::Barrier { of, before, after } => {
                        if of.as_ref().is_none_or(|&(texture, which, bytes)| (texture, which) == kind && (texture || bytes[0] <= cell[0] && cell[0] < bytes[1])) {
                            write.iter_mut().chain(&mut reads).for_each(|(_, since)| since.push((*before, *after)));
                        }
                        continue;
                    }
                    Said::Command(n) => *n,
                };
                for u in uses[n].iter().filter(|u| (u.texture, u.which) == kind && (0..2).all(|i| u.from[i] <= cell[i] && cell[i] < u.to[i])) {
                    let writes = bit(u.by) & WRITES != 0;
                    for (first, between) in write.iter().chain(reads.iter().filter(|_| writes)) {
                        if !ordered(*first, u.by, between) {
                            wrong.push(format!("command {n}, {u:?} at {cell:?} after {first:?} with {between:?}"));
                        }
                    }
                    if writes {
                        write = Some((u.by, Vec::new()));
                        reads.clear();
                    } else {
                        reads.push((u.by, Vec::new()));
                    }
                }
            }
        }
    }
    wrong
}

#[test]
fn random_uses_are_in_order() {
    let rounds = if cfg!(debug_assertions) { 400 } else { 4000 };
    let mut barriers = 0;
    for seed in 1..=rounds {
        let mut r = Random(seed * 0x9E37_79B9);
        let world = world(&mut r);
        // One tracker for two lists: the second begins anew.
        let mut tracker = Tracker::default();
        for _ in 0..2 {
            let list = world.device.list(opos_winabi::gpu::QUEUE_GRAPHICS, Hold::Everything);
            let mut run = Run { world: &world, list, tracker, commands: std::vec![Vec::new()] };
            for _ in 0..1 + r.below(40) {
                run.step(&mut r);
            }
            let Run { list, tracker: old, commands, .. } = run;
            tracker = old;
            tracker.submitted();
            if let Err(e) = list.finish() {
                panic!("seed {seed}: {e:?}\n{commands:?}");
            }
            let said = world.spy.last();
            let wrong = mistakes(&world, &commands, &said);
            assert!(wrong.is_empty(), "seed {seed}: {wrong:#?}");
            barriers += said.iter().filter(|c| matches!(c, Command::Barrier { .. })).count();
        }
    }
    assert!(barriers as u64 > rounds * 10);
}

/// What a frame does needs one barrier for each change, not more.
#[test]
fn a_frame_has_no_barriers_to_spare() {
    let (device, spy) = Spy::device();
    let desc = TextureDesc { dimension: Dimension::D2, format: Format::Rgba8Unorm, width: 64, height: 64, depth: 1, layers: 6, mips: 1, samples: 1, usage: usage::TARGET | usage::SAMPLED | usage::STORAGE };
    let texture = device.texture(&desc).unwrap();
    let buffer = device.buffer(4096).unwrap();
    let count = |work: &dyn Fn(&mut Tracker, &mut List)| {
        let mut list = device.list(opos_winabi::gpu::QUEUE_GRAPHICS, Hold::Everything);
        let mut tracker = Tracker::default();
        work(&mut tracker, &mut list);
        list.finish().unwrap();
        spy.last().iter().filter(|c| matches!(c, Command::Barrier { .. })).count()
    };
    // Drawn many times, then sampled many times.
    let draws = count(&|t, list| {
        for layer in 0..6 {
            for _ in 0..10 {
                t.texture(list, &texture, [0, 1], [layer, 1], Use::Target);
            }
        }
        list.push(Command::ClearColor { target: Attachment { part: Part { texture: texture.clone(), mip: 0, layer: 0, plane: 0 }, format: desc.format, layers: 6 }, color: [0.0; 4], areas: Vec::new() });
        for _ in 0..10 {
            t.texture(list, &texture, [0, 1], [0, 6], Use::Sampled);
        }
    });
    assert_eq!(draws, 1);
    // A buffer that is only read, by everything.
    let reads = count(&|t, list| [Use::Vertex, Use::Index, Use::Constant, Use::Sampled, Use::CopyFrom].into_iter().cycle().take(50).for_each(|u| t.buffer(list, &buffer, u)));
    assert_eq!(reads, 0);
    // Storage after storage: only where the caller asks, and once.
    let storage = count(&|t, list| {
        t.buffer(list, &buffer, Use::Storage);
        t.buffer(list, &buffer, Use::Storage);
        t.storage(list);
        t.storage(list);
    });
    assert_eq!(storage, 1);
}

#[test]
fn bytes_join_again() {
    let (device, _) = Spy::device();
    let buffer = device.buffer(1 << 16).unwrap();
    let mut list = device.list(opos_winabi::gpu::QUEUE_GRAPHICS, Hold::Everything);
    let mut tracker = Tracker::default();
    let mut r = Random(7);
    for _ in 0..1000 {
        let offset = u64::from(r.below(1 << 14)) * 4;
        let some = Buffer { offset, size: u64::from(r.below(4096) * 4 + 4).min((1 << 16) - offset), ..buffer.clone() };
        tracker.buffer(&mut list, &some, *r.one(&[Use::CopyTo, Use::Vertex, Use::Storage]));
        let ranges = &tracker.buffers.values().next().unwrap().ranges;
        let all: Vec<_> = ranges.iter().map(|(&s, &(e, b))| (s, e, b)).collect();
        assert!(all.iter().all(|(s, e, _)| s < e));
        assert!(all.windows(2).all(|w| w[0].1 <= w[1].0), "ranges over each other");
    }
    // All of it used in one way is one range.
    tracker.buffer(&mut list, &buffer, Use::Storage);
    tracker.buffer(&mut list, &buffer, Use::CopyTo);
    assert_eq!(tracker.buffers.values().next().unwrap().ranges.len(), 1);
    // Nothing, and what wraps, is nothing.
    tracker.buffer(&mut list, &Buffer { size: 0, ..buffer.clone() }, Use::CopyTo);
    tracker.buffer(&mut list, &Buffer { offset: u64::MAX, ..buffer }, Use::CopyTo);
}
