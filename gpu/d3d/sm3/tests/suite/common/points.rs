//! Cases of 64 pixels, each a point that brings four vectors to one shader:
//! to the vertex shader, or through a plain one to the pixel shader.

use super::case::{Case, POINTS, element};
use super::write::assemble;
use opos_sm3::Usage;

pub const WIDE: u32 = 16;
pub const HIGH: u32 = 4;

const SPECIAL: &[f32] = &[0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 1.5, 2.5, -2.5, 3.25, -7.75, 0.1, 100.0, -1000.0, 1e-3, 65536.0, 0.49999997, 127.0, -127.5];

/// Four operands for each of 64 pixels; `special` ones for the first half.
pub fn numbers(special: &[f32]) -> Vec<[[f32; 4]; 4]> {
    let mut state = 0x1234_5678u32;
    let mut next = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        state >> 8
    };
    (0..WIDE * HIGH)
        .map(|n| {
            std::array::from_fn(|_| {
                std::array::from_fn(|_| {
                    let r = next();
                    if n < 32 && !special.is_empty() { special[r as usize % special.len()] } else { (r % 4096) as f32 / 256.0 - 8.0 }
                })
            })
        })
        .collect()
}

/// Gives the points their operands.
fn fill(c: &mut Case, special: &[f32]) {
    let mut words = Vec::new();
    for (n, v) in (0..).zip(numbers(special)) {
        let (x, y) = ((n % WIDE) as f32, (n / WIDE) as f32);
        // Pixel centres are at whole numbers.
        let at = [2.0 * x / WIDE as f32 - 1.0, 1.0 - 2.0 * y / HIGH as f32, 0.5, 1.0];
        words.extend(at.iter().chain(v.as_flattened()).map(|f| f.to_bits()));
    }
    c.streams = vec![(80, words)];
}

/// The case with numbers that every device can find a texel by: none is
/// huge, none as great as another.
pub fn tame(mut c: Case) -> Case {
    fill(&mut c, &[]);
    c
}

/// Each pixel is a point that carries its operands.
pub fn case(name: &str, vertex: &str, pixel: &str) -> Case {
    let mut c = Case::new(name, [WIDE, HIGH]);
    c.vertex = Some(assemble(vertex));
    c.pixel = Some(assemble(pixel));
    c.elements = (0..5).map(|n| element(0, 16 * n, 3, if n == 0 { Usage::Position } else { Usage::TexCoord }, (n as u8).saturating_sub(1))).collect();
    fill(&mut c, SPECIAL);
    c.draws = vec![(POINTS, WIDE * HIGH)];
    c
}

pub const PASS_VERTEX: &str = "vs_3_0
dcl_position v0
dcl_texcoord0 v1
dcl_texcoord1 v2
dcl_texcoord2 v3
dcl_texcoord3 v4
dcl_position o0
dcl_texcoord0 o1
dcl_texcoord1 o2
dcl_texcoord2 o3
dcl_texcoord3 o4
mov o0, v0
mov o1, v1
mov o2, v2
mov o3, v3
mov o4, v4
";
/// The first coordinates as the picture, for shaders before 3.0.
pub const PASS_TEXEL: &str = "ps_2_0\ndcl t0\nmov r0, t0\nmov oC0, r0\n";
pub const PASS_PIXEL: &str = "ps_3_0
dcl_texcoord0 v0
mov oC0, v0
";

/// An instruction reads one input register at most, so r10 to r13 stand for v0 to v3.
/// `last` writes the result, where the body does not do it before a subroutine.
fn copied(body: &str, last: &str) -> String {
    let (defined, rest): (Vec<&str>, Vec<&str>) = body.lines().partition(|l| l.starts_with("def") || l.starts_with("dcl"));
    let copies = (0..4).map(|n| format!("mov r1{n}, v{n}\n")).collect::<String>();
    let rest = (0..4).fold(rest.join("\n"), |b, n| b.replace(&format!("v{n}"), &format!("r1{n}")));
    let last = if rest.contains("label") { "" } else { last };
    format!("{}\n{copies}{rest}\n{last}\n", defined.join("\n"))
}

/// `body` finds the four vectors in v0 to v3, and leaves its result in r0.
pub fn pixel(name: &str, body: &str) -> Case {
    let body = copied(body, "mov oC0, r0");
    case(name, PASS_VERTEX, &format!("ps_3_0\ndcl_texcoord0 v0\ndcl_texcoord1 v1\ndcl_texcoord2 v2\ndcl_texcoord3 v3\n{body}"))
}

pub fn vertex(name: &str, body: &str) -> Case {
    let body = copied(body, "mov o1, r0");
    let head = "vs_3_0\ndcl_position v4\ndcl_texcoord0 v0\ndcl_texcoord1 v1\ndcl_texcoord2 v2\ndcl_texcoord3 v3\ndcl_position o0\ndcl_texcoord0 o1\n";
    // After the definitions, and before a subroutine.
    let body = body.replacen("mov r10, v0", "mov o0, v4\nmov r10, v0", 1);
    case(name, &format!("{head}{body}"), PASS_PIXEL)
}

const PASS_OLD: &str = "vs_2_0
dcl_position v0
dcl_texcoord0 v1
dcl_texcoord1 v2
dcl_texcoord2 v3
dcl_texcoord3 v4
mov oPos, v0
mov oD0, v3
mov oD1, v4
mov oT0, v1
mov oT1, v2
mov oT2, v3
mov oT3, v4
";

/// A pixel shader before 3.0 as it stands: t0 to t3 are the four vectors,
/// v0 and v1 the last two, held to 0 and 1.
pub fn old(name: &str, text: &str) -> Case {
    case(name, PASS_OLD, text)
}
