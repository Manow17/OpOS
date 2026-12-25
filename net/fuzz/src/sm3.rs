//! Direct3D 9 (`opos-sm3`): bytecode of shader models 1 to 3, and states the
//! fixed functions are made from. Whatever comes, there is a reason or a
//! shader the form's checker takes, alone and joined with the other stage.

use crate::engine::{Memory, Target, bucket, features, sig, variant};
use crate::rng::Rng;
use opos_gputypes::front::{Binding, Class, Places, Refused, Where};
use opos_gputypes::shader::Shader;
use opos_shader::check;
use opos_sm3::device::{Device, Element, Light, rs, tss};
use opos_sm3::*;

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Bytecode), Box::new(Fixed)]
}

struct Bytecode;
struct Fixed;

/// Where the constants stand (one of three ways, or nowhere) and how much is bound.
fn bindings(how: u8) -> Vec<Binding> {
    let numbers = |register: u32| match how & 3 {
        0 => Where::Address { word: 2 * register, bytes: 0 },
        1 => Where::Table { word: register, first: 3 },
        2 => Where::Root { word: 16, words: 64 },
        _ => Where::Root { word: 16 * register, words: 1 << 11 },
    };
    let block = |register| Binding { class: Class::Constants, space: 0, first: register, count: 1, to: numbers(register) };
    let count = if how & 0x70 == 0x70 { 2 } else { 16 };
    let table = |class, word| Binding { class, space: 0, first: 0, count, to: Where::Table { word, first: 0 } };
    let mut list = vec![block(0), block(1), table(Class::View, 8), table(Class::Sampler, 9)];
    if how & 0x88 == 0x88 {
        list.remove(usize::from(how & 3));
    }
    list
}

fn places(bindings: &[Binding]) -> Places<'_> {
    Places { bindings, zero: None, data: None, fused: false }
}

fn reason(r: Refused) -> Vec<u64> {
    let text = match r {
        Refused::Broken(t) | Refused::Unsupported(t) | Refused::Large(t) => t,
        Refused::Unbound(..) => "unbound",
    };
    vec![sig(&text.bytes().map(u64::from).collect::<Vec<_>>())]
}

fn valid(s: &Shader) {
    assert_eq!(check(s), Ok(()), "an invalid shader was made");
}

/// Both stages have to go together, whatever each of them hands over.
fn joined(vertex: &Linked, pixel: &Linked) {
    valid(&vertex.front.shader);
    valid(&pixel.front.shader);
    valid(&join(vertex, pixel));
}

// ------------------------------------------------------------ bytecode ----

/// The bytes before the words: the state, and where things are.
const STATE: usize = 32;

/// Writes shaders that could be valid, with something wrong now and then.
struct Writer<'a> {
    r: &'a mut Rng,
    pixel: bool,
    model: u8,
    words: Vec<u32>,
    /// What closes the blocks that are open.
    open: Vec<Op>,
    labels: u32,
}

fn token(file: File, number: u32) -> u32 {
    let file = if file == File::Texture { 3 } else { file as u32 };
    1 << 31 | (file & 7) << 28 | (file & 0x18) << 8 | number
}

impl Writer<'_> {
    fn dst(&mut self, file: File, number: u32, mask: u32) -> u32 {
        let wild = if self.r.one_in(12) { (self.r.below(8) as u32) << 20 | (self.r.below(16) as u32) << 24 } else { 0 };
        token(file, number) | mask << 16 | wild
    }

    fn plain(file: File, number: u32) -> u32 {
        token(file, number) | 0xe4 << 16
    }

    /// Something an instruction may read.
    fn src(&mut self) -> Vec<u32> {
        let three = self.model >= 0x30;
        let (file, count) = match self.r.below(8) {
            0..=3 => (File::Temp, if self.model < 0x14 && self.pixel { 2 } else { 6 }),
            4 | 5 => (File::Const, 8),
            6 if self.pixel && !three => (File::Texture, 4),
            _ => (File::Input, if self.pixel && !three { 2 } else { 4 }),
        };
        let number = self.r.below(count) as u32;
        let one = self.r.below(4) as u32 * 0x55;
        let swizzle = [0xe4, 0xe4, one, one, self.r.byte().into()][self.r.below(5)];
        let modifier = if self.r.one_in(4) { self.r.below(14) as u32 } else { 0 };
        let mut words = vec![token(file, number) | swizzle << 16 | modifier << 24];
        if self.r.one_in(8) && (!self.pixel && file == File::Const || three) {
            words[0] |= 1 << 13;
            if self.model >= 0x20 {
                let file = if self.pixel || self.r.one_in(3) { File::Loop } else { File::Address };
                words.push(token(file, 0) | one << 16);
            }
        }
        words
    }

    fn put(&mut self, op: Op, control: u32, operands: &[u32]) {
        let length = if self.model >= 0x20 { operands.len() as u32 } else { 0 };
        self.words.push(op as u32 | control << 16 | length << 24);
        self.words.extend(operands);
    }

    fn declare(&mut self) {
        let (pixel, model) = (self.pixel, self.model);
        let semantic = |usage: Usage, index: u32| 1 << 31 | usage as u32 | index << 16;
        for n in 0..4 {
            let usage = [Usage::Position, Usage::TexCoord, Usage::Color, Usage::Normal][n as usize];
            match (pixel, model) {
                (false, _) => self.put(Op::Dcl, 0, &[semantic(usage, 0), token(File::Input, n) | 15 << 16]),
                (true, 0x30) => self.put(Op::Dcl, 0, &[semantic(if n == 0 { Usage::TexCoord } else { usage }, n), token(File::Input, n) | 15 << 16]),
                (true, 0x20..) => {
                    self.put(Op::Dcl, 0, &[1 << 31, token(File::Texture, n) | 15 << 16]);
                    if n < 2 {
                        self.put(Op::Dcl, 0, &[1 << 31, token(File::Input, n) | 15 << 16]);
                    }
                }
                _ => {}
            }
            if !pixel && model == 0x30 {
                self.put(Op::Dcl, 0, &[semantic(usage, 0), token(File::Output, n) | 15 << 16]);
            }
            if n < 3 && (pixel && model >= 0x20 || model == 0x30) {
                self.put(Op::Dcl, 0, &[1 << 31 | (2 + n) << 27, token(File::Sampler, n) | 15 << 16]);
            }
        }
        if model == 0x30 && pixel && self.r.one_in(2) {
            self.put(Op::Dcl, 0, &[1 << 31, token(File::Misc, 0) | 3 << 16]);
            self.put(Op::Dcl, 0, &[1 << 31, token(File::Misc, 1) | 15 << 16]);
        }
        if self.r.one_in(3) {
            let v = [0; 4].map(|_| self.r.u32());
            self.put(Op::Def, 0, &[token(File::Const, 1) | 15 << 16, v[0], v[1], v[2], v[3]]);
        }
        if model >= 0x20 && self.r.one_in(3) {
            let v = [255, 3, 1, 0].map(|n| self.r.below(n + 1) as u32);
            self.put(Op::DefI, 0, &[token(File::ConstInt, 0) | 15 << 16, v[0], v[1], v[2], v[3]]);
        }
        if pixel && model < 0x20 {
            for n in 0..4 {
                let op = *self.r.pick(&[Op::Tex, Op::TexCoord]);
                match model {
                    0x14 => self.put(op, 0, &[token(File::Temp, n) | if op == Op::Tex { 15 } else { 7 } << 16, Self::plain(File::Texture, n)]),
                    _ => self.put(op, 0, &[token(File::Texture, n) | 15 << 16]),
                }
            }
            if model == 0x14 && self.r.one_in(2) {
                self.put(Op::Phase, 0, &[]);
            }
        }
        let count = if pixel && model < 0x14 { 2 } else { 6 };
        for n in 0..count {
            self.put(Op::Mov, 0, &[token(File::Temp, n) | 15 << 16, Self::plain(File::Const, n)]);
        }
        if model >= 0x21 {
            self.put(Op::SetP, 1, &[token(File::Predicate, 0) | 15 << 16, Self::plain(File::Temp, 0), Self::plain(File::Temp, 1)]);
        }
        if !pixel {
            let op = if model >= 0x20 { Op::MovA } else { Op::Mov };
            self.put(op, 0, &[token(File::Address, 0) | 1 << 16, token(File::Const, 0)]);
        }
    }

    fn inst(&mut self) {
        let here: Vec<Op> = Op::ALL.iter().copied().filter(|op| op.exists(self.pixel, self.model)).collect();
        let op = *self.r.pick(&here);
        let temps = if self.pixel && self.model < 0x14 { 2 } else { 6 };
        let scalar = |me: &mut Self| token(File::Temp, me.r.below(temps) as u32) | me.r.below(4) as u32 * 0x55 << 16;
        let control = 1 + self.r.below(6) as u32;
        let mut operands: Vec<u32> = match op {
            Op::Dcl | Op::Def | Op::DefI | Op::DefB | Op::Phase | Op::Ret | Op::Label if !self.r.one_in(30) => return,
            Op::If => vec![Self::plain(File::ConstBool, self.r.below(3) as u32)],
            Op::IfC | Op::BreakC => vec![scalar(self), scalar(self)],
            Op::BreakP => vec![token(File::Predicate, 0)],
            Op::Rep => vec![Self::plain(File::ConstInt, 0)],
            Op::Loop => vec![Self::plain(File::Loop, 0), Self::plain(File::ConstInt, 0)],
            Op::Call | Op::CallNz => {
                self.labels = (self.labels + 1).min(3);
                let mut v = vec![Self::plain(File::Label, self.r.below(self.labels as usize) as u32)];
                v.extend((op == Op::CallNz).then(|| Self::plain(File::ConstBool, 0)));
                v
            }
            Op::Else if self.open.last() == Some(&Op::EndIf) => Vec::new(),
            Op::EndIf | Op::EndLoop | Op::EndRep | Op::Else => {
                if let Some(end) = self.open.pop() {
                    self.put(end, 0, &[]);
                }
                return;
            }
            _ => {
                let (writes, reads) = op.form(self.model);
                let old = self.pixel && self.model < 0x14 && op as u32 >= 64 && !matches!(op, Op::Cnd | Op::Cmp | Op::Def);
                let mask = match op {
                    Op::Nrm | Op::Crs | Op::M4x3 | Op::M3x3 => 7,
                    Op::M3x2 | Op::SinCos => 3,
                    _ if self.r.one_in(2) || old => 15,
                    _ => 1 + self.r.below(15) as u32,
                };
                let mut v = Vec::new();
                if writes {
                    v.push(match op {
                        Op::SetP => token(File::Predicate, 0) | mask << 16,
                        Op::MovA => token(File::Address, 0) | mask << 16,
                        Op::TexKill if self.model < 0x20 => token(File::Texture, 1) | 15 << 16,
                        _ if old => token(File::Texture, self.r.below(4) as u32) | 15 << 16,
                        _ => {
                            let n = self.r.below(temps) as u32;
                            self.dst(File::Temp, n, mask)
                        }
                    });
                }
                for n in 0..reads {
                    match (op, n) {
                        (Op::Tex | Op::TexLdl | Op::TexLdd, 1) => v.push(Self::plain(File::Sampler, self.r.below(3) as u32)),
                        (Op::M4x4 | Op::M4x3 | Op::M3x4 | Op::M3x3 | Op::M3x2, 1) | (Op::SinCos, 1 | 2) => v.push(Self::plain(File::Const, 2 + n as u32)),
                        (Op::Rcp | Op::Rsq | Op::Exp | Op::Log | Op::Pow | Op::SinCos | Op::ExpP | Op::LogP, _) | (Op::Dp2Add, 2) => v.push(scalar(self)),
                        _ if old => v.push(Self::plain(File::Texture, self.r.below(3) as u32)),
                        _ => v.extend(self.src()),
                    }
                }
                v
            }
        };
        match op {
            Op::If | Op::IfC => self.open.push(Op::EndIf),
            Op::Loop => self.open.push(Op::EndLoop),
            Op::Rep => self.open.push(Op::EndRep),
            _ => {}
        }
        let predicated = self.model >= 0x21 && op.form(self.model).0 && self.r.one_in(8);
        if predicated {
            operands.insert(1, Self::plain(File::Predicate, 0) | (self.r.below(2) as u32 * 13) << 24);
        }
        let compares = matches!(op, Op::IfC | Op::BreakC | Op::SetP);
        self.put(op, if compares { control } else { 0 }, &operands);
        if predicated {
            let at = self.words.len() - operands.len() - 1;
            self.words[at] |= 1 << 28;
        }
    }

    fn finish(&mut self) {
        while let Some(end) = self.open.pop() {
            self.put(end, 0, &[]);
        }
        let (file, op) = match (self.pixel, self.model) {
            (true, 0x20..) => (File::ColorOut, Op::Mov),
            (false, 0x30) => (File::Output, Op::Mov),
            (false, _) => (File::RastOut, Op::Mov),
            _ => return,
        };
        self.put(op, 0, &[token(file, 0) | 15 << 16, Self::plain(File::Temp, 0)]);
        if !self.pixel {
            self.put(op, 0, &[token(File::Output, 1) | 15 << 16, Self::plain(File::Temp, 1)]);
        }
        if self.labels > 0 {
            self.put(Op::Ret, 0, &[]);
        }
        for n in 0..self.labels {
            self.put(Op::Label, 0, &[Self::plain(File::Label, n)]);
            for _ in 0..self.r.below(4) {
                self.inst();
            }
            while let Some(end) = self.open.pop() {
                self.put(end, 0, &[]);
            }
            self.put(Op::Ret, 0, &[]);
        }
    }
}

/// A comment with the names of two constants, one of them a structure.
fn table() -> Vec<u32> {
    let short = |a: u16, b: u16| u32::from(a) | u32::from(b) << 16;
    let mut words = vec![28, 120, 0xfffe_0300, 2, 28, 0, 124];
    // Name, set and first, count, type, default.
    words.extend([128, short(2, 4), 4, 68, 0, 132, short(3, 0), 1, 84, 0]);
    // Class, type, rows, columns, elements, members, where they are.
    words.extend([short(5, 0), short(1, 4), short(1, 1), 100]);
    words.extend([short(4, 12), short(1, 1), short(1, 0), 0]);
    words.extend([128, 84, 0, 0, 0]);
    words.extend(["fxc\0", "vs3\0", "abc\0", "tex\0"].map(|s| u32::from_le_bytes(s.as_bytes().try_into().unwrap())));
    words.insert(0, u32::from_le_bytes(*b"CTAB"));
    words.insert(0, 0xfffe | (words.len() as u32) << 16);
    words
}

fn gen_bytecode(r: &mut Rng) -> Vec<u8> {
    let mut bytes = r.bytes(STATE);
    let pixel = r.one_in(2);
    let model = if pixel { *r.pick(&[0x11, 0x12, 0x13, 0x14, 0x20, 0x21, 0x30, 0x30]) } else { *r.pick(&[0x11, 0x20, 0x21, 0x30, 0x30]) };
    let version = if pixel { 0xffff_0000 } else { 0xfffe_0000 } | u32::from(model >> 4) << 8 | u32::from(model & 15);
    let count = r.size(if model < 0x20 { 8 } else { 40 });
    let mut w = Writer { r, pixel, model, words: vec![version], open: Vec::new(), labels: 0 };
    if w.r.one_in(8) {
        w.words.extend(table());
    }
    w.declare();
    (0..count).for_each(|_| w.inst());
    w.finish();
    w.words.push(0xffff);
    let mut words = w.words;
    if r.one_in(3) {
        let at = r.below(words.len());
        words[at] ^= 1 << r.below(32);
    }
    bytes.extend(words.iter().flat_map(|w| w.to_le_bytes()));
    bytes
}

/// The state out of a few bytes, sensible or not.
fn state(pixel: bool, s: &[u8]) -> State {
    if pixel {
        let mode = [FogMode::Exp, FogMode::Exp2, FogMode::Linear][usize::from(s[1] >> 4) % 3];
        let fog = [Fog::None, Fog::Vertex, Fog::Table { mode, w: s[1] & 8 != 0 }][usize::from(s[1] & 7) % 3];
        let two = |at: usize| u16::from_le_bytes([s[at], s[at + 1]]);
        return State::Pixel(PixelKey { alpha: if s[0] < 200 { s[0] % 9 } else { s[0] }, fog, flat: s[2] & 1 != 0, sprites: s[2] & 2 != 0, shadow: two(3) & two(5), shapes: two(7), projected: s[9] });
    }
    const FETCH: [Fetch; 8] = [Fetch::Float, Fetch::Float, Fetch::Float, Fetch::Uint, Fetch::Sint, Fetch::Udec3, Fetch::Dec3n, Fetch::Missing];
    let fetch = core::array::from_fn(|n| FETCH[usize::from(s[n] & 7)]);
    State::Vertex(VertexKey { fetch, planes: s[16] & s[17], points: s[18] & 1 != 0, sprites: s[18] & 2 != 0 })
}

/// The other stage of a shader, as simple as it gets.
fn partner(pixel: bool) -> Linked {
    let (device, list) = (Device::default(), bindings(0));
    let made = if pixel {
        let position = Element { stream: 0, offset: 0, kind: 2, semantic: Semantic { usage: Usage::Position, index: 0 } };
        fixed_vertex(&device.fixed_vertex_key(&[position], false), &places(&list))
    } else {
        fixed_pixel(&device.fixed_pixel_key(false), &places(&list))
    };
    made.expect("the default state")
}

impl Target for Bytecode {
    fn name(&self) -> &'static str {
        "sm3"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_bytecode(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let Some((head, bytes)) = input.split_at_checked(STATE) else { return Vec::new() };
        let words: Vec<u32> = bytes.chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
        let listing = match decode(&words) {
            Ok(l) => l,
            Err(r) => return reason(r),
        };
        // It is written whatever it says.
        assert!(!listing.to_string().is_empty());
        let mut kinds: Vec<u64> = listing.code.iter().map(|i| i.op as u64).collect();
        kinds.sort_unstable();
        kinds.dedup();
        let pixel = listing.stage == opos_gputypes::shader::Stage::Pixel;
        let program = match parse(&words) {
            Ok(p) => p,
            Err(r) => return reason(r),
        };
        let (_, inputs) = (program.facts(), program.inputs());
        assert!(inputs.len() <= 16, "too many inputs");
        program.define(&mut [[0.0; 4]; 224]);
        let list = bindings(head[31]);
        let stage = if head[30] == 0xff { !pixel } else { pixel };
        let made = match program.translate(&state(stage, head), &places(&list)) {
            Ok(m) => m,
            Err(r) => return reason(r),
        };
        let other = partner(pixel);
        if pixel { joined(&other, &made) } else { joined(&made, &other) }
        kinds.push(sig(&[listing.model.into(), pixel.into(), bucket(made.front.shader.blocks.len())]));
        kinds.push(sig(&[variant("table"), listing.table.is_some().into()]));
        features(&kinds)
    }

    fn max_input(&self) -> usize {
        8 * 1024
    }

    fn memory(&self) -> Memory {
        // Two thousand words whose loops and calls are written out.
        Memory::PerInput(64 << 20)
    }
}

// ----------------------------------------------------- fixed functions ----

/// The input is a list of these: what is set, which one, and a value.
const RECORD: usize = 4;

/// Numbers with a point that states hold.
const REALS: [f32; 8] = [0.0, 1.0, -1.0, 0.5, 1e30, f32::INFINITY, f32::NAN, 1e-40];

fn gen_state(r: &mut Rng) -> Vec<u8> {
    // The states and stage states that decide something.
    const RENDER: [usize; 26] = [
        rs::SHADEMODE, rs::ALPHATESTENABLE, rs::ALPHAFUNC, rs::FOGENABLE, rs::SPECULARENABLE, rs::FOGTABLEMODE, rs::RANGEFOGENABLE, rs::LIGHTING, rs::FOGVERTEXMODE,
        rs::COLORVERTEX, rs::LOCALVIEWER, rs::NORMALIZENORMALS, rs::DIFFUSEMATERIALSOURCE, rs::SPECULARMATERIALSOURCE, rs::AMBIENTMATERIALSOURCE, rs::EMISSIVEMATERIALSOURCE,
        rs::VERTEXBLEND, rs::CLIPPLANEENABLE, rs::POINTSIZE, rs::POINTSPRITEENABLE, rs::POINTSCALEENABLE, rs::INDEXEDVERTEXBLENDENABLE, rs::TWEENFACTOR, rs::FOGEND, rs::FOGDENSITY,
        rs::ALPHAREF,
    ];
    const STAGE: [usize; 11] = [
        tss::COLOROP, tss::COLOROP, tss::COLORARG1, tss::COLORARG2, tss::ALPHAOP, tss::ALPHAARG1, tss::ALPHAARG2, tss::TEXCOORDINDEX, tss::TEXTURETRANSFORMFLAGS, tss::COLORARG0,
        tss::RESULTARG,
    ];
    let mut list = Vec::new();
    for _ in 0..1 + r.size(60) {
        let kind = r.below(7) as u8;
        let (which, value) = match kind {
            0 => (*r.pick(&RENDER) as u8, r.below(4)),
            1 => ((r.below(8) << 5) as u8 | *r.pick(&STAGE) as u8 % 32, r.below(28)),
            2 => (r.below(14) as u8 | (r.below(2) << 4) as u8, r.below(17)),
            _ => (r.byte(), r.below(256)),
        };
        let value = if r.one_in(10) { r.u16() } else { value as u16 };
        list.extend([kind, which, value as u8, (value >> 8) as u8]);
    }
    list
}

fn device(input: &[u8]) -> (Device, Vec<Element>, bool) {
    let (mut d, mut elements, mut points) = (Device::default(), Vec::new(), false);
    for record in input.chunks_exact(RECORD) {
        let (which, low, high) = (usize::from(record[1]), record[2], record[3]);
        let value = u32::from(low) | u32::from(high) << 8;
        let real = REALS[usize::from(low & 7)];
        match record[0] % 7 {
            0 if which < rs::COUNT => d.render[which] = if high == 0xff { real.to_bits() } else { value },
            1 => d.stages[which >> 5][which & 31] = if high == 0xff { value << 16 } else { value },
            2 => {
                if let Some(&usage) = Usage::ALL.get(which & 15) {
                    elements.push(Element { stream: 0, offset: 0, kind: low, semantic: Semantic { usage, index: (which >> 4) as u8 } });
                }
            }
            3 => d.textures[which % 16] = [None, Some(Shape::Flat), Some(Shape::Cube), Some(Shape::Volume)][usize::from(low & 3)],
            4 => drop(d.lights.insert(which as u32, Light { kind: low.into(), theta: real, phi: f32::from(high) / 64.0, ..Light::default() })),
            5 => {
                if let Some(m) = d.transform(which as u32 * if high & 1 != 0 { 1 } else { 8 }) {
                    m[usize::from(high >> 1 & 3)][usize::from(high >> 3 & 3)] = real;
                }
            }
            _ => (d.shadow, points) = (value as u16, high & 1 != 0),
        }
    }
    (d, elements, points)
}

impl Target for Fixed {
    fn name(&self) -> &'static str {
        "fixed"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        gen_state(r)
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let (d, elements, points) = device(input);
        let (vertex, pixel) = (d.fixed_vertex_key(&elements, points), d.fixed_pixel_key(points));
        let _ = (d.fixed_state(), d.pixel_state(), d.depths(&elements));
        let list = bindings(input.first().map_or(0, |b| b / 7));
        let (v, p) = match (fixed_vertex(&vertex, &places(&list)), fixed_pixel(&pixel, &places(&list))) {
            (Ok(v), Ok(p)) => (v, p),
            (Err(r), _) | (_, Err(r)) => return reason(r),
        };
        joined(&v, &p);
        let mut parts: Vec<u64> = pixel.stages.iter().flat_map(|s| [s.color.op, s.alpha.op]).map(u64::from).collect();
        parts.extend(vertex.coordinates.iter().map(|c| variant(&format!("{:?}", c.from))));
        parts.extend([format!("{:?}", vertex.blend), format!("{:?}", vertex.fog), format!("{:?}", pixel.pixel.fog), format!("{:?}", vertex.lighting)].map(|s| sig(&s.bytes().map(u64::from).collect::<Vec<_>>())));
        features(&parts)
    }

    fn max_input(&self) -> usize {
        RECORD * 256
    }

    fn memory(&self) -> Memory {
        // Constants that are root words have no index: a blended vertex asks
        // all 64 for each number of its matrices, 20,000 instructions.
        Memory::PerInput(16 << 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaders of every model get all the way through, and many do not.
    #[test]
    fn some_shaders_are_translated_and_some_refused() {
        let mut r = Rng::new(5);
        let mut good = std::collections::BTreeMap::new();
        for _ in 0..4000 {
            let input = gen_bytecode(&mut r);
            let words: Vec<u32> = input[STATE..].chunks_exact(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
            Bytecode.run(&input);
            if let Ok(p) = parse(&words) {
                *good.entry((words[0] >> 16, p.listing.model)).or_insert(0) += 1;
            }
        }
        assert_eq!(good.len(), 11, "{good:?}");
        assert!(good.values().all(|n| *n > 20) && good.values().sum::<i32>() < 3500, "{good:?}");
    }

    #[test]
    fn states_become_shaders() {
        let mut r = Rng::new(6);
        let made = (0..2000).filter(|_| Fixed.run(&gen_state(&mut r)).len() > 1).count();
        assert!((400..2000).contains(&made), "{made}");
    }
}
