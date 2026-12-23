//! Self-tests of the raw input queue and the PS/2 devices (Phase 5).
//!
//! * `raw_input_ring_and_ps2_decoding`: the ring (wrapping, lost events,
//!   independent readers), the decoding of mouse packets and key
//!   prefixes, on bytes made up here, and the raw input thread's layout
//!   tables and key state.
//! * `injected_input_arrives_in_order`: the test harness injects keys,
//!   moves, clicks and wheel turns into QEMU's PS/2 keyboard and mouse
//!   through QMP `input-send-event`. The test asks for each step with an
//!   `OPOS-INJECT <spec>` line on the serial port (the harness turns the
//!   spec into the QMP command) and checks the events that arrive: their
//!   order, values, sequence numbers and time stamps. With `opos.inject`
//!   missing from the command line (no harness), it has nothing to test.

use super::TestResult;
use crate::arch::cpu;
use crate::drivers::ps2;
use crate::gui::display;
use crate::gui::input::{self, EMPTY, Reader, Ring};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use opos_winabi::gui::{self as abi, InputEvent};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

fn ev(n: u32) -> InputEvent {
    InputEvent { time: u64::from(n) * 10, kind: abi::INPUT_KEYBOARD, code: n as u16, ..EMPTY }
}

pub fn raw_input_ring_and_ps2_decoding() -> TestResult {
    // The ring: 20 events into 8 places; a reader from the start loses 12.
    let mut ring: Ring<8> = Ring::new();
    let (mut a, mut b) = (0u64, 0u64);
    for n in 0..20 {
        ring.push(ev(n));
    }
    let mut out = [EMPTY; 16];
    let (n, lost) = ring.read(&mut a, &mut out);
    check!(n == 8 && lost == 12, "read {n} with {lost} lost from a full ring");
    for (i, e) in out[..8].iter().enumerate() {
        check!(e.sequence == 12 + i as u32 && e.code == 12 + i as u16, "event {i}: sequence {} code {}", e.sequence, e.code);
    }
    check!(ring.read(&mut a, &mut out) == (0, 0), "a second read found more");
    // A reader at the head sees only what comes next; reads into a short
    // buffer leave the rest for later; readers do not take from each other.
    b = b.max(ring.head());
    for n in 20..23 {
        ring.push(ev(n));
    }
    let (n, lost) = ring.read(&mut b, &mut out[..2]);
    check!(n == 2 && lost == 0 && out[0].sequence == 20 && out[1].sequence == 21, "short read: {n}, {lost} lost");
    let (n, _) = ring.read(&mut b, &mut out);
    check!(n == 1 && out[0].sequence == 22, "the rest of a short read: {n}");
    let (n, lost) = ring.read(&mut a, &mut out);
    check!(n == 3 && lost == 0 && out[0].sequence == 20, "the other reader read {n} ({lost} lost)");

    // Mouse packets (four bytes, wheel mouse).
    let mut m = ps2::Packet::new(ps2::Kind::Wheel);
    let t = cpu::rdtsc();
    // Every packet the bytes complete (at most one is expected).
    let feed = |m: &mut ps2::Packet, bytes: &[u8], at: u64| -> Vec<(i32, i32, u16, i16, u32)> {
        bytes.iter().filter_map(|&b| m.add(b, at)).collect()
    };
    use abi::{MOUSE_LEFT_DOWN as LD, MOUSE_LEFT_UP as LU, MOUSE_RIGHT_DOWN as RD, MOUSE_WHEEL as W};
    // (bytes, expected (dx, dy, transitions, wheel, buttons))
    let cases: &[(&[u8], Option<(i32, i32, u16, i16, u32)>)] = &[
        (&[0x08, 5, 3, 0], Some((5, -3, 0, 0, 0))),                // right and up
        (&[0x38, 0xFF, 0xFE, 0], Some((-1, 2, 0, 0, 0))),          // left and down (sign bits)
        (&[0x09, 0, 0, 0], Some((0, 0, LD, 0, 1))),                // left button down
        (&[0x0B, 1, 0, 0], Some((1, 0, RD, 0, 3))),                // right too
        (&[0x08, 0, 0, 0], Some((0, 0, LU | abi::MOUSE_RIGHT_UP, 0, 0))),
        (&[0x08, 0, 0, 0xFF], Some((0, 0, W, 120, 0))),            // wheel away from the user
        (&[0x08, 0, 0, 0x02], Some((0, 0, W, -240, 0))),           // two notches towards
        (&[0x48, 0x10, 0, 0], Some((255, 0, 0, 0, 0))),            // x overflow, positive
        (&[0xA8, 0, 0x10, 0], Some((0, 256, 0, 0, 0))),            // y overflow, negative (down)
        (&[0x08, 0, 0, 0], None),                                   // nothing happened
        (&[0x01, 0x08, 2, 0, 0], Some((2, 0, 0, 0, 0))),           // out of step: wait for bit 3
    ];
    for (i, (bytes, want)) in cases.iter().enumerate() {
        let got = feed(&mut m, bytes, t);
        check!(got.as_slice() == want.as_slice(), "mouse packet {i} {bytes:02x?}: {got:?} instead of {want:?}");
    }
    // A packet whose bytes are too far apart starts again.
    check!(m.add(0x08, t).is_none() && m.add(9, t).is_none());
    let later = t + time::us_to_ticks(60_000);
    check!(feed(&mut m, &[0x08, 4, 0, 0], later) == [(4, 0, 0, 0, 0)], "a stale half packet was not dropped");
    // A packet that lost its first byte (0x08 of 08 09 0A 00): its motion
    // bytes are not taken for a packet with the left button down, and the
    // stream is in step again two packets later. (Phase 5 review.)
    let mut m = ps2::Packet::new(ps2::Kind::Wheel);
    let got = feed(&mut m, &[0x08, 1, 0, 0, 0x09, 0x0A, 0x00, 0x08, 2, 0, 0, 0x08, 3, 0, 0, 0x08, 4, 0, 0], t);
    check!(got == [(1, 0, 0, 0, 0), (2, 0, 0, 0, 0), (3, 0, 0, 0, 0), (4, 0, 0, 0, 0)], "a packet out of step: {got:?}");
    // Out of step with a whole packet's worth of junk first.
    let got = feed(&mut m, &[0x0F, 0x0F, 0x0F, 0x0F, 0x0F, 0x08, 5, 0, 0, 0x09, 0, 0, 0, 0x08, 0, 0, 0], t);
    check!(got == [(5, 0, 0, 0, 0), (0, 0, LD, 0, 1), (0, 0, LU, 0, 0)], "junk then packets: {got:?}");
    // Three-byte packets (no wheel).
    let mut m3 = ps2::Packet::new(ps2::Kind::Standard);
    check!(feed(&mut m3, &[0x0C, 0, 1], t) == [(0, -1, abi::MOUSE_MIDDLE_DOWN, 0, 4)], "three-byte packet");
    // Five buttons: the side buttons share the fourth byte with the wheel.
    use abi::{MOUSE_BUTTON_4_DOWN as B4D, MOUSE_BUTTON_4_UP as B4U, MOUSE_BUTTON_5_DOWN as B5D, MOUSE_BUTTON_5_UP as B5U};
    let mut m5 = ps2::Packet::new(ps2::Kind::FiveButtons);
    let got = feed(&mut m5, &[0x08, 0, 0, 0x10, 0x09, 2, 0, 0x3F, 0x09, 0, 0, 0x21, 0x08, 0, 0, 0x00], t);
    let want = [(0, 0, B4D, 0, 8), (2, 0, LD | B5D | W, 120, 25), (0, 0, B4U | W, -120, 17), (0, 0, LU | B5U, 0, 0)];
    check!(got == want, "five-button packets: {got:?}");
    // One that lost its first byte: in step again, with no button pressed.
    let got = feed(&mut m5, &[9, 10, 0, 0x08, 1, 0, 0, 0x08, 2, 0, 0, 0x08, 3, 0, 0], t);
    check!(!got.is_empty() && got.iter().all(|e| e.2 == 0 && e.4 == 0), "a five-button packet out of step: {got:?}");

    // Key prefixes.
    let mut k = ps2::RawKeys::new();
    let keys: Vec<(u8, u16)> = [0x1E, 0x9E, 0xE0, 0x48, 0xE0, 0xC8, 0x00, 0xE1, 0x1D, 0x45, 0xE1, 0x9D, 0xC5, 0xFF, 0x2A]
        .iter()
        .filter_map(|&b| k.add(b))
        .collect();
    let (b, e0, e1) = (abi::KEY_BREAK, abi::KEY_E0, abi::KEY_E1);
    let want = [(0x1E, 0), (0x1E, b), (0x48, e0), (0x48, e0 | b), (0x1D, e1), (0x45, 0), (0x1D, e1 | b), (0x45, b), (0x2A, 0)];
    check!(keys == want, "keys {keys:02x?}");

    // The raw input thread's tables: scan codes and virtual keys, key
    // state, key messages' lParams.
    if let Some(what) = crate::gui::router::selftest() {
        return Err(format!("raw input thread: {what}"));
    }
    Ok(())
}

/// What a step of the injection test must produce.
#[derive(Clone, Copy, Debug)]
enum Want {
    Key(u8, u16),
    /// dx, dy, transitions, wheel, buttons held.
    Mouse(i32, i32, u16, i16, u32),
    /// Pure moves adding up to (dx, dy), each within one packet's reach.
    MoveSum(i32, i32),
}

const B: u16 = abi::KEY_BREAK;
const E0: u16 = abi::KEY_E0;
const E1: u16 = abi::KEY_E1;

fn keys_of(word: &str) -> Vec<Want> {
    // Set 1 make codes of the letters used.
    let code = |c: char| match c {
        'o' => 0x18,
        'p' => 0x19,
        's' => 0x1F,
        'x' => 0x2D,
        _ => 0,
    };
    word.chars().flat_map(|c| [Want::Key(code(c), 0), Want::Key(code(c), B)]).collect()
}

/// Asks the harness for `spec` and checks what arrives against `want`.
/// Appends the events read to `seen`; returns the wake-up latency of the
/// step's first event (microseconds).
fn step(r: &mut Reader, spec: &str, want: &[Want], seen: &mut Vec<InputEvent>) -> Result<u64, String> {
    kprintln!("OPOS-INJECT {spec}");
    let deadline = cpu::rdtsc() + time::us_to_ticks(10_000_000);
    let mut got: Vec<InputEvent> = Vec::new();
    let mut wake = None;
    let mut i = 0;
    let mut sum = (0, 0);
    let mut buf = [EMPTY; 16];
    while i < want.len() {
        let n = r.wait_read(&mut buf, Some(deadline), || false);
        let now = cpu::rdtsc();
        if n == 0 {
            return Err(format!("{spec}: no event after {:?} (wanted {:?})", got.iter().map(show).collect::<Vec<_>>(), &want[i..]));
        }
        wake.get_or_insert(time::ticks_to_us(now.saturating_sub(buf[0].time)));
        for e in &buf[..n] {
            check!(e.time <= now, "{spec}: an event from the future");
            check!(e.device == abi::DEVICE_PS2, "{spec}: device {}", e.device);
            got.push(*e);
            let Some(w) = want.get(i) else {
                return Err(format!("{spec}: an extra event {}", show(e)));
            };
            let ok = match *w {
                Want::Key(code, flags) => e.kind == abi::INPUT_KEYBOARD && e.code == u16::from(code) && e.flags == flags,
                Want::Mouse(dx, dy, code, wheel, buttons) => {
                    e.kind == abi::INPUT_MOUSE
                        && e.flags == abi::MOUSE_MOVE_RELATIVE
                        && (e.x, e.y, e.code, e.wheel, e.buttons) == (dx, dy, code, wheel, buttons)
                }
                Want::MoveSum(dx, dy) => {
                    let pure = e.kind == abi::INPUT_MOUSE && e.code == 0 && e.wheel == 0 && e.buttons == 0;
                    let reach = e.x.abs() <= 255 && e.y.abs() <= 255;
                    sum = (sum.0 + e.x, sum.1 + e.y);
                    if pure && reach && sum == (dx, dy) {
                        true
                    } else if pure && reach && (sum.0.abs() < dx.abs() || sum.1.abs() < dy.abs()) {
                        continue; // more packets to come
                    } else {
                        false
                    }
                }
            };
            check!(ok, "{spec}: event {} is {}, expected {w:?}", got.len() - 1, show(e));
            i += 1;
        }
    }
    // Nothing more comes for this step.
    let n = r.wait_read(&mut buf, Some(cpu::rdtsc() + time::us_to_ticks(20_000)), || false);
    check!(n == 0, "{spec}: an extra event {}", show(&buf[0]));
    seen.extend_from_slice(&got);
    Ok(wake.unwrap_or(0))
}

fn show(e: &InputEvent) -> String {
    if e.kind == abi::INPUT_KEYBOARD {
        format!("key {:#04x} flags {}", e.code, e.flags)
    } else {
        format!("mouse ({},{}) code {:#x} wheel {} buttons {}", e.x, e.y, e.code, e.wheel, e.buttons)
    }
}

pub fn injected_input_arrives_in_order() -> TestResult {
    if !fwcfg::has_flag("opos.inject") {
        kprintln!("  (no input injection: the harness passes opos.inject when it drives QMP)");
        return Ok(());
    }
    check!(ps2::present(), "no PS/2 controller");
    // A USB mouse becomes QEMU's first mouse when it is first polled: let
    // that happen before the harness chooses the PS/2 mouse for each step.
    check!(crate::drivers::usb::wait_idle(20_000), "USB devices were still being enumerated after 20 s");
    check!(ps2::mouse_id() == Some(4), "the PS/2 mouse is {:?}, not one with a wheel and five buttons (ID 4)", ps2::mouse_id());
    let (keys0, pointer0) = input::counts();
    let mut r = Reader::new();
    let mut seen = Vec::new();
    let mut wakes = Vec::new();
    use abi::{
        MOUSE_BUTTON_4_DOWN as B4D, MOUSE_BUTTON_4_UP as B4U, MOUSE_BUTTON_5_DOWN as B5D, MOUSE_BUTTON_5_UP as B5U, MOUSE_LEFT_DOWN as LD,
        MOUSE_LEFT_UP as LU, MOUSE_MIDDLE_DOWN as MD, MOUSE_MIDDLE_UP as MU, MOUSE_RIGHT_DOWN as RD, MOUSE_RIGHT_UP as RU, MOUSE_WHEEL as W,
    };
    let steps: &[(&str, &[Want])] = &[
        ("key:a:down", &[Want::Key(0x1E, 0)]),
        ("key:a:up", &[Want::Key(0x1E, B)]),
        ("rel:40:-25", &[Want::Mouse(40, -25, 0, 0, 0)]),
        ("btn:left:down", &[Want::Mouse(0, 0, LD, 0, 1)]),
        ("rel:-7:12", &[Want::Mouse(-7, 12, 0, 0, 1)]),
        ("btn:left:up", &[Want::Mouse(0, 0, LU, 0, 0)]),
        ("rel:10:-5 btn:right:down", &[Want::Mouse(10, -5, RD, 0, 2)]),
        ("btn:middle:down", &[Want::Mouse(0, 0, MD, 0, 6)]),
        ("btn:right:up btn:middle:up", &[Want::Mouse(0, 0, RU | MU, 0, 0)]),
        ("btn:side:down", &[Want::Mouse(0, 0, B4D, 0, 8)]),
        ("rel:3:4 btn:extra:down", &[Want::Mouse(3, 4, B5D, 0, 24)]),
        ("btn:side:up", &[Want::Mouse(0, 0, B4U, 0, 16)]),
        ("btn:extra:up", &[Want::Mouse(0, 0, B5U, 0, 0)]),
        ("wheel:up", &[Want::Mouse(0, 0, W, 120, 0)]),
        ("wheel:down:3", &[Want::Mouse(0, 0, W, -360, 0)]),
        ("key:ctrl_r", &[Want::Key(0x1D, E0), Want::Key(0x1D, E0 | B)]),
        ("key:right", &[Want::Key(0x4D, E0), Want::Key(0x4D, E0 | B)]),
        ("key:pause", &[Want::Key(0x1D, E1), Want::Key(0x45, 0), Want::Key(0x1D, E1 | B), Want::Key(0x45, B)]),
        ("rel:300:0", &[Want::MoveSum(300, 0)]),
        ("rel:0:-200", &[Want::MoveSum(0, -200)]),
    ];
    for (spec, want) in steps {
        wakes.push(step(&mut r, spec, want, &mut seen)?);
    }
    // A burst: a word typed in one command arrives whole and in order, and
    // the shell's input stream gets its characters.
    while crate::input::try_read_byte().is_some() {}
    wakes.push(step(&mut r, "type:opos", &keys_of("opos"), &mut seen)?);
    let mut typed = Vec::new();
    while let Some(c) = crate::input::try_read_byte() {
        typed.push(c);
    }
    check!(typed == b"opos", "the shell's input stream got {:?}", String::from_utf8_lossy(&typed));
    // While a compositor owns the display, keys reach only the raw input
    // queue.
    if let Some(d) = display::get() {
        let owner = d.acquire().map_err(|e| format!("acquiring the display: {e:#x}"))?;
        let r2 = step(&mut r, "type:x", &keys_of("x"), &mut seen);
        let leaked = crate::input::try_read_byte();
        drop(owner);
        wakes.push(r2?);
        check!(leaked.is_none(), "the shell's input stream got {leaked:?} while the display was owned");
    }

    // Sequence numbers without gaps, time stamps in order, nothing lost.
    for w in seen.windows(2) {
        check!(w[1].sequence == w[0].sequence.wrapping_add(1), "sequence {} after {}", w[1].sequence, w[0].sequence);
        check!(w[1].time >= w[0].time, "time stamps out of order at sequence {}", w[1].sequence);
    }
    check!(r.lost == 0, "{} events lost", r.lost);
    let (keys1, pointer1) = input::counts();
    let keys = seen.iter().filter(|e| e.kind == abi::INPUT_KEYBOARD).count() as u64;
    check!(keys1 - keys0 == keys && pointer1 - pointer0 == seen.len() as u64 - keys, "the queue counted other events");
    let avg = wakes.iter().sum::<u64>() / wakes.len() as u64;
    kprintln!(
        "OPOS-METRIC raw_input steps={} events={} keys={keys} pointer={} wake_us_avg={avg} wake_us_max={}",
        wakes.len(),
        seen.len(),
        seen.len() as u64 - keys,
        wakes.iter().max().copied().unwrap_or(0)
    );
    Ok(())
}
