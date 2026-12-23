//! Verbs: the 28 bits of a command below the codec's address (7.3): the node
//! in bits 27:20, then either a 4-bit verb with 16 bits of payload or a
//! 12-bit verb with 8. Only the verbs this crate sends are here.

/// The highest node a verb reaches: bit 27 asks for indirect addressing,
/// which the specification leaves undefined (7.1.2).
pub const LAST_NODE: u8 = 127;

/// A command for one codec, without the codec's address (bits 31:28).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Verb(u32);

/// Which of a widget's amplifiers a verb is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Output,
    /// The amplifier of one input: its place in the connection list, 0 to
    /// 15 (the field has four bits).
    Input(u8),
}

impl Verb {
    /// A 12-bit verb with 8 bits of payload.
    const fn short(node: u8, verb: u32, payload: u8) -> Verb {
        Verb(((node & LAST_NODE) as u32) << 20 | verb << 8 | payload as u32)
    }

    /// A 4-bit verb with 16 bits of payload.
    const fn long(node: u8, verb: u32, payload: u16) -> Verb {
        Verb(((node & LAST_NODE) as u32) << 20 | verb << 16 | payload as u32)
    }

    /// Bits 27:0 of the command; bits 31:28 are 0.
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Reads a parameter, one of [`parameter`] (7.3.3.1).
    pub const fn parameter(node: u8, id: u8) -> Verb {
        Verb::short(node, 0xF00, id)
    }

    /// Chooses the input of a widget with several (7.3.3.2).
    pub const fn select(node: u8, index: u8) -> Verb {
        Verb::short(node, 0x701, index)
    }

    /// Reads four short or two long connection list entries (7.3.3.3).
    pub const fn connections(node: u8, index: u8) -> Verb {
        Verb::short(node, 0xF02, index)
    }

    /// Sets both channels of an amplifier (7.3.3.7).
    pub const fn set_amplifier(node: u8, side: Side, mute: bool, gain: u8) -> Verb {
        const BOTH_CHANNELS: u16 = 1 << 13 | 1 << 12;
        let side = match side {
            Side::Output => 1 << 15,
            Side::Input(index) => 1 << 14 | ((index & 15) as u16) << 8,
        };
        Verb::long(node, 0x3, side | BOTH_CHANNELS | (mute as u16) << 7 | (gain & 0x7F) as u16)
    }

    /// Sets a converter's format (7.3.3.8).
    pub const fn set_format(node: u8, word: u16) -> Verb {
        Verb::long(node, 0x2, word)
    }

    /// Sets bits 7:0 of a digital converter's control (7.3.3.9).
    pub const fn set_digital(node: u8, bits: u8) -> Verb {
        Verb::short(node, 0x70D, bits)
    }

    /// Reads a node's power state, see [`power`] (7.3.3.10).
    pub const fn power_state(node: u8) -> Verb {
        Verb::short(node, 0xF05, 0)
    }

    pub const fn set_power_state(node: u8, state: u8) -> Verb {
        Verb::short(node, 0x705, state & 15)
    }

    /// Puts a converter on a stream, from this channel on (7.3.3.11).
    pub const fn set_stream(node: u8, stream: u8, channel: u8) -> Verb {
        Verb::short(node, 0x706, stream << 4 | channel & 15)
    }

    /// Sets a pin's control, bits of [`pin`] (7.3.3.13).
    pub const fn set_pin(node: u8, bits: u8) -> Verb {
        Verb::short(node, 0x707, bits)
    }

    /// Turns on unsolicited responses with a tag of 6 bits (7.3.3.14).
    pub const fn enable_unsolicited(node: u8, tag: u8) -> Verb {
        Verb::short(node, 0x708, 1 << 7 | tag & 0x3F)
    }

    /// Reads a pin's sense: bit 31 is presence (7.3.3.15).
    pub const fn pin_sense(node: u8) -> Verb {
        Verb::short(node, 0xF09, 0)
    }

    /// Reads left-right swap (bit 2), EAPD (bit 1) and BTL (bit 0) (7.3.3.16).
    pub const fn eapd(node: u8) -> Verb {
        Verb::short(node, 0xF0C, 0)
    }

    pub const fn set_eapd(node: u8, bits: u8) -> Verb {
        Verb::short(node, 0x70C, bits & 7)
    }

    /// Reads a pin's configuration default, see [`config`] (7.3.3.31).
    pub const fn configuration(node: u8) -> Verb {
        Verb::short(node, 0xF1C, 0)
    }

    /// Sets on how many data lines a converter listens; 0: one (7.3.3.32).
    pub const fn set_stripe(node: u8, bits: u8) -> Verb {
        Verb::short(node, 0x724, bits)
    }

    /// Sets how many channels a converter of more than two takes from its
    /// stream, less one (7.3.3.35).
    pub const fn set_channel_count(node: u8, less_one: u8) -> Verb {
        Verb::short(node, 0x72D, less_one)
    }

    /// Resets a function group; two in a row reset everything (7.3.3.33).
    pub const fn reset(node: u8) -> Verb {
        Verb::short(node, 0x7FF, 0)
    }
}

/// The tag of an unsolicited response (3.7).
pub fn unsolicited_tag(response: u32) -> u8 {
    (response >> 26) as u8
}

/// Parameters of [`Verb::parameter`] (7.3.4).
pub mod parameter {
    pub const VENDOR: u8 = 0x00;
    pub const REVISION: u8 = 0x02;
    pub const NODES: u8 = 0x04;
    pub const GROUP_TYPE: u8 = 0x05;
    pub const WIDGET: u8 = 0x09;
    pub const PCM: u8 = 0x0A;
    pub const FORMATS: u8 = 0x0B;
    pub const PIN: u8 = 0x0C;
    pub const INPUT_AMPLIFIER: u8 = 0x0D;
    pub const CONNECTIONS: u8 = 0x0E;
    pub const POWER_STATES: u8 = 0x0F;
    pub const OUTPUT_AMPLIFIER: u8 = 0x12;
}

/// Audio widget capabilities (7.3.4.6).
pub mod widget {
    pub const INPUT_AMPLIFIER: u32 = 1 << 1;
    pub const OUTPUT_AMPLIFIER: u32 = 1 << 2;
    pub const OWN_AMPLIFIERS: u32 = 1 << 3;
    pub const OWN_FORMATS: u32 = 1 << 4;
    pub const STRIPE: u32 = 1 << 5;
    pub const UNSOLICITED: u32 = 1 << 7;
    pub const CONNECTIONS: u32 = 1 << 8;
    pub const DIGITAL: u32 = 1 << 9;
    pub const POWER: u32 = 1 << 10;

    /// The widget's type, bits 23:20.
    pub const fn kind(capabilities: u32) -> u32 {
        capabilities >> 20 & 15
    }
    pub const CONVERTER: u32 = 0;
    pub const MIXER: u32 = 2;
    pub const SELECTOR: u32 = 3;
    pub const PIN: u32 = 4;
    pub const POWER_WIDGET: u32 = 5;

    /// The channels a widget has; bits 15:13 and 0 hold the count less one.
    pub const fn channels(capabilities: u32) -> u32 {
        ((capabilities >> 13 & 7) << 1 | capabilities & 1) + 1
    }
}

/// Pin capabilities (7.3.4.9), and the bits of a pin's control (7.3.3.13).
pub mod pin {
    pub const PRESENCE: u32 = 1 << 2;
    pub const HEADPHONE_DRIVE: u32 = 1 << 3;
    pub const OUTPUT: u32 = 1 << 4;
    pub const HDMI: u32 = 1 << 7;
    pub const EAPD: u32 = 1 << 16;
    pub const DISPLAY_PORT: u32 = 1 << 24;

    pub const OUT_ENABLE: u8 = 1 << 6;
    pub const HEADPHONE_ENABLE: u8 = 1 << 7;
}

/// The bits of [`Verb::eapd`] (7.3.3.16).
pub mod eapd {
    /// The external amplifier runs.
    pub const ON: u8 = 1 << 1;
}

/// A pin's configuration default (7.3.3.31).
pub mod config {
    /// How the pin is connected, bits 31:30.
    pub const fn connectivity(config: u32) -> u32 {
        config >> 30
    }
    pub const JACK: u32 = 0;
    pub const NOTHING: u32 = 1;

    /// What the pin is for, bits 23:20.
    pub const fn device(config: u32) -> u32 {
        config >> 20 & 15
    }
    pub const LINE_OUT: u32 = 0;
    pub const SPEAKER: u32 = 1;
    pub const HEADPHONES: u32 = 2;
    pub const SPDIF_OUT: u32 = 4;
    pub const DIGITAL_OUT: u32 = 5;

    /// The jack's circuit has no presence detection, whatever the pin says.
    pub const NO_PRESENCE: u32 = 1 << 8;

    pub const fn association(config: u32) -> u32 {
        config >> 4 & 15
    }
    pub const fn sequence(config: u32) -> u32 {
        config & 15
    }
}

/// Power states and the response of [`Verb::power_state`] (7.3.3.10).
pub mod power {
    pub const D0: u8 = 0;
    pub const D3: u8 = 3;
    /// The state asked for last is not possible at this time.
    pub const ERROR: u32 = 1 << 8;
    /// In the supported power states of a group: extended power states.
    pub const EPSS: u32 = 1 << 31;

    /// The state a node really is in.
    pub const fn actual(response: u32) -> u8 {
        (response >> 4 & 15) as u8
    }
}
