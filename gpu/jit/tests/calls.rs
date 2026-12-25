//! What the code owes to those who call it and to those it calls.

mod common;

use common::empty_call;
use core::arch::{asm, naked_asm};
use core::ffi::c_void;
use opos_jit::compile;
use opos_shader::random::{ENDLESS, HELP, Plan, World, shader};
use opos_shader::run::{Call, Help, Lanes, Program, SampleHow, interpret};
use opos_shader::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

// ------------------------------------------- a callee that keeps nothing ----

/// What a program finds, and must leave: exceptions masked, rounding down.
const MXCSR: u32 = 0x3f80;

fn mxcsr() -> u32 {
    let mut x = 0u32;
    // SAFETY: writes to `x` alone.
    unsafe { asm!("stmxcsr [{}]", in(reg) &mut x, options(nostack)) };
    x
}

fn set_mxcsr(x: u32) {
    // SAFETY: the caller sets it back before anything rounds.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &x, options(nostack, readonly)) };
}

/// Destroys what a function may: the lower six registers, the upper halves of
/// the others, and the flags of mxcsr.
fn destroy() {
    // SAFETY: it says what it changes; upper halves count as changed always.
    unsafe {
        asm!(
            "vpcmpeqd ymm0, ymm0, ymm0", "vmovaps ymm1, ymm0", "vmovaps ymm2, ymm0", "vmovaps ymm3, ymm0", "vmovaps ymm4, ymm0", "vmovaps ymm5, ymm0",
            "vmovaps xmm6, xmm6", "vmovaps xmm7, xmm7", "vmovaps xmm8, xmm8", "vmovaps xmm9, xmm9", "vmovaps xmm10, xmm10",
            "vmovaps xmm11, xmm11", "vmovaps xmm12, xmm12", "vmovaps xmm13, xmm13", "vmovaps xmm14, xmm14", "vmovaps xmm15, xmm15",
            "mov rax, -1", "mov rcx, rax", "mov rdx, rax", "mov r8, rax", "mov r9, rax", "mov r10, rax", "mov r11, rax",
            out("rax") _, out("rcx") _, out("rdx") _, out("r8") _, out("r9") _, out("r10") _, out("r11") _,
            out("ymm0") _, out("ymm1") _, out("ymm2") _, out("ymm3") _, out("ymm4") _, out("ymm5") _,
        );
    }
}

/// `$name` checks the stack, uses its 32 bytes there and goes on to `$inner`,
/// which does what `HELP` does and destroys what it may.
macro_rules! rude {
    ($name:ident, $inner:ident, $of:ident, ($($a:ident: $t:ty),*)) => {
        #[unsafe(naked)]
        unsafe extern "C" fn $name($($a: $t),*) {
            naked_asm!(
                "lea rax, [rsp + 8]", "test al, 15", "jz 2f", "ud2", "2:",
                "mov rax, -1", "mov [rsp + 8], rax", "mov [rsp + 16], rax", "mov [rsp + 24], rax", "mov [rsp + 32], rax",
                "mov r10, rax", "mov r11, rax",
                "jmp {}", sym $inner
            )
        }
        unsafe extern "C" fn $inner($($a: $t),*) {
            assert_eq!(mxcsr(), MXCSR, "a callee finds mxcsr as the caller had it");
            // SAFETY: the same arguments.
            unsafe { (HELP.$of)($($a),*) };
            destroy();
            set_mxcsr(MXCSR | 0x3f);
        }
    };
}
type L = *const Lanes;
rude!(sample, sample_in, sample, (c: *const Call, v: L, s: L, how: *const SampleHow, at: L, lod: L, compare: L, live: u32, out: *mut Lanes));
rude!(fetch, fetch_in, fetch, (c: *const Call, v: L, at: L, lod: L, s: L, live: u32, out: *mut Lanes));
rude!(write, write_in, write, (c: *const Call, v: L, at: L, values: L, live: u32));
rude!(atomic, atomic_in, atomic, (c: *const Call, v: L, op: u32, at: L, value: L, compare: L, live: u32, out: *mut Lanes));
rude!(size, size_in, size, (c: *const Call, v: L, lod: L, live: u32, out: *mut Lanes));
rude!(barrier, barrier_in, barrier, (c: *const Call));
rude!(emit, emit_in, emit, (c: *const Call, stream: u32, cut: u32, live: u32));
rude!(at, at_in, at, (c: *const Call, slot: u32, component: u32, how: u32, x: L, y: L, live: u32, out: *mut Lanes));
rude!(samples, samples_in, samples, (c: *const Call, v: L, live: u32, out: *mut Lanes));
static RUDE: Help = Help { sample, fetch, write, atomic, size, barrier, emit, at, samples };

// -------------------------------------------- a caller that looks closely ----

/// Runs `f(a, b)` with every register that a function must keep set to a
/// number of its own, and writes them to `kept` afterwards.
#[unsafe(naked)]
unsafe extern "C" fn watched(kept: *mut [u64; 27], f: extern "C" fn(*mut c_void, *mut c_void), a: *mut c_void, b: *mut c_void) {
    naked_asm!(
        "push rbp", "push rbx", "push rsi", "push rdi", "push r12", "push r13", "push r14", "push r15",
        "sub rsp, 216",
        "movups [rsp + 48], xmm6", "movups [rsp + 64], xmm7", "movups [rsp + 80], xmm8", "movups [rsp + 96], xmm9", "movups [rsp + 112], xmm10",
        "movups [rsp + 128], xmm11", "movups [rsp + 144], xmm12", "movups [rsp + 160], xmm13", "movups [rsp + 176], xmm14", "movups [rsp + 192], xmm15",
        "mov [rsp + 32], rcx",
        "movups xmm6, [rcx]", "movups xmm7, [rcx + 16]", "movups xmm8, [rcx + 32]", "movups xmm9, [rcx + 48]", "movups xmm10, [rcx + 64]",
        "movups xmm11, [rcx + 80]", "movups xmm12, [rcx + 96]", "movups xmm13, [rcx + 112]", "movups xmm14, [rcx + 128]", "movups xmm15, [rcx + 144]",
        "mov rbx, [rcx + 160]", "mov rsi, [rcx + 168]", "mov rdi, [rcx + 176]", "mov rbp, [rcx + 184]", "mov r12, [rcx + 192]", "mov r13, [rcx + 200]", "mov r14, [rcx + 208]",
        "mov r15, rcx",
        "mov rax, rdx", "mov rcx, r8", "mov rdx, r9",
        "call rax",
        "mov rcx, [rsp + 32]",
        "xor r15, rcx", // 0
        "movups [rcx], xmm6", "movups [rcx + 16], xmm7", "movups [rcx + 32], xmm8", "movups [rcx + 48], xmm9", "movups [rcx + 64], xmm10",
        "movups [rcx + 80], xmm11", "movups [rcx + 96], xmm12", "movups [rcx + 112], xmm13", "movups [rcx + 128], xmm14", "movups [rcx + 144], xmm15",
        "mov [rcx + 160], rbx", "mov [rcx + 168], rsi", "mov [rcx + 176], rdi", "mov [rcx + 184], rbp", "mov [rcx + 192], r12", "mov [rcx + 200], r13", "mov [rcx + 208], r14",
        "test r15, r15", "jz 2f", "ud2", "2:",
        "movups xmm6, [rsp + 48]", "movups xmm7, [rsp + 64]", "movups xmm8, [rsp + 80]", "movups xmm9, [rsp + 96]", "movups xmm10, [rsp + 112]",
        "movups xmm11, [rsp + 128]", "movups xmm12, [rsp + 144]", "movups xmm13, [rsp + 160]", "movups xmm14, [rsp + 176]", "movups xmm15, [rsp + 192]",
        "add rsp, 216",
        "pop r15", "pop r14", "pop r13", "pop r12", "pop rdi", "pop rsi", "pop rbx", "pop rbp", "ret"
    )
}

/// A program watched from both sides.
struct Watched(Arc<dyn Program>);

impl Program for Watched {
    unsafe fn run(&self, call: &mut Call) {
        extern "C" fn go(program: *mut c_void, call: *mut c_void) {
            // SAFETY: what `run` below gave.
            unsafe { (*program.cast::<Arc<dyn Program>>()).run(&mut *call.cast::<Call>()) };
        }
        call.help = &RUDE;
        let first: [u64; 27] = core::array::from_fn(|i| 0x0123_4567_89ab_cdef * (i as u64 + 1));
        let mut kept = first;
        let before = mxcsr();
        set_mxcsr(MXCSR);
        // SAFETY: `go` gets what it expects.
        unsafe { watched(&mut kept, go, core::ptr::from_ref(&self.0).cast_mut().cast(), core::ptr::from_mut(call).cast()) };
        let after = mxcsr();
        set_mxcsr(before);
        assert_eq!(after, MXCSR, "mxcsr");
        assert_eq!(kept, first, "xmm6 to xmm15, then rbx, rsi, rdi, rbp, r12, r13, r14");
    }
}

#[test]
fn registers_are_kept_and_nothing_is_expected_of_callees() {
    for seed in 0..4_000 {
        let form = shader(seed, &Plan { textures: true, inexact: false, ..Plan::any(seed) });
        // Some slopes are of lanes that have returned: see random.rs.
        if form.blocks.iter().flatten().any(|i| matches!(i.op, Op::Slope { .. })) {
            continue;
        }
        let mut world = World::new(seed, &form);
        let ours = world.run(&Watched(compile(&form).unwrap()));
        assert!(ours == world.run(&*interpret(&Arc::new(form))), "seed {seed}");
    }
}

// ------------------------------------------------------------ barriers ----

/// Every lane writes its number, waits and reads its neighbour's twice.
#[test]
fn a_barrier_waits_once_and_sees_others_memory() {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    unsafe extern "C" fn others(call: *const Call) {
        CALLS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: 16 words are shared.
        unsafe { (0..16).for_each(|i| *(*call).shared.cast::<u32>().add(i) += 100) };
        destroy();
    }
    let mut b = Builder::new(Stage::Compute);
    b.group([8, 1, 1], 64);
    let i32 = |b: &mut Builder, x| b.i32(x);
    let lane = b.one(Op::System(SysValue::LocalX));
    let two = i32(&mut b, 2);
    let at = b.bin(Bin::Shl, lane, two);
    b.op(0, Op::Store { to: Place::Shared, at, values: [lane; 4], count: 1 });
    b.op(0, Op::Barrier { group: true, memory: true });
    let limit = i32(&mut b, 8);
    let never = b.cmp(Cmp::LtU, limit, lane);
    b.when(never, &mut |b| {
        b.op(0, Op::Barrier { group: true, memory: false });
    }, None);
    let v = b.op(1, Op::Load { from: Place::Shared, at })[0];
    let sum = b.bin(Bin::Add, v, lane);
    let far = i32(&mut b, 32);
    let to = b.bin(Bin::Add, at, far);
    b.op(0, Op::Store { to: Place::Shared, at: to, values: [sum; 4], count: 1 });
    let program = compile(&b.finish().unwrap()).unwrap();

    let system: Vec<Lanes> = (0..opos_shader::SYSTEM_VALUES).map(|_| core::array::from_fn(|i| i as u32)).collect();
    let mut shared = [0u32; 16];
    let help = Help { barrier: others, ..HELP };
    let mut call = Call { system: system.as_ptr(), shared: shared.as_mut_ptr().cast(), help: &help, ..empty_call() };
    // SAFETY: all the shader looks at is there.
    unsafe { program.run(&mut call) };
    assert_eq!(CALLS.load(Ordering::Relaxed), 1);
    assert_eq!(shared, core::array::from_fn(|i| if i < 8 { i as u32 + 100 } else { 2 * (i as u32 - 8) + 100 }));
}

/// As the interpreter does it: the loop turns once, and nothing behind it runs.
#[test]
fn a_stopped_shader_ends() {
    let system = vec![core::array::from_fn(|i| i as u32); opos_shader::SYSTEM_VALUES];
    let mut outputs: [Lanes; 4] = [[7; 8]; 4];
    let stop = AtomicU32::new(1);
    let mut call = Call { system: system.as_ptr(), outputs: outputs.as_mut_ptr(), stop: &stop, ..empty_call() };
    // SAFETY: all the shader looks at is there.
    unsafe { Watched(compile(&read(ENDLESS).unwrap()).unwrap()).run(&mut call) };
    assert_eq!(outputs[..2], [[7; 8], [1; 8]]);
}

/// What the interpreter must do itself.
#[test]
fn too_much_stack_is_unsupported() {
    let mut b = Builder::new(Stage::Vertex);
    let x: Vec<_> = (0..1_100).map(|k| {
        let (x, k) = (b.input(0, 0, Interpolate::Flat), b.f32(k as f32));
        b.bin(Bin::Add, x, k)
    }).collect();
    let mut sum = b.f32(0.0);
    for x in x.into_iter().rev() {
        sum = b.bin(Bin::Mul, sum, x);
    }
    b.output(0, 0, None, sum);
    assert!(matches!(compile(&b.finish().unwrap()), Err(opos_gputypes::Error::Unsupported)));
}

/// A call that no lane makes leaves mxcsr as the call would: the product
/// behind it is a denormal, which counts as zero.
#[test]
fn a_write_no_lane_makes() {
    const TEXT: &str = "shader pixel
in 0 xyzw smooth
in 1 xyzw flat
out 0 xyzw flat
0 {
  v0 f32 = input 1 x
  v1 f32 = const -69.0
  v2 i32 = const 0
  v3 bool = system lane_alive
  v4 bool = not v3
  v5 i32 = root 0
  if v4 1 {
    v6 i32 = mad v5 v5 v5
    write t2[v2] v6 v6 v6 v2 v6 v6 v6 v6
  }
  v7 f32 = mul v0 v1
  output 0 x v7
}
";
    let form = read(TEXT).unwrap();
    // A world whose input makes such products.
    let mut world = World::new(5308304, &form);
    let (ours, right) = (world.run(&*compile(&form).unwrap()), world.run(&*interpret(&Arc::new(form.clone()))));
    assert_eq!(ours.outputs, right.outputs);
}
