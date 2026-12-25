//! What Microsoft's compiler makes of shaders in HLSL: read, named, and
//! drawn as Windows draws it.

use crate::common::case::{Case, Tex};
use crate::common::{Bound, hold, kept};
use crate::stage::{FAR, FLAT, square};
use opos_gputypes::front::{Class, slot};
use opos_sm3::constants::Set;
use opos_sm3::{Shape, parse};

const VERTEX: &str = "
struct Lamp { float3 way; float power; float4 color; };
float4x4 turn : register(c0);
Lamp lamps[3] : register(c4);
float4 table[8] : register(c13);
int count : register(i0);
bool bright : register(b0);

struct Out { float4 at : POSITION; float2 where : TEXCOORD0; float4 color : COLOR0; float4 more : TEXCOORD1; };

Out main(float4 at : POSITION, float4 where : TEXCOORD0, float4 color : COLOR0) {
    Out o;
    o.at = at;
    o.where = where.xy * 0.5 + 0.5;
    float3 normal = normalize(mul(where.xyz, (float3x3)turn));
    float4 sum = 0;
    for (int n = 0; n < COUNT; n++)
        sum += lamps[n].color * pow(max(dot(normal, lamps[n].way), 0.01), lamps[n].power);
    if (bright) sum = sum * 1.5 + 0.1;
    o.color = saturate(sum * color);
    o.more = table[(int)(abs(color.x) * 6.9)] + sin(where.w);
    return o;
}
";

const PIXEL: &str = "
sampler2D wall : register(s0);
samplerCUBE sky : register(s1);
float4 tint : register(c0);
float4 weights[4] : register(c1);

float4 main(float2 where : TEXCOORD0, float4 color : COLOR0, float4 more : TEXCOORD1) : COLOR0 {
    float4 sum = 0;
    for (int n = 0; n < 4; n++)
        sum += tex2D(wall, where + weights[n].xy) * weights[n].z;
    float3 away = reflect(float3(where, -0.7), normalize(float3(0.2, 0.3, 1)));
    sum.rgb += texCUBE(sky, away).rgb * tint.rgb;
    sum = lerp(sum, color, 0.25);
    #ifdef FLOWS
    if (more.x > tint.w) sum = sum.wzyx * 0.5; else sum += frac(more) * 0.2;
    #endif
    return sum;
}
";

/// The words the compiler makes for a profile.
fn compiled(profile: &str) -> Vec<u32> {
    let source = match profile {
        "vs_3_0" => VERTEX.replace("COUNT", "count"),
        // It has floats alone.
        "vs_1_1" => VERTEX.replace("COUNT", "3").replace("int count : register(i0);", "").replace("bool bright : register(b0);", "static const bool bright = true;"),
        "ps_3_0" => format!("#define FLOWS\n{PIXEL}"),
        _ if profile.starts_with('v') => VERTEX.replace("COUNT", "3"),
        _ => PIXEL.into(),
    };
    let said = kept(&format!("hlsl-{profile}"), &["hlsl", profile, "main"], source);
    let words = said.trim().strip_prefix("words ").unwrap_or_else(|| panic!("{profile}: {said}"));
    words.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap()).collect()
}

fn scene(name: &str, vertex: &str, pixel: &str) -> Case {
    let mut c = square(name, FLAT, FAR, "vs_2_0\nmov oPos, c0\n", "ps_2_0\nmov oC0, c0\n");
    (c.vertex, c.pixel) = (Some(compiled(vertex)), Some(compiled(pixel)));
    let v = &mut c.vertex_constants;
    v.floats[..4].copy_from_slice(&[[0.8, 0.1, -0.3, 0.0], [-0.2, 0.9, 0.1, 0.0], [0.3, 0.2, 0.7, 0.0], [0.0; 4]]);
    for n in 0..3 {
        let n = n as f32;
        let lamp = [[0.6 - 0.5 * n, 0.2 + 0.3 * n, 0.7, 0.0], [2.0 + n, 0.0, 0.0, 0.0], [0.3 * n + 0.1, 0.5, 0.9 - 0.3 * n, 0.4]];
        v.floats[4 + 3 * n as usize..7 + 3 * n as usize].copy_from_slice(&lamp);
    }
    for n in 0..8 {
        let n = n as f32;
        v.floats[13 + n as usize] = [0.13 * n, 0.9 - 0.11 * n, 0.21 * n, 0.5];
    }
    v.ints[0] = [3, 0, 1, 0];
    v.bools = 1;
    let p = &mut c.pixel_constants.floats;
    p[0] = [0.4, 0.5, 0.6, 0.55];
    p[1..5].copy_from_slice(&[[0.013, 0.021, 0.25, 0.0], [-0.111, 0.032, 0.3, 0.0], [0.054, -0.143, 0.35, 0.0], [0.301, 0.209, 0.1, 0.0]]);
    let told = |[x, y, z, _]: [u32; 4]| [x as f32 / 8.0, y as f32 / 8.0, z as f32 / 6.0, 0.5];
    c.texture(0, Tex::floats(Shape::Flat, [8, 8, 1], 1, told));
    c.texture(1, Tex::floats(Shape::Cube, [2, 2, 1], 1, told));
    c
}

/// WARP, since the reference finds other texels where two are as near.
#[test]
pub fn compiled_shaders_draw() {
    let pairs = [("vs_1_1", "ps_2_0"), ("vs_2_0", "ps_2_0"), ("vs_2_a", "ps_2_b"), ("vs_3_0", "ps_3_0")];
    hold("hlsl", "warp", &pairs.map(|(v, p)| (scene(&format!("{v}-{p}"), v, p), Bound(1e-5, 1e-5))));
}

#[test]
fn constants_have_names() {
    let table = parse(&compiled("vs_3_0")).unwrap().listing.table.expect("a table");
    assert_eq!(table.target, "vs_3_0");
    let mut names: Vec<_> = table.constants.iter().map(|c| (c.name.as_str(), c.set, c.first, c.count)).collect();
    names.sort_by_key(|n| n.0);
    assert_eq!(names, [("bright", Set::Bool, 0, 1), ("count", Set::Int, 0, 1), ("lamps", Set::Float, 4, 9), ("table", Set::Float, 13, 8), ("turn", Set::Float, 0, 3)]);
    let lamps = &table.constants.iter().find(|c| c.name == "lamps").unwrap().kind;
    let members: Vec<_> = lamps.members.iter().map(|(n, k)| (n.as_str(), k.rows, k.columns)).collect();
    assert_eq!((lamps.elements, &members[..]), (3, &[("way", 1, 3), ("power", 1, 1), ("color", 1, 4)][..]));

    let table = parse(&compiled("ps_2_0")).unwrap().listing.table.expect("a table");
    assert!(table.constants.iter().any(|c| (c.name.as_str(), c.set, c.first) == ("sky", Set::Sampler, 1)));
}

#[test]
fn facts_are_told() {
    let facts = parse(&compiled("vs_3_0")).unwrap().facts();
    assert_eq!(facts.model, [3, 0]);
    let inputs: Vec<_> = facts.inputs.iter().map(|s| (s.name.as_str(), s.index, s.register)).collect();
    assert_eq!(inputs, [("POSITION", 0, 0), ("TEXCOORD", 0, 1), ("COLOR", 0, 2)]);
    let outputs: Vec<_> = facts.outputs.iter().map(|s| (s.name.as_str(), s.index, s.mask, s.slot)).collect();
    assert_eq!(outputs, [("POSITION", 0, 15, slot::POSITION), ("TEXCOORD", 0, 3, 1), ("COLOR", 0, 15, 2), ("TEXCOORD", 1, 15, 3)]);

    for profile in ["ps_2_0", "ps_3_0"] {
        let facts = parse(&compiled(profile)).unwrap().facts();
        let of = |class| facts.resources.iter().filter(|r| r.class == class).map(|r| r.first).collect::<Vec<_>>();
        assert_eq!([Class::Constants, Class::View, Class::Sampler].map(of), [[0, 1]; 3]);
        assert_eq!(facts.outputs.iter().map(|s| (s.name.as_str(), s.used, s.slot)).collect::<Vec<_>>(), [("COLOR", 15, 0)]);
        assert!(facts.inputs.iter().any(|s| (s.name.as_str(), s.index) == ("TEXCOORD", 0)), "{profile}");
    }
}
