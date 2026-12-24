//! Self-tests of USB (Phase 5, piece 9).
//!
//! * `usb_hid_reports_decode`: the HID decoding on reports made up here:
//!   report descriptors (a tablet's absolute axes, a mouse with report
//!   IDs, packed 12-bit axes and five buttons behind a keyboard
//!   collection, malformed descriptors), pointer reports, and boot
//!   keyboard reports becoming set 1 scan codes in the raw input queue
//!   (modifiers, E0 keys, Pause, Print Screen, roll-over) and characters
//!   for the shell; the horizontal wheel and buttons 4 and 5; and media
//!   keys, of the consumer page (arrays and bits, alone and beside a
//!   mouse) and of the boot keyboard, with hostile descriptors of them.
//! * `usb_devices_enumerated`: QEMU's xHCI controller with a keyboard and
//!   a mouse on root ports and a hub with a tablet behind it, and two
//!   SuperSpeed devices (the harness passes `opos.usb`; the mass storage
//!   one has tests of its own): every device found where it is, at its
//!   speed, with its descriptors and class driver; 600 commands and 300
//!   control transfers through rings that wrap; a request the device
//!   stalls, and the endpoint working again after it.
//! * `usb_controller_that_does_not_answer`: registers that lie outside of
//!   the controller's BAR are refused, not read.
//! * `usb_injected_input_arrives_in_order`: the harness injects keys,
//!   moves, buttons, wheel turns and absolute positions into the USB
//!   keyboard, mouse and tablet (`OPOS-INJECT dev:<device> ...`); every
//!   event must arrive in order with the right values, from the USB
//!   devices. The mouse is also put in the boot protocol for a few steps,
//!   and its pipe is reset once as after a failed transfer.
//! * `usb_devices_come_and_go`: the harness unplugs and plugs back the
//!   keyboard (a root port) and the tablet (behind the hub); each is
//!   detached and enumerated again, and works afterwards. A handle to the
//!   keyboard kept from before cannot command its slot (the new
//!   keyboard's): resetting its pipe through it fails as gone.

use super::TestResult;
use crate::arch::cpu;
use crate::drivers::usb::{self, Info, Role, Setup, Speed, UsbError, hid, xhci};
use crate::gui::input::{self, EMPTY, Reader};
use crate::{fwcfg, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::Ordering;
use opos_winabi::gui::{self as abi, InputEvent};
use opos_winabi::kbd;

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

const B: u16 = abi::KEY_BREAK;
const E0: u16 = abi::KEY_E0;
const E1: u16 = abi::KEY_E1;

fn show(e: &InputEvent) -> String {
    if e.kind == abi::INPUT_KEYBOARD {
        format!("key {:#04x} flags {} (device {})", e.code, e.flags, e.device)
    } else {
        format!(
            "mouse{} ({},{}) code {:#x} wheel {} buttons {} (device {})",
            if e.flags & abi::MOUSE_MOVE_ABSOLUTE != 0 { " at" } else { "" },
            e.x,
            e.y,
            e.code,
            e.wheel,
            e.buttons,
            e.device
        )
    }
}

// ----------------------------------------------------------- decoding ----

/// A tablet's descriptor (buttons, 16-bit absolute X and Y, a wheel), as
/// the HID specification's examples lay one out.
const TABLET: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, // Generic Desktop, Mouse, Application
    0x09, 0x01, 0xA1, 0x00, // Pointer, Physical
    0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, // 3 buttons
    0x95, 0x01, 0x75, 0x05, 0x81, 0x01, // 5 bits of padding
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF, 0x7F, 0x35, 0x00, 0x46, 0xFF, 0x7F, //
    0x75, 0x10, 0x95, 0x02, 0x81, 0x02, // X, Y: 0-32767, absolute
    0x05, 0x01, 0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x35, 0x00, 0x45, 0x00, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, // wheel
    0xC0, 0xC0,
];

/// A keyboard (report 1) and then a mouse (report 2): five buttons, 12-bit
/// relative X and Y packed across bytes, a wheel.
const COMBO: &[u8] = &[
    0x05, 0x01, 0x09, 0x06, 0xA1, 0x01, 0x85, 0x01, // Keyboard, report 1
    0x05, 0x07, 0x19, 0xE0, 0x29, 0xE7, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x08, 0x81, 0x02, //
    0xC0, //
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x02, // Mouse, report 2
    0x09, 0x01, 0xA1, 0x00, //
    0x05, 0x09, 0x19, 0x01, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x95, 0x05, 0x75, 0x01, 0x81, 0x02, //
    0x95, 0x01, 0x75, 0x03, 0x81, 0x03, //
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x16, 0x01, 0xF8, 0x26, 0xFF, 0x07, 0x75, 0x0C, 0x95, 0x02, 0x81, 0x06, //
    0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, //
    0xC0, 0xC0,
];

/// Buttons 1 to `n` in the first bits of a report.
fn buttons(n: u32) -> [Option<u32>; 5] {
    core::array::from_fn(|i| Some(i as u32).filter(|&b| b < n))
}

/// A game mouse. Report 1: 16 buttons, 16-bit relative X and Y, a wheel
/// (beside its resolution multiplier, a feature) and AC Pan, the horizontal
/// wheel. Report 2: a consumer control's array of two 16-bit usages.
const GAME_MOUSE: &[u8] = &[
    0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0xA1, 0x00, // Mouse, report 1, Pointer
    0x05, 0x09, 0x19, 0x01, 0x29, 0x10, 0x15, 0x00, 0x25, 0x01, 0x95, 0x10, 0x75, 0x01, 0x81, 0x02, // 16 buttons
    0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x16, 0x01, 0x80, 0x26, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, // X, Y
    0xA1, 0x02, 0x09, 0x48, 0x15, 0x00, 0x25, 0x01, 0x35, 0x01, 0x45, 0x04, 0x75, 0x02, 0x95, 0x01, 0xB1, 0x02, // multiplier
    0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x35, 0x00, 0x45, 0x00, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0xC0, // wheel
    0x05, 0x0C, 0x0A, 0x38, 0x02, 0x81, 0x06, 0xC0, 0xC0, // AC Pan
    0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, // Consumer Control, report 2
    0x19, 0x00, 0x2A, 0xFF, 0x03, 0x15, 0x00, 0x26, 0xFF, 0x03, 0x75, 0x10, 0x95, 0x02, 0x81, 0x00, 0xC0,
];

/// A keyboard's second interface: one bit each for volume up and down,
/// mute, play/pause, next, previous and Menu (not a key Windows has a code
/// for), and one of padding.
const MEDIA_BITS: &[u8] = &[
    0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, //
    0x09, 0xE9, 0x09, 0xEA, 0x09, 0xE2, 0x09, 0xCD, 0x09, 0xB5, 0x09, 0xB6, 0x09, 0x40, //
    0x75, 0x01, 0x95, 0x07, 0x81, 0x02, 0x95, 0x01, 0x81, 0x01, 0xC0,
];

/// Every media key: its usage on the consumer page, and the scan code
/// (after E0) and virtual key Windows gives it.
const MEDIA: [(u16, u16, u8); 18] = [
    (0x0B5, 0x19, 0xB0),
    (0x0B6, 0x10, 0xB1),
    (0x0B7, 0x24, 0xB2),
    (0x0CD, 0x22, 0xB3),
    (0x0E2, 0x20, 0xAD),
    (0x0E9, 0x30, 0xAF),
    (0x0EA, 0x2E, 0xAE),
    (0x183, 0x6D, 0xB5),
    (0x18A, 0x6C, 0xB4),
    (0x192, 0x21, 0xB7),
    (0x194, 0x6B, 0xB6),
    (0x221, 0x65, 0xAA),
    (0x223, 0x32, 0xAC),
    (0x224, 0x6A, 0xA6),
    (0x225, 0x69, 0xA7),
    (0x226, 0x68, 0xA9),
    (0x227, 0x67, 0xA8),
    (0x22A, 0x66, 0xAB),
];

/// The key events waiting in the queue, as (scan code, flags).
fn waiting_keys(r: &mut Reader) -> Result<Vec<(u16, u16)>, String> {
    let mut buf = [EMPTY; 64];
    let n = r.read(&mut buf);
    let other = buf[..n].iter().find(|e| e.kind != abi::INPUT_KEYBOARD || e.device != abi::DEVICE_USB);
    check!(other.is_none(), "not a USB key: {}", show(other.unwrap_or(&EMPTY)));
    Ok(buf[..n].iter().map(|e| (e.code, e.flags)).collect())
}

/// Buttons 4 and 5 and the horizontal wheel.
fn wheels_and_side_buttons() -> TestResult {
    use abi::{
        MOUSE_BUTTON_4_DOWN as B4D, MOUSE_BUTTON_4_UP as B4U, MOUSE_BUTTON_5_DOWN as B5D, MOUSE_BUTTON_5_UP as B5U, MOUSE_HWHEEL as H,
        MOUSE_MOVE_ABSOLUTE as ABS, MOUSE_WHEEL as W,
    };
    let g = hid::parse(GAME_MOUSE).ok_or("the game mouse's descriptor was not understood")?;
    let l = g.pointer.ok_or("the game mouse is no pointer")?;
    check!(l.report_id == 1 && l.buttons == buttons(5) && !l.absolute, "game mouse layout {l:?}");
    check!(l.x == hid::Field { offset: 16, size: 16, min: -32767, max: 32767, relative: true }, "game mouse X {:?}", l.x);
    check!(l.wheel.is_some_and(|w| w.offset == 48) && l.pan.is_some_and(|p| p.offset == 56 && p.size == 8), "wheels {:?} {:?}", l.wheel, l.pan);
    // Its reports in the queue: a report with both wheels is two events.
    let mut r = Reader::new();
    let mut p = hid::Pointer::new(g, 0);
    for rep in [
        [1, 0x18, 0x00, 0xF6, 0xFF, 0x2C, 0x01, 1, 0xFF], // buttons 4 and 5, (-10, 300), wheel up, pan left
        [1, 0x18, 0x00, 0, 0, 0, 0, 0, 2],                // pan right by two alone
        [1, 0x18, 0xFF, 0, 0, 0, 0, 0, 0],                // buttons past the fifth: nothing
        [1, 0x10, 0x00, 0, 0, 0, 0, 0, 0],
        [1, 0x00, 0x00, 0, 0, 0, 0, 0, 0],
    ] {
        p.report(&rep);
    }
    let mut buf = [EMPTY; 16];
    let n = r.read(&mut buf);
    let got: Vec<_> = buf[..n].iter().map(|e| (e.kind, e.flags, e.x, e.y, e.code, e.wheel, e.buttons)).collect();
    let mouse = |flags, x, y, code, wheel, held| (abi::INPUT_MOUSE, flags, x, y, code, wheel, held);
    let want = [
        mouse(0, -10, 300, B4D | B5D | W, 120, 24),
        mouse(H, 0, 0, W, -120, 24),
        mouse(H, 0, 0, W, 240, 24),
        mouse(0, 0, 0, B4U, 0, 16),
        mouse(0, 0, 0, B5U, 0, 0),
    ];
    check!(got == want, "game mouse events {got:x?}");

    // Buttons 4 and 5 in an item of their own, after the axes.
    const SPLIT: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, //
        0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02, 0x95, 0x05, 0x81, 0x01, //
        0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, //
        0x05, 0x09, 0x19, 0x04, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x81, 0x02, 0x95, 0x06, 0x81, 0x01, 0xC0,
    ];
    let s = hid::parse(SPLIT).ok_or("the split buttons were not understood")?;
    let at = s.pointer.map(|l| l.buttons);
    check!(at == Some([Some(0), Some(1), Some(2), Some(24), Some(25)]), "split buttons {at:?}");
    let e = hid::Pointer::new(s, 0).decode(&[0, 1, 0, 3]);
    check!(e == Some((1, 0, B4D | B5D, 0, 24, false)), "split buttons' report: {e:?}");

    // A tablet's horizontal wheel turns where the tablet is.
    let mut d = TABLET[..TABLET.len() - 2].to_vec();
    d.extend([0x05, 0x0C, 0x0A, 0x38, 0x02, 0x81, 0x06, 0xC0, 0xC0]);
    let mut t = hid::Pointer::new(hid::parse(&d).ok_or("the tablet with AC Pan was not understood")?, 0);
    let mut r = Reader::new();
    t.report(&[0, 0x00, 0x40, 0x00, 0x20, 0, 1]);
    let n = r.read(&mut buf);
    let got: Vec<_> = buf[..n].iter().map(|e| (e.kind, e.flags, e.x, e.y, e.code, e.wheel, e.buttons)).collect();
    let want = [mouse(ABS, 32768, 16384, 0, 0, 0), mouse(ABS | H, 32768, 16384, W, 120, 0)];
    check!(got == want, "tablet events {got:x?}");
    Ok(())
}

/// Media keys: arrays and bits on the consumer page, and the keyboard
/// page's volume keys.
fn media_keys() -> TestResult {
    let mut r = Reader::new();
    // The game mouse's second report: press, a second key beside it, the
    // first up, a roll to another key, all up; the mouse's own report,
    // repeats, unknown usages and short reports change nothing.
    let mut p = hid::Pointer::new(hid::parse(GAME_MOUSE).ok_or("the game mouse's descriptor was not understood")?, 0);
    for rep in [
        &[2, 0xB5, 0, 0, 0][..],
        &[2, 0xB5, 0, 0xE9, 0],
        &[2, 0xE9, 0, 0xB5, 0],
        &[1, 0, 0, 0, 0, 0, 0, 0, 0],
        &[2, 0xE9, 0, 0, 0],
        &[2, 0xCD, 0, 0xFF, 0x03],
        &[2, 0, 0],
        &[2],
        &[],
        &[2, 0, 0, 0, 0],
    ] {
        p.report(rep);
    }
    let got = waiting_keys(&mut r)?;
    let want = [(0x19, E0), (0x30, E0), (0x19, E0 | B), (0x30, E0 | B), (0x22, E0), (0x22, E0 | B)];
    check!(got == want, "keys of an array: {got:02x?}");

    // Bits.
    let b = hid::parse(MEDIA_BITS).ok_or("the media keys' descriptor was not understood")?;
    check!(b.pointer.is_none(), "media keys were taken for a pointer");
    let mut p = hid::Pointer::new(b, 1);
    for rep in [0x01, 0x05, 0x05, 0x04, 0x40, 0x80, 0x08, 0x00] {
        p.report(&[rep]);
    }
    let got = waiting_keys(&mut r)?;
    let want = [(0x30, E0), (0x20, E0), (0x30, E0 | B), (0x20, E0 | B), (0x22, E0), (0x22, E0 | B)];
    check!(got == want, "keys of single bits: {got:02x?}");

    // Every key, in an array whose values 1 to 18 stand for a list of
    // usages.
    let mut d = alloc::vec![0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01];
    for (usage, ..) in MEDIA {
        d.extend([0x0A, usage as u8, (usage >> 8) as u8]);
    }
    d.extend([0x15, 0x01, 0x25, 0x12, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00, 0xC0]);
    let mut p = hid::Pointer::new(hid::parse(&d).ok_or("the list of media keys was not understood")?, 1);
    for (i, (usage, code, vk)) in MEDIA.into_iter().enumerate() {
        p.report(&[i as u8 + 1]);
        p.report(&[0]);
        let got = waiting_keys(&mut r)?;
        check!(got == [(code, E0), (code, E0 | B)], "usage {usage:#05x}: {got:02x?}");
        check!(kbd::vk_of(code as u8, true) == vk && kbd::scan_of(vk) == 0xE000 | code, "scan code E0 {code:02x} is not virtual key {vk:#x}");
    }

    // The boot keyboard's mute and volume keys; they type nothing.
    while crate::input::try_read_byte().is_some() {}
    let mut k = hid::Keyboard::new();
    k.report(&[0, 0, 0x7F, 0x80, 0, 0, 0, 0]);
    k.report(&[0, 0, 0x81, 0, 0, 0, 0, 0]);
    k.report(&[0; 8]);
    let got = waiting_keys(&mut r)?;
    let want = [(0x20, E0), (0x30, E0), (0x20, E0 | B), (0x30, E0 | B), (0x2E, E0), (0x2E, E0 | B)];
    check!(got == want, "the boot keyboard's volume keys: {got:02x?}");
    check!(crate::input::try_read_byte().is_none(), "a volume key typed a character");
    Ok(())
}

/// Consumer controls that no device would describe: nothing is taken past
/// the report, no count is followed to its end, nothing panics.
fn hostile_media_descriptors() -> TestResult {
    for (what, d) in [
        ("an array of 2^32 - 1 slots", &[0x19, 0x00, 0x2A, 0xFF, 0x03, 0x26, 0xFF, 0x03, 0x75, 0x10, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x00][..]),
        ("an array past any report", &[0x75, 0x08, 0x97, 0xFF, 0xFF, 0xFF, 0x1F, 0x81, 0x01, 0x19, 0x00, 0x29, 0xFF, 0x25, 0x7F, 0x95, 0x01, 0x81, 0x00]),
        ("a key past any report", &[0x75, 0x08, 0x97, 0xFF, 0xFF, 0xFF, 0x1F, 0x81, 0x01, 0x09, 0xE9, 0x95, 0x01, 0x81, 0x02]),
        ("an array with no values", &[0x19, 0x00, 0x29, 0xFF, 0x15, 0x05, 0x25, 0x01, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00]),
        ("an array of no slots", &[0x19, 0x00, 0x29, 0xFF, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x00, 0x81, 0x00]),
        ("slots of no bits", &[0x19, 0x00, 0x29, 0xFF, 0x25, 0x7F, 0x75, 0x00, 0x95, 0x01, 0x81, 0x00]),
        ("slots of 2^32 - 1 bits", &[0x19, 0x00, 0x29, 0xFF, 0x25, 0x7F, 0x77, 0xFF, 0xFF, 0xFF, 0xFF, 0x95, 0x01, 0x81, 0x00]),
        ("no usages", &[0x25, 0x7F, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00, 0x81, 0x02]),
    ] {
        let mut all = alloc::vec![0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01];
        all.extend_from_slice(d);
        all.push(0xC0);
        check!(hid::parse(&all).is_none(), "{what} was taken for media keys");
    }
    // 2^32 - 1 volume keys: some are taken, and those in the report read.
    const MANY: &[u8] = &[0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x09, 0xE9, 0x75, 0x01, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x02, 0xC0];
    let many = hid::parse(MANY).ok_or("2^32 - 1 volume keys: none was taken")?;
    check!(many.media.len() == hid::MAX_MEDIA_FIELDS, "{} fields for 2^32 - 1 volume keys", many.media.len());
    let mut p = hid::Pointer::new(many, 0);
    let (_, down) = p.media(&[0x80]);
    check!(down.count_ones() == 1 && p.media(&[0]) == (down, 0), "one of many volume keys");
    // Every descriptor cut short anywhere, and one byte of it changed, with
    // reports of every length.
    let mut d = Vec::new();
    for whole in [GAME_MOUSE, MEDIA_BITS, TABLET, COMBO] {
        for i in 0..whole.len() {
            for v in [0x00, 0x7F, 0x80, 0xFF] {
                d.clear();
                d.extend_from_slice(whole);
                d[i] = v;
                for end in [i, whole.len()] {
                    let Some(reports) = hid::parse(&d[..end]) else { continue };
                    let mut p = hid::Pointer::new(reports, 0);
                    for len in 0..12 {
                        for fill in [0x01, 0x02, 0xFF] {
                            let data = [fill; 12];
                            let _ = (p.decode(&data[..len]), p.pan(&data[..len]), p.media(&data[..len]));
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub fn usb_hid_reports_decode() -> TestResult {
    use abi::{MOUSE_BUTTON_5_DOWN as B5D, MOUSE_LEFT_DOWN as LD, MOUSE_LEFT_UP as LU, MOUSE_WHEEL as W};
    // The tablet.
    let t = hid::parse(TABLET).ok_or("the tablet's descriptor was not understood")?;
    let axis = |offset| hid::Field { offset, size: 16, min: 0, max: 32767, relative: false };
    let want = hid::Layout {
        report_id: 0,
        buttons: buttons(3),
        x: axis(8),
        y: axis(24),
        wheel: Some(hid::Field { offset: 40, size: 8, min: -127, max: 127, relative: true }),
        pan: None,
        absolute: true,
    };
    check!(t.pointer == Some(want) && t.media.is_empty(), "tablet layout {t:?}");
    let mut p = hid::Pointer::new(t, 0);
    check!(p.decode(&[1, 0, 0, 0, 0, 0]) == Some((0, 0, LD, 0, 1, true)), "tablet press at the corner");
    let r = p.decode(&[1, 0xFF, 0x7F, 0x00, 0x40, 0]);
    check!(r == Some((65535, 32768, 0, 0, 1, true)), "tablet move: {r:?}");
    check!(p.decode(&[1, 0xFF, 0x7F, 0x00, 0x40, 0]).is_none(), "a repeated report made an event");
    check!(p.decode(&[0, 0xFF, 0x7F, 0x00, 0x40, 1]) == Some((65535, 32768, LU | W, 120, 0, true)), "tablet release and wheel");
    // Values past the logical maximum are held at the edge.
    check!(p.decode(&[0, 0xFF, 0xFF, 0x00, 0x00, 0]) == Some((65535, 0, 0, 0, 0, true)), "tablet clamping");

    // The mouse behind a keyboard collection.
    let m = hid::parse(COMBO).and_then(|r| r.pointer).ok_or("the combined descriptor was not understood")?;
    check!(m.report_id == 2 && m.buttons == buttons(5) && !m.absolute, "mouse layout {m:?}");
    check!(m.x == hid::Field { offset: 8, size: 12, min: -2047, max: 2047, relative: true }, "mouse X {:?}", m.x);
    check!(m.y.offset == 20 && m.y.size == 12, "mouse Y {:?}", m.y);
    let mut p = hid::Pointer::new(m, 1);
    // X = -5, Y = 300, buttons 1 and 5, wheel one notch towards the user.
    let r = p.decode(&[2, 0x11, 0xFB, 0xCF, 0x12, 0xFF]);
    check!(r == Some((-5, 300, LD | B5D | W, -120, 1 | 16, false)), "mouse report: {r:?}");
    check!(p.decode(&[1, 0x11, 0xFB, 0xCF, 0x12, 0xFF]).is_none(), "the keyboard's report was taken for the mouse's");
    check!(p.decode(&[2, 0x11, 0, 0, 0, 0]).is_none(), "a report with nothing new made an event");
    check!(p.decode(&[2, 0x11, 0xFB]).is_none(), "a short report was decoded");
    // The boot protocol's report.
    let mut b = hid::Pointer::new(hid::Layout::boot_mouse(), 0);
    check!(b.decode(&[1, 5, 0xFB, 0x7F]) == Some((5, -5, LD, 0, 1, false)), "boot mouse report");

    // Descriptors with no pointer, or broken ones.
    for (what, d) in [
        ("a keyboard alone", &COMBO[..25]),
        ("a cut item", &TABLET[..TABLET.len() - 21]),
        ("an extra end of collection", &[0xC0u8][..]),
        ("X without Y", &[0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x30, 0x75, 0x08, 0x95, 0x01, 0x81, 0x06, 0xC0][..]),
        ("nothing", &[][..]),
    ] {
        check!(hid::parse(d).is_none(), "{what} was taken for a pointer");
    }
    // Fields 2^32 bits on (offsets wrapped round to the start, and reading
    // one indexed past the report), and an item of 2^32 - 1 buttons
    // (looked at one by one).
    const FAR: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, //
        0x75, 0x08, 0x97, 0xFF, 0xFF, 0xFF, 0x1F, 0x81, 0x01, // 2^32 - 8 bits of padding
        0x09, 0x30, 0x09, 0x31, 0x75, 0x10, 0x95, 0x02, 0x81, 0x06, 0xC0, // relative X and Y
    ];
    if let Some(l) = hid::parse(FAR) {
        let _ = hid::Pointer::new(l, 0).decode(&[0, 1, 2, 3, 4, 5, 6, 7]);
        return Err("fields past any report were taken".into());
    }
    const MANY: &[u8] = &[
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, //
        0x05, 0x09, 0x19, 0x01, 0x29, 0x05, 0x75, 0x01, 0x97, 0xFF, 0xFF, 0xFF, 0xFF, 0x81, 0x02, //
        0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0,
    ];
    let t0 = crate::time::now_us();
    check!(hid::parse(MANY).is_none(), "a pointer with its axes past 2^32 - 1 buttons was taken");
    let us = crate::time::now_us() - t0;
    check!(us < 1_000_000, "an item of 2^32 - 1 buttons took {} ms", us / 1000);

    // A boot keyboard: its reports become set 1 scan codes in the raw
    // input queue (and characters for the shell).
    while crate::input::try_read_byte().is_some() {}
    let mut r = Reader::new();
    let mut k = hid::Keyboard::new();
    let reports: [[u8; 8]; 11] = [
        [0x02, 0, 0x04, 0, 0, 0, 0, 0],       // left Shift, a
        [0x02, 0, 0x04, 0x05, 0, 0, 0, 0],    // b too
        [0x00, 0, 0x05, 0, 0, 0, 0, 0],       // a and Shift up
        [0x00, 0, 1, 1, 1, 1, 1, 1],          // roll-over: ignored
        [0x10, 0, 0x05, 0x4F, 0, 0, 0, 0],    // right Ctrl, right arrow
        [0x20, 0, 0, 0, 0, 0, 0, 0],          // all up but right Shift
        [0x00, 0, 0x48, 0, 0, 0, 0, 0],       // Shift up, Pause
        [0x00, 0, 0, 0, 0, 0, 0, 0],          // Pause up: nothing
        [0x00, 0, 0x46, 0x54, 0, 0, 0, 0],    // Print Screen, keypad /
        [0x00, 0, 0x2C, 0, 0, 0, 0, 0],       // both up, space
        [0x00, 0, 0, 0, 0, 0, 0, 0],          // space up
    ];
    for rep in &reports {
        k.report(rep);
    }
    let want: &[(u16, u16)] = &[
        (0x2A, 0),
        (0x1E, 0),
        (0x30, 0),
        (0x1E, B),
        (0x2A, B),
        (0x1D, E0),
        (0x4D, E0),
        (0x30, B),
        (0x4D, E0 | B),
        (0x1D, E0 | B),
        (0x36, 0),
        (0x36, B),
        (0x1D, E1),
        (0x45, 0),
        (0x1D, E1 | B),
        (0x45, B),
        (0x2A, E0),
        (0x37, E0),
        (0x35, E0),
        (0x37, E0 | B),
        (0x2A, E0 | B),
        (0x35, E0 | B),
        (0x39, 0),
        (0x39, B),
    ];
    let mut buf = [EMPTY; 64];
    let n = r.read(&mut buf);
    let got: Vec<(u16, u16)> = buf[..n].iter().map(|e| (e.code, e.flags)).collect();
    check!(got == want, "keyboard events {got:02x?}");
    check!(buf[..n].iter().all(|e| e.kind == abi::INPUT_KEYBOARD && e.device == abi::DEVICE_USB), "events of another kind");
    let mut typed = Vec::new();
    while let Some(c) = crate::input::try_read_byte() {
        typed.push(c);
    }
    check!(typed == b"AB ", "the shell got {:?}", String::from_utf8_lossy(&typed));
    // The translation table: every usage of the boot keyboard's range has
    // a distinct code (but the two that share one, as on PS/2 keyboards).
    let mut seen = Vec::new();
    for u in (0x04u8..=0x67).chain(0x7F..=0x81).chain(0xE0..=0xE7) {
        if matches!(u, 0x46 | 0x48) {
            continue;
        }
        let c = hid::scan_code(u).ok_or(format!("usage {u:#04x} has no scan code"))?;
        if u != 0x32 {
            check!(!seen.contains(&c), "usage {u:#04x} has the same code as another");
        }
        seen.push(c);
    }
    wheels_and_side_buttons()?;
    media_keys()?;
    hostile_media_descriptors()
}

// -------------------------------------------------------- enumeration ----

fn find<'a>(devs: &'a [Info], role: Role, what: &str) -> Result<&'a Info, String> {
    let mut it = devs.iter().filter(|d| d.role == role);
    let d = it.next().ok_or(format!("no {what} found among {} devices", devs.len()))?;
    check!(it.next().is_none(), "more than one {what}");
    Ok(d)
}

/// The devices the harness attaches: keyboard, mouse, hub, tablet, the
/// USB Attached SCSI adapter and the USB disk.
pub const DEVICES: usize = 6;

/// Whether the harness has attached QEMU's USB devices.
pub fn has_usb() -> bool {
    if !fwcfg::has_flag("opos.usb") {
        kprintln!("  (no USB devices: the harness passes opos.usb when it attaches them)");
        return false;
    }
    true
}

pub fn usb_controller_that_does_not_answer() -> TestResult {
    let refuses = |what: &str, words: &[u32]| {
        let read = xhci::Capabilities::read(words.as_ptr() as u64, 4 * words.len() as u64);
        check!(read.is_err(), "{what} is taken");
        Ok(())
    };
    refuses("a controller that reads as ones", &vec![!0; 1024])?;
    refuses("a BAR of 16 bytes", &[0x0110_0020, 0x0800_0140, 0, 0])?;
    // Version 1.1, 64 slots and 8 ports; doorbells at 0x800, runtime at 0x600.
    let mut words = vec![0u32; 1024];
    (words[0], words[1], words[5], words[6]) = (0x0110_0020, 0x0800_0140, 0x800, 0x600);
    check!(xhci::Capabilities::read(words.as_ptr() as u64, 4096).is_ok(), "a plain controller is refused");
    for (what, at, value) in [("a list of capabilities behind the BAR", 4, 0x400 << 16), ("doorbells behind it", 5, 0xFFC), ("a runtime behind it", 6, 0x1000)] {
        let mut wrong = words.clone();
        wrong[at] = value;
        refuses(what, &wrong)?;
    }
    // The list goes on behind the BAR.
    (words[4], words[0x3FF]) = (0x3FF << 16, 0x0110);
    refuses("a capability that is followed by one behind it", &words)
}

pub fn usb_devices_enumerated() -> TestResult {
    if !has_usb() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let cs = xhci::controllers();
    check!(cs.len() == 1, "{} xHCI controllers", cs.len());
    let c = cs[0];
    check!(c.msix, "the controller is not on MSI-X");
    check!(c.version >= 0x100 && c.ports >= 2 && c.max_slots >= 4, "version {:#x}, {} ports, {} slots", c.version, c.ports, c.max_slots);
    let usb2: Vec<u8> = (1..=c.ports).filter(|&p| c.port_protocol(p).is_some_and(|v| v.0 == 2)).collect();
    let usb3: Vec<u8> = (1..=c.ports).filter(|&p| c.port_protocol(p).is_some_and(|v| v.0 == 3)).collect();
    check!(!usb2.is_empty() && !usb3.is_empty() && usb2.len() + usb3.len() == usize::from(c.ports), "ports: USB 2 {usb2:?}, USB 3 {usb3:?}");
    let devs = usb::devices();
    for d in &devs {
        kprintln!(
            "  {} at {}: USB {:x}.{:02x}, class {}, {:?}, address {}, slot {}, {:?}",
            usb::describe(d),
            usb::path(d),
            d.usb_version >> 8,
            d.usb_version & 0xFF,
            d.class,
            d.speed,
            d.address,
            d.slot,
            d.role
        );
    }
    check!(devs.len() == DEVICES, "{} devices instead of {DEVICES}", devs.len());
    let kbd = find(&devs, Role::Keyboard, "keyboard")?;
    let mouse = find(&devs, Role::Mouse, "mouse")?;
    let hub = find(&devs, Role::Hub, "hub")?;
    let tablet = find(&devs, Role::Tablet, "tablet")?;
    // The SuperSpeed device on a USB 3 port (no driver of its class yet):
    // EP0's 512-byte packets come as an exponent in its descriptor.
    let ss = find(&devs, Role::None, "SuperSpeed device")?;
    check!(ss.speed == Some(Speed::Super) && usb3.contains(&ss.root_port) && ss.depth == 0, "SuperSpeed device: {:?} at {}", ss.speed, usb::path(ss));
    check!(ss.max_packet0 == 512 && ss.usb_version >= 0x0300 && ss.vendor == 0x46F4, "SuperSpeed device: {}, EP0 {}, USB {:#x}", usb::describe(ss), ss.max_packet0, ss.usb_version);
    check!(ss.interfaces.first().is_some_and(|i| i.class == 8 && !i.endpoints.is_empty()), "SuperSpeed device interfaces {:?}", ss.interfaces);
    // What QEMU's devices say about themselves.
    for (d, name, vendor, product, speed) in [
        (kbd, "QEMU USB Keyboard", 0x0627, 0x0001, Speed::High),
        (mouse, "QEMU USB Mouse", 0x0627, 0x0001, Speed::High),
        (hub, "QEMU USB Hub", 0x0409, 0x55AA, Speed::Full),
        (tablet, "QEMU USB Tablet", 0x0627, 0x0001, Speed::Full),
    ] {
        check!(d.product_name == name && d.vendor == vendor && d.product == product, "{name}: found {}", usb::describe(d));
        check!(d.speed == Some(speed), "{name}: {:?} instead of {speed:?}", d.speed);
        check!(d.manufacturer == "QEMU", "{name}: manufacturer {:?}", d.manufacturer);
        check!(d.max_packet0 == if speed == Speed::High { 64 } else { 8 }, "{name}: EP0 max packet {}", d.max_packet0);
        check!(d.address != 0 && d.pipe >= 3 && d.pipe % 2 == 1, "{name}: address {}, pipe {}", d.address, d.pipe);
    }
    // Where they are: three root ports, the tablet on the hub's port 1.
    for (d, what) in [(kbd, "keyboard"), (mouse, "mouse"), (hub, "hub")] {
        check!(d.parent.is_none() && d.depth == 0 && d.route == 0 && usb2.contains(&d.root_port), "{what} at {}", usb::path(d));
    }
    check!(kbd.root_port + 1 == mouse.root_port && mouse.root_port + 1 == hub.root_port, "root ports {} {} {}", kbd.root_port, mouse.root_port, hub.root_port);
    check!(tablet.parent == Some((hub.slot, 1)) && tablet.depth == 1 && tablet.route == 1 && tablet.root_port == hub.root_port, "tablet at {} behind {:?}", usb::path(tablet), tablet.parent);
    check!(hub.hub_ports == 8 && hub.class == usb::CLASS_HUB, "the hub has {} ports, class {}", hub.hub_ports, hub.class);
    check!(kbd.usb_version >= 0x0200 && mouse.usb_version >= 0x0200, "USB versions {:#x} {:#x}", kbd.usb_version, mouse.usb_version);
    let mut addresses: Vec<u8> = devs.iter().map(|d| d.address).collect();
    addresses.sort_unstable();
    addresses.dedup();
    check!(addresses.len() == DEVICES, "addresses repeat: {addresses:?}");
    check!(c.slots_in_use() == DEVICES, "{} slots in use", c.slots_in_use());
    check!(kbd.interfaces.len() == 1 && kbd.interfaces[0].class == usb::CLASS_HID && kbd.interfaces[0].subclass == 1 && kbd.interfaces[0].protocol == 1, "keyboard interfaces {:?}", kbd.interfaces);
    check!(tablet.interfaces[0].report_length > 0, "the tablet has no report descriptor");

    // The command ring (255 TRBs before its link) and the event ring (256)
    // each wrap twice.
    let events0 = c.events_handled.load(Ordering::Relaxed);
    let irqs0 = c.interrupts.load(Ordering::Relaxed);
    let t0 = cpu::rdtsc();
    for i in 0..600 {
        c.noop().map_err(|e| format!("no-op command {i}: {e:?}"))?;
    }
    let command_ns = time::ticks_to_ns(cpu::rdtsc() - t0) / 600;
    check!(c.events_handled.load(Ordering::Relaxed) - events0 >= 600, "events for 600 commands: {}", c.events_handled.load(Ordering::Relaxed) - events0);
    check!(c.interrupts.load(Ordering::Relaxed) > irqs0, "no interrupt for 600 commands");

    // Control transfers: EP0's ring wraps three times; every answer is the
    // same.
    let dev = usb::device(kbd.controller, kbd.slot).ok_or("the keyboard's device is gone")?;
    let mut first = [0u8; 18];
    check!(dev.control(Setup::get_descriptor(0, usb::DESC_DEVICE, 0, 0, 18), &mut first) == Ok(18), "device descriptor");
    check!(first[0] == 18 && first[1] == 1 && u16::from_le_bytes([first[8], first[9]]) == 0x0627, "device descriptor {first:02x?}");
    let t0 = cpu::rdtsc();
    for i in 0..300 {
        let mut d = [0u8; 18];
        let n = dev.control(Setup::get_descriptor(0, usb::DESC_DEVICE, 0, 0, 18), &mut d).map_err(|e| format!("transfer {i}: {e:?}"))?;
        check!(n == 18 && d == first, "transfer {i} read {n} bytes: {d:02x?}");
    }
    let control_us = time::ticks_to_us(cpu::rdtsc() - t0) / 300;
    // A short answer: the length of what came.
    let mut big = [0u8; 64];
    check!(dev.control(Setup::get_descriptor(0, usb::DESC_DEVICE, 0, 0, 64), &mut big) == Ok(18), "a 64-byte read of an 18-byte descriptor");
    // A request the device refuses stalls; EP0 works after it.
    let mut d = [0u8; 8];
    let r = dev.control(Setup::get_descriptor(0, 0x55, 0, 0, 8), &mut d);
    check!(r == Err(UsbError::Stall), "an unknown descriptor type gave {r:?}");
    check!(dev.endpoint_state(1) != xhci::EP_STATE_HALTED, "EP0 stayed halted");
    let mut d = [0u8; 18];
    check!(dev.control(Setup::get_descriptor(0, usb::DESC_DEVICE, 0, 0, 18), &mut d) == Ok(18) && d == first, "EP0 after the stall");
    kprintln!(
        "OPOS-METRIC usb devices={} enumeration_ms={} command_us={}.{:02} control_us={control_us}",
        devs.len(),
        usb::enumeration_ms(),
        command_ns / 1000,
        command_ns % 1000 / 10
    );
    Ok(())
}

// ------------------------------------------------------------ injection ----

/// What a step must produce.
#[derive(Clone, Copy, Debug)]
enum Want {
    Key(u8, u16),
    /// dx, dy, transitions, wheel, buttons held.
    Rel(i32, i32, u16, i16, u32),
    /// Pure moves adding up to (dx, dy), each within a report's reach.
    MoveSum(i32, i32),
    /// x, y (0-65535), transitions, wheel, buttons held.
    Abs(i32, i32, u16, i16, u32),
}

/// QEMU's absolute coordinate (0-32767) as the tablet's event has it.
fn abs(v: i32) -> i32 {
    v * 65535 / 32767
}

/// Asks the harness for `spec` and checks what arrives against `want`.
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
            check!(e.device == abi::DEVICE_USB, "{spec}: {} did not come from USB", show(e));
            got.push(*e);
            let Some(w) = want.get(i) else {
                return Err(format!("{spec}: an extra event {}", show(e)));
            };
            let rel = e.kind == abi::INPUT_MOUSE && e.flags == abi::MOUSE_MOVE_RELATIVE;
            let ok = match *w {
                Want::Key(code, flags) => e.kind == abi::INPUT_KEYBOARD && e.code == u16::from(code) && e.flags == flags,
                Want::Rel(dx, dy, code, wheel, buttons) => rel && (e.x, e.y, e.code, e.wheel, e.buttons) == (dx, dy, code, wheel, buttons),
                Want::Abs(x, y, code, wheel, buttons) => {
                    e.kind == abi::INPUT_MOUSE
                        && e.flags == abi::MOUSE_MOVE_ABSOLUTE
                        && (e.x, e.y, e.code, e.wheel, e.buttons) == (x, y, code, wheel, buttons)
                }
                Want::MoveSum(dx, dy) => {
                    let pure = rel && e.code == 0 && e.wheel == 0 && e.buttons == 0;
                    let reach = e.x.abs() <= 127 && e.y.abs() <= 127;
                    sum = (sum.0 + e.x, sum.1 + e.y);
                    if pure && reach && sum == (dx, dy) {
                        true
                    } else if pure && reach && (sum.0.abs() < dx.abs() || sum.1.abs() < dy.abs()) {
                        continue;
                    } else {
                        false
                    }
                }
            };
            check!(ok, "{spec}: event {} is {}, expected {w:?}", got.len() - 1, show(e));
            i += 1;
        }
    }
    let n = r.wait_read(&mut buf, Some(cpu::rdtsc() + time::us_to_ticks(30_000)), || false);
    check!(n == 0, "{spec}: an extra event {}", show(&buf[0]));
    seen.extend_from_slice(&got);
    Ok(wake.unwrap_or(0))
}

fn keys(word: &str) -> Vec<Want> {
    let code = |c: char| match c {
        'u' => 0x16,
        's' => 0x1F,
        'b' => 0x30,
        _ => 0,
    };
    word.chars().flat_map(|c| [Want::Key(code(c), 0), Want::Key(code(c), B)]).collect()
}

pub fn usb_injected_input_arrives_in_order() -> TestResult {
    if !has_usb() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let devs = usb::devices();
    let mouse = find(&devs, Role::Mouse, "mouse")?.clone();
    let mouse_dev = usb::device(mouse.controller, mouse.slot).ok_or("no mouse device")?;
    let (keys0, pointer0) = input::counts();
    let mut r = Reader::new();
    let mut seen = Vec::new();
    let mut wakes = Vec::new();
    use abi::{
        MOUSE_BUTTON_4_DOWN as B4D, MOUSE_BUTTON_4_UP as B4U, MOUSE_BUTTON_5_DOWN as B5D, MOUSE_BUTTON_5_UP as B5U, MOUSE_LEFT_DOWN as LD,
        MOUSE_LEFT_UP as LU, MOUSE_MIDDLE_DOWN as MD, MOUSE_MIDDLE_UP as MU, MOUSE_RIGHT_DOWN as RD, MOUSE_RIGHT_UP as RU, MOUSE_WHEEL as W,
    };
    let (x1, y1) = (abs(16384), abs(8192));
    let (x2, y2) = (abs(100), abs(32000));
    let steps: &[(&str, &[Want])] = &[
        // The keyboard.
        ("dev:usb-kbd key:a:down", &[Want::Key(0x1E, 0)]),
        ("dev:usb-kbd key:a:up", &[Want::Key(0x1E, B)]),
        ("dev:usb-kbd key:shift:down", &[Want::Key(0x2A, 0)]),
        ("dev:usb-kbd key:shift:up", &[Want::Key(0x2A, B)]),
        ("dev:usb-kbd key:ctrl_r", &[Want::Key(0x1D, E0), Want::Key(0x1D, E0 | B)]),
        ("dev:usb-kbd key:shift_r", &[Want::Key(0x36, 0), Want::Key(0x36, B)]),
        ("dev:usb-kbd key:right", &[Want::Key(0x4D, E0), Want::Key(0x4D, E0 | B)]),
        ("dev:usb-kbd key:kp_divide", &[Want::Key(0x35, E0), Want::Key(0x35, E0 | B)]),
        ("dev:usb-kbd key:kp_enter", &[Want::Key(0x1C, E0), Want::Key(0x1C, E0 | B)]),
        ("dev:usb-kbd key:f12", &[Want::Key(0x58, 0), Want::Key(0x58, B)]),
        ("dev:usb-kbd key:meta_l", &[Want::Key(0x5B, E0), Want::Key(0x5B, E0 | B)]),
        ("dev:usb-kbd key:pause", &[Want::Key(0x1D, E1), Want::Key(0x45, 0), Want::Key(0x1D, E1 | B), Want::Key(0x45, B)]),
        // The mouse.
        ("dev:usb-mouse rel:40:-25", &[Want::Rel(40, -25, 0, 0, 0)]),
        ("dev:usb-mouse btn:left:down", &[Want::Rel(0, 0, LD, 0, 1)]),
        ("dev:usb-mouse rel:-7:12", &[Want::Rel(-7, 12, 0, 0, 1)]),
        ("dev:usb-mouse btn:left:up", &[Want::Rel(0, 0, LU, 0, 0)]),
        ("dev:usb-mouse rel:10:-5 btn:right:down", &[Want::Rel(10, -5, RD, 0, 2)]),
        ("dev:usb-mouse btn:middle:down", &[Want::Rel(0, 0, MD, 0, 6)]),
        ("dev:usb-mouse btn:right:up btn:middle:up", &[Want::Rel(0, 0, RU | MU, 0, 0)]),
        ("dev:usb-mouse wheel:up", &[Want::Rel(0, 0, W, 120, 0)]),
        ("dev:usb-mouse wheel:down:3", &[Want::Rel(0, 0, W, -360, 0)]),
        ("dev:usb-mouse rel:300:0", &[Want::MoveSum(300, 0)]),
        ("dev:usb-mouse rel:0:-200", &[Want::MoveSum(0, -200)]),
        // The tablet, behind the hub.
        ("dev:usb-tablet abs:16384:8192", &[Want::Abs(x1, y1, 0, 0, 0)]),
        ("dev:usb-tablet btn:left:down", &[Want::Abs(x1, y1, LD, 0, 1)]),
        ("dev:usb-tablet abs:100:32000", &[Want::Abs(x2, y2, 0, 0, 1)]),
        ("dev:usb-tablet btn:left:up", &[Want::Abs(x2, y2, LU, 0, 0)]),
        ("dev:usb-tablet abs:0:0 btn:right:down", &[Want::Abs(0, 0, RD, 0, 2)]),
        ("dev:usb-tablet btn:right:up wheel:up:2", &[Want::Abs(0, 0, RU | W, 240, 0)]),
        ("dev:usb-tablet abs:32767:32767", &[Want::Abs(65535, 65535, 0, 0, 0)]),
    ];
    // The mouse's side buttons (4 and 5) and the keyboard's volume keys.
    let extra: &[(&str, &[Want])] = &[
        ("dev:usb-mouse btn:side:down", &[Want::Rel(0, 0, B4D, 0, 8)]),
        ("dev:usb-mouse btn:extra:down", &[Want::Rel(0, 0, B5D, 0, 24)]),
        ("dev:usb-mouse btn:side:up", &[Want::Rel(0, 0, B4U, 0, 16)]),
        ("dev:usb-mouse btn:extra:up", &[Want::Rel(0, 0, B5U, 0, 0)]),
        ("dev:usb-kbd key:volumeup", &[Want::Key(0x30, E0), Want::Key(0x30, E0 | B)]),
        ("dev:usb-kbd key:volumedown", &[Want::Key(0x2E, E0), Want::Key(0x2E, E0 | B)]),
        ("dev:usb-kbd key:audiomute", &[Want::Key(0x20, E0), Want::Key(0x20, E0 | B)]),
    ];
    for (spec, want) in steps.iter().chain(extra) {
        wakes.push(step(&mut r, spec, want, &mut seen)?);
    }
    // The mouse in the boot protocol: three-byte reports, no wheel.
    hid::set_boot_protocol(&mouse_dev, &mouse, true).map_err(|e| format!("SET_PROTOCOL boot: {e:?}"))?;
    let boot = [
        ("dev:usb-mouse rel:5:6", Want::Rel(5, 6, 0, 0, 0)),
        ("dev:usb-mouse btn:left:down", Want::Rel(0, 0, LD, 0, 1)),
        ("dev:usb-mouse btn:left:up", Want::Rel(0, 0, LU, 0, 0)),
    ];
    let boot_result = boot.iter().try_for_each(|(spec, want)| step(&mut r, spec, &[*want], &mut seen).map(|w| wakes.push(w)));
    hid::set_boot_protocol(&mouse_dev, &mouse, false).map_err(|e| format!("SET_PROTOCOL report: {e:?}"))?;
    boot_result?;
    wakes.push(step(&mut r, "dev:usb-mouse wheel:down", &[Want::Rel(0, 0, W, -120, 0)], &mut seen)?);
    // The mouse's pipe marked as failed (as the interrupt handler marks a
    // pipe whose transfer ended in an error; QEMU's mouse cannot be made
    // to stall): the USB thread stops the endpoint, moves its dequeue
    // pointer past the abandoned transfer and queues the buffer again, and
    // the next move arrives.
    let restarts = usb::PIPE_RESTARTS.load(Ordering::Relaxed);
    mouse_dev.broken.fetch_or(1 << mouse.pipe, Ordering::AcqRel);
    usb::kick();
    check!(usb::wait_idle(5_000), "the USB thread did not finish the restart");
    check!(usb::PIPE_RESTARTS.load(Ordering::Relaxed) == restarts + 1, "{} pipe restarts", usb::PIPE_RESTARTS.load(Ordering::Relaxed) - restarts);
    check!(mouse_dev.endpoint_state(mouse.pipe) != xhci::EP_STATE_HALTED, "the mouse's endpoint is halted");
    wakes.push(step(&mut r, "dev:usb-mouse rel:3:4", &[Want::Rel(3, 4, 0, 0, 0)], &mut seen)?);

    // A word typed in one command arrives whole and in order, and the
    // shell's input stream gets it.
    while crate::input::try_read_byte().is_some() {}
    wakes.push(step(&mut r, "dev:usb-kbd type:usb", &keys("usb"), &mut seen)?);
    let mut typed = Vec::new();
    while let Some(c) = crate::input::try_read_byte() {
        typed.push(c);
    }
    check!(typed == b"usb", "the shell's input stream got {:?}", String::from_utf8_lossy(&typed));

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
        "OPOS-METRIC usb_input steps={} events={} keys={keys} pointer={} wake_us_avg={avg} wake_us_max={}",
        wakes.len(),
        seen.len(),
        seen.len() as u64 - keys,
        wakes.iter().max().copied().unwrap_or(0)
    );
    Ok(())
}

// ------------------------------------------------------------ hot plug ----

/// Waits until `f` holds for the device list (5 s at most).
fn wait_devices(what: &str, f: impl Fn(&[Info]) -> bool) -> Result<Vec<Info>, String> {
    let end = cpu::rdtsc() + time::us_to_ticks(5_000_000);
    loop {
        if usb::wait_idle(1_000) {
            let d = usb::devices();
            if f(&d) {
                return Ok(d);
            }
        }
        if cpu::rdtsc() > end {
            return Err(format!("{what}: devices now {:?}", usb::devices().iter().map(usb::describe).collect::<Vec<_>>()));
        }
        sched::sleep_ms(10);
    }
}

pub fn usb_devices_come_and_go() -> TestResult {
    if !has_usb() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let before = usb::devices();
    let kbd = find(&before, Role::Keyboard, "keyboard")?.clone();
    let tablet = find(&before, Role::Tablet, "tablet")?.clone();
    let (enumerated0, detached0) = (usb::ENUMERATED.load(Ordering::Relaxed), usb::DETACHED.load(Ordering::Relaxed));
    let has = |d: &[Info], role| d.iter().any(|i| i.role == role);
    let old = usb::device(kbd.controller, kbd.slot).ok_or("the keyboard's device is gone")?;

    // The keyboard leaves its root port and comes back.
    kprintln!("OPOS-INJECT unplug:usb-kbd");
    wait_devices("the keyboard did not go", |d| !has(d, Role::Keyboard) && d.len() == DEVICES - 1)?;
    kprintln!("OPOS-INJECT plug:usb-kbd");
    let d = wait_devices("the keyboard did not come back", |d| has(d, Role::Keyboard))?;
    let k2 = find(&d, Role::Keyboard, "keyboard")?;
    check!(k2.root_port == kbd.root_port && k2.depth == 0, "the keyboard came back at {}", usb::path(k2));
    // The old handle: its slot is the new keyboard's (or free); resetting
    // its interrupt pipe (DCI 3) would stop the new keyboard's and point it
    // at the old ring.
    check!(old.gone.load(Ordering::Acquire), "the old keyboard is not gone");
    let r = old.reset_endpoint(3);
    check!(r == Err(UsbError::Gone), "a pipe reset through the old keyboard's handle gave {r:?} (slot {} then, {} now)", kbd.slot, k2.slot);
    drop(old);

    // The tablet leaves the hub's port 1 and comes back.
    kprintln!("OPOS-INJECT unplug:usb-tablet");
    wait_devices("the tablet did not go", |d| !has(d, Role::Tablet) && d.len() == DEVICES - 1)?;
    kprintln!("OPOS-INJECT plug:usb-tablet");
    let d = wait_devices("the tablet did not come back", |d| has(d, Role::Tablet))?;
    let t2 = find(&d, Role::Tablet, "tablet")?;
    check!(t2.parent == tablet.parent && t2.route == tablet.route, "the tablet came back at {}", usb::path(t2));
    check!(d.len() == DEVICES, "{} devices after plugging", d.len());
    check!(usb::ENUMERATED.load(Ordering::Relaxed) - enumerated0 == 2, "enumerated {} times", usb::ENUMERATED.load(Ordering::Relaxed) - enumerated0);
    check!(usb::DETACHED.load(Ordering::Relaxed) - detached0 == 2, "detached {} times", usb::DETACHED.load(Ordering::Relaxed) - detached0);
    check!(xhci::controllers()[0].slots_in_use() == DEVICES, "{} slots in use", xhci::controllers()[0].slots_in_use());

    // Both work again.
    let mut r = Reader::new();
    let mut seen = Vec::new();
    step(&mut r, "dev:usb-kbd key:b", &keys("b"), &mut seen)?;
    step(&mut r, "dev:usb-tablet abs:8192:16384", &[Want::Abs(abs(8192), abs(16384), 0, 0, 0)], &mut seen)?;
    Ok(())
}
