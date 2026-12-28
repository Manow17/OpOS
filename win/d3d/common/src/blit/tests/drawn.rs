//! Mips, stretched copies and resolves.

use super::*;

/// The mean of two texels a side, or of one where there is but one.
fn boxes(from: &[[f32; 4]], size: [u32; 3]) -> Vec<[f32; 4]> {
    let to = size.map(|s| (s / 2).max(1));
    let two = |s: u32, i: u32| if s > 1 { [i * 2, i * 2 + 1] } else { [0, 0] };
    let mut all = Vec::new();
    for z in 0..to[2] {
        for y in 0..to[1] {
            for x in 0..to[0] {
                let mut sum = [0.0; 4];
                for (z, y, x) in two(size[2], z).into_iter().flat_map(|z| two(size[1], y).map(move |y| (z, y))).flat_map(|(z, y)| two(size[0], x).map(move |x| (z, y, x))) {
                    let t = from[((z * size[1] + y) * size[0] + x) as usize];
                    (0..4).for_each(|c| sum[c] += t[c] / 8.0);
                }
                all.push(sum);
            }
        }
    }
    all
}

#[test]
fn mips_are_means() {
    let mut b = Bench::new();
    let mut r = Random(3);
    use Dimension::*;
    use Format::*;
    let shapes = [(D2, [16, 16, 1]), (D2, [13, 7, 3]), (D2, [1, 9, 1]), (Cube, [12, 12, 6]), (D1, [37, 1, 2]), (D3, [9, 6, 5]), (D3, [4, 4, 1])];
    for (dimension, size) in shapes {
        for format in [Rgba32Float, Rgba8Unorm, Rgba8Srgb, Bgra8Unorm, B5g6r5Unorm] {
            let longest: u32 = size[0].max(size[1]).max(if dimension == D3 { size[2] } else { 1 });
            let mips = longest.ilog2() + 1;
            let t = b.texture(dimension, format, size, mips, 1, usage::TARGET);
            let layers = if dimension == D3 { 1 } else { size[2] };
            // Every layer but the last, where there are several; that one stays as it is.
            let made = [0, if layers > 1 { layers - 1 } else { 1 }];
            for layer in 0..layers {
                for mip in 0..mips {
                    let p = part(&t, mip, layer, 0);
                    let [w, h, d] = Bench::size(&p);
                    let texels = if mip == 0 { shares(&mut r, w * h * d) } else { std::vec![[0.25; 4]; (w * h * d) as usize] };
                    b.write_floats(&p, &texels);
                }
            }
            b.run(|blit, list, tracker| blit.mips(list, tracker, &t, format, [0, mips - 1], made)).unwrap();
            for layer in 0..layers {
                for mip in 1..mips {
                    let (above, here) = (part(&t, mip - 1, layer, 0), part(&t, mip, layer, 0));
                    let got = b.read_floats(&here);
                    let want = if layer < made[1] { boxes(&b.read_floats(&above), Bench::size(&above)) } else { std::vec![decode(format, &encode(format, [0.25; 4])); got.len()] };
                    for (i, (got, want)) in got.into_iter().zip(want).enumerate() {
                        // What a format lacks reads as it always does.
                        let want = decode(format, &encode(format, want));
                        close(got, want, step(format), &text!("{format:?} {size:?} mip {mip} layer {layer} at {i}"));
                    }
                }
            }
        }
    }
}

/// Numbers that a program got from WARP: x * x in a row, then `GenerateMips`.
#[test]
fn mips_are_those_of_windows() {
    let mut b = Bench::new();
    let mut all = |dimension, size: [u32; 3], mips: &[&[f32]]| {
        let t = b.texture(dimension, Format::R32Float, size, mips.len() as u32 + 1, 1, usage::TARGET);
        let squares: Vec<[f32; 4]> = (0..size.iter().product()).map(|i| [(i * i) as f32, 0.0, 0.0, 1.0]).collect();
        b.write_floats(&part(&t, 0, 0, 0), &squares);
        b.run(|blit, list, tracker| blit.mips(list, tracker, &t, Format::R32Float, [0, mips.len() as u32], [0, 1])).unwrap();
        for (i, want) in mips.iter().enumerate() {
            let got: Vec<f32> = b.read_floats(&part(&t, i as u32 + 1, 0, 0)).iter().map(|t| t[0]).collect();
            assert_eq!(got, *want, "mip {} of {size:?}", i + 1);
        }
    };
    all(Dimension::D2, [5, 3, 1], &[&[15.5, 31.5], &[23.5]]);
    all(Dimension::D2, [4, 4, 1], &[&[10.5, 24.5, 114.5, 160.5], &[77.5]]);
    all(Dimension::D2, [7, 1, 1], &[&[0.5, 6.5, 20.5], &[3.5]]);
    all(Dimension::D3, [4, 2, 3], &[&[62.5, 92.5], &[77.5]]);
}

/// What a coordinate falls on: a texel, or two and the share of the second.
fn between(at: f64, least: u32, most: u32) -> (u32, u32, f64) {
    let at = at.clamp(f64::from(least) + 0.5, f64::from(most) - 0.5) - 0.5;
    let low = at.floor();
    (low as u32, (low as u32 + 1).min(most - 1), at - low)
}

#[test]
fn stretched_copies_are_samples() {
    let mut b = Bench::new();
    let mut r = Random(8);
    use Format::*;
    for round in 0..if cfg!(debug_assertions) { 40 } else { 300 } {
        let (from_format, to_format) = (*r.one(&[Rgba32Float, Rgba8Unorm, Rgba8Srgb, Bgra8Unorm, Bgrx8Unorm, B5g6r5Unorm, R8Unorm]), *r.one(&[Rgba32Float, Rgba8Unorm, Rgba8Srgb, Bgra8Unorm, B5g6r5Unorm]));
        let volume = r.below(4) == 0;
        let size = [1 + r.below(24), 1 + r.below(24), 1 + r.below(3)];
        let to_size = [1 + r.below(24), 1 + r.below(24), 1 + r.below(3)];
        let from = b.texture(if volume { Dimension::D3 } else { Dimension::D2 }, from_format, size, 1, 1, 0);
        let to = b.texture(Dimension::D2, to_format, to_size, 1, 1, usage::TARGET);
        let layer = r.below(size[2]);
        let (from_part, to_part) = (part(&from, 0, layer, 0), part(&to, 0, r.below(to_size[2]), 0));
        let whole = part(&from, 0, if volume { 0 } else { layer }, 0);
        let texels = shares(&mut r, size[0] * size[1] * if volume { size[2] } else { 1 });
        b.write_floats(&whole, &texels);
        let texels = b.read_floats(&whole);
        let texels = &texels[(if volume { layer } else { 0 } * size[0] * size[1]) as usize..];
        let before = shares(&mut r, to_size[0] * to_size[1]);
        b.write_floats(&to_part, &before);
        let before = b.read_floats(&to_part);

        let mut side = |most: u32| {
            let first = r.below(most);
            (first, first + 1 + r.below(most - first))
        };
        let ([x0, y0], [x1, y1]) = ([side(size[0]), side(size[1])].map(|s| s.0), [size[0], size[1]]);
        let area = [x0, y0, x0 + 1 + (x1 - x0) / 2, y0 + 1 + (y1 - y0 - 1) / 2].map(|v| v);
        let area = [area[0], area[1], area[2].min(size[0]), area[3].min(size[1])];
        let (tx, ty) = (side(to_size[0]), side(to_size[1]));
        let to_area = [tx.0, ty.0, tx.1, ty.1];
        let linear = r.below(2) == 0;
        let swizzle = if from_format == R8Unorm { [0, 0, 0, 5] } else { [0, 1, 2, 3] };
        b.run(|blit, list, tracker| blit.stretch(list, tracker, &Seen { part: from_part, area, format: from_format, swizzle, table: None }, &into(&to_part, to_area, to_format), linear)).unwrap();

        let got = b.read_floats(&to_part);
        let texel = |x: u32, y: u32| {
            let t = texels[(y * size[0] + x) as usize];
            swizzle.map(|s| if s == 5 { 1.0 } else { t[usize::from(s)] })
        };
        for (i, got) in got.into_iter().enumerate() {
            let (x, y) = (i as u32 % to_size[0], i as u32 / to_size[0]);
            let what = text!("round {round}: {from_format:?} {area:?} to {to_format:?} {to_area:?}, linear {linear}, at {x} {y}");
            if x < to_area[0] || x >= to_area[2] || y < to_area[1] || y >= to_area[3] {
                assert_eq!(got, before[i], "{what}");
                continue;
            }
            let at = [x, y].into_iter().enumerate().map(|(i, v)| f64::from(area[i]) + (f64::from(v - to_area[i]) + 0.5) * f64::from(area[i + 2] - area[i]) / f64::from(to_area[i + 2] - to_area[i])).collect::<Vec<_>>();
            let coded = |v| decode(to_format, &encode(to_format, v));
            if linear {
                let ((x0, x1, fx), (y0, y1, fy)) = (between(at[0], area[0], area[2]), between(at[1], area[1], area[3]));
                let mix = |a: [f32; 4], b: [f32; 4], f: f64| core::array::from_fn(|c| a[c] + (b[c] - a[c]) * f as f32);
                let want = mix(mix(texel(x0, y0), texel(x1, y0), fx), mix(texel(x0, y1), texel(x1, y1), fx), fy);
                // Shares are whole 256ths, on either side.
                close(got, coded(want), step(to_format) + 2.0 / 256.0, &what);
            } else {
                // On an edge between two texels it may be either.
                let near = |at: f64, most: u32| [(at - 1e-4).max(0.0) as u32, ((at + 1e-4) as u32).min(most - 1)];
                let fits = near(at[1], area[3]).into_iter().any(|y| near(at[0], area[2]).into_iter().any(|x| coded(texel(x, y)).iter().zip(got).all(|(a, b)| (a - b).abs() <= step(to_format))));
                assert!(fits, "{what}: {got:?}");
            }
        }
    }
}

/// Whole numbers keep every bit.
#[test]
fn whole_numbers_are_stretched_too() {
    let mut b = Bench::new();
    let from = b.texture(Dimension::D2, Format::Rg32Uint, [2, 2, 1], 1, 1, 0);
    let to = b.texture(Dimension::D2, Format::Rgba32Uint, [4, 4, 1], 1, 1, usage::TARGET);
    let (from, to) = (part(&from, 0, 0, 0), part(&to, 0, 0, 0));
    let words = [u32::MAX, 0x7FC0_0001, 0xFF80_0001, 3, 4, 5, 0x8000_0000, 7];
    b.write(&from, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    b.run(|blit, list, tracker| blit.stretch(list, tracker, &seen(&from, [0, 0, 2, 2], Format::Rg32Uint), &into(&to, [0, 0, 4, 4], Format::Rgba32Uint), true)).unwrap();
    let got: Vec<u32> = b.read(&to).as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect();
    for (i, t) in got.chunks(4).enumerate() {
        let at = (i / 4 / 2 * 2 + i % 4 / 2) * 2;
        assert_eq!(t, [words[at], words[at + 1], 0, 1]);
    }
    // They become no fractions.
    let float = b.texture(Dimension::D2, Format::Rgba32Float, [4, 4, 1], 1, 1, usage::TARGET);
    let wrong = b.run(|blit, list, tracker| blit.stretch(list, tracker, &seen(&from, [0, 0, 2, 2], Format::Rg32Uint), &into(&part(&float, 0, 0, 0), [0, 0, 4, 4], Format::Rgba32Float), false));
    assert!(matches!(wrong, Err(Error::Invalid(_))));
}

/// Fills a texture with samples: sample s of pixel (x, y) is texel
/// (x * samples + s, y) of `texels`.
fn fill(b: &mut Bench, to: &Part, into: To, texels: &Part, format: Format) {
    let samples = to.texture.desc.samples;
    let mut s = Builder::new(Stage::Pixel);
    s.per_sample();
    let [x, y] = [SysValue::PositionX, SysValue::PositionY].map(|v| {
        let at = s.one(Op::System(v));
        s.convert(Conv::FloatToInt, Type::I32, at)
    });
    let (count, sample, zero) = (s.i32(samples as i32), s.one(Op::System(SysValue::SampleIndex)), s.i32(0));
    let x = s.op(1, Op::Ternary(Tri::Mad, x, count, sample))[0];
    let t = if matches!(into, To::Stencil(_)) { Type::I32 } else { Type::F32 };
    let texel = s.op_as(t, 4, Op::Fetch { view: Bound { table: 0, index: zero, varies: false }, at: [x, y, zero, zero], lod: zero, sample: zero });
    match into {
        To::Color(_) => (0..4).for_each(|c| s.output(0, c, None, texel[c as usize])),
        _ => s.output(into.slot().into(), 0, None, texel[0]),
    }
    let shader = Arc::new(s.finish().unwrap());
    let gpu = b.gpu.clone();
    let pipeline = covering(&gpu.device, &gpu.pipelines, gpu.tools.shader(What::Cover).unwrap(), shader, into, samples).unwrap();
    let quad = Quad { pipeline, sampler: gpu.tools.sampler(&gpu.device).unwrap(), to: into };
    b.run(|blit, list, tracker| {
        let view = blit.view(texels, format, SAME).unwrap();
        tracker.texture(list, &texels.texture, [0, 1], layers(texels), Use::Sampled);
        tracker.texture(list, &to.texture, [0, 1], layers(to), if deep(&to.texture) { Use::DepthWrite } else { Use::Target });
        let [width, height, _] = extent(&to.texture, 0);
        quad.draw(list, view, &[0; word::COUNT], to, [0, 0, width, height]);
    });
}

fn combined<T: Copy>(how: ResolveHow, samples: &[T], less: impl Fn(T, T) -> bool, mean: impl Fn(&[T]) -> T) -> T {
    match how {
        ResolveHow::First => samples[0],
        ResolveHow::Average => mean(samples),
        ResolveHow::Min => samples.iter().copied().reduce(|a, b| if less(b, a) { b } else { a }).unwrap(),
        ResolveHow::Max => samples.iter().copied().reduce(|a, b| if less(a, b) { b } else { a }).unwrap(),
    }
}

const HOW: [ResolveHow; 4] = [ResolveHow::Average, ResolveHow::Min, ResolveHow::Max, ResolveHow::First];

#[test]
fn samples_are_resolved() {
    let mut b = Bench::new();
    let mut r = Random(21);
    let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
    for round in 0..if cfg!(debug_assertions) { 48 } else { 300 } {
        let samples = *r.one(&[2, 4, 8]);
        let how = HOW[round % 4];
        let (width, height) = (1 + r.below(12), 1 + r.below(12));
        let format = *r.one(&[Format::Rgba32Float, Format::Rgba8Unorm, Format::Bgra8Unorm]);
        let from = part(&b.texture(Dimension::D2, format, [width, height, 2], 1, samples, usage::TARGET), 0, r.below(2), 0);
        let texels = part(&b.texture(Dimension::D2, format, [width * samples, height, 1], 1, 1, 0), 0, 0, 0);
        let some = shares(&mut r, width * height * samples);
        b.write_floats(&texels, &some);
        let some = b.read_floats(&texels);
        fill(&mut b, &from, To::Color(format), &texels, format);

        // A whole one, a part of it; into a target, into what is none.
        let whole = r.below(3) == 0;
        let to_size = if whole { [width, height] } else { [width + r.below(5), height + r.below(5)] };
        let to = part(&b.texture(Dimension::D2, format, [to_size[0], to_size[1], 1], 1, 1, *r.one(&[0, usage::TARGET])), 0, 0, 0);
        let before = shares(&mut r, to_size[0] * to_size[1]);
        b.write_floats(&to, &before);
        let before = b.read_floats(&to);
        let area = if whole { [0, 0, width, height] } else { [r.below(width), r.below(height), width, height] };
        let at = [0, 1].map(|i| r.below(to_size[i] - (area[i + 2] - area[i]) + 1));
        b.run(|blit, list, tracker| blit.resolve(list, tracker, (&from, area), (&to, at), format, how)).unwrap();
        for (i, got) in b.read_floats(&to).into_iter().enumerate() {
            let (x, y) = ((i as u32 % to_size[0]).wrapping_sub(at[0]), (i as u32 / to_size[0]).wrapping_sub(at[1]));
            let what = text!("round {round}: {samples} samples, {how:?}, {format:?} {area:?} to {at:?} at {i}");
            if x >= area[2] - area[0] || y >= area[3] - area[1] {
                assert_eq!(got, before[i], "{what}");
                continue;
            }
            let first = (((y + area[1]) * width + x + area[0]) * samples) as usize;
            let want = core::array::from_fn(|c| combined(how, &some[first..first + samples as usize].iter().map(|t| t[c]).collect::<Vec<_>>(), |a, b| a < b, mean));
            close(got, decode(format, &encode(format, want)), step(format), &what);
        }
    }
}

/// Depth and stencil, each by itself: the other plane stays.
#[test]
fn planes_of_depth_are_resolved() {
    let mut b = Bench::new();
    let mut r = Random(5);
    let mean = |s: &[f32]| s.iter().sum::<f32>() / s.len() as f32;
    for (round, format) in [Format::D32Float, Format::D24UnormS8, Format::D32FloatS8, Format::D16Unorm].into_iter().flat_map(|f| HOW.map(|how| (how, f))).enumerate() {
        let (how, format) = format;
        let samples = *r.one(&[2, 4, 8]);
        let (width, height) = (5, 4);
        let stencil = matches!(format, Format::D24UnormS8 | Format::D32FloatS8);
        let from = b.texture(Dimension::D2, format, [width, height, 1], 1, samples, usage::DEPTH);
        let to = b.texture(Dimension::D2, format, [width + 2, height + 1, 1], 1, 1, usage::DEPTH);
        let count = (width * height * samples) as usize;
        let depths = part(&b.texture(Dimension::D2, Format::R32Float, [width * samples, height, 1], 1, 1, 0), 0, 0, 0);
        let some = shares(&mut r, count as u32);
        b.write_floats(&depths, &some);
        fill(&mut b, &part(&from, 0, 0, 0), To::Depth(format), &depths, Format::R32Float);
        let counts = part(&b.texture(Dimension::D2, Format::R8Uint, [width * samples, height, 1], 1, 1, 0), 0, 0, 0);
        let numbers: Vec<u8> = (0..count).map(|_| r.next() as u8).collect();
        b.write(&counts, &numbers);
        if stencil {
            fill(&mut b, &part(&from, 0, 0, 0), To::Stencil(format), &counts, Format::R8Uint);
        }
        b.run(|_, list, tracker| {
            let target = Attachment { part: part(&to, 0, 0, 0), format, layers: 1 };
            tracker.texture(list, &to, [0, 1], [0, 1], Use::DepthWrite);
            list.push(Command::ClearDepth { target, depth: Some(0.5), stencil: stencil.then_some(77), areas: Vec::new() });
        });

        let place = |i: usize| {
            let (x, y) = ((i as u32 % (width + 2)).wrapping_sub(2), (i as u32 / (width + 2)).wrapping_sub(1));
            (x < width - 1 && y < height).then(|| ((y * width + x + 1) * samples) as usize)
        };
        let area = [1, 0, width, height];
        let what = text!("round {round}: {format:?}, {samples} samples, {how:?}");
        b.run(|blit, list, tracker| blit.resolve(list, tracker, (&part(&from, 0, 0, 0), area), (&part(&to, 0, 0, 0), [2, 1]), format, how)).unwrap();
        let depth = |bytes: Vec<u8>| -> Vec<f32> {
            match format {
                Format::D16Unorm => bytes.as_chunks::<2>().0.iter().map(|b| f32::from(u16::from_le_bytes(*b)) / 65535.0).collect(),
                Format::D24UnormS8 => bytes.as_chunks::<4>().0.iter().map(|b| (u32::from_le_bytes(*b) & 0xFF_FFFF) as f32 / 16_777_215.0).collect(),
                _ => bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
            }
        };
        for (i, got) in depth(b.read(&part(&to, 0, 0, 0))).into_iter().enumerate() {
            let want = place(i).map_or(0.5, |first| combined(how, &some[first..first + samples as usize].iter().map(|t| t[0]).collect::<Vec<_>>(), |a, b| a < b, mean));
            assert!((got - want).abs() < 2e-5, "{what} at {i}: {got}, not {want}");
        }
        if !stencil {
            continue;
        }
        assert!(b.read(&part(&to, 0, 0, 1)).iter().all(|s| *s == 77), "{what}: depth changed stencil");
        let answer = b.run(|blit, list, tracker| blit.resolve(list, tracker, (&part(&from, 0, 0, 1), area), (&part(&to, 0, 0, 1), [2, 1]), format, how));
        if how == ResolveHow::Average {
            assert!(matches!(answer, Err(Error::Invalid(_))));
            continue;
        }
        let kept = b.read(&part(&to, 0, 0, 0));
        answer.unwrap();
        for (i, got) in b.read(&part(&to, 0, 0, 1)).into_iter().enumerate() {
            let want = place(i).map_or(77, |first| combined(how, &numbers[first..first + samples as usize], |a, b| a < b, |_| 0));
            assert_eq!(got, want, "{what}: stencil at {i}");
        }
        assert_eq!(b.read(&part(&to, 0, 0, 0)), kept, "{what}: stencil changed depth");
    }
}

/// Direct3D 9 stretches from targets with samples.
#[test]
fn samples_are_stretched_as_their_mean() {
    let mut b = Bench::new();
    let format = Format::Rgba8Unorm;
    let from = part(&b.texture(Dimension::D2, format, [2, 2, 1], 1, 4, usage::TARGET), 0, 0, 0);
    let texels = part(&b.texture(Dimension::D2, format, [8, 2, 1], 1, 1, 0), 0, 0, 0);
    let some = shares(&mut Random(2), 16);
    b.write_floats(&texels, &some);
    fill(&mut b, &from, To::Color(format), &texels, format);
    let to = part(&b.texture(Dimension::D2, Format::Bgra8Unorm, [4, 4, 1], 1, 1, usage::TARGET), 0, 0, 0);
    b.run(|blit, list, tracker| blit.stretch(list, tracker, &seen(&from, [0, 0, 2, 2], format), &into(&to, [0, 0, 4, 4], Format::Bgra8Unorm), false)).unwrap();
    for (i, got) in b.read_floats(&to).into_iter().enumerate() {
        let first = (i / 4 / 2 * 2 + i % 4 / 2) * 4;
        let want = core::array::from_fn(|c| some[first..first + 4].iter().map(|t| t[c]).sum::<f32>() / 4.0);
        close(got, want, 2.0 / 255.0, &text!("at {i}"));
    }
}

/// The layer does not see what shaders read, so the list itself is looked at:
/// between what was drawn or stored and the draw that reads it stands a barrier.
#[test]
fn blits_wait_for_what_they_read() {
    let (device, spy) = Spy::device();
    let gpu = Gpu::over(device).unwrap();
    let mut b = Bench { blit: Blit::new(&gpu), gpu, runs: 0 };
    let f = Format::Rgba8Unorm;
    let from = b.texture(Dimension::D2, f, [8, 8, 1], 4, 1, usage::TARGET);
    let samples = b.texture(Dimension::D2, f, [8, 8, 1], 1, 4, usage::TARGET);
    let to = part(&b.texture(Dimension::D2, f, [8, 8, 1], 1, 1, usage::TARGET), 0, 0, 0);
    let colors = table(&b, &[[0.0; 4]; 2], false);
    let all = [0, 0, 8, 8];
    let mut check = |what: &str, reads: &Texture, buffer: bool, draws: usize, record: &dyn Fn(&mut Blit, &mut List, &mut Tracker) -> Result<(), Error>| {
        let mut list = b.gpu.device.list(QUEUE_GRAPHICS, Hold::Everything);
        let mut tracker = Tracker::default();
        tracker.buffer(&mut list, &colors.colors, Use::Storage);
        tracker.texture(&mut list, reads, [0, 1], [0, 1], Use::Target);
        list.push(Command::ClearColor { target: Attachment { part: part(reads, 0, 0, 0), format: f, layers: 1 }, color: [0.0; 4], areas: Vec::new() });
        record(&mut b.blit, &mut list, &mut tracker).unwrap();
        list.finish().unwrap();
        let commands = spy.last();
        let parts: Vec<&[Command]> = commands.split_inclusive(|c| matches!(c, Command::Draw { .. })).filter(|p| matches!(p.last(), Some(Command::Draw { .. }))).collect();
        assert_eq!(parts.len(), draws, "{what}");
        for (i, part) in parts.into_iter().enumerate() {
            let picture = |c: &Command| matches!(c, Command::Barrier { texture: Some(t), before: Use::Target, after: Use::Sampled, .. } if Arc::ptr_eq(&t.memory, &reads.memory));
            assert!(part.iter().any(picture), "{what}, draw {i}: the picture");
            let table = |c: &Command| matches!(c, Command::Barrier { buffer: Some(t), before: Use::Storage, after: Use::Sampled, .. } if Arc::ptr_eq(&t.memory, &colors.colors.memory));
            assert!(!buffer || part.iter().any(table), "{what}, draw {i}: the table");
        }
    };
    check("mips", &from, false, 3, &|blit, list, tracker| blit.mips(list, tracker, &from, f, [0, 3], [0, 1]));
    let source = part(&from, 0, 0, 0);
    check("a stretched copy", &from, true, 1, &|blit, list, tracker| blit.stretch(list, tracker, &Seen { table: Some(colors.clone()), ..seen(&source, all, f) }, &into(&to, all, f), true));
    check("a resolve", &samples, false, 1, &|blit, list, tracker| blit.resolve(list, tracker, (&part(&samples, 0, 0, 0), all), (&to, [0, 0]), f, ResolveHow::Max));
}

/// Mistakes come back at once, and the list they were asked of still runs.
#[test]
fn mistakes_leave_the_list_as_it_was() {
    let mut b = Bench::new();
    let plain = b.texture(Dimension::D2, Format::Rgba8Unorm, [8, 8, 1], 2, 1, 0);
    let target = b.texture(Dimension::D2, Format::Rgba8Unorm, [8, 8, 1], 2, 1, usage::TARGET);
    let samples = b.texture(Dimension::D2, Format::Rgba8Unorm, [8, 8, 1], 1, 4, usage::TARGET);
    let f = Format::Rgba8Unorm;
    let all = [0, 0, 8, 8];
    let p = |t: &Texture, mip, layer, plane| part(t, mip, layer, plane);
    b.run(|blit, list, tracker| {
        let wrong = |answer: Result<(), Error>| assert!(matches!(answer, Err(Error::Invalid(_))));
        wrong(blit.mips(list, tracker, &plain, f, [0, 1], [0, 1]));
        for (mips, layers) in [([0, 2], [0, 1]), ([2, 0], [0, 1]), ([u32::MAX, 1], [0, 1]), ([0, 1], [1, 1]), ([0, 1], [0, 0]), ([0, 1], [u32::MAX, 2])] {
            wrong(blit.mips(list, tracker, &target, f, mips, layers));
        }
        let good = seen(&p(&plain, 0, 0, 0), all, f);
        wrong(blit.stretch(list, tracker, &good, &into(&p(&plain, 1, 0, 0), [0, 0, 1, 1], f), true));
        wrong(blit.stretch(list, tracker, &seen(&p(&target, 0, 0, 0), all, f), &into(&p(&target, 0, 0, 0), [0, 0, 1, 1], f), true));
        for (from, area, to, to_area) in [
            (p(&plain, 2, 0, 0), all, p(&target, 0, 0, 0), all),
            (p(&plain, 0, 1, 0), all, p(&target, 0, 0, 0), all),
            (p(&plain, 0, 0, 1), all, p(&target, 0, 0, 0), all),
            (p(&plain, 0, 0, 0), [0, 0, 9, 8], p(&target, 0, 0, 0), all),
            (p(&plain, 0, 0, 0), [4, 0, 4, 8], p(&target, 0, 0, 0), all),
            (p(&plain, 0, 0, 0), all, p(&target, 1, 0, 0), all),
            (p(&plain, 0, 0, 0), all, p(&target, 0, 0, 0), [8, 8, 0, 0]),
        ] {
            wrong(blit.stretch(list, tracker, &seen(&from, area, f), &into(&to, to_area, f), true));
        }
        let how = ResolveHow::Average;
        wrong(blit.resolve(list, tracker, (&p(&plain, 0, 0, 0), all), (&p(&target, 0, 0, 0), [0, 0]), f, how));
        wrong(blit.resolve(list, tracker, (&p(&samples, 0, 0, 0), all), (&p(&samples, 0, 0, 0), [0, 0]), f, how));
        wrong(blit.resolve(list, tracker, (&p(&samples, 0, 0, 0), all), (&p(&target, 0, 0, 0), [1, 0]), f, how));
        wrong(blit.resolve(list, tracker, (&p(&samples, 0, 0, 0), all), (&p(&target, 0, 0, 0), [u32::MAX, 0]), f, how));
        wrong(blit.resolve(list, tracker, (&p(&samples, 0, 0, 0), all), (&p(&target, 0, 0, 0), [0, 0]), Format::Rgba8Uint, how));
        blit.stretch(list, tracker, &good, &into(&p(&target, 0, 0, 0), all, f), true).unwrap();
    });
}

fn table(b: &Bench, entries: &[[f32; 4]], palette: bool) -> Table {
    let colors = b.gpu.device.buffer(entries.len() as u64 * 16).unwrap();
    let words: Vec<u8> = entries.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
    // SAFETY: new memory of that size.
    unsafe { colors.memory.cpu.add(colors.offset as usize).copy_from_nonoverlapping(words.as_ptr(), words.len()) };
    Table { colors, count: entries.len() as u32, palette }
}

/// Ramps, palettes, and DXGI's format 89 by its 1024 entries.
#[test]
fn colours_go_through_tables() {
    let mut b = Bench::new();
    let mut r = Random(17);
    let float = Format::Rgba32Float;
    for count in [2, 3, 256, 1025] {
        let entries = shares(&mut r, count);
        // From below 0 to above 1.
        let mut texels = shares(&mut r, 64);
        texels.iter_mut().flatten().for_each(|v| *v = *v * 1.5 - 0.25);
        texels[..3].copy_from_slice(&[[0.0; 4], [1.0; 4], [f32::NAN, 0.5, -0.0, 0.25]]);
        let from = part(&b.texture(Dimension::D2, float, [8, 8, 1], 1, 1, 0), 0, 0, 0);
        let to = part(&b.texture(Dimension::D2, float, [8, 8, 1], 1, 1, usage::TARGET), 0, 0, 0);
        b.write_floats(&from, &texels);
        for palette in [false, true] {
            let table = Some(table(&b, &entries, palette));
            let all = [0, 0, 8, 8];
            b.run(|blit, list, tracker| blit.stretch(list, tracker, &Seen { table: table.clone(), ..seen(&from, all, float) }, &into(&to, all, float), palette)).unwrap();
            for (got, t) in b.read_floats(&to).into_iter().zip(&texels) {
                let at = t.map(|v| v.clamp(0.0, 1.0).max(0.0) * (count - 1) as f32);
                if palette {
                    assert_eq!(got, entries[(at[0] + 0.5) as usize], "{t:?} of {count}");
                    continue;
                }
                let want = core::array::from_fn(|c| {
                    let low = at[c] as usize;
                    let high = (low + 1).min(entries.len() - 1);
                    if c == 3 { t[3] } else { entries[low][c] + (entries[high][c] - entries[low][c]) * (at[c] - low as f32) }
                });
                close(got, want, 1e-4, &text!("{t:?} of {count}"));
            }
        }
    }

    // 10 bits each, of which 384 is black and 894 white.
    let ten = Format::Rgb10a2Unorm;
    let from = part(&b.texture(Dimension::D2, ten, [1024, 1, 1], 1, 1, 0), 0, 0, 0);
    let to = part(&b.texture(Dimension::D2, float, [1024, 1, 1], 1, 1, usage::TARGET), 0, 0, 0);
    b.write(&from, &(0..1024_u32).flat_map(|n| (n | (1023 - n) << 10 | n << 20 | 3 << 30).to_le_bytes()).collect::<Vec<_>>());
    let real = |n: u32| (n as f32 - 384.0) / 510.0;
    let table = Some(table(&b, &(0..1024).map(|n| [real(n); 4]).collect::<Vec<_>>(), false));
    let all = [0, 0, 1024, 1];
    b.run(|blit, list, tracker| blit.stretch(list, tracker, &Seen { table: table.clone(), ..seen(&from, all, ten) }, &into(&to, all, float), false)).unwrap();
    for (n, got) in b.read_floats(&to).into_iter().enumerate() {
        close(got, [real(n as u32), real(1023 - n as u32), real(n as u32), 1.0], 1e-6, &text!("{n}"));
    }
}

#[test]
fn wrong_tables_leave_the_list_as_it_was() {
    let mut b = Bench::new();
    let f = Format::Rgba8Unorm;
    let from = part(&b.texture(Dimension::D2, f, [2, 2, 1], 1, 1, 0), 0, 0, 0);
    let to = part(&b.texture(Dimension::D2, f, [2, 2, 1], 1, 1, usage::TARGET), 0, 0, 0);
    let all = [0, 0, 2, 2];
    let good = table(&b, &[[0.0; 4]; 4], true);
    b.run(|blit, list, tracker| {
        for count in [0, 1, 5, u32::MAX] {
            let table = Some(Table { count, ..good.clone() });
            let answer = blit.stretch(list, tracker, &Seen { table, ..seen(&from, all, f) }, &into(&to, all, f), true);
            assert!(matches!(answer, Err(Error::Invalid(_))), "{count}");
        }
        blit.stretch(list, tracker, &Seen { table: Some(good.clone()), ..seen(&from, all, f) }, &into(&to, all, f), true).unwrap();
    });
}

/// A picture's view and its table's are in one heap, also where a heap ends:
/// three views a round never fill one evenly.
#[test]
fn a_table_is_beside_its_picture() {
    const ROUNDS: u32 = 100;
    let mut b = Bench::new();
    let f = Format::Rgba8Unorm;
    let from = part(&b.texture(Dimension::D2, f, [1, 1, 1], 1, 1, 0), 0, 0, 0);
    let to = part(&b.texture(Dimension::D2, f, [2 * ROUNDS, 1, 1], 1, 1, usage::TARGET), 0, 0, 0);
    let (plain, changed) = ([1.0, 0.0, 0.0, 1.0], [0.2, 0.4, 0.6, 0.8]);
    b.write_floats(&from, &[plain]);
    let table = Some(table(&b, &[[0.0; 4], changed], true));
    b.run(|blit, list, tracker| {
        for x in (0..2 * ROUNDS).step_by(2) {
            let texel = seen(&from, [0, 0, 1, 1], f);
            blit.stretch(list, tracker, &texel, &into(&to, [x, 0, x + 1, 1], f), true).unwrap();
            blit.stretch(list, tracker, &Seen { table: table.clone(), ..texel }, &into(&to, [x + 1, 0, x + 2, 1], f), true).unwrap();
        }
    });
    for (x, got) in b.read_floats(&to).into_iter().enumerate() {
        close(got, [plain, changed][x % 2], step(f), &text!("at {x}"));
    }
}

/// Into a swap chain's picture, which is linear, and from there again.
#[test]
fn pictures_of_the_screen_are_stretched() {
    let mut b = Bench::new();
    let f = Format::Bgra8Unorm;
    let from = part(&b.texture(Dimension::D2, Format::Rgba8Unorm, [2, 2, 1], 1, 1, 0), 0, 0, 0);
    let screen = part(&b.texture(Dimension::D2, f, [10, 6, 1], 1, 1, usage::TARGET | usage::SCREEN), 0, 0, 0);
    assert_eq!(screen.texture.layout.tiling, 0, "linear");
    let to = part(&b.texture(Dimension::D2, f, [5, 3, 1], 1, 1, usage::TARGET), 0, 0, 0);
    let corners = [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 1.0], [0.0, 0.0, 1.0, 1.0], [1.0, 1.0, 0.0, 0.0]];
    b.write_floats(&from, &corners);
    b.write_floats(&screen, &[[0.4; 4]; 60]);
    b.run(|blit, list, tracker| {
        blit.stretch(list, tracker, &seen(&from, [0, 0, 2, 2], Format::Rgba8Unorm), &into(&screen, [1, 1, 9, 5], f), false).unwrap();
        blit.stretch(list, tracker, &seen(&screen, [0, 0, 10, 6], f), &into(&to, [0, 0, 5, 3], f), false).unwrap();
    });
    let want = |x: usize, y: usize| if (1..9).contains(&x) && (1..5).contains(&y) { corners[(x - 1) / 4 + (y - 1) / 2 * 2] } else { [0.4; 4] };
    for (i, got) in b.read_floats(&screen).into_iter().enumerate() {
        close(got, want(i % 10, i / 10), step(f), &text!("{i} of the screen's"));
    }
    // The middle of each two texels a side is the second one's edge.
    for (i, got) in b.read_floats(&to).into_iter().enumerate() {
        close(got, want(i % 5 * 2 + 1, i / 5 * 2 + 1), step(f), &text!("{i} of the copy"));
    }
}

/// More views than a heap has, in one list; heaps are used again.
#[test]
fn many_blits_share_few_heaps() {
    let mut b = Bench::new();
    let from = part(&b.texture(Dimension::D2, Format::Rgba8Unorm, [2, 2, 1], 1, 1, 0), 0, 0, 0);
    let to = part(&b.texture(Dimension::D2, Format::Rgba8Unorm, [200, 1, 1], 1, 1, usage::TARGET), 0, 0, 0);
    let some = [[0.0; 4], [0.2; 4], [0.4; 4], [1.0; 4]];
    b.write_floats(&from, &some);
    for _ in 0..3 {
        b.run(|blit, list, tracker| {
            for x in 0..200 {
                let texel = [x % 2, x / 2 % 2, x % 2 + 1, x / 2 % 2 + 1];
                blit.stretch(list, tracker, &seen(&from, texel, Format::Rgba8Unorm), &into(&to, [x, 0, x + 1, 1], Format::Rgba8Unorm), true).unwrap();
            }
        });
        for (x, got) in b.read_floats(&to).into_iter().enumerate() {
            close(got, some[x % 4], 1.0 / 255.0, &text!("at {x}"));
        }
    }
    assert!(b.blit.free.len() + b.blit.waits.len() + b.blit.kept.len() <= 4);
}
