//! From the kernel's controller to what a program sees: packet numbers,
//! the neutral state of XInputEnable(FALSE), and capabilities.

use crate::{Battery, Capabilities, Gamepad, State, Vibration, button};

/// `XINPUT_DEVTYPE_GAMEPAD`.
const GAMEPAD: u8 = 1;
/// `XINPUT_CAPS_FFB_SUPPORTED`.
const CAPS_FFB: u16 = 1;
const BATTERY_WIRED: u8 = 1;
const BATTERY_FULL: u8 = 3;

/// What this program was last told about one controller.
///
/// The packet number is the program's own, not the kernel's: XInputEnable
/// changes the state a program sees without a report from the controller,
/// and a program that skips states with a known number must not miss that
/// (it would keep a button pressed).
pub struct View {
    packet: u32,
    kernel: u32,
    shown: Gamepad,
    enabled: bool,
}

impl View {
    pub const fn new() -> Self {
        Self { packet: 0, kernel: 0, shown: NEUTRAL, enabled: true }
    }

    /// What to show of `pad`, whose packet number in the kernel is `kernel`:
    /// the state, or a neutral one while XInput is not `enabled`. The packet
    /// number moves when the state does, and when it moved and came back
    /// between two calls.
    pub fn look(&mut self, kernel: u32, pad: Gamepad, enabled: bool) -> State {
        let shown = if enabled { pad } else { NEUTRAL };
        if shown != self.shown || (enabled && self.enabled && kernel != self.kernel) {
            self.packet = self.packet.wrapping_add(1);
        }
        (self.kernel, self.shown, self.enabled) = (kernel, shown, enabled);
        State { packet: self.packet, gamepad: shown }
    }
}

/// Nothing pressed, everything centred.
pub const NEUTRAL: Gamepad = Gamepad { buttons: 0, left_trigger: 0, right_trigger: 0, left_x: 0, left_y: 0, right_x: 0, right_y: 0 };

/// A controller's capabilities: each field holds the bits its value can
/// have. The kernel hands every axis over in 16 bits; motors have the 8
/// bits of an Xbox controller's. `tells_rumble`: versions before 1.4 have
/// no flag for it.
pub fn capabilities(subtype: u16, can_rumble: bool, tells_rumble: bool) -> Capabilities {
    let motor = if can_rumble { 0xFF } else { 0 };
    Capabilities {
        kind: GAMEPAD,
        subtype: subtype as u8,
        flags: if can_rumble && tells_rumble { CAPS_FFB } else { 0 },
        gamepad: Gamepad { buttons: !(button::GUIDE | 0x0800), left_trigger: 0xFF, right_trigger: 0xFF, left_x: -1, left_y: -1, right_x: -1, right_y: -1 },
        vibration: Vibration { left: motor, right: motor },
    }
}

/// The battery of a connected controller (`device` 0) or of its headset:
/// every controller is on a cable, and none has a headset.
pub fn battery(device: u8) -> Battery {
    if device == 0 { Battery { kind: BATTERY_WIRED, level: BATTERY_FULL } } else { Battery::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Gamepad = Gamepad { buttons: button::A, ..NEUTRAL };

    #[test]
    fn packets_move_only_with_the_state() {
        let mut v = View::new();
        let first = v.look(7, A, true);
        assert_eq!(first.gamepad, A);
        assert_eq!(v.look(7, A, true), first);
        let up = v.look(8, NEUTRAL, true);
        assert_ne!(up.packet, first.packet);
        // Pressed and released between two calls: the same state, another packet.
        let again = v.look(10, NEUTRAL, true);
        assert_eq!(again.gamepad, NEUTRAL);
        assert_ne!(again.packet, up.packet);
    }

    #[test]
    fn disabled_is_neutral_and_still() {
        let mut v = View::new();
        let on = v.look(1, A, true);
        let off = v.look(1, A, false);
        assert_eq!(off.gamepad, NEUTRAL);
        assert_ne!(off.packet, on.packet);
        assert_eq!(v.look(9, Gamepad { left_x: 5, ..A }, false), off);
        let back = v.look(9, A, true);
        assert_eq!(back.gamepad, A);
        assert_ne!(back.packet, off.packet);
    }

    #[test]
    fn disabling_a_neutral_pad_changes_nothing() {
        let mut v = View::new();
        let on = v.look(3, NEUTRAL, true);
        assert_eq!(v.look(3, NEUTRAL, false), on);
        assert_eq!(v.look(3, NEUTRAL, true), on);
    }

    #[test]
    fn packet_numbers_wrap() {
        let mut v = View { packet: u32::MAX, ..View::new() };
        assert_eq!(v.look(1, A, true).packet, 0);
    }

    #[test]
    fn what_a_gamepad_can_do() {
        let c = capabilities(1, true, true);
        assert_eq!((c.kind, c.subtype, c.flags, c.gamepad.buttons), (1, 1, 1, 0xF3FF));
        assert_eq!(c.vibration, Vibration { left: 0xFF, right: 0xFF });
        assert_eq!(capabilities(1, true, false).flags, 0);
        let still = capabilities(2, false, true);
        assert_eq!((still.subtype, still.flags, still.vibration), (2, 0, Vibration::default()));
        assert_eq!(battery(0), Battery { kind: 1, level: 3 });
        assert_eq!(battery(1), Battery { kind: 0, level: 0 });
    }
}
