//! Changing stacks at a barrier, seen by a program of Rust's own.

use super::*;
use opos_shader::run::interpret;
use opos_shader::{AtomicOp, Builder, Cmp, Place, Stage};
use core::arch::asm;
use core::sync::atomic::AtomicU32;
use std::vec;

/// Alone or in parts, as the crew of a test.
struct Threads(usize);

impl Crew for Threads {
    fn threads(&self) -> usize {
        self.0
    }

    fn run(&self, jobs: usize, work: &(dyn Fn(usize) + Sync)) {
        std::thread::scope(|s| {
            for thread in 0..self.0 {
                s.spawn(move || (thread..jobs).step_by(self.0).for_each(work));
            }
        });
    }
}

/// The thread block's words about the stack: its end, its start in use.
fn bounds() -> [usize; 2] {
    let (end, start);
    // SAFETY: reads two words every thread of Windows has.
    unsafe { asm!("mov {}, gs:[0x08]", "mov {}, gs:[0x10]", out(reg) end, out(reg) start, options(nostack, readonly)) };
    [end, start]
}

fn control() -> u32 {
    let mut word = 0_u32;
    // SAFETY: stores MXCSR into the word.
    unsafe { asm!("stmxcsr [{}]", in(reg) &mut word, options(nostack)) };
    word
}

fn set_control(word: u32) {
    // SAFETY: only the rounding and the flags below differ from what Rust
    // expects, and every caller puts them back.
    unsafe { asm!("ldmxcsr [{}]", in(reg) &word, options(nostack, readonly)) };
}

/// Waits with a number of its own in every register that calls keep and
/// `asm!` lets one name, and gives back what is in them after.
///
/// # Safety
/// `call` is one a program was given.
unsafe fn wait_with_registers(call: &Call, number: u64) -> ([u64; 6], [f64; 10]) {
    let mut whole: [u64; 6] = core::array::from_fn(|i| number + i as u64);
    let mut vectors: [f64; 10] = core::array::from_fn(|i| (number + i as u64) as f64);
    // SAFETY: the caller's promise; 32 bytes for the called function.
    unsafe {
        asm!(
            "sub rsp, 32",
            "call {barrier}",
            "add rsp, 32",
            barrier = in(reg) (*call.help).barrier,
            in("rcx") call,
            inout("rsi") whole[0], inout("rdi") whole[1], inout("r12") whole[2],
            inout("r13") whole[3], inout("r14") whole[4], inout("r15") whole[5],
            inout("xmm6") vectors[0], inout("xmm7") vectors[1], inout("xmm8") vectors[2], inout("xmm9") vectors[3],
            inout("xmm10") vectors[4], inout("xmm11") vectors[5], inout("xmm12") vectors[6], inout("xmm13") vectors[7],
            inout("xmm14") vectors[8], inout("xmm15") vectors[9],
            clobber_abi("win64"),
        );
    }
    (whole, vectors)
}

/// Fills its stack, waits, and looks whether anybody touched it.
struct Marks {
    rounds: u32,
}

impl Program for Marks {
    unsafe fn run(&self, call: &mut Call) {
        // Longer than the pages Windows' stacks are grown by, so that the
        // compiler probes them against the thread block's words.
        let mut large = [0_u8; 40 << 10];
        // SAFETY: `group` made the system values.
        let me = unsafe { (*call.system.add(SysValue::LocalX as usize))[0] };
        large.fill(me as u8);
        let here = &raw const large as usize;
        let [end, start] = bounds();
        assert!((start..end).contains(&here), "a stack the thread block does not know");
        // Rounds down in some bundles, up in others.
        let mine = MXCSR_PLAIN | (1 + me / 8 % 2) << 13;
        set_control(mine);
        for round in 0..self.rounds {
            // SAFETY: the help and the shared memory `group` gave.
            unsafe {
                let turn = call.shared.cast::<u32>();
                // Bundles take their turns in order: none is left out.
                assert_eq!(turn.read(), round * COUNT + me / 8);
                turn.write(turn.read() + 1);
                let number = u64::from(me) << 8;
                let (whole, vectors) = wait_with_registers(call, number);
                assert_eq!(whole, core::array::from_fn(|i| number + i as u64));
                assert_eq!(vectors, core::array::from_fn(|i| (number + i as u64) as f64));
            }
            assert_eq!(control() & !0x3F, mine);
            assert!(std::hint::black_box(&large).iter().all(|&b| b == me as u8));
        }
        set_control(MXCSR_PLAIN);
    }
}

const MXCSR_PLAIN: u32 = 0x1F80;
const COUNT: u32 = 128;

/// Makes the system give the thread's stack more pages.
#[inline(never)]
fn grow() {
    std::hint::black_box([1u8; 64 << 10]);
}

#[test]
fn stacks_are_kept_apart() {
    let mut b = opos_shader::Builder::new(opos_shader::Stage::Compute);
    b.group([COUNT * 8, 1, 1], 16);
    b.op(0, Op::Barrier { group: true, memory: true });
    let shader = Arc::new(b.finish().unwrap());
    let compute = Compute::over(&shader, Arc::new(Marks { rounds: 5 }));
    let root = Root { words: [0; opos_gputypes::ROOT_WORDS], views: core::ptr::null(), samplers: core::ptr::null() };
    let before = (bounds(), control() & !0x3F);
    grow();
    for threads in [1, 4] {
        // SAFETY: the program reads nothing of the root.
        unsafe { compute.dispatch([3, 2, 2], &root, &Threads(threads), &Watch::new()).unwrap() };
    }
    // The same stack; the system moves its low end down as it grows.
    let ([end, start], control) = (bounds(), control() & !0x3F);
    assert_eq!((end, control), (before.0[0], before.1), "the thread's own stack is not what it was");
    assert!(start < before.0[1], "the stack's low end from before it grew");
    // Benches are used again: never more than there were threads.
    assert!((1..=4).contains(&compute.benches.lock().len()));
}

#[test]
fn stacks_have_a_guard() {
    let stacks = Stacks::new(3, 8192).unwrap();
    let all = [0, 1, 2].map(|i| stacks.get(i));
    assert!(all.windows(2).all(|w| w[0].end + 4096 == w[1].start), "{all:x?}");
    let marks = vec![1_u8, 2, 3];
    for (range, mark) in all.iter().zip(&marks) {
        // SAFETY: the whole stack is ours to write.
        unsafe { core::slice::from_raw_parts_mut(range.start as *mut u8, range.len()).fill(*mark) };
    }
}

/// Three bundles: one never ends, the others wait at a barrier, in every turn
/// or once. Group 0 adds 1 to the word the root names when it begins.
fn stuck(endless: i32, again: bool) -> Compute {
    let mut b = Builder::new(Stage::Compute);
    b.group([24, 1, 1], 16);
    let (zero, one, never) = (b.i32(0), b.i32(1), b.i32(-1));
    let local = b.one(Op::System(SysValue::LocalX));
    let three = b.i32(3);
    let bundle = b.bin(opos_shader::Bin::ShrU, local, three);
    let mine = b.i32(endless);
    let mine = b.cmp(Cmp::Eq, bundle, mine);
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let wait = Op::Barrier { group: true, memory: true };
    let forever = |b: &mut Builder, wait: Option<&Op>| {
        b.repeat(&mut |b| {
            wait.iter().for_each(|&op| _ = b.op(0, op.clone()));
            let over = b.cmp(Cmp::Eq, local, never);
            b.when(over, &mut |b| _ = b.op(0, Op::Break), None);
        });
    };
    b.when(mine, &mut |b| forever(b, None), Some(&mut |b| if again { forever(b, Some(&wait)) } else { _ = b.op(0, wait.clone()) }));
    let shader = Arc::new(b.finish().unwrap());
    Compute::over(&shader, interpret(&shader))
}

/// Whichever bundle never ends, and whoever waits: all threads of a crew come
/// back, and work for others.
#[test]
fn groups_stop_at_their_barriers() {
    let mut b = Builder::new(Stage::Compute);
    b.group([24, 1, 1], 16);
    let (zero, one) = (b.i32(0), b.i32(1));
    b.op(0, Op::Barrier { group: true, memory: true });
    b.op(1, Op::Atomic { op: AtomicOp::Add, on: Place::Root(0), at: zero, value: one, compare: None });
    let shader = Arc::new(b.finish().unwrap());
    let honest = Compute::over(&shader, interpret(&shader));
    for threads in [1, 8] {
        let crew = opos_crew::start(threads);
        for (endless, again) in [(0, false), (1, false), (2, false), (0, true), (1, true), (2, true)] {
            let compute = stuck(endless, again);
            let (watch, word) = (Watch::new(), AtomicU32::new(0));
            let run = |compute: &Compute, word: &AtomicU32, watch: &Watch| {
                let mut words = [0; opos_gputypes::ROOT_WORDS];
                let address = word.as_ptr() as u64;
                (words[0], words[1]) = (address as u32, (address >> 32) as u32);
                let root = Root { words, views: core::ptr::null(), samplers: core::ptr::null() };
                // SAFETY: the shaders reach the word alone, by atomics.
                unsafe { compute.dispatch([1000, 1, 1], &root, &*crew, watch).unwrap() };
            };
            std::thread::scope(|s| {
                s.spawn(|| run(&compute, &word, &watch));
                while word.load(Ordering::Relaxed) == 0 {
                    std::thread::yield_now();
                }
                watch.stop();
            });
            // Only the groups that were under way, one a thread.
            assert!(word.load(Ordering::Relaxed) <= threads as u32 * 24, "{endless} {again}: groups began after the stop");
            let sum = AtomicU32::new(0);
            run(&honest, &sum, &Watch::new());
            assert_eq!(sum.into_inner(), 24_000, "{endless} {again}: the crew has not come back");
        }
    }
}
