//! Blending, logic operations, depth, stencil and interpolation: against
//! plain references written here, and against what WARP drew
//! (`warp/states.cpp` recorded it).

mod common;
use common::*;
use opos_gputypes::shader::*;
use opos_gputypes::*;

const S: u32 = 8;

/// `colour` of `warp/states.cpp`: some channels lie outside 0..1.
fn colour(x: u32, y: u32, n: u32) -> [f32; 4] {
    let k = |a: u32, b: u32, c: u32| (((x * a + y * b + n * c + n * n) % 49) as f32 - 8.0) / 32.0;
    [k(7, 19, 37), k(11, 23, 41), k(13, 29, 43), k(17, 31, 47)]
}

/// Corners of a triangle over the whole target.
fn cover(z: [f32; 3]) -> [[f32; 4]; 3] {
    [[-1.0, 1.0, z[0], 1.0], [3.0, 1.0, z[1], 1.0], [-1.0, -3.0, z[2], 1.0]]
}

/// Paints `colour(.., n)` and `colour(.., n + 100)` over the target.
fn paint(image: &Image, target: Target, constant: [f32; 4], n: u32) {
    let (vs, v) = pass(&[]);
    let (ps, p) = native(asking(shader(Stage::Pixel, vec![], vec![io(Interpolate::Flat); 2]), &[SysValue::PositionX, SysValue::PositionY]), move |r| {
        for l in r.lanes() {
            let at = |v| f32::from_bits(r.system(v, l)) as u32;
            let (x, y) = (at(SysValue::PositionX), at(SysValue::PositionY));
            r.set4(0, l, colour(x, y, n));
            r.set4(1, l, colour(x, y, n + 100));
        }
    });
    let mut state = desc(&vs, Some(&ps), elements(1), image.plane.format, 1);
    state.targets[0] = target;
    let (data, view) = (cover([0.5; 3]), [full(S, S)]);
    let mut d = drawing(&state, &v, Some(&p), Some(image), &view, stream(&data, 16), 3);
    d.blend = constant;
    draw(&d, 1);
}

const FACTORS: [Factor; 17] = [
    Factor::Zero,
    Factor::One,
    Factor::Src,
    Factor::InvSrc,
    Factor::SrcAlpha,
    Factor::InvSrcAlpha,
    Factor::Dst,
    Factor::InvDst,
    Factor::DstAlpha,
    Factor::InvDstAlpha,
    Factor::SrcAlphaSat,
    Factor::Constant,
    Factor::InvConstant,
    Factor::Src1,
    Factor::InvSrc1,
    Factor::Src1Alpha,
    Factor::InvSrc1Alpha,
];
const ALPHAS: [Factor; 10] = [
    Factor::Zero,
    Factor::One,
    Factor::SrcAlpha,
    Factor::InvSrcAlpha,
    Factor::DstAlpha,
    Factor::InvDstAlpha,
    Factor::SrcAlphaSat,
    Factor::Constant,
    Factor::Src1Alpha,
    Factor::InvSrc1Alpha,
];
const OPS: [BlendOp; 5] = [BlendOp::Add, BlendOp::Sub, BlendOp::RevSub, BlendOp::Min, BlendOp::Max];

/// One channel of blending, by the book, in f64.
fn reference(b: &Blend, s: [f64; 4], s1: [f64; 4], d: [f64; 4], k: [f64; 4], c: usize) -> f64 {
    let f = |f: Factor| match f {
        Factor::Zero => 0.0,
        Factor::One => 1.0,
        Factor::Src => s[c],
        Factor::InvSrc => 1.0 - s[c],
        Factor::SrcAlpha => s[3],
        Factor::InvSrcAlpha => 1.0 - s[3],
        Factor::Dst => d[c],
        Factor::InvDst => 1.0 - d[c],
        Factor::DstAlpha => d[3],
        Factor::InvDstAlpha => 1.0 - d[3],
        Factor::SrcAlphaSat if c == 3 => 1.0,
        Factor::SrcAlphaSat => s[3].min(1.0 - d[3]),
        Factor::Constant => k[c],
        Factor::InvConstant => 1.0 - k[c],
        Factor::Src1 => s1[c],
        Factor::InvSrc1 => 1.0 - s1[c],
        Factor::Src1Alpha => s1[3],
        Factor::InvSrc1Alpha => 1.0 - s1[3],
    };
    let (op, fs, fd) = if c == 3 { (b.op_alpha, b.src_alpha, b.dst_alpha) } else { (b.op, b.src, b.dst) };
    let (x, y) = (s[c] * f(fs), d[c] * f(fd));
    match op {
        BlendOp::Add => x + y,
        BlendOp::Sub => x - y,
        BlendOp::RevSub => y - x,
        BlendOp::Min => s[c].min(d[c]),
        BlendOp::Max => s[c].max(d[c]),
    }
}

#[test]
fn every_blend_state() {
    // Every pair of factors with every operation, for colour and for alpha;
    // the alpha's state walks on by another step, so they are mixed.
    let mut r = Random(77);
    for i in 0..17 * 17 * 5 {
        let j = (i * 7 + 3) % (17 * 17 * 5);
        let of = |i: usize| (FACTORS[i % 17], FACTORS[i / 17 % 17], OPS[i / 289]);
        let ((src, dst, op), (src_alpha, dst_alpha, op_alpha)) = (of(i), of(j));
        let blend = Blend { src, dst, op, src_alpha, dst_alpha, op_alpha };
        let constant: [f32; 4] = std::array::from_fn(|_| r.unit() * 1.5 - 0.25);
        let mask = if i % 3 == 0 { (r.next() % 16) as u8 } else { 15 };
        for (format, float) in [(Format::Rgba8Unorm, false), (Format::Bgra8Unorm, false), (Format::Rgba32Float, true)] {
            let image = Image::new(S, S, 1, 1, format, if float { 16 } else { 4 });
            let plain = Target { format, blend: None, logic: None, mask: 15 };
            paint(&image, plain, constant, i as u32 * 2);
            paint(&image, Target { blend: Some(blend), mask, ..plain }, constant, i as u32 * 2 + 1);
            let clamp = |v: f32| if float { v as f64 } else { v.clamp(0.0, 1.0) as f64 };
            for y in 0..S {
                for x in 0..S {
                    let first = colour(x, y, i as u32 * 2).map(clamp);
                    let old = if float { first } else { first.map(|v| (v * 255.0).round_ties_even() / 255.0) };
                    let (s, s1, k) = (colour(x, y, i as u32 * 2 + 1).map(clamp), colour(x, y, i as u32 * 2 + 101).map(clamp), constant.map(clamp));
                    for c in 0..4 {
                        let want = if mask & 1 << c == 0 { old[c] } else { reference(&blend, s, s1, old, k, c) };
                        let t = image.at(0, x, y, 0);
                        if float {
                            let got = f32::from_le_bytes(t[c * 4..c * 4 + 4].try_into().unwrap()) as f64;
                            assert!((got - want).abs() <= 1e-6, "{blend:?} channel {c}: {got}, not {want}");
                        } else {
                            let got = t[if format == Format::Bgra8Unorm && c < 3 { 2 - c } else { c }] as f64;
                            // At most the rounding of a half.
                            assert!((got - want.clamp(0.0, 1.0) * 255.0).abs() <= 0.5001, "{blend:?} {format:?} channel {c}: {got}, not {}", want * 255.0);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn every_logic_operation() {
    let truth: [fn(bool, bool) -> bool; 16] = [
        |_, _| false,
        |_, _| true,
        |s, _| s,
        |s, _| !s,
        |_, d| d,
        |_, d| !d,
        |s, d| s && d,
        |s, d| !(s && d),
        |s, d| s || d,
        |s, d| !(s || d),
        |s, d| s != d,
        |s, d| s == d,
        |s, d| s && !d,
        |s, d| !s && d,
        |s, d| s || !d,
        |s, d| !s || d,
    ];
    for op in 0..16u8 {
        for mask in 0..16u8 {
            for format in [Format::Rgba8Unorm, Format::Bgra8Unorm] {
                let [old, new, both] = std::array::from_fn(|_| Image::new(S, S, 1, 1, format, 4));
                let plain = Target { format, blend: None, logic: None, mask: 15 };
                paint(&old, plain, [0.0; 4], op as u32);
                paint(&both, plain, [0.0; 4], op as u32);
                paint(&new, plain, [0.0; 4], 50 + op as u32);
                paint(&both, Target { logic: Some(op), mask, ..plain }, [0.0; 4], 50 + op as u32);
                for i in 0..S * S {
                    let of = |m: &Image| m.at(0, i % S, i / S, 0).to_vec();
                    let (s, d, got) = (of(&new), of(&old), of(&both));
                    for bit in 0..32 {
                        let channel = if format == Format::Bgra8Unorm { [2, 1, 0, 3][bit / 8] } else { bit / 8 };
                        let get = |v: &[u8]| v[bit / 8] >> (bit % 8) & 1 != 0;
                        let want = if mask & 1 << channel == 0 { get(&d) } else { truth[op as usize](get(&s), get(&d)) };
                        assert_eq!(get(&got), want, "operation {op}, mask {mask}, bit {bit}");
                    }
                }
            }
        }
    }
}

const COMPARES: [Compare; 8] = [Compare::Never, Compare::Less, Compare::Equal, Compare::LessEqual, Compare::Greater, Compare::NotEqual, Compare::GreaterEqual, Compare::Always];
const STENCILS: [StencilOp; 8] =
    [StencilOp::Keep, StencilOp::Zero, StencilOp::Replace, StencilOp::IncClamp, StencilOp::DecClamp, StencilOp::Invert, StencilOp::IncWrap, StencilOp::DecWrap];

/// Draws a triangle over the depth target; with a pixel shader the tests come
/// after it.
fn deepen(image: &Image, depth: Depth, reference: u8, z: [f32; 3], turned: bool, late: bool) -> u64 {
    let (vs, v) = pass(&[]);
    let mut s = shader(Stage::Pixel, vec![], vec![]);
    s.blocks[0].push(Inst { first: Value(0), count: 0, op: Op::Store { to: Place::Shared, at: Value(0), values: [Value(0); 4], count: 1 } });
    let (ps, p) = native(s, |_| {});
    let mut state = desc(&vs, late.then_some(&ps), elements(1), Format::Unknown, image.plane.samples);
    state.targets.clear();
    state.depth = depth;
    state.depth_format = image.plane.format;
    let mut data = cover(z);
    if turned {
        data.swap(1, 2);
    }
    let view = [full(image.plane.width, image.plane.height)];
    let mut d = drawing(&state, &v, late.then_some(&p), None, &view, stream(&data, 16), 3);
    d.depth = Some(image.plane);
    d.stencil = reference;
    draw(&d, 1).samples
}

fn compare(c: Compare, a: u32, b: u32) -> bool {
    match c {
        Compare::Never => false,
        Compare::Less => a < b,
        Compare::Equal => a == b,
        Compare::LessEqual => a <= b,
        Compare::Greater => a > b,
        Compare::NotEqual => a != b,
        Compare::GreaterEqual => a >= b,
        Compare::Always => true,
    }
}

#[test]
fn every_stencil_state() {
    // Every operation in every place with every comparison, on both sides,
    // for values around the ends of the range, with random masks.
    let mut r = Random(5);
    for i in 0..8 * 8 * 8 * 8u32 {
        let face = |i: u32| StencilFace { fail: STENCILS[i as usize % 8], depth_fail: STENCILS[i as usize / 8 % 8], pass: STENCILS[i as usize / 64 % 8], test: COMPARES[i as usize / 512 % 8] };
        let (format, bytes, at) = r.pick(&[(Format::D24UnormS8, 4, 3), (Format::D32FloatS8, 8, 4)]);
        let depth = Depth {
            test: r.pick(&[None, Some(Compare::Less), Some(Compare::GreaterEqual)]),
            write: r.next() % 2 == 0,
            stencil: true,
            read_mask: r.pick(&[0xff, 0xff, 0x0f, 0xa5]),
            write_mask: r.pick(&[0xff, 0xff, 0xf0, 0x3c]),
            front: face(i),
            back: face(i.wrapping_mul(2731) + 77),
        };
        let reference = r.pick(&[0, 1, 0x7f, 0x80, 0xfe, 0xff, 0x33]);
        let (turned, late) = (r.next() % 2 == 0, r.next() % 2 == 0);
        let mut image = Image::new(S, 2, 1, 1, format, bytes);
        let row = image.plane.row as usize;
        let olds = [0u8, 1, 2, 0x7f, 0x80, 0xa5, 0xfe, 0xff];
        for y in 0..2 {
            for x in 0..8 {
                // The first row is nearer than what is drawn, the second farther.
                let z = if y == 0 { 0.25f32 } else { 0.75 };
                let t = &mut image.all()[y * row + x * bytes..][..bytes];
                match format {
                    Format::D24UnormS8 => t.copy_from_slice(&((z * 16777215.0) as u32).to_le_bytes()),
                    _ => t[..4].copy_from_slice(&z.to_le_bytes()),
                }
                t[at] = olds[x];
            }
        }
        let passed = deepen(&image, depth, reference, [0.5; 3], turned, late);
        let mut count = 0;
        for y in 0..2 {
            for (x, &old) in olds.iter().enumerate() {
                let f = if turned { &depth.back } else { &depth.front };
                let near = depth.test.is_none_or(|c| compare(c, 1, y * 2));
                let holds = compare(f.test, (reference & depth.read_mask) as u32, (old & depth.read_mask) as u32);
                let op = if !holds { f.fail } else if near { f.pass } else { f.depth_fail };
                let new = match op {
                    StencilOp::Keep => old,
                    StencilOp::Zero => 0,
                    StencilOp::Replace => reference,
                    StencilOp::IncClamp => if old == 255 { 255 } else { old + 1 },
                    StencilOp::DecClamp => if old == 0 { 0 } else { old - 1 },
                    StencilOp::Invert => 255 - old,
                    StencilOp::IncWrap => ((old as u32 + 1) % 256) as u8,
                    StencilOp::DecWrap => ((old as u32 + 255) % 256) as u8,
                };
                let want = (0..8).fold(0, |v, b| v | (if depth.write_mask >> b & 1 != 0 { new } else { old }) & 1 << b);
                let t = image.at(0, x as u32, y, 0);
                assert_eq!(t[at], want, "{depth:?} reference {reference} old {old} row {y} turned {turned} late {late}");
                let pass = holds && near;
                count += pass as u64;
                let z = match format {
                    Format::D24UnormS8 => (u32::from_le_bytes(t.try_into().unwrap()) & 0xff_ffff) as f32 / 16777215.0,
                    _ => f32::from_le_bytes(t[..4].try_into().unwrap()),
                };
                let written = pass && depth.write && depth.test.is_some();
                assert!((z - if written { 0.5 } else if y == 0 { 0.25 } else { 0.75 }).abs() < 1e-6);
            }
        }
        assert_eq!(passed, count);
    }
}

/// Reads the recording.
struct Record<'a>(&'a [u8]);
impl Record<'_> {
    fn u8(&mut self) -> u8 {
        let v = self.0[0];
        self.0 = &self.0[1..];
        v
    }
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.0[..4].try_into().unwrap());
        self.0 = &self.0[4..];
        v
    }
    fn f32s<const N: usize>(&mut self) -> [f32; N] {
        std::array::from_fn(|_| self.f32())
    }
}

/// How far a float may be from WARP's: one step of 1/255 of the value.
fn near(got: f32, want: f32) -> bool {
    (got - want).abs() <= want.abs().max(1.0) / 255.0
}

#[test]
fn warp_draws_the_same() {
    let mut r = Record(include_bytes!("warp/states.bin"));
    for format in [Format::Rgba8Unorm, Format::Rgba32Float] {
        let mut worst = 0.0f32;
        for i in 0..if format == Format::Rgba8Unorm { 300 } else { 60 } {
            let n: [u8; 7] = std::array::from_fn(|_| r.u8());
            let of = |k: usize| n[k] as usize;
            let constant = r.f32s();
            let blend = Blend { src: FACTORS[of(0)], dst: FACTORS[of(1)], op: OPS[of(2)], src_alpha: ALPHAS[of(3)], dst_alpha: ALPHAS[of(4)], op_alpha: OPS[of(5)] };
            let float = format == Format::Rgba32Float;
            let image = Image::new(S, S, 1, 1, format, if float { 16 } else { 4 });
            let plain = Target { format, blend: None, logic: None, mask: 15 };
            paint(&image, plain, constant, i * 2);
            paint(&image, Target { blend: Some(blend), mask: n[6], ..plain }, constant, i * 2 + 1);
            for p in 0..S * S {
                let t = image.at(0, p % S, p / S, 0);
                for c in 0..4 {
                    if float {
                        let (got, want) = (f32::from_le_bytes(t[c * 4..c * 4 + 4].try_into().unwrap()), r.f32());
                        assert!(near(got, want), "state {i} {blend:?} pixel {p} channel {c}: {got}, WARP {want}");
                        worst = worst.max((got - want).abs());
                    } else {
                        let (got, want) = (t[c] as i32, r.u8() as i32);
                        assert!((got - want).abs() <= 1, "state {i} {blend:?} constant {constant:?} mask {} pixel {p} channel {c}: {got}, WARP {want}", n[6]);
                        worst = worst.max((got - want).abs() as f32);
                    }
                }
            }
        }
        println!("{format:?}: at most {worst} from WARP");
    }
    for (format, bytes, at) in [(Format::D24UnormS8, 4, 3), (Format::D32FloatS8, 8, 4)] {
        let mut worst = 0.0f32;
        for i in 0..150 {
            let mut image = Image::new(S, S, 1, 1, format, bytes);
            let first = r.u8();
            for t in image.all().chunks_mut(bytes) {
                match format {
                    Format::D24UnormS8 => t.copy_from_slice(&(8388608u32).to_le_bytes()),
                    _ => t[..4].copy_from_slice(&0.5f32.to_le_bytes()),
                }
                t[at] = first;
            }
            for draw in 0..4 {
                let n: [u8; 15] = std::array::from_fn(|_| r.u8());
                let turned = r.u8() != 0;
                let z = r.f32s();
                let face = |k: usize| StencilFace { fail: STENCILS[n[k] as usize], depth_fail: STENCILS[n[k + 1] as usize], pass: STENCILS[n[k + 2] as usize], test: COMPARES[n[k + 3] as usize] };
                let depth = Depth {
                    test: (n[0] != 0).then_some(COMPARES[n[2] as usize]),
                    write: n[1] > 1,
                    stencil: n[3] != 0,
                    read_mask: n[4],
                    write_mask: n[5],
                    front: face(6),
                    back: face(10),
                };
                deepen(&image, depth, n[14], z, turned, draw % 2 == 1);
            }
            let depths: [f32; 64] = r.f32s();
            for p in 0..64 {
                let t = image.at(0, p % S, p / S, 0);
                let z = match format {
                    Format::D24UnormS8 => (u32::from_le_bytes(t.try_into().unwrap()) & 0xff_ffff) as f32 / 16777215.0,
                    _ => f32::from_le_bytes(t[..4].try_into().unwrap()),
                };
                assert!((z - depths[p as usize]).abs() < 1e-6, "{format:?} state {i} pixel {p}: depth {z}, WARP {}", depths[p as usize]);
                worst = worst.max((z - depths[p as usize]).abs());
                let stencil = r.u8();
                assert_eq!(t[at], stencil, "{format:?} state {i} pixel {p}: stencil");
            }
        }
        println!("{format:?}: at most {worst} from WARP");
    }
    // Perspective. A pixel on the edge of a clipped triangle may differ.
    let (vs, v) = pass(&[Interpolate::Smooth, Interpolate::Linear]);
    let inputs = vec![io(Interpolate::Flat), io(Interpolate::Smooth), io(Interpolate::Linear)];
    let (ps, p) = native(asking(shader(Stage::Pixel, inputs, vec![io(Interpolate::Flat); 2]), &[SysValue::PositionZ, SysValue::PositionW]), |r| {
        for l in r.lanes() {
            let [z, w] = [SysValue::PositionZ, SysValue::PositionW].map(|v| f32::from_bits(r.system(v, l)));
            r.set4(0, l, [r.f(1, 0, l), r.f(1, 1, l), r.f(1, 2, l), w]);
            r.set4(1, l, [r.f(2, 0, l), r.f(2, 1, l), r.f(2, 2, l), z]);
        }
    });
    let mut state = desc(&vs, Some(&ps), elements(3), Format::Rgba32Float, 1);
    state.targets.push(state.targets[0]);
    // WARP cuts a triangle at the viewport's border and rounds the new corners
    // to 1/256 pixel, which tilts it a little; here it is not cut.
    let (mut worst, mut worst_cut, mut edges) = (0.0f32, 0.0f32, 0);
    for _ in 0..30 {
        let data: [f32; 36] = r.f32s();
        let cut = data.chunks(12).any(|v| v[0].abs() > v[3] || v[1].abs() > v[3] || v[2] < 0.0);
        let images = [0, 1].map(|_| Image::new(S * 2, S * 2, 1, 1, Format::Rgba32Float, 16));
        let view = [full(S * 2, S * 2)];
        let mut d = drawing(&state, &v, Some(&p), Some(&images[0]), &view, stream(&data, 48), 3);
        d.color[1] = Some(images[1].plane);
        draw(&d, 1);
        for image in &images {
            for q in 0..256 {
                let got = image.f(q % 16, q / 16, 0);
                let want: [f32; 4] = r.f32s();
                if (want == [0.0; 4]) != (got[..] == [0.0; 4]) {
                    edges += 1;
                    continue;
                }
                for c in 0..4 {
                    let off = (got[c] - want[c]).abs() / want[c].abs().max(1.0);
                    let most = if cut { &mut worst_cut } else { &mut worst };
                    *most = most.max(off);
                }
            }
        }
    }
    println!("interpolation: at most {worst} from WARP, {worst_cut} where it cuts, {edges} pixels only in one");
    assert!(worst < 1e-5 && worst_cut < 6.0 / 255.0);
    assert!(r.0.is_empty());
    assert!(edges <= 20, "{edges} pixels covered by one alone");
}
