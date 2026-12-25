//! Every form against what `objdump` reads in its bytes. Where the host has no
//! `objdump` the test says so and compares nothing.

use super::*;
use std::format;
use std::println;
use std::process::Command;
use std::string::{String, ToString};
use std::vec;

const WIDE: [&str; 16] = ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"];
const HALF: [&str; 16] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi", "r8d", "r9d", "r10d", "r11d", "r12d", "r13d", "r14d", "r15d"];

/// What an operand is: 256 or 128 bits, 32 or 64 (general), or a vector
/// register whose memory has 32 bits.
#[derive(Clone, Copy, PartialEq)]
enum O { Y, X, S, D, Q, B }

fn reg(o: O, r: u8) -> String {
    match o {
        O::Y => format!("ymm{r}"),
        O::X | O::S => format!("xmm{r}"),
        O::D | O::B => HALF[r as usize].into(),
        O::Q => WIDE[r as usize].into(),
    }
}

fn memory(o: O, m: Mem, vector: bool) -> String {
    let size = match o { O::Y => "YMMWORD", O::X => "XMMWORD", O::S | O::D => "DWORD", O::Q => "QWORD", O::B => "BYTE" };
    let Base::R(b) = m.base else { unreachable!() };
    let index = m.index.map_or(String::new(), |(i, s)| format!("+{}*{}", if vector { format!("ymm{i}") } else { WIDE[i as usize].into() }, 1 << s));
    let sign = if m.disp < 0 { '-' } else { '+' };
    let disp = if m.disp == 0 && b.0 & 7 != 5 { String::new() } else { format!("{sign}{:#x}", m.disp.unsigned_abs()) };
    format!("{size} PTR [{}{index}{disp}]", WIDE[b.0 as usize])
}

fn text(o: O, rm: Rm) -> String {
    match rm { Rm::Reg(r) => reg(o, r), Rm::Mem(m) => memory(o, m, false) }
}

/// Every way to name memory: each base alone, near and far, and with an index.
fn places() -> Vec<Mem> {
    let mut v = Vec::new();
    for b in 0..16 {
        for disp in [0, 0x10, -0x80, 0x80, -0x1234, 0x12_3456] {
            v.push(at(R(b), disp));
        }
        for (i, s, disp) in [(0, 0, 0), (1, 2, 8), (9, 3, 0x400), (15, 1, -8), (13, 2, 0), (5, 2, 0)] {
            v.push(at(R(b), disp).by(R(i), s));
        }
    }
    v
}

struct Case { asm: Asm, want: Vec<String> }

impl Case {
    fn add(&mut self, f: impl FnOnce(&mut Asm), want: String) {
        f(&mut self.asm);
        self.want.push(want);
    }
    /// Registers of both halves and every place, for the one operand that may be either.
    fn each(&mut self, mut f: impl FnMut(&mut Case, u8, u8, Rm)) {
        for (d, a, b) in [(1, 2, 3), (9, 2, 3), (1, 10, 3), (1, 2, 11), (15, 14, 13), (0, 15, 7), (8, 8, 8)] {
            f(self, d, a, Rm::Reg(b));
        }
        for (k, m) in places().into_iter().enumerate() {
            let k = k as u8;
            f(self, k & 15, k.wrapping_mul(7) & 15, Rm::Mem(m));
        }
    }
}

/// `objdump`'s reading of these bytes, one line an instruction; None without it.
fn read(bytes: &[u8]) -> Option<Vec<String>> {
    let file = std::env::temp_dir().join(format!("opos-jit-{}-{}.bin", std::process::id(), bytes.len()));
    std::fs::write(&file, bytes).expect("a file in the temporary folder");
    let out = Command::new("objdump").args(["-D", "-b", "binary", "-m", "i386:x86-64", "-M", "intel", "--no-show-raw-insn", "-w"]).arg(&file).output();
    let _ = std::fs::remove_file(&file);
    let out = out.ok().filter(|o| o.status.success())?;
    let lines = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| Some(l.split_once(":\t")?.1.split_whitespace().collect::<Vec<_>>().join(" "))).collect();
    Some(lines)
}

fn compare(c: Case) {
    let n = c.want.len();
    let Some(got) = read(&c.asm.code) else {
        println!("OPOS-HOST-NOT-COMPARED: no objdump here");
        return;
    };
    for (i, (g, w)) in got.iter().zip(&c.want).enumerate() {
        assert_eq!(g, w, "instruction {i}");
    }
    assert_eq!(got.len(), n);
    println!("{n} instructions read back");
}

#[test]
fn vector_instructions() {
    use O::{S, X, Y as V};
    let mut c = Case { asm: Asm::default(), want: vec![] };
    let three = [
        (VADDPS, "vaddps"), (VSUBPS, "vsubps"), (VMULPS, "vmulps"), (VDIVPS, "vdivps"), (VMINPS, "vminps"), (VMAXPS, "vmaxps"),
        (VANDPS, "vandps"), (VANDNPS, "vandnps"), (VORPS, "vorps"), (VXORPS, "vxorps"),
        (VADDPD, "vaddpd"), (VSUBPD, "vsubpd"), (VMULPD, "vmulpd"), (VDIVPD, "vdivpd"), (VMINPD, "vminpd"), (VMAXPD, "vmaxpd"),
        (VFMADD213PS, "vfmadd213ps"), (VFMADD231PS, "vfmadd231ps"), (VFNMADD231PS, "vfnmadd231ps"),
        (VFMADD213PD, "vfmadd213pd"), (VFMADD231PD, "vfmadd231pd"),
        (VPADDD, "vpaddd"), (VPSUBD, "vpsubd"), (VPADDQ, "vpaddq"), (VPSUBQ, "vpsubq"), (VPMULLD, "vpmulld"), (VPMULDQ, "vpmuldq"), (VPMULUDQ, "vpmuludq"),
        (VPAND, "vpand"), (VPOR, "vpor"), (VPXOR, "vpxor"),
        (VPCMPEQD, "vpcmpeqd"), (VPCMPGTD, "vpcmpgtd"), (VPCMPEQQ, "vpcmpeqq"), (VPCMPGTQ, "vpcmpgtq"),
        (VPMINSD, "vpminsd"), (VPMAXSD, "vpmaxsd"), (VPMINUD, "vpminud"), (VPMAXUD, "vpmaxud"),
        (VPSLLVD, "vpsllvd"), (VPSRLVD, "vpsrlvd"), (VPSRAVD, "vpsravd"), (VPSLLVQ, "vpsllvq"), (VPSRLVQ, "vpsrlvq"),
        (VPSHUFB, "vpshufb"), (VPADDB, "vpaddb"), (VPMADDUBSW, "vpmaddubsw"), (VPMADDWD, "vpmaddwd"), (VPACKUSDW, "vpackusdw"), (VUNPCKLPS, "vunpcklps"), (VUNPCKHPS, "vunpckhps"), (VPERMD, "vpermd"),
    ];
    for (x, name) in three {
        c.each(|c, d, a, b| c.add(|s| s.rvm(x, Y(d), Y(a), b), format!("{name} ymm{d},ymm{a},{}", text(V, b))));
    }
    let compared = [(EQ, "eq"), (LT, "lt_oq"), (LE, "le_oq"), (GE, "ge_oq"), (ORDERED, "ord"), (UNORDERED, "unord"), (NE, "neq")];
    for (x, name) in [(VCMPPS, "ps"), (VCMPPD, "pd")] {
        for (n, how) in compared {
            c.each(|c, d, a, b| c.add(|s| s.rvmi(x, Y(d), Y(a), b, n), format!("vcmp{how}{name} ymm{d},ymm{a},{}", text(V, b))));
        }
    }
    for (x, name) in [(VSHUFPS, "vshufps"), (VPBLENDD, "vpblendd"), (VPERM2F128, "vperm2f128")] {
        c.each(|c, d, a, b| c.add(|s| s.rvmi(x, Y(d), Y(a), b, 0x31), format!("{name} ymm{d},ymm{a},{},0x31", text(V, b))));
    }
    for (x, name) in [(VBLENDVPS, "vblendvps"), (VBLENDVPD, "vblendvpd")] {
        c.each(|c, d, a, b| {
            let m = (d + 5) & 15;
            c.add(|s| s.blend(x, Y(d), Y(a), b, Y(m)), format!("{name} ymm{d},ymm{a},{},ymm{m}", text(V, b)));
        });
    }
    let two = [
        (VMOVUPS, "vmovups", V, V), (VMOVAPS, "vmovaps", V, V), (VSQRTPS, "vsqrtps", V, V), 
        (VPABSD, "vpabsd", V, V), (VCVTDQ2PS, "vcvtdq2ps", V, V), (VCVTTPS2DQ, "vcvttps2dq", V, V), (VCVTPS2DQ, "vcvtps2dq", V, V),
        (VCVTDQ2PD, "vcvtdq2pd", V, X), (VCVTPS2PD, "vcvtps2pd", V, X), (VCVTPH2PS, "vcvtph2ps", V, X), (VPMOVSXDQ, "vpmovsxdq", V, X), (VPMOVZXDQ, "vpmovzxdq", V, X), (VPMOVZXWD, "vpmovzxwd", V, X),
        (VCVTPD2PS, "vcvtpd2ps", X, V), (VBROADCASTSS, "vbroadcastss", V, S), (VMOVD, "vmovd", X, O::D), (XMM_LOAD, "vmovaps", X, X), (XMM_LOADU, "vmovups", X, X),
    ];
    for (x, name, to, from) in two {
        c.each(|c, d, _, b| c.add(|s| s.rm(x, Y(d), b), format!("{name} {},{}", reg(to, d), text(from, b))));
    }
    for (x, name) in [(VROUNDPS, "vroundps"), (VROUNDPD, "vroundpd"), (VPERMILPS, "vpermilps"), (VPERMQ, "vpermq")] {
        c.each(|c, d, _, b| c.add(|s| s.rmi(x, Y(d), b, 9), format!("{name} ymm{d},{},0x9", text(V, b))));
    }
    for (x, name, to, from) in [(VMOVUPS_OUT, "vmovups", V, V), (VMOVAPS_OUT, "vmovaps", V, V), (VMOVD_OUT, "vmovd", O::D, X), (XMM_STORE, "vmovaps", X, X), (XMM_STOREU, "vmovups", X, X)] {
        c.each(|c, a, _, d| c.add(|s| s.mr(x, d, Y(a)), format!("{name} {},{}", text(to, d), reg(from, a))));
    }
    c.each(|c, d, a, b| c.add(|s| s.rvmi(VINSERTF128, Y(d), Y(a), b, 1), format!("vinsertf128 ymm{d},ymm{a},{},0x1", text(X, b))));
    // Half a vector register: its memory has 64 bits.
    c.each(|c, d, a, b| match b {
        Rm::Reg(r) => {
            c.add(|s| s.rm(VPMOVZXBD, Y(d), b), format!("vpmovzxbd ymm{d},xmm{r}"));
            c.add(|s| s.rm(VMOVQ, Y(d), b), format!("vmovq xmm{d},{}", WIDE[r as usize]));
        }
        Rm::Mem(m) => {
            let m = memory(O::Q, m, false);
            c.add(|s| s.rm(VPMOVZXBD, Y(d), b), format!("vpmovzxbd ymm{d},{m}"));
            c.add(|s| s.rm(VMOVSD, Y(d), b), format!("vmovsd xmm{d},{m}"));
            c.add(|s| s.rvm(VMOVHPS, Y(d), Y(a), b), format!("vmovhps xmm{d},xmm{a},{m}"));
        }
    });
    for (x, name) in [(VEXTRACTF128, "vextractf128"), (VCVTPS2PH, "vcvtps2ph")] {
        c.each(|c, a, _, d| c.add(|s| s.mri(x, d, Y(a), 1), format!("{name} {},ymm{a},0x1", text(X, d))));
    }
    for (x, name) in [(VPSLLD, "vpslld"), (VPSRLD, "vpsrld"), (VPSRAD, "vpsrad"), (VPSLLQ, "vpsllq"), (VPSRLQ, "vpsrlq")] {
        for (d, a, n) in [(1, 2, 3), (9, 2, 31), (1, 10, 3), (15, 14, 1)] {
            c.add(|s| s.shift(x, Y(d), Y(a), n), format!("{name} ymm{d},ymm{a},{n:#x}"));
        }
    }
    for b in 0..16 {
        for (d, i, m) in [(1, 2, 3), (9, 2, 3), (1, 10, 3), (1, 2, 11), (15, 12, 13), (0, 4, 5)] {
            let from = at(R(b), 12).lanes(Y(i), 2);
            c.add(|s| s.gather(Y(d), from, Y(m)), format!("vpgatherdd ymm{d},{},ymm{m}", memory(O::S, from, true)));
        }
    }
    for (d, a) in [(0, 1), (9, 1), (1, 9), (15, 15)] {
        c.add(|s| s.bits(R(d), Y(a)), format!("vmovmskps {},ymm{a}", HALF[d as usize]));
    }
    c.add(|s| s.clear_uppers(), "vzeroupper".into());
    compare(c);
}

#[test]
fn general_instructions() {
    let mut c = Case { asm: Asm::default(), want: vec![] };
    for (size, o) in [(D, O::D), (Q, O::Q)] {
        c.each(|c, d, _, b| {
            c.add(|s| s.load(size, R(d), b), format!("mov {},{}", reg(o, d), text(o, b)));
            for (op, name) in [(Alu::Add, "add"), (Alu::Or, "or"), (Alu::And, "and"), (Alu::Sub, "sub"), (Alu::Xor, "xor"), (Alu::Cmp, "cmp")] {
                c.add(|s| s.alu(op, size, R(d), b), format!("{name} {},{}", reg(o, d), text(o, b)));
                c.add(|s| s.alu_imm(op, size, b, 0x7f), format!("{name} {},0x7f", text(o, b)));
                // The accumulator has a shorter form, which is not used.
                c.add(|s| s.alu_imm(op, size, b, 0x1234), format!("{name} {},0x1234", text(o, b)));
            }
            for (on, name) in [(If::Below, "b"), (If::NotBelow, "ae"), (If::Zero, "e"), (If::NotZero, "ne"), (If::Above, "a"), (If::Less, "l"), (If::Greater, "g")] {
                c.add(|s| s.mov_if(on, size, R(d), b), format!("cmov{name} {},{}", reg(o, d), text(o, b)));
            }
            c.add(|s| s.mul(size, R(d), b), format!("imul {},{}", reg(o, d), text(o, b)));
            c.add(|s| s.mul_imm(size, R(d), b, 0x1234), format!("imul {},{},0x1234", reg(o, d), text(o, b)));
            if let Rm::Mem(m) = b {
                c.add(|s| s.store(size, m, R(d)), format!("mov {},{}", text(o, b), reg(o, d)));
                c.add(|s| s.alu_out(Alu::Or, size, m, R(d)), format!("or {},{}", text(o, b), reg(o, d)));
            }
        });
        for (a, b) in [(1, 2), (9, 2), (1, 10), (15, 15)] {
            c.add(|s| s.test(size, R(a), R(b)), format!("test {},{}", reg(o, a), reg(o, b)));
            c.add(|s| s.shift_imm(Shift::Left, size, R(a), 6), format!("shl {},0x6", reg(o, a)));
            c.add(|s| s.shift_imm(Shift::Right, size, R(a), 2), format!("shr {},0x2", reg(o, a)));
        }
    }
    for m in places() {
        let t = |o| memory(o, m, false);
        c.add(|s| s.load_byte(R10, m), format!("movzx r10d,{}", t(O::B)));
        c.add(|s| s.load_byte(RDX, m), format!("movzx edx,{}", t(O::B)));
        c.add(|s| s.lea(R9, m), format!("lea r9,{}", t(O::Q).trim_start_matches("QWORD PTR ")));
        c.add(|s| s.store_imm(m, 0x1234_5678), format!("mov {},0x12345678", t(O::D)));
        for (r, lock) in [(RDX, true), (R15, false)] {
            let l = if lock { "lock " } else { "" };
            for (size, o) in [(D, O::D), (Q, O::Q)] {
                c.add(|s| s.exchange_add(lock, size, m, r), format!("{l}xadd {},{}", t(o), reg(o, r.0)));
                c.add(|s| s.compare_exchange(lock, size, m, r), format!("{l}cmpxchg {},{}", t(o), reg(o, r.0)));
                c.add(|s| s.exchange(size, m, r), format!("xchg {},{}", t(o), reg(o, r.0)));
            }
        }
        c.add(|s| s.load_mxcsr(m), format!("ldmxcsr {}", t(O::D)));
        c.add(|s| s.store_mxcsr(m), format!("stmxcsr {}", t(O::D)));
        c.add(|s| s.call(m), format!("call {}", t(O::Q)));
    }
    for r in 0..16 {
        let (q, d) = (reg(O::Q, r), reg(O::D, r));
        c.add(|s| s.push(R(r)), format!("push {q}"));
        c.add(|s| s.pop(R(r)), format!("pop {q}"));
        c.add(|s| s.call(R(r)), format!("call {q}"));
        c.add(|s| s.imm(R(r), 0x1234), format!("mov {d},0x1234"));
        c.add(|s| s.imm(R(r), 0x1234_5678_9abc_def0), format!("movabs {q},0x123456789abcdef0"));
        c.add(|s| s.lowest(R(r), R(15 - r)), format!("tzcnt {d},{}", reg(O::D, 15 - r)));
        c.add(|s| s.count_bits(R(r), R(15 - r)), format!("popcnt {d},{}", reg(O::D, 15 - r)));
        c.add(|s| s.deposit(R(r), R(15 - r), R(r ^ 9)), format!("pdep {q},{},{}", WIDE[15 - r as usize], WIDE[r as usize ^ 9]));
        c.add(|s| s.clear_lowest(R(r), R(15 - r)), format!("blsr {d},{}", reg(O::D, 15 - r)));
    }

    c.add(|s| s.ret(), "ret".into());
    compare(c);
}

#[test]
fn jumps_and_constants() {
    let mut s = Asm::default();
    let (back, on) = (s.label(), s.label());
    let same = (s.all(7), s.all(9), s.all(7));
    assert_eq!(same.0, same.2);
    s.here(back);
    s.rm(VMOVUPS, Y(1), same.1);
    s.jump_if(If::NotZero, on);
    s.rvmi(VCMPPS, Y(9), Y(1), same.0, LT);
    s.jump(back);
    s.here(on);
    s.alu_imm(Alu::Cmp, D, same.1.plus(4), 1000);
    s.ret();
    let mut start = Asm::default();
    start.push(RBP);
    let bytes = s.finish(start);
    let data = bytes.len() - 64;
    assert_eq!((data % 32, &bytes[data..data + 4], &bytes[data + 32..data + 36]), (0, &[7, 0, 0, 0][..], &[9, 0, 0, 0][..]));
    let Some(got) = read(&bytes[..data]) else { return };
    let end = |i: usize| got[i].rsplit_once("0x").map(|(_, n)| usize::from_str_radix(n, 16).expect("a number")).expect("a target");
    assert_eq!((end(1), end(3)), (data + 32, data));
    assert_eq!(got[4], "jmp 0x1");
    assert_eq!(got[2], format!("jne {:#x}", 1 + 8 + 6 + 9 + 5));
    assert_eq!(got[5].split('#').next().map(str::trim_end).map(|t| t.ends_with(",0x3e8")), Some(true), "{}", got[5]);
    assert!(got[5].ends_with(&(data + 36).to_string()) || end(5) == data + 36, "{}", got[5]);
}
