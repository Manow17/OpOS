//! What the manual forbids is refused: each rule by the least that breaks it.

use opos_xe_model::decode::{self, order::Order, COMPUTE, RENDER};

/// The rule that a packet breaks.
fn alone(words: &[u32]) -> &'static str {
    decode::command(RENDER, 0, words).map_or_else(|b| b.rule, |_| "")
}

/// The rule that packets break one after another, each fine by itself.
fn after(engine: u8, packets: &[&[u32]]) -> &'static str {
    let mut order = Order::new(engine);
    let next = |words: &&[u32]| order.next(&decode::command(engine, 0, words).unwrap_or_else(|b| panic!("{b:x?}"))).err();
    packets.iter().find_map(next).map_or("", |b| b.rule)
}

const fn pipe_control(what: u32) -> [u32; 6] {
    [0x7A00_0004, what, 0, 0, 0, 0]
}
const DEPTH: u32 = 1;
const SCOREBOARD: u32 = 1 << 1;
const STATE: u32 = 1 << 2;
const POINTERS: u32 = 1 << 9;
const TEXTURE: u32 = 1 << 10;
const TARGET: u32 = 1 << 12;
const DEPTH_STALL: u32 = 1 << 13;
const DEPTH_COUNT: u32 = 2 << 14;
const MEDIA: u32 = 1 << 16;
const ADDRESSES: u32 = 1 << 18;
const STALL: u32 = 1 << 20;
const REGISTER: u32 = 1 << 23;
const TILE: u32 = 1 << 28;

#[test]
fn a_pipe_control_that_breaks_a_rule() {
    for (what, rule) in [
        (0, "without an argument"),
        (ADDRESSES, "address caches"),
        (1 << 14 | ADDRESSES, "address caches"),
        (MEDIA, "media state"),
        (POINTERS, "pointers are taken back"),
        (STALL | DEPTH, "depth is flushed with its stall"),
        (DEPTH_COUNT, "needs the depth stall"),
        (DEPTH_COUNT | DEPTH_STALL | DEPTH, "goes without"),
        (DEPTH_COUNT | DEPTH_STALL | SCOREBOARD, "goes without"),
    ] {
        assert!(alone(&pipe_control(what)).contains(rule), "{what:#x}: {:?}", alone(&pipe_control(what)));
    }
    for what in [STALL | ADDRESSES | MEDIA | POINTERS, STALL | DEPTH | DEPTH_STALL, DEPTH_COUNT | DEPTH_STALL] {
        assert_eq!(alone(&pipe_control(what)), "");
    }
    assert_eq!(alone(&[0x7A00_0004, REGISTER, 0x7F_FFFC, 0, 0, 0]), "");
    assert!(alone(&[0x7A00_0004, REGISTER, 0x80_0000, 0, 0, 0]).contains("23 bits"));
}

/// On the render engine the short form goes to a wrong address (14:4).
#[test]
fn an_atomic_operation_is_long() {
    let of = |head: u32, more: &[u32]| [&[head, 0x1_0000, 0], more].concat();
    let (inline, registers) = (0x1784_0709, 0x1780_0709);
    assert_eq!([alone(&of(inline, &[3; 8])), alone(&of(registers, &[0; 8]))], [""; 2]);
    assert!(alone(&of(registers & !0xFF | 1, &[])).contains("eleven words"));
    assert!(alone(&of(registers, &[0, 0, 0, 0, 0, 0, 0, 1])).contains("Inline Data"));
}

#[test]
fn a_share_of_the_urb() {
    let share = |kind: u32, from: u32, units: u32, entries: u32| alone(&[0x7800_0000 | kind << 16, from << 25 | (units - 1) << 16 | entries]);
    assert_eq!([share(0x30, 4, 2, 64), share(0x30, 4, 2, 3576), share(0x31, 4, 1, 0), share(0x30, 4, 10, 65)], [""; 4]);
    assert!(share(0x30, 4, 2, 0).contains("always has entries"));
    assert!(share(0x30, 4, 2, 56).contains("fewer"));
    assert!(share(0x30, 4, 2, 3584).contains("more"));
    assert!(share(0x30, 4, 9, 100).contains("eights"));
    // Hull and geometry shaders have fewer than domain shaders.
    assert!(share(0x31, 4, 1, 1552).contains("more"));
    assert_eq!(share(0x32, 4, 1, 1552), "");
    assert!(share(0x33, 4, 1, 1552).contains("more"));
}

const ELEMENTS: [u32; 3] = [0x7809_0001, 1 << 25, 0x2222_0000];
const DRAW: [u32; 7] = [0x7B00_0005, 4, 3, 0, 1, 0, 0];
const TO_COMPUTE: [u32; 1] = [0x6904_0302];
const TO_DRAW: [u32; 1] = [0x6904_0300];

#[test]
fn shares_of_the_urb_side_by_side() {
    let share = |kind: u32, from: u32, entries: u32| [0x7800_0000 | kind << 16, from << 25 | 1 << 16 | entries];
    let draw = |all: &[&[u32]]| after(RENDER, &[&[&ELEMENTS as &[u32]], all, &[&DRAW]].concat());
    // 64 entries of 128 bytes are one step.
    assert_eq!(draw(&[&share(0x30, 4, 64), &share(0x31, 5, 64)]), "");
    assert!(draw(&[&share(0x30, 4, 72), &share(0x31, 5, 64)]).contains("for itself"));
    // Constants in the first 32 KB, which are settled before the draw.
    let constants: [&[u32]; 2] = [&[0x7912_0000, 16], &pipe_control(STALL)];
    assert_eq!(draw(&[&share(0x30, 0, 64)]), "");
    assert!(draw(&[&constants[..], &[&share(0x30, 3, 64)]].concat()).contains("the constants'"));
    assert_eq!(draw(&[&constants[..], &[&share(0x30, 4, 64)]].concat()), "");
}

#[test]
fn caches_one_after_another() {
    let draw: [&[u32]; 2] = [&ELEMENTS, &DRAW];
    let then = |what: &[u32], last: &[u32]| {
        let what: Vec<_> = what.iter().map(|&w| pipe_control(w)).collect();
        after(RENDER, &[&draw[..], &what.iter().map(|w| &w[..]).collect::<Vec<_>>(), &[last]].concat())
    };
    // The depth stall holds colours back.
    let leave = |first: u32, second: u32| {
        let data = [0x7A00_0204, STALL | second, 0, 0, 0, 0];
        after(RENDER, &[&ELEMENTS, &DRAW, &pipe_control(STALL | first), &data, &TO_COMPUTE])
    };
    assert_eq!(leave(TARGET, DEPTH | DEPTH_STALL), "");
    assert!(leave(0, TARGET | DEPTH | DEPTH_STALL).contains("before the 3D pipeline is left"));
    // The cache behind both.
    assert!(then(&[], &pipe_control(STALL | TILE | DEPTH | DEPTH_STALL | TARGET)).contains("colours"));
    assert!(then(&[], &pipe_control(STALL | TILE | TARGET)).contains("depth"));
    assert_eq!(then(&[STALL | TARGET], &pipe_control(STALL | TILE | DEPTH | DEPTH_STALL)), "");
    // The state's cache is dropped once all is still.
    assert!(then(&[], &pipe_control(STALL | STATE)).contains("state's cache"));
    assert_eq!(then(&[STALL], &pipe_control(STALL | STATE)), "");
    // The textures' may go at any time, but not from under a group.
    assert_eq!(then(&[], &pipe_control(TEXTURE)), "");
    assert!(after(RENDER, &[&TO_COMPUTE, &pipe_control(TEXTURE)]).contains("with a stall"));
    assert_eq!(after(RENDER, &[&TO_COMPUTE, &pipe_control(TEXTURE | STALL)]), "");
}

#[test]
fn state_of_the_other_pipeline() {
    let vfe = [0x7000_0007, 0, 0, 63 << 16 | 1 << 8, 0, 0, 0, 0, 0];
    assert!(after(RENDER, &[&vfe]).contains("does not know this state"));
    assert_eq!(after(RENDER, &[&TO_COMPUTE, &vfe]), "");
    assert_eq!(after(COMPUTE, &[&vfe]), "");
    assert!(after(RENDER, &[&TO_COMPUTE, &ELEMENTS]).contains("only the 3D pipeline"));
    assert_eq!(after(RENDER, &[&TO_COMPUTE, &TO_DRAW, &ELEMENTS]), "");
}

#[test]
fn pointers_after_new_bases() {
    let mut bases = [0; 22];
    bases[0] = 0x6101_0014;
    let pointers = [0x0E, 0x24, 0x23, 0x21].map(|kind| [0x7800_0000 | kind << 16, 0]);
    let draw = |some: usize| {
        let pointers: Vec<&[u32]> = pointers[..some].iter().map(|p| &p[..]).collect();
        after(RENDER, &[&[&ELEMENTS as &[u32], &bases], &pointers[..], &[&DRAW]].concat())
    };
    assert!((0..4).all(|some| draw(some).contains("sent again")));
    assert_eq!(draw(4), "");
}
