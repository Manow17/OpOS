//! Words to text and back.

use crate::common::write::assemble;
use opos_sm3::decode;

const SHADERS: &[&str] = &[
    "vs_1_1
    dcl_position v0
    dcl_color1 v1
    def c3, 1.0, -2.5, 0.0, 4.0
    mov a0.x, v0.x
    mov oPos, v0
    dp4 oT0.x, v0, c[a0.x + 4]
    mad oT3.xy, v1, c3.yxzw, -c3.w
    mov oFog, v0.z
",
    "vs_3_0
    dcl_position v0
    dcl_texcoord3 o4.yz
    dcl_volume s2
    defi i3, 4, 0, 1, 0
    defb b2, true
    mova a0.xy, v0
    loop aL, i3
        add r0, r0, v[aL + 1]
        setp_gt p0, r0, c[a0.y]
        break_le r0.x, c[aL + 2].y
        (!p0.x) mov o[aL].x, r0_abs
    endloop
    if b2
        texldl r1, r0.xyz, s2
    else
        callnz l5, !b3
    endif
    ret
    label l5
    mul r1, -r0_abs, r1
    ret
",
    "ps_1_1
    tex t0
    texm3x2pad t1, t0_bx2
    texm3x2tex t2, t0_bx2
    mul_x2_sat r0.xyz, t0, 1-v0
    + mov_d2 r0.w, t2.z
",
    "ps_1_4
    texld r0, t0
    texcrd r1.xy, t1_dw.xyw
    phase
    texld r2, r0
    cnd r0.xy, r2, -r1_bias, r0_x2
    mov r0.zw, c0
",
    "ps_2_0
    dcl t0
    dcl v0
    dcl_2d s0
    texld_pp r0, t0, s0
    texldp r1, t0, s0
    texldb r2, t0, s0
    sincos r1.xy, r0.w, c0, c1
    mov oC0, r0
    mov oDepth, r1.x
",
    "ps_3_0
    dcl_texcoord1 v0
    dcl vPos.xy
    dcl vFace
    dcl_cube s9
    texldd r0, v0, s9, r1, v0.wzyx
    if_ge vFace, c0.x
        texkill r0.xy
    endif
    setp_ge p0, r0, r1
    rep i0
        breakp p0.y
    endrep
    mov oC3, vPos.xy
",
];

#[test]
pub fn a_listing_reads_back() {
    for text in SHADERS {
        let words = assemble(text);
        let listing = decode(&words).unwrap_or_else(|e| panic!("{e:?} in {text}"));
        assert_eq!(listing.length, words.len());
        let said = listing.to_string();
        assert_eq!(&said, text);
        assert_eq!(assemble(&said), words);
    }
}

/// Microsoft's assembler makes the same words.
#[test]
pub fn windows_assembles_the_same() {
    let input: String = SHADERS.iter().enumerate().map(|(n, s)| format!("case {n}\n{s}")).collect();
    let out = crate::common::kept("listing", &["asm"], input);
    for (n, block) in out.split("case ").skip(1).enumerate() {
        let words = block.lines().find_map(|l| l.strip_prefix("words ")).unwrap_or_else(|| panic!("{block}"));
        let words: Vec<u32> = words.split_whitespace().map(|w| u32::from_str_radix(w, 16).unwrap()).collect();
        let theirs = decode(&words).unwrap();
        assert_eq!(theirs.to_string(), SHADERS[n]);
        let comments: usize = theirs.comments.iter().map(|c| c.1.len() + 1).sum();
        assert_eq!(words.len() - comments, assemble(SHADERS[n]).len());
    }
}
