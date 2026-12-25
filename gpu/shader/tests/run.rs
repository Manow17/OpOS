//! The interpreter: flow, memory, helpers and slopes.

use opos_shader::run::*;
use opos_shader::*;
use std::ptr::null;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

unsafe extern "C" fn count(call: *const Call) {
    // SAFETY: the test's shared memory.
    unsafe { *(*call).shared.cast::<u32>().add(1) += 100 };
}

/// What a test sets up, by hand.
struct Bench {
    live: u32,
    helpers: u32,
    inputs: Vec<Lanes>,
    outputs: [Lanes; 40],
    system: Vec<Lanes>,
    root: [u32; 80],
    views: Vec<SoftView>,
    shared: Vec<u32>,
    scratch: Vec<u32>,
    vertices: Vec<Lanes>,
    points: Vec<Lanes>,
    stop: AtomicU32,
    killed: u32,
    barrier: unsafe extern "C" fn(*const Call),
}

const NONE: SoftView = SoftView { base: 0, layer: 0, width: 0, height: 0, depth: 0, format: 0, dimension: 0, samples: 0, first_mip: 0, mips: 0, swizzle: 0, first_layer: 0, layers: 0, stride: 0, write: 0, texture_mips: 0, counter: 0 };

impl Bench {
    fn new() -> Bench {
        Bench { live: 0xff, helpers: 0, inputs: vec![[0; 8]; 8], outputs: [[0; 8]; 40], system: (0..opos_shader::SYSTEM_VALUES).map(|_| [0, 1, 2, 3, 4, 5, 6, 7]).collect(), root: [0; 80], views: vec![NONE; 4], shared: vec![0; 16], scratch: vec![0; 64], vertices: vec![], points: vec![], stop: AtomicU32::new(0), killed: 0, barrier: count }
    }

    fn run(&mut self, s: Shader) {
        let help = Help { barrier: self.barrier, ..HELP };
        let mut call = Call { live: self.live, helpers: self.helpers, killed: 0xdead, reserved: 0, inputs: self.inputs.as_ptr(), outputs: self.outputs.as_mut_ptr(), system: self.system.as_ptr(), root: self.root.as_ptr(), views: self.views.as_ptr().cast(), samplers: null(), shared: self.shared.as_mut_ptr().cast(), scratch: self.scratch.as_mut_ptr().cast(), vertices: self.vertices.as_ptr(), points: self.points.as_ptr(), stop: &self.stop, ..Call::new(&help) };
        // SAFETY: all of it is there.
        unsafe { interpret(&Arc::new(s)).run(&mut call) };
        self.killed = call.killed;
    }

    fn address(&mut self, at: usize, to: *mut u32) {
        let a = to.expose_provenance() as u64;
        (self.root[at], self.root[at + 1]) = (a as u32, (a >> 32) as u32);
    }
}

const HELP: Help = {
    unsafe extern "C" fn sample(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const SampleHow, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
    unsafe extern "C" fn fetch(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
    unsafe extern "C" fn write(_: *const Call, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32) {}
    unsafe extern "C" fn atomic(_: *const Call, _: *const Lanes, _: u32, _: *const Lanes, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
    unsafe extern "C" fn size(_: *const Call, _: *const Lanes, _: *const Lanes, _: u32, _: *mut Lanes) {}
    Help { sample, fetch, write, atomic, size, barrier: count, ..opos_shader::run::REFUSED }
};

fn text(t: &str) -> Shader {
    read(t).unwrap_or_else(|e| panic!("{e:?}\n{t}"))
}

/// Each lane counts its own turns; one leaves by Break, odd ones skip by
/// Continue, one returns before it writes.
#[test]
fn lanes_go_their_own_ways() {
    let mut b = Bench::new();
    b.outputs[0] = [77; 8];
    b.run(text(
        "shader vertex out 0 xy flat var i32 var i32 0 {
           v0 i32 = system vertex_id v1 i32 = const 1 v2 i32 = const 0 v3 i32 = const 6
           loop 1 {
             v4 i32 = get x0 v5 bool = eq v4 v0 if v5 2 { break }
             v6 i32 = add v4 v1 set x0 v6
             v7 i32 = and v4 v1 v8 bool = eq v7 v1 if v8 3 { continue }
             v9 i32 = get x1 v10 i32 = add v9 v6 set x1 v10
           }
           v11 bool = eq v0 v3 if v11 4 { return }
           v12 i32 = get x1 output 0 x v12
         }",
    ));
    // The sum of 1, 3, 5... for each even turn before the lane's number.
    assert_eq!(b.outputs[0], [0, 1, 1, 4, 4, 9, 77, 16]);
}

#[test]
fn both_sides_of_an_if_run_for_their_lanes() {
    let mut b = Bench::new();
    b.live = 0b1101_1110;
    b.run(text(
        "shader vertex out 0 x flat 0 {
           v0 i32 = system vertex_id v1 i32 = const 3 v2 bool = lt v0 v1
           if v2 1 { v3 i32 = neg v0 output 0 x v3 } else 2 { v4 i32 = mul v0 v0 output 0 x v4 }
         }",
    ));
    assert_eq!(b.outputs[0], [0, !0, !1, 9, 16, 0, 36, 49]);
}

/// As WARP does: each word for itself, the two low bits of the offset ignored.
#[test]
fn words_outside_read_as_nothing() {
    let mut b = Bench::new();
    let mut memory: Vec<u32> = (0x1000..0x1010).collect();
    b.views[1] = SoftView { base: memory.as_mut_ptr().expose_provenance() as u64, width: 50, dimension: 1, write: 1, ..NONE };
    b.views[2] = SoftView { write: 0, ..b.views[1] };
    b.views[3] = SoftView { dimension: 3, ..b.views[1] };
    b.root[2] = 1;
    b.inputs[0] = [40, 5, 7, 48, 0xffff_fffc, 0xffff_fff8, 0, 44];
    b.run(text(
        "shader vertex in 0 xy flat out 0 xyzw flat out 1 xy flat 0 {
           v0 i32 = input 0 x v1 i32 = const 0 v2 i32 = const 1 v3 i32 = const 2 v4 i32 = const -1
           v5 i32 i32 i32 i32 = load t2[v1] v0
           output 0 x v5 output 0 y v6 output 0 z v7 output 0 w v8
           v9 i32 = load t2[v3] v0 output 1 x v9
           v10 i32 = load t2[v4] v0 output 1 y v10
         }",
    ));
    assert_eq!(b.outputs[0], [0x100a, 0x1001, 0x1001, 0, 0, 0, 0x1000, 0x100b]);
    assert_eq!(b.outputs[1], [0x100b, 0x1002, 0x1002, 0, 0, 0, 0x1001, 0]);
    assert_eq!(b.outputs[2], [0, 0x1003, 0x1003, 0, 0, 0, 0x1002, 0]);
    assert_eq!((b.outputs[4], b.outputs[5]), ([0; 8], [0; 8]));
    b.inputs[0] = [40, 41, 9, 48, 0xffff_fffc, 0, 0, 200];
    b.inputs[1] = [1, 2, 3, 4, 5, 6, 7, 8];
    b.run(text(
        "shader vertex in 0 xy flat 0 {
           v0 i32 = input 0 x v1 i32 = input 0 y v2 i32 = const 0 v3 i32 = const 1
           store t2[v2] v0 1 v1 v1 v1 v1
           store t2[v3] v0 1 v2 v2 v2 v2
         }",
    ));
    let mut want: Vec<u32> = (0x1000..0x1010).collect();
    (want[10], want[2], want[0]) = (2, 3, 7); // of two lanes the higher wins
    assert_eq!(memory, want);
}

#[test]
fn atomics_go_by_lane() {
    let mut b = Bench::new();
    let mut memory = [100u32, 0x8000_0000, 7, 50];
    b.address(4, memory.as_mut_ptr());
    b.views[1] = SoftView { base: 1 << 40, width: 0, dimension: 1, write: 1, counter: (&raw mut memory[3]).expose_provenance() as u64, ..NONE };
    b.live = 0xf0;
    b.run(text(
        "shader vertex out 0 xyzw flat out 1 x flat 0 {
           v0 i32 = system vertex_id v1 i32 = const 0 v2 i32 = const 4 v3 i32 = const 8 v4 i32 = const 1
           v5 i32 = atomic add root4 v1 v0 output 0 x v5
           v6 i32 = atomic max root4 v2 v0 output 0 y v6
           v7 i32 = const 5
           v8 i32 = atomic compare_swap root4 v3 v0 v7 output 0 z v8
           v9 i32 = counter down t0[v4] output 0 w v9
           v10 i32 = counter up t0[v4] output 1 x v10
         }",
    ));
    assert_eq!(b.outputs[0][4..], [100, 104, 109, 115]);
    assert_eq!(b.outputs[1][4..], [0x8000_0000, 4, 5, 6]);
    assert_eq!(b.outputs[2][4..], [7; 4]);
    assert_eq!(b.outputs[3][4..], [49, 48, 47, 46]);
    assert_eq!(b.outputs[4][4..], [46, 47, 48, 49]);
    assert_eq!(memory, [122, 7, 7, 50]);
}

#[test]
fn shared_memory_scratch_and_barriers() {
    let mut b = Bench::new();
    b.run(text(
        "shader compute group 8 1 1 shared 8 scratch 8 0 {
           v0 i32 = system local_x v1 i32 = const 4 v2 i32 = const 0 v3 i32 = mul v0 v1
           store shared v3 1 v0 v0 v0 v0
           barrier group memory
           v4 i32 = load shared v1
           store scratch v1 1 v4 v4 v4 v4
           store scratch v3 1 v0 v0 v0 v0
         }",
    ));
    assert_eq!(b.shared[..3], [0, 101, 0]);
    let mut want = [0; 16];
    (0..8).for_each(|i| want[2 * i + 1] = 101);
    want[3] = 1; // lane 1 writes at 4; the lanes above it would write outside
    assert_eq!(b.scratch[..16], want);
}

/// A discarded lane goes on for its neighbours but writes nothing.
#[test]
fn discarded_lanes_become_helpers() {
    let mut b = Bench::new();
    b.helpers = 0b1000;
    let mut memory = [0u32; 1];
    b.address(4, memory.as_mut_ptr());
    b.inputs[0] = [0f32, 1.0, 10.0, 111.0, 5.0, 5.0, 5.0, 6.0].map(f32::to_bits);
    b.run(text(
        "shader pixel scratch 4 in 0 x smooth out 0 xyzw flat 0 {
           v0 f32 = input 0 x v1 f32 = const 1.0 v2 bool = eq v0 v1 v3 bool = system lane_alive
           discard v2
           v4 bool = system lane_alive v5 i32 = const 0 v6 i32 = const 1
           v7 i32 = atomic add root4 v5 v6
           store scratch v5 1 v0 v0 v0 v0 v8 f32 = load scratch v5
           v9 f32 = slope x coarse v8 v10 f32 = slope y coarse v8 v11 f32 = slope x fine v8 v12 f32 = slope y fine v8
           output 0 x v9 output 0 y v10 output 0 z v11 output 0 w v12
         }",
    ));
    assert_eq!((b.killed, memory[0]), (0b10, 6));
    let f = |k: usize| b.outputs[k].map(f32::from_bits);
    // Lanes 1 and 3 do not count.
    assert_eq!([f(0)[0], f(0)[2], f(1)[0], f(1)[2], f(2)[2], f(3)[0]], [1.0, 1.0, 10.0, 10.0, 101.0, 10.0]);
    assert_eq!((f(0)[1], f(0)[3]), (0.0, 0.0));
    assert_eq!((&f(0)[4..], &f(2)[4..], &f(3)[4..]), (&[0.0; 4][..], &[0.0, 0.0, 1.0, 1.0][..], &[0.0, 1.0, 0.0, 1.0][..]));
}

/// Bits that nobody computes with stay as they are.
#[test]
fn moves_keep_denormals_and_nans() {
    let mut b = Bench::new();
    b.inputs[0] = [1, 0x807f_ffff, 0xffa1_2345, 0x7f80_0001, 0, 0x8000_0000, 5, 6];
    b.run(text("shader vertex in 0 x flat out 0 xy flat var f32 0 { v0 f32 = input 0 x set x0 v0 v1 f32 = get x0 v2 bool = const true v3 f32 = select v2 v1 v0 v4 i32 = convert bits v3 output 0 x v4 output 0 y v3 }"));
    assert_eq!((b.outputs[0], b.outputs[1]), (b.inputs[0], b.inputs[0]));
}

/// The software GPU gives each bundle of a group a stack of 64 KiB and 4 KiB
/// for each level of nesting; a quarter of the first is left to `Help`.
#[test]
fn deep_nesting_fits_the_stack_of_a_bundle() {
    unsafe extern "C" fn here(call: *const Call) {
        let local = 0u8;
        // SAFETY: the test's shared memory.
        unsafe { (*call).shared.cast::<u64>().write((&raw const local).addr() as u64) };
    }
    let depth = opos_shader::check::DEPTH;
    let mut b = Bench::new();
    b.barrier = here;
    let open: String = (1..=depth).map(|n| format!("if v0 {n} {{\n")).collect();
    let top = 0u8;
    b.run(text(&format!("shader compute group 8 1 1 shared 64 0 {{ v0 bool = const true {open} barrier group memory {} }}", "} ".repeat(depth))));
    let bottom = u64::from(b.shared[1]) << 32 | u64::from(b.shared[0]);
    let used = (&raw const top).addr() as u64 - bottom;
    println!("{used} bytes for {depth} levels");
    assert!(used < 48 * 1024 + depth as u64 * 4096);
}

/// Each turn fewer lanes vote: the ballot is of those still in the loop.
#[test]
fn a_ballot_counts_the_lanes_that_are_there() {
    let mut b = Bench::new();
    b.live = 0b1110_1101;
    b.run(text(
        "shader vertex out 0 xyzw flat var i32 0 {
           v0 i32 = system vertex_id v1 i32 = const 1 v2 bool = const true
           loop 1 {
             v3 i32 = get x0 v4 bool = eq v3 v0 v5 i32 = ballot v2 v6 i32 = read_lane v0 v3
             if v4 2 { output 0 x v5 output 0 y v6 break }
             v7 i32 = add v3 v1 set x0 v7
           }
           v8 bool = lt v1 v0 v9 i32 = ballot v8 output 0 z v9
           v10 i32 = const 8 v11 i32 = read_lane v1 v10 output 0 w v11
         }",
    ));
    assert_eq!(b.outputs[0], [0b1110_1101, 0, 0b1110_1100, 0b1110_1000, 0, 0b1110_0000, 0b1100_0000, 0b1000_0000]);
    assert_eq!(b.outputs[1], [0, 0, 2, 3, 0, 5, 6, 7]);
    assert_eq!(b.outputs[2], [0b1110_1100, 0, 0b1110_1100, 0b1110_1100, 0, 0b1110_1100, 0b1110_1100, 0b1110_1100]);
    assert_eq!(b.outputs[3], [0; 8]);
}

/// 64 bits at once: at multiples of 8, wholly inside, and nowhere else.
#[test]
fn long_atomics_take_both_words() {
    let mut b = Bench::new();
    let mut memory = [u64::MAX, 5, 7, 9];
    let base = memory.as_mut_ptr().expose_provenance() as u64;
    b.views[0] = SoftView { base, width: 28, dimension: 1, write: 1, ..NONE };
    b.views[1] = SoftView { base: base + 4, ..b.views[0] };
    b.inputs[0] = [0, 0, 12, 24, 16, 16, 1000, 0];
    b.run(text(
        "shader vertex in 0 x flat out 0 xyz flat 0 {
           v0 i32 = input 0 x v1 i32 = const 0 v2 i64 = const 3 v3 i32 = const 1 v9 i64 = const 32
           v4 i64 = atomic add t0[v1] v0 v2 v5 i32 = convert narrow v4 v10 i64 = shr_u v4 v9 v6 i32 = convert narrow v10
           v7 i64 = atomic add t0[v3] v0 v2 v8 i32 = convert narrow v7
           output 0 x v5 output 0 y v6 output 0 z v8
         }",
    ));
    assert_eq!(b.outputs[0], [!0, 2, 5, 0, 7, 10, 0, 5]);
    assert_eq!(b.outputs[1], [!0, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(b.outputs[2], [0; 8]);
    assert_eq!(memory, [8, 8, 13, 9]);
}

#[test]
fn a_vertex_the_primitive_lacks_reads_as_nothing() {
    let mut b = Bench::new();
    b.vertices = (0..3 * 2 * 4).map(|k| [k * 10; 8]).collect();
    b.points = (0..2 * 4).map(|k| [k * 100; 8]).collect();
    b.system[SysValue::InvocationId as usize] = [0, 1, 2, 3, 4, !0, 1, 2];
    b.run(text(
        "shader hull patch 3 2 point 0 xyzw flat in 0 xyzw flat in 1 xyzw flat out 0 xy flat 0 {
           v0 i32 = system invocation_id v1 i32 = input_of v0 1 y v2 i32 = point_of v0 0 z output 0 x v1 output 0 y v2
         }",
    ));
    assert_eq!(b.outputs[0], [50, 130, 210, 0, 0, 0, 130, 210]);
    assert_eq!(b.outputs[1], [200, 600, 0, 0, 0, 0, 600, 0]);
}

/// A stop ends the shader where a loop turns, for every lane.
#[test]
fn a_stopped_shader_ends() {
    let mut b = Bench::new();
    b.stop = AtomicU32::new(1);
    b.outputs[0] = [7; 8];
    b.run(text(opos_shader::random::ENDLESS));
    assert_eq!((b.outputs[0], b.outputs[1]), ([7; 8], [1; 8]));
}
