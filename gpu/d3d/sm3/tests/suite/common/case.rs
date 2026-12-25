//! One thing to draw: what a program would tell a Direct3D 9 device, and
//! the same as `windows/judge.cpp` reads it.

use opos_sm3::device::{Device, Element, rs, tss};
use opos_sm3::{PixelConstants, Semantic, Shape, Usage, VertexConstants};
use std::collections::BTreeMap;
use std::fmt::Write;

/// D3DPRIMITIVETYPE.
pub const POINTS: u32 = 1;
pub const TRIANGLES: u32 = 4;
pub const STRIP: u32 = 5;

/// D3DFORMAT.
pub const FLOATS: u32 = 116;

#[derive(Clone)]
pub struct Tex {
    pub shape: Shape,
    pub format: u32,
    pub size: [u32; 3],
    pub mips: u32,
    /// Face by face, mip by mip, tight.
    pub words: Vec<u32>,
}

impl Tex {
    /// Bytes of a texel.
    pub fn texel(format: u32) -> u32 {
        match format {
            FLOATS => 16,
            115 => 8,
            _ => 4,
        }
    }

    /// Filled with four floats for each texel: x, y, z or face, mip.
    pub fn floats(shape: Shape, size: [u32; 3], mips: u32, f: impl Fn([u32; 4]) -> [f32; 4]) -> Tex {
        Tex { shape, format: FLOATS, size, mips, words: Self::walk(shape, size, mips).flat_map(|at| f(at).map(f32::to_bits)).collect() }
    }

    fn walk(shape: Shape, size: [u32; 3], mips: u32) -> impl Iterator<Item = [u32; 4]> {
        let faces = if shape == Shape::Cube { 6 } else { 1 };
        (0..faces).flat_map(move |face| (0..mips).map(move |m| (face, m))).flat_map(move |(face, m)| {
            let [w, h, d] = size.map(|s| (s >> m).max(1));
            let d = if shape == Shape::Volume { d } else { 1 };
            (0..w * h * d).map(move |n| [n % w, n / w % h, n / (w * h) + face, m])
        })
    }
}

#[derive(Clone)]
pub struct Case {
    pub name: String,
    pub size: [u32; 2],
    pub clear: [f32; 4],
    pub depth: bool,
    pub vertex: Option<Vec<u32>>,
    pub pixel: Option<Vec<u32>>,
    pub elements: Vec<Element>,
    pub streams: Vec<(u32, Vec<u32>)>,
    pub draws: Vec<(u32, u32)>,
    pub vertex_constants: VertexConstants,
    pub pixel_constants: PixelConstants,
    pub device: Device,
    /// Render states beside the device's own: culling, depth.
    pub other: BTreeMap<usize, u32>,
    pub samplers: BTreeMap<(u32, u32), u32>,
    pub textures: BTreeMap<u32, Tex>,
    /// Statements for the judge that nothing else says.
    pub more: String,
}

pub const fn element(stream: u16, offset: u16, kind: u8, usage: Usage, index: u8) -> Element {
    Element { stream, offset, kind, semantic: Semantic { usage, index } }
}

/// Differs from Direct3D's defaults as the judge's does.
pub fn device() -> Device {
    let mut d = Device::default();
    d.render[rs::LIGHTING] = 0;
    d
}

impl Case {
    pub fn new(name: impl Into<String>, size: [u32; 2]) -> Case {
        let mut device = device();
        device.viewport = [0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0];
        Case {
            name: name.into(),
            size,
            clear: [0.0; 4],
            depth: false,
            vertex: None,
            pixel: None,
            elements: Vec::new(),
            streams: Vec::new(),
            draws: Vec::new(),
            vertex_constants: Default::default(),
            pixel_constants: Default::default(),
            device,
            other: BTreeMap::new(),
            samplers: BTreeMap::new(),
            textures: BTreeMap::new(),
            more: String::new(),
        }
    }

    pub fn real(&mut self, state: usize, v: f32) {
        self.device.render[state] = v.to_bits();
    }

    pub fn texture(&mut self, sampler: u32, t: Tex) {
        if let Some(s) = self.device.textures.get_mut(sampler as usize) {
            *s = Some(t.shape);
        }
        self.textures.insert(sampler, t);
    }

    /// As the judge reads it.
    pub fn text(&self) -> String {
        let mut s = String::new();
        let hex = |v: &mut dyn Iterator<Item = u32>| v.map(|w| format!(" {w:x}")).collect::<String>();
        let reals = |v: &[f32]| v.iter().map(|w| format!(" {:x}", w.to_bits())).collect::<String>();
        let mut line = |l: String| writeln!(s, "{l}").unwrap();
        line(format!("case {}", self.name));
        line(format!("target {} {}", self.size[0], self.size[1]));
        line(format!("clear{}", reals(&self.clear)));
        if self.depth {
            line("depth".into());
        }
        for (what, words) in [("vs", &self.vertex), ("ps", &self.pixel)] {
            if let Some(w) = words {
                line(format!("{what}{}", hex(&mut w.iter().copied())));
            }
        }
        for e in &self.elements {
            line(format!("decl {:x} {:x} {:x} 0 {:x} {:x}", e.stream, e.offset, e.kind, e.semantic.usage as u8, e.semantic.index));
        }
        for (n, (stride, words)) in self.streams.iter().enumerate() {
            line(format!("vertices {n:x} {stride:x}{}", hex(&mut words.iter().copied())));
        }
        fn constants<const N: usize>(line: &mut dyn FnMut(String), k: char, c: &opos_sm3::Constants<N>) {
            for (n, v) in c.floats.iter().enumerate().filter(|(_, v)| v.map(f32::to_bits) != [0; 4]) {
                line(format!("{k}f {n:x} {}", v.map(|w| format!("{:x}", w.to_bits())).join(" ")));
            }
            for (n, v) in c.ints.iter().enumerate().filter(|(_, v)| **v != [0; 4]) {
                line(format!("{k}i {n:x} {}", v.map(|w| format!("{w:x}")).join(" ")));
            }
            for n in (0..16).filter(|n| c.bools >> n & 1 != 0) {
                line(format!("{k}b {n:x} 1"));
            }
        }
        constants(&mut line, 'v', &self.vertex_constants);
        constants(&mut line, 'p', &self.pixel_constants);
        let usual = device();
        for n in (0..rs::COUNT).filter(|&n| self.device.render[n] != usual.render[n]) {
            line(format!("rs {n:x} {:x}", self.device.render[n]));
        }
        for (n, v) in &self.other {
            line(format!("rs {n:x} {v:x}"));
        }
        for (n, k) in (0..8).flat_map(|n| (0..tss::COUNT).map(move |k| (n, k))) {
            if self.device.stages[n][k] != usual.stages[n][k] {
                line(format!("tss {n:x} {k:x} {:x}", self.device.stages[n][k]));
            }
        }
        for ((n, k), v) in &self.samplers {
            line(format!("ss {n:x} {k:x} {v:x}"));
        }
        for (n, p) in self.device.planes.iter().enumerate().filter(|(_, p)| **p != [0.0; 4]) {
            line(format!("clip {n:x}{}", reals(p)));
        }
        let [x, y, w, h, near, far] = self.device.viewport;
        line(format!("viewport {x} {y} {w} {h} {:x} {:x}", near.to_bits(), far.to_bits()));
        if self.device.projection != usual.projection {
            line(format!("xf 3{}", reals(self.device.projection.as_flattened())));
        }
        if self.device.view != usual.view {
            line(format!("xf 2{}", reals(self.device.view.as_flattened())));
        }
        for (n, m) in self.device.coordinates.iter().enumerate().filter(|(n, m)| **m != usual.coordinates[*n]) {
            line(format!("xf {:x}{}", 16 + n, reals(m.as_flattened())));
        }
        for (n, m) in &self.device.worlds {
            line(format!("xf {:x}{}", 256 + u32::from(*n), reals(m.as_flattened())));
        }
        for (n, l) in &self.device.lights {
            let rest = [l.range, l.falloff, l.attenuation[0], l.attenuation[1], l.attenuation[2], l.theta, l.phi];
            line(format!("light {n:x} {:x}{}{}{}{}{}{}", l.kind, reals(&l.diffuse), reals(&l.specular), reals(&l.ambient), reals(&l.position), reals(&l.direction), reals(&rest)));
        }
        let m = &self.device.material;
        if *m != usual.material {
            line(format!("material{}{}{}{}{}", reals(&m.diffuse), reals(&m.ambient), reals(&m.specular), reals(&m.emissive), reals(&[m.power])));
        }
        for (n, t) in &self.textures {
            let [w, h, d] = t.size;
            line(format!("tex {n:x} {:x} {:x} {w} {h} {d} {}{}", t.shape as u8, t.format, t.mips, hex(&mut t.words.iter().copied())));
        }
        for (kind, count) in &self.draws {
            line(format!("draw {kind:x} {count:x}"));
        }
        line(format!("{}end", self.more));
        s
    }
}
