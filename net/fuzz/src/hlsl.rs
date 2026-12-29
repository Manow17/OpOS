//! HLSL sources (`opos-hlsl`): the shaders, layouts and mistakes that the
//! compiler is compared with, their words mixed; things that nest, loop,
//! include themselves or grow while macros are replaced. Each ends with a
//! valid shader or with a message, within the time and memory of a target.
//!
//! An input is a source whose first line names its profile: `//ps_5_0`.

use crate::engine::{Memory, Target, bucket, mutate, sig, variant};
use crate::rng::Rng;
use opos_hlsl::{Input, Unit, preprocess, read, write};
use opos_shader::check;
use std::path::Path;

const PROFILES: [&str; 14] = ["cs_4_0", "cs_5_0", "cs_5_1", "ds_5_0", "gs_4_0", "gs_5_0", "hs_5_0", "ps_4_0", "ps_4_1", "ps_5_0", "ps_5_1", "vs_4_0", "vs_5_0", "vs_4_0_level_9_1"];
/// Words that change what the ones around them mean.
const WORDS: &[&str] = &[
    "{", "}", "(", ")", "[", "]", "<", ">", ";", ",", ".", ":", "::", "?", "=", "+=", "<<=", "++", "--", "-", "~", "!", "*", "/", "%", "&&", "^", "#", "##", "\\\n", "\n", "\"", "/*", "//",
    "0", "1", "-1", "4", "4294967295u", "2147483647", "1e38", "1.0f", "0.5h", "1.0L", "0x80000000", "08", "1.#INF",
    "if", "else", "for", "while", "do", "switch", "case", "default", "break", "continue", "return", "discard", "[unroll]", "[loop]", "[branch]", "[flatten]", "[unroll(3)]",
    "bool", "int", "uint", "float", "double", "half", "min16float", "float4", "float4x4", "row_major", "int2x3", "double3", "matrix", "vector<int, 3>", "void", "string",
    "struct", "class", "interface", "cbuffer", "tbuffer", "typedef", "namespace", "static", "const", "groupshared", "in", "out", "inout", "uniform", "precise", "nointerpolation", "unsigned",
    "Texture2D", "Texture2D<float>", "RWTexture2D<uint>", "SamplerState", "Buffer<float4>", "RWStructuredBuffer<float>", "ByteAddressBuffer", "ConstantBuffer<S>", "InputPatch<S, 3>", "TriangleStream<S>",
    "register(t0)", "packoffset(c0.y)", "SV_Position", "SV_Target", "SV_Depth", "SV_VertexID", "x", "xyzw", "_m00", "_11_22", "this", "main",
    "mul", "dot", "clamp", "lerp", "asuint", "ddx", "clip", "sincos", "transpose", "InterlockedAdd", "Load", "Sample", "GetDimensions", "Append",
    "\n#define A A\n", "\n#define B(x, y) x##y #x\n", "\n#if 1\n", "\n#else\n", "\n#endif\n", "\n#include \"self\"\n", "\n#line 5\n", "\n#pragma pack_matrix(row_major)\n", "\n#undef A\n", "__LINE__",
];

pub fn targets() -> Vec<Box<dyn Target>> {
    vec![Box::new(Source::new())]
}

struct Source {
    /// The word its file's name begins with (the stage of a shader), and the source.
    seeds: Vec<(String, Vec<u8>)>,
    world: Vec<u8>,
}

impl Source {
    fn new() -> Source {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files: Vec<_> = ["shaders", "layouts", "mistakes"].iter().flat_map(|f| std::fs::read_dir(root.join("win/tests/d3d/hlsl").join(f)).expect("the shaders")).map(|f| f.expect("a shader").path()).collect();
        files.sort();
        let seeds = files.iter().map(|f| {
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            (name.split('-').next().unwrap_or_default().into(), std::fs::read(f).expect("a shader"))
        });
        Source { seeds: seeds.collect(), world: std::fs::read(root.join("gpu/d3d/dxbc/windows/world.hlsl")).expect("the world") }
    }
}

/// Cuts a source between its words; put together they are the source again.
fn words(source: &[u8]) -> Vec<&[u8]> {
    let word = |c: &u8| c.is_ascii_alphanumeric() || *c == b'_';
    source.chunk_by(|a, b| word(a) && word(b) || a.is_ascii_whitespace() && b.is_ascii_whitespace()).collect()
}

/// Something deep, long or growing, as an expression, a statement or lines of macros.
fn grown(r: &mut Rng) -> Vec<u8> {
    let n = r.size(3000);
    let around = |open: &str, inner: &str, close: &str| [open.repeat(n), inner.into(), close.repeat(n)].concat();
    let doubled = |n: usize, body: &str| (0..n).map(|k| format!("#define M{}(x) {}\n", k + 1, body.replace("M", &format!("M{k}")))).collect::<String>();
    let made = match r.below(22) {
        0 => around("(", "1", ")"),
        1 => around("{", ";", "}"),
        2 => around("-", "1", ""),
        3 => around("1 + ", "1", ""),
        4 => around("if (1) ; else ", ";", ""),
        5 => around("while (x) ", ";", ""),
        6 => around("1 ? 2 : ", "3", ""),
        7 => around("a[", "0", "]"),
        8 => around("sin(", "1", ")"),
        9 => around("struct { ", "int a;", " } a;"),
        10 => around("{ ", "1", " }, "),
        11 => around("(float4)", "1", ""),
        12 => around("a = ", "1", ""),
        13 => format!("a{}", ".x".repeat(n)),
        14 => format!("float a{};", "[100]".repeat(n)),
        15 => format!("float4x4 a[{}]; a[x][y].x = 1;", r.edgy(32)),
        16 => format!("[unroll] for (int i = 0; i < {}; i++) for (int k = 0; k < 1024; k++) a += k;", r.edgy(20)),
        17 => format!("\n#define M0(x) x\n{}M{}(1)", doubled(r.size(64), "M(x) M(x)"), r.size(64)),
        18 => format!("\n#define M0(x) x\n{}M{}(1)", doubled(r.size(64), "M(M(x))"), r.size(64)),
        19 => format!("\n{}", "#if 1\n".repeat(n)),
        20 => "case 1: ".repeat(n),
        _ => format!("switch (x) {{ {} }}", (0..n).map(|k| format!("case {k}: a++; break; ")).collect::<String>()),
    };
    made.into_bytes()
}

/// Changes a few words of a source; some come from `other`.
fn change(r: &mut Rng, source: &[u8], other: &[u8]) -> Vec<u8> {
    let (mut all, other) = (words(source), words(other));
    let grown = if r.one_in(6) { grown(r) } else { Vec::new() };
    for _ in 0..r.below(4) {
        let (i, j) = (r.below(all.len().max(1)), r.below(all.len().max(1)));
        if all.is_empty() || other.is_empty() {
            break;
        }
        let new = if r.one_in(2) { r.pick(WORDS).as_bytes() } else { other[r.below(other.len())] };
        match r.below(8) {
            0 => drop(all.remove(i)),
            1 => all.insert(i, all[j]),
            2 => all.swap(i, j),
            3 => all.insert(i, new),
            // A stretch of either, somewhere else.
            4 => {
                let from = r.below(other.len());
                let part = &other[from..(from + r.size(60)).min(other.len())];
                all.splice(i..i, part.iter().copied());
            }
            5 => drop(all.drain(i..(i + r.size(12)).min(all.len()))),
            _ => all[i] = new,
        }
    }
    if !grown.is_empty() {
        // Most often where a statement may stand.
        let from = r.below(all.len() + 1);
        let next = all[from..].iter().position(|w| matches!(*w, b";" | b"{")).map_or(from, |n| from + n + 1);
        let at = if r.one_in(3) { from } else { next };
        all.insert(at, &grown);
    }
    all.concat()
}

/// What a unit has to be, whatever it came from; and what it is like.
fn look(unit: &Unit) -> Vec<u64> {
    assert_eq!(unit.names.len(), unit.facts.resources.len(), "a resource without a name");
    let shaders = [Some(&unit.shader), unit.patch.as_ref()];
    let mut kinds = vec![sig(&[bucket(unit.data.len()), bucket(unit.constants.len()), bucket(unit.shader.blocks.len())])];
    for s in shaders.into_iter().flatten() {
        assert_eq!(check(s), Ok(()), "an invalid shader was made");
        kinds.extend(s.blocks.iter().flatten().map(|i| variant(&format!("{:?}", i.op))));
    }
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

impl Target for Source {
    fn name(&self) -> &'static str {
        "hlsl"
    }

    fn generate(&mut self, r: &mut Rng) -> Vec<u8> {
        let ((stage, seed), (_, other)) = (r.pick(&self.seeds), r.pick(&self.seeds));
        let own: Vec<&str> = PROFILES.into_iter().filter(|p| p.starts_with(stage.as_str())).collect();
        let profile = if own.is_empty() || r.one_in(16) { *r.pick(&PROFILES) } else { *r.pick(&own) };
        let made = if r.one_in(10) { mutate(r, seed, other) } else { change(r, seed, other) };
        [b"//", profile.as_bytes(), b"\n", &made].concat()
    }

    fn run(&mut self, input: &[u8]) -> Vec<u64> {
        let first = input.split(|&c| c == b'\n').next().unwrap_or_default();
        let named = first.strip_prefix(b"//").and_then(|p| PROFILES.into_iter().find(|n| n.as_bytes() == p));
        let profile = named.unwrap_or("ps_5_0");
        let mut include = |name: &str, _: bool, _: usize| match name {
            "world.hlsl" => Some(self.world.clone()),
            "self" => Some(input.to_vec()),
            _ => None,
        };
        let mut asked = Input { source: input, name: "f", defines: &[("sample", "")][..usize::from(profile.contains("4_0"))], include: Some(&mut include), entry: "main", profile, flags: 0 };
        let text = preprocess(&mut asked);
        assert!(text.is_ok() || text.is_err_and(|e| !e.is_empty()), "no reason given");
        match read(&mut asked) {
            Ok((unit, _)) => {
                assert_eq!(profile.contains("hs"), unit.patch.is_some(), "a hull shader has two parts");
                let _ = write(&unit);
                look(&unit)
            }
            Err(e) => {
                // The numbers of its errors and warnings.
                let mut numbers: Vec<u64> = e.lines().filter_map(|l| l.split(" X").nth(1)?.get(..4)?.parse().ok()).collect();
                assert!(e.contains("error"), "nothing made, and no error: {e}");
                numbers.sort_unstable();
                numbers.dedup();
                numbers.iter().map(|&n| sig(&[n])).collect()
            }
        }
    }

    fn max_input(&self) -> usize {
        64 << 10
    }

    fn memory(&self) -> Memory {
        Memory::PerInput(256 << 20)
    }
}
