//! XInputGetKeystroke's rules: a controller as a small keyboard. Each
//! button, trigger and stick direction is a key (VK_PAD_*) that goes down,
//! repeats while held and comes up again, one event a call.
//!
//! An event is the difference between the controller's state now and what
//! was told before, so a press that begins and ends between two calls is
//! never seen. Releases go before presses, both in the order of their key
//! codes, and either before a repeat. Of the keys held only the one whose
//! press was told last repeats.

use crate::{Gamepad, button};

/// XINPUT_KEYSTROKE_*: what happened to the key. A repeat has KEYDOWN too.
pub const KEYDOWN: u16 = 1;
pub const KEYUP: u16 = 2;
pub const REPEAT: u16 = 4;

/// From a press to its first repeat, and from one repeat to the next.
/// OpOS's own choice: Microsoft documents that held keys repeat, not when.
pub const DELAY_MS: u64 = 400;
pub const INTERVAL_MS: u64 = 100;

/// A trigger is held above this, a stick outside this radius
/// (XINPUT_GAMEPAD_TRIGGER_THRESHOLD, _LEFT_THUMB_DEADZONE and
/// _RIGHT_THUMB_DEADZONE).
const TRIGGER_THRESHOLD: u8 = 30;
const LEFT_DEAD_ZONE: i64 = 7849;
const RIGHT_DEAD_ZONE: i64 = 8689;

/// The keys, VK_PAD_*, ascending. A set of keys is a `u32` with bit `i` for
/// `VK[i]`.
const VK: [u16; 32] = [
    0x5800, 0x5801, 0x5802, 0x5803, 0x5804, 0x5805, 0x5806, 0x5807, // A B X Y, RSHOULDER LSHOULDER, LTRIGGER RTRIGGER
    0x5810, 0x5811, 0x5812, 0x5813, 0x5814, 0x5815, 0x5816, 0x5817, // DPAD_*, START BACK, LTHUMB_PRESS RTHUMB_PRESS
    0x5820, 0x5821, 0x5822, 0x5823, 0x5824, 0x5825, 0x5826, 0x5827, // LTHUMB_*, in the order `direction` gives
    0x5830, 0x5831, 0x5832, 0x5833, 0x5834, 0x5835, 0x5836, 0x5837, // RTHUMB_*, the same
];

/// The buttons behind the first keys of [`VK`]; the triggers have none. The
/// guide button is no key.
const BUTTONS: [u16; 16] = [
    button::A,
    button::B,
    button::X,
    button::Y,
    button::RIGHT_SHOULDER,
    button::LEFT_SHOULDER,
    0,
    0,
    button::UP,
    button::DOWN,
    button::LEFT,
    button::RIGHT,
    button::START,
    button::BACK,
    button::LEFT_THUMB,
    button::RIGHT_THUMB,
];
const LEFT_TRIGGER: u32 = 6;
const RIGHT_TRIGGER: u32 = 7;
const LEFT_STICK: u32 = 16;
const RIGHT_STICK: u32 = 24;

/// The keys held in a state.
fn held(pad: &Gamepad) -> u32 {
    let mut keys = 0;
    for (i, &b) in BUTTONS.iter().enumerate() {
        keys |= u32::from(pad.buttons & b != 0) << i;
    }
    keys |= u32::from(pad.left_trigger > TRIGGER_THRESHOLD) << LEFT_TRIGGER;
    keys |= u32::from(pad.right_trigger > TRIGGER_THRESHOLD) << RIGHT_TRIGGER;
    keys |= direction(pad.left_x, pad.left_y, LEFT_DEAD_ZONE) << LEFT_STICK;
    keys | direction(pad.right_x, pad.right_y, RIGHT_DEAD_ZONE) << RIGHT_STICK
}

/// The direction a stick points in, as one bit in the order of the key
/// codes (up, down, right, left, up-left, up-right, down-right, down-left),
/// or 0 inside the dead zone. Each has the 45 degrees around it.
fn direction(x: i16, y: i16, dead_zone: i64) -> u32 {
    let (x, y) = (i64::from(x), i64::from(y));
    if x * x + y * y <= dead_zone * dead_zone {
        return 0;
    }
    // Diagonal is more than 22.5 degrees off the nearer axis: short / long >
    // tan 22.5 = sqrt 2 - 1, so (short + long)^2 > 2 * long^2, which is exact.
    let (across, along) = (x.abs(), y.abs());
    let long = across.max(along);
    let diagonal = (across + along).pow(2) > 2 * long * long;
    let h = if diagonal || across > along { x.signum() } else { 0 };
    let v = if diagonal || along > across { y.signum() } else { 0 };
    1 << match (h, v) {
        (0, 1) => 0,
        (0, _) => 1,
        (1, 0) => 2,
        (_, 0) => 3,
        (-1, 1) => 4,
        (_, 1) => 5,
        (1, _) => 6,
        _ => 7,
    }
}

/// The key that repeats: its index in [`VK`], when its last event was told,
/// and how long after that the next is due.
#[derive(Clone, Copy, Debug)]
struct Repeating {
    key: u32,
    told_ms: u64,
    wait_ms: u64,
}

/// What XInputGetKeystroke has told about one controller. For one that is
/// gone, pass the state at rest: its keys come up.
#[derive(Clone, Default, Debug)]
pub struct Keys {
    /// The keys told as down.
    told: u32,
    repeating: Option<Repeating>,
}

impl Keys {
    pub const fn new() -> Self {
        Keys { told: 0, repeating: None }
    }

    /// The next event given the controller's state now: (VK_PAD_*, flags),
    /// or None. One event a call.
    pub fn next(&mut self, pad: &Gamepad, now_ms: u64) -> Option<(u16, u16)> {
        let held = held(pad);
        let (released, pressed) = (self.told & !held, held & !self.told);
        if released != 0 {
            let key = released.trailing_zeros();
            self.told &= !(1 << key);
            self.repeating = self.repeating.filter(|r| r.key != key);
            return Some((VK[key as usize], KEYUP));
        }
        if pressed != 0 {
            let key = pressed.trailing_zeros();
            self.told |= 1 << key;
            self.repeating = Some(Repeating { key, told_ms: now_ms, wait_ms: DELAY_MS });
            return Some((VK[key as usize], KEYDOWN));
        }
        // A clock that went back has no time passed: the key waits for it.
        let r = self.repeating.as_mut().filter(|r| now_ms.saturating_sub(r.told_ms) >= r.wait_ms)?;
        // The next is due from now, not from when this one was: no burst.
        (r.told_ms, r.wait_ms) = (now_ms, INTERVAL_MS);
        Some((VK[r.key as usize], KEYDOWN | REPEAT))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    const REST: Gamepad =
        Gamepad { buttons: 0, left_trigger: 0, right_trigger: 0, left_x: 0, left_y: 0, right_x: 0, right_y: 0 };
    const AGAIN: u16 = KEYDOWN | REPEAT;

    fn buttons(buttons: u16) -> Gamepad {
        Gamepad { buttons, ..REST }
    }
    fn left(left_x: i16, left_y: i16) -> Gamepad {
        Gamepad { left_x, left_y, ..REST }
    }
    fn right(right_x: i16, right_y: i16) -> Gamepad {
        Gamepad { right_x, right_y, ..REST }
    }

    /// Every event a state gives at one time.
    fn drain(keys: &mut Keys, pad: &Gamepad, now_ms: u64) -> Vec<(u16, u16)> {
        std::iter::from_fn(|| keys.next(pad, now_ms)).collect()
    }

    /// The state gives this key alone, down and then up.
    fn down_and_up(pad: &Gamepad, vk: u16) {
        let mut keys = Keys::new();
        assert_eq!(keys.told, 0);
        assert_eq!(drain(&mut keys, pad, 0), [(vk, KEYDOWN)], "{pad:?}");
        assert_ne!(keys.told, 0);
        assert_eq!(drain(&mut keys, &REST, 1), [(vk, KEYUP)], "{pad:?}");
        assert_eq!(keys.told, 0);
    }

    fn nothing(pad: &Gamepad) {
        let mut keys = Keys::new();
        assert_eq!(keys.next(pad, 0), None, "{pad:?}");
        assert_eq!(keys.told, 0);
    }

    #[test]
    fn codes_ascend() {
        assert!(VK.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn every_button() {
        for (b, vk) in [
            (button::A, 0x5800),
            (button::B, 0x5801),
            (button::X, 0x5802),
            (button::Y, 0x5803),
            (button::RIGHT_SHOULDER, 0x5804),
            (button::LEFT_SHOULDER, 0x5805),
            (button::UP, 0x5810),
            (button::DOWN, 0x5811),
            (button::LEFT, 0x5812),
            (button::RIGHT, 0x5813),
            (button::START, 0x5814),
            (button::BACK, 0x5815),
            (button::LEFT_THUMB, 0x5816),
            (button::RIGHT_THUMB, 0x5817),
        ] {
            down_and_up(&buttons(b), vk);
        }
    }

    #[test]
    fn guide_is_no_key() {
        nothing(&buttons(button::GUIDE));
        down_and_up(&buttons(button::GUIDE | button::A), 0x5800);
    }

    #[test]
    fn triggers_above_the_threshold() {
        for value in [31, 255] {
            down_and_up(&Gamepad { left_trigger: value, ..REST }, 0x5806);
            down_and_up(&Gamepad { right_trigger: value, ..REST }, 0x5807);
        }
        nothing(&Gamepad { left_trigger: 30, right_trigger: 30, ..REST });
        let mut keys = Keys::new();
        assert_eq!(keys.next(&Gamepad { left_trigger: 31, ..REST }, 0), Some((0x5806, KEYDOWN)));
        assert_eq!(keys.next(&Gamepad { left_trigger: 30, ..REST }, 0), Some((0x5806, KEYUP)));
    }

    #[test]
    fn dead_zones_are_round() {
        nothing(&left(7849, 0));
        nothing(&left(0, -7849));
        nothing(&left(5550, 5550));
        down_and_up(&left(7850, 0), 0x5822);
        down_and_up(&left(0, -7850), 0x5821);
        down_and_up(&left(5551, 5551), 0x5825);
        nothing(&right(-8689, 0));
        nothing(&right(0, 8689));
        nothing(&right(-6144, -6144));
        down_and_up(&right(-8690, 0), 0x5833);
        down_and_up(&right(0, 8690), 0x5830);
        down_and_up(&right(-6145, -6145), 0x5837);
    }

    /// Both sticks at a point, by the direction's place in the key codes.
    fn points(x: i16, y: i16, place: u16) {
        down_and_up(&left(x, y), 0x5820 + place);
        down_and_up(&right(x, y), 0x5830 + place);
    }

    #[test]
    fn eight_directions() {
        let centres =
            [(0, 1, 0), (0, -1, 1), (1, 0, 2), (-1, 0, 3), (-1, 1, 4), (1, 1, 5), (1, -1, 6), (-1, -1, 7)];
        for (x, y, place) in centres {
            points(x * 20000, y * 20000, place);
            points(x * i16::MAX, y * i16::MAX, place);
        }
    }

    #[test]
    fn sector_borders() {
        // 20000 * tan 22.5 = 8284.27.
        for (x, y, straight, diagonal) in [(1, 1, 2, 5), (1, -1, 2, 6), (-1, 1, 3, 4), (-1, -1, 3, 7)] {
            points(x * 20000, y * 8284, straight);
            points(x * 20000, y * 8285, diagonal);
        }
        for (x, y, straight, diagonal) in [(1, 1, 0, 5), (-1, 1, 0, 4), (1, -1, 1, 6), (-1, -1, 1, 7)] {
            points(x * 8284, y * 20000, straight);
            points(x * 8285, y * 20000, diagonal);
        }
    }

    #[test]
    fn far_corners() {
        const MIN: i16 = i16::MIN;
        const MAX: i16 = i16::MAX;
        for (x, y, place) in
            [(MIN, MIN, 7), (MIN, MAX, 4), (MAX, MIN, 6), (MAX, MAX, 5), (MIN, 0, 3), (0, MIN, 1)]
        {
            points(x, y, place);
        }
    }

    #[test]
    fn one_change_a_call_in_order() {
        let mut keys = Keys::new();
        let before =
            Gamepad { buttons: button::Y | button::BACK, right_trigger: 200, left_y: 30000, right_x: 30000, ..REST };
        let down = [0x5803, 0x5807, 0x5815, 0x5820, 0x5832].map(|vk| (vk, KEYDOWN));
        assert_eq!(drain(&mut keys, &before, 0), down);
        // BACK and the right stick stay; the left stick turns.
        let after = Gamepad { buttons: button::BACK | button::A | button::UP, left_x: 30000, right_x: 30000, ..REST };
        let want = [
            (0x5803, KEYUP),
            (0x5807, KEYUP),
            (0x5820, KEYUP),
            (0x5800, KEYDOWN),
            (0x5810, KEYDOWN),
            (0x5822, KEYDOWN),
        ];
        assert_eq!(drain(&mut keys, &after, 10), want);
        let up = [0x5800, 0x5810, 0x5815, 0x5822, 0x5832].map(|vk| (vk, KEYUP));
        assert_eq!(drain(&mut keys, &REST, 20), up);
        assert_eq!(keys.told, 0);
    }

    #[test]
    fn only_the_state_now_counts() {
        let mut keys = Keys::new();
        keys.next(&buttons(button::A | button::B), 0);
        // B went before its press was told: nothing of it shows.
        assert_eq!(drain(&mut keys, &buttons(button::A), 1), []);
        assert_eq!(drain(&mut keys, &REST, 2), [(0x5800, KEYUP)]);
    }

    #[test]
    fn repeats_on_time() {
        let (mut keys, a) = (Keys::new(), buttons(button::A));
        assert_eq!(keys.next(&a, 1000), Some((0x5800, KEYDOWN)));
        let told: Vec<u64> = (1000..=1750).filter(|&t| keys.next(&a, t) == Some((0x5800, AGAIN))).collect();
        assert_eq!(told, [1400, 1500, 1600, 1700]);
    }

    #[test]
    fn no_burst_after_a_pause() {
        let (mut keys, a) = (Keys::new(), buttons(button::A));
        keys.next(&a, 0);
        assert_eq!(drain(&mut keys, &a, 5050), [(0x5800, AGAIN)]);
        assert_eq!(keys.next(&a, 5149), None);
        assert_eq!(drain(&mut keys, &a, 5150), [(0x5800, AGAIN)]);
    }

    #[test]
    fn the_last_pressed_repeats() {
        let (mut keys, both) = (Keys::new(), buttons(button::A | button::B));
        keys.next(&buttons(button::B), 0);
        // A's press starts the wait again, for A.
        assert_eq!(keys.next(&both, 399), Some((0x5800, KEYDOWN)));
        assert_eq!(keys.next(&both, 798), None);
        assert_eq!(drain(&mut keys, &both, 799), [(0x5800, AGAIN)]);
        // Another key's release leaves A's times alone, and goes first.
        assert_eq!(drain(&mut keys, &buttons(button::A), 899), [(0x5801, KEYUP), (0x5800, AGAIN)]);
    }

    #[test]
    fn a_release_stops_repeats() {
        let (mut keys, b) = (Keys::new(), buttons(button::B));
        keys.next(&b, 0);
        keys.next(&buttons(button::A | button::B), 10);
        assert_eq!(keys.next(&b, 20), Some((0x5800, KEYUP)));
        // B is still held, but does not take over.
        assert_eq!(drain(&mut keys, &b, 100_000), []);
        assert_ne!(keys.told, 0);
        assert_eq!(keys.next(&buttons(button::B | button::X), 100_000), Some((0x5802, KEYDOWN)));
        assert_eq!(keys.next(&buttons(button::B | button::X), 100_400), Some((0x5802, AGAIN)));
    }

    #[test]
    fn any_clock() {
        let (mut keys, a) = (Keys::new(), buttons(button::A));
        assert_eq!(keys.next(&a, u64::MAX), Some((0x5800, KEYDOWN)));
        assert_eq!(keys.next(&a, u64::MAX), None);
        assert_eq!(keys.next(&a, 0), None);
        assert_eq!(keys.next(&REST, 0), Some((0x5800, KEYUP)));
        assert_eq!(keys.next(&a, 0), Some((0x5800, KEYDOWN)));
        assert_eq!(drain(&mut keys, &a, u64::MAX), [(0x5800, AGAIN)]);
    }
}
