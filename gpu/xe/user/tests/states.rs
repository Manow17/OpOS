//! Views and samplers, field by field, against what the manual asks for each
//! kind (volume 2d, RENDER_SURFACE_STATE and SAMPLER_STATE).

use opos_gputypes::*;
use opos_xe_user::layout::layout;
use opos_xe_user::surface::{self, Look, plane};
use opos_xe_user::words::{Form, get};
use opos_xe_user::{forms, layout::Plane};
use std::sync::Arc;

fn memory(address: u64) -> Arc<Memory> {
    Arc::new(Memory { handle: 0, size: 1 << 32, cpu: std::ptr::null_mut(), address, owner: None })
}

fn texture(desc: TextureDesc) -> Texture {
    Texture { memory: memory(0x1_2345_6000), offset: 0x1000, layout: Arc::new(layout(&desc).unwrap()), desc }
}

const FLAT: TextureDesc = TextureDesc { dimension: Dimension::D2, format: Format::Rgba8Unorm, width: 200, height: 100, depth: 1, layers: 6, mips: 4, samples: 1, usage: usage::SAMPLED };

/// Every field of a form that is not named has to be 0.
#[track_caller]
fn holds(form: &Form, words: &[u32], fields: &[(&str, u64)]) {
    for name in fields.iter().map(|f| f.0) {
        assert!(form.fields.iter().any(|f| f.0 == name), "{} has no {name}", form.name);
    }
    for (name, field) in form.fields {
        let want = fields.iter().find(|f| f.0 == *name).map_or(0, |f| f.1);
        assert_eq!(get(words, *field), want, "{name}");
    }
}

fn view(desc: &ViewDesc) -> [u32; 16] {
    surface::view(desc).unwrap()
}

fn of(texture: &Texture, format: Format, dimension: Dimension) -> ViewDesc {
    let d = texture.desc;
    let layers = if d.dimension == Dimension::D3 { d.depth } else { d.layers };
    ViewDesc::Texture { texture: texture.clone(), format, dimension, mip: 0, mips: d.mips, layer: 0, layers, plane: 0, swizzle: [0, 1, 2, 3], write: false }
}

const ALWAYS: [(&str, u64); 6] = [
    ("Enable Unorm Path in Color Pipe", 1),
    ("Memory Object Control State", (mocs::CACHED as u64) << 1),
    ("Shader Channel Select Red", 4),
    ("Shader Channel Select Green", 5),
    ("Shader Channel Select Blue", 6),
    ("Shader Channel Select Alpha", 7),
];

fn surfaces(words: &[u32], fields: &[(&str, u64)]) {
    // What is named comes before what is always so.
    let mut all = fields.to_vec();
    all.extend(ALWAYS.iter().filter(|a| fields.iter().all(|f| f.0 != a.0)));
    holds(&forms::render_surface_state::FORM, words, &all);
}

#[test]
fn a_flat_texture() {
    let t = texture(FLAT);
    // 200x100 with 4 mips: 200x100, 100x52 (50 high), 52x28, 28x12.
    // Rows: 200 * 4 = 800, to 896; a layer: 100 + 52 = 152 rows.
    let ViewDesc::Texture { texture, format, dimension, plane: which, swizzle, write, .. } = of(&t, Format::Rgba8Unorm, Dimension::D2) else { unreachable!() };
    let part = ViewDesc::Texture { texture, format, dimension, mip: 1, mips: 2, layer: 2, layers: 3, plane: which, swizzle, write };
    surfaces(&view(&part), &[
        ("Surface Type", 1),
        ("Surface Array", 1),
        ("Surface Format", 0xc7),
        ("Surface Vertical Alignment", 1),
        ("Surface Horizontal Alignment", 1),
        ("Tile Mode", 3),
        ("Surface QPitch", 152 / 4),
        ("Width", 199),
        ("Height", 99),
        ("Depth", 2),
        ("Surface Pitch", 895),
        ("Minimum Array Element", 2),
        ("Render Target View Extent", 2),
        ("Surface Min LOD", 1),
        ("MIP Count / LOD", 1),
        ("Surface Base Address", 0x1_2345_7000),
    ]);
    // A target tells its mip where a view counts them.
    let look = Look { format: Format::Bgrx8Unorm, dimension: Dimension::D2, mip: 3, mips: 1, layer: 5, layers: 1, target: true, swizzle: [0, 1, 2, 3] };
    surfaces(&plane(&Plane::new(&FLAT, 0), 0x5000, &look), &[
        ("Surface Type", 1),
        ("Surface Array", 1),
        ("Surface Format", 0xe9),
        ("Surface Vertical Alignment", 1),
        ("Surface Horizontal Alignment", 1),
        ("Tile Mode", 3),
        ("Surface QPitch", 152 / 4),
        ("Width", 199),
        ("Height", 99),
        ("Surface Pitch", 895),
        ("Minimum Array Element", 5),
        ("MIP Count / LOD", 3),
        ("Surface Base Address", 0x5000),
    ]);
}

#[test]
fn cubes_volumes_and_lines() {
    let cubes = texture(TextureDesc { dimension: Dimension::Cube, width: 64, height: 64, layers: 12, mips: 1, format: Format::Bc7Unorm, ..FLAT });
    let faces = ["Positive X", "Negative X", "Positive Y", "Negative Y", "Positive Z", "Negative Z"].map(|f| format!("Cube Face Enable - {f}"));
    let mut fields: Vec<(&str, u64)> = faces.iter().map(|f| (f.as_str(), 1)).collect();
    fields.extend([
        ("Surface Type", 3),
        ("Surface Array", 1),
        ("Surface Format", 0x1a2),
        ("Sampler L2 Out of Order Mode Disable", 1),
        ("Surface Vertical Alignment", 1),
        ("Surface Horizontal Alignment", 1),
        ("Tile Mode", 3),
        // 16 rows of blocks.
        ("Surface QPitch", 4),
        ("Width", 63),
        ("Height", 63),
        ("Depth", 1),
        ("Surface Pitch", 255),
        ("Render Target View Extent", 11),
        ("Surface Base Address", 0x1_2345_7000),
    ]);
    surfaces(&view(&of(&cubes, Format::Bc7Unorm, Dimension::Cube)), &fields);

    let volume = texture(TextureDesc { dimension: Dimension::D3, width: 16, height: 16, depth: 5, layers: 1, mips: 1, format: Format::R32Float, ..FLAT });
    surfaces(&view(&of(&volume, Format::R32Float, Dimension::D3)), &[
        ("Surface Type", 2),
        ("Surface Format", 0xd8),
        ("Surface Vertical Alignment", 1),
        ("Surface Horizontal Alignment", 1),
        ("Tile Mode", 3),
        ("Surface QPitch", 8),
        ("Width", 15),
        ("Height", 15),
        ("Depth", 4),
        ("Surface Pitch", 127),
        ("Render Target View Extent", 4),
        ("Shader Channel Select Green", 0),
        ("Shader Channel Select Blue", 0),
        ("Shader Channel Select Alpha", 1),
        ("Surface Base Address", 0x1_2345_7000),
    ]);

    let line = texture(TextureDesc { dimension: Dimension::D1, width: 100, height: 1, layers: 2, mips: 2, format: Format::Rgba8Unorm, ..FLAT });
    surfaces(&view(&of(&line, Format::Rgba8Unorm, Dimension::D1)), &[
        ("Surface Array", 1),
        ("Surface Format", 0xc7),
        ("Surface Vertical Alignment", 1),
        ("Surface Horizontal Alignment", 1),
        // 128 texels and 64 more.
        ("Surface QPitch", 192 / 4),
        ("Width", 99),
        ("Depth", 1),
        ("Surface Pitch", 767),
        ("Render Target View Extent", 1),
        ("MIP Count / LOD", 1),
        ("Surface Base Address", 0x1_2345_7000),
    ]);
}

#[test]
fn depth_stencil_and_samples() {
    let d = TextureDesc { format: Format::D24UnormS8, layers: 1, mips: 1, samples: 4, usage: usage::DEPTH | usage::SAMPLED, ..FLAT };
    let t = texture(d);
    // Cells of 2x2: 400x200 samples, in rows of 1600 bytes, to 1664.
    let common = [("Surface Type", 1), ("Surface Array", 1), ("Tile Mode", 3), ("Width", 199), ("Height", 99), ("Depth/Stencil Resource", 1), ("Number of Multisamples", 2), ("Multisampled Surface Storage Format", 1), ("Shader Channel Select Blue", 0), ("Shader Channel Select Alpha", 1)];
    let depth = [("Surface Format", 0xd9), ("Surface Vertical Alignment", 1), ("Surface Horizontal Alignment", 2), ("Surface QPitch", 50), ("Surface Pitch", 1663), ("Shader Channel Select Green", 0), ("Surface Base Address", 0x1_2345_7000)];
    surfaces(&view(&of(&t, Format::R24UnormX8, Dimension::D2)), &[&common[..], &depth].concat());
    // Stencil: 200 rows come to 224, which are 7 rows of tiles of 13 each.
    let ViewDesc::Texture { texture, dimension, mip, mips, layer, layers, swizzle, write, .. } = of(&t, Format::X24G8Uint, Dimension::D2) else { unreachable!() };
    let stencil = ViewDesc::Texture { texture, format: Format::X24G8Uint, dimension, mip, mips, layer, layers, plane: 1, swizzle, write };
    let its = [("Surface Format", 0x143), ("Surface Vertical Alignment", 2), ("Surface Horizontal Alignment", 3), ("Surface QPitch", 50), ("Surface Pitch", 511), ("Shader Channel Select Red", 0), ("Shader Channel Select Green", 4), ("Surface Base Address", 0x1_2345_7000 + 7 * 13 * 4096)];
    surfaces(&view(&stencil), &[&common[..], &its].concat());
}

#[test]
fn buffers() {
    let buffer = Buffer { memory: memory(0x2_0000_0000), offset: 0x40, size: 0x1234_5670 };
    let typed = view(&ViewDesc::Buffer { buffer: buffer.clone(), stride: 0, format: Format::Rgba32Float, write: false, counter: None });
    // 0x1234567 elements.
    let last = 0x123_4566;
    let counts = |last: u64| [("Width", last & 0x7f), ("Height", last >> 7 & 0x3fff), ("Depth", last >> 21)];
    let common = [("Surface Type", 4), ("Surface Vertical Alignment", 1), ("Surface Horizontal Alignment", 1), ("Surface Base Address", 0x2_0000_0040)];
    surfaces(&typed, &[&common[..], &counts(last), &[("Surface Pitch", 15)]].concat());
    assert_eq!(typed[10..], [0, 0, 1 << 6, 0, 0, 0]);

    let counter = Buffer { memory: memory(0x3_0000_0000), offset: 0x2ffc, size: 4 };
    let piled = view(&ViewDesc::Buffer { buffer, stride: 24, format: Format::Unknown, write: true, counter: Some(counter) });
    let none = ["Red", "Green", "Blue", "Alpha"].map(|c| format!("Shader Channel Select {c}"));
    let mut fields = [&common[..], &counts(0x1234_566f), &[("Surface Format", 0x1ff)]].concat();
    fields.extend(none.iter().map(|n| (n.as_str(), 0)));
    surfaces(&piled, &fields);
    // What our shaders look for: the counter's page, its place there, 24 bytes.
    assert_eq!(piled[10..], [0x2000, 3, 0x3ff << 18 | 24 << 6, 0, 0, 0]);

    let words = view(&ViewDesc::Null(Dimension::D3));
    assert_eq!((words[0] >> 29, words[8]), (7, 0));
}

#[test]
fn samplers() {
    let d = SamplerDesc {
        min: Filter::Linear,
        mag: Filter::Point,
        mip: Filter::Linear,
        anisotropy: 8,
        wrap: [Wrap::Border, Wrap::MirrorOnce, Wrap::Clamp],
        bias: -1.5,
        min_lod: 0.25,
        max_lod: 1000.0,
        compare: Some(Compare::LessEqual),
        border: [0.0; 4],
    };
    holds(&forms::sampler_state::FORM, &surface::sampler(&d, 0x1040), &[
        ("LOD algorithm", 1),
        ("Texture LOD Bias", (-384i64 as u64) & 0x1fff),
        ("Min Mode Filter", 2),
        ("Mip Mode Filter", 3),
        ("LOD PreClamp Mode", 2),
        ("Cube Surface Control Mode", 1),
        ("Shadow Function", 2),
        ("Max LOD", 14 * 256),
        ("Min LOD", 64),
        ("Indirect State Pointer", 0x1040),
        ("TCX Address Control Mode", 4),
        ("TCY Address Control Mode", 5),
        ("TCZ Address Control Mode", 2),
        ("U Address Min Filter Rounding Enable", 1),
        ("V Address Min Filter Rounding Enable", 1),
        ("R Address Min Filter Rounding Enable", 1),
        ("Maximum Anisotropy", 3),
    ]);
}
