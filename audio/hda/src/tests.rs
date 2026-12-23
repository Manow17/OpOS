//! Codecs written by hand from the specification, each opened and closed on
//! a simulated codec ([`sim`]) while a tracer ([`trace`]) works out from its
//! settings alone what can be heard where.

mod hostile;
mod random;
mod sim;
mod trace;

use crate::path::MAX_PATH;
use crate::verb::Side;
use crate::{Codec, Error, Format, Jacks, Kind, Output, Verb, Volume, rings_are_dead, unsolicited_tag};
use sim::*;
use trace::{Source, driven, heard, only, silent};

/// Devices of a configuration default (table 111).
const LINE: u32 = 0;
const SPEAKER: u32 = 1;
const HEADPHONES: u32 = 2;
const SPDIF: u32 = 4;
const MIC: u32 = 10;

fn cd() -> Format {
    Format::new(44_100, 16, 2).unwrap()
}

/// Reads a codec and gives its outputs; nothing may be heard after that.
#[track_caller]
fn read(sim: &mut Sim) -> Vec<Output> {
    let codec = Codec::read(sim).expect("a sound codec");
    assert_eq!(sim.faults, [""; 0]);
    silent(sim);
    codec.outputs()
}

/// Opens and closes every output after every other: only it must be heard,
/// at exactly 0 dB, and nothing once it is closed.
#[track_caller]
fn check(sim: &mut Sim) -> Vec<Output> {
    let outputs = read(sim);
    let after_each = outputs.iter().flat_map(|a| outputs.iter().flat_map(move |b| [a, b]));
    for (i, output) in after_each.enumerate() {
        let stream = (i % 15) as u8 + 1;
        output.open(sim, cd(), stream).expect("opens");
        assert_eq!(sim.faults, [""; 0]);
        only(sim, output.pin, output.converter, stream, 0);
        assert_eq!(sim.node(output.converter.into()).set.format, cd().word().into());
        let Volume { quietest, loudest, step } = output.volume;
        for value in [quietest, quietest / 2, loudest, -step, 0] {
            let set = output.set_volume(sim, value);
            assert!((set - value).abs() * 2 <= step, "asked for {value}, got {set}");
            only(sim, output.pin, output.converter, stream, set);
        }
        output.close(sim);
        assert_eq!(sim.faults, [""; 0]);
        silent(sim);
        let converter = &sim.node(output.converter.into()).set;
        assert_eq!((converter.stream >> 4, converter.digital), (0, 0));
    }
    outputs
}

/// (kind, pin, converter) of each output.
fn routes(outputs: &[Output]) -> Vec<(Kind, u8, u8)> {
    outputs.iter().map(|o| (o.kind, o.pin, o.converter)).collect()
}

#[test]
fn verbs_are_the_specifications() {
    let amplifier = |side, mute| Verb::set_amplifier(0x14, side, mute, 0x2A).bits();
    let known = [
        (Verb::parameter(0x14, 0x09).bits(), 0x014F_0009), // table 72
        (Verb::select(0x14, 3).bits(), 0x0147_0103),       // table 73
        (Verb::connections(0x14, 4).bits(), 0x014F_0204),  // table 74
        (amplifier(Side::Output, false), 0x0143_B02A),     // figure 64
        (amplifier(Side::Output, true), 0x0143_B0AA),
        (amplifier(Side::Input(5), false), 0x0143_752A),
        (amplifier(Side::Input(15), true), 0x0143_7FAA),
        (Verb::set_format(0x02, 0x4011).bits(), 0x0022_4011), // table 79
        (Verb::set_digital(0x02, 1).bits(), 0x0027_0D01),     // table 81
        (Verb::power_state(0x01).bits(), 0x001F_0500),        // table 82
        (Verb::set_power_state(0x01, 3).bits(), 0x0017_0503),
        (Verb::set_stream(0x02, 5, 0).bits(), 0x0027_0650), // table 85
        (Verb::set_stream(0x02, 15, 1).bits(), 0x0027_06F1),
        (Verb::set_pin(0x14, 0xC0).bits(), 0x0147_07C0), // table 87
        (Verb::enable_unsolicited(0x14, 0x2A).bits(), 0x0147_08AA), // table 90
        (Verb::pin_sense(0x14).bits(), 0x014F_0900),     // table 92
        (Verb::eapd(0x14).bits(), 0x014F_0C00),          // table 93
        (Verb::set_eapd(0x14, 2).bits(), 0x0147_0C02),
        (Verb::configuration(0x14).bits(), 0x014F_1C00), // table 108
        (Verb::set_stripe(0x02, 0).bits(), 0x0027_2400), // table 115
        (Verb::reset(0x01).bits(), 0x0017_FF00),         // table 116
        (Verb::set_channel_count(0x02, 1).bits(), 0x0027_2D01), // table 124
        (Verb::parameter(127, 0x12).bits(), 0x07FF_0012),
        // Payloads too large never reach the fields beside them.
        (Verb::parameter(255, 0).bits(), 0x07FF_0000),
        (Verb::set_amplifier(0x14, Side::Input(16), false, 0xFF).bits(), 0x0143_707F),
        (Verb::enable_unsolicited(0x14, 0xFF).bits(), 0x0147_08BF),
    ];
    for (i, (made, right)) in known.into_iter().enumerate() {
        assert_eq!(made, right, "verb {i}: {made:07x}, not {right:07x}");
    }
    // Figure 7: the tag in bits 31:26, the sub tag below it.
    assert_eq!(unsolicited_tag(0xABE0_0003), 0x2A);
    assert_eq!(unsolicited_tag(0x03FF_FFFF), 0);
    assert_eq!(unsolicited_tag(u32::MAX), 63);
}

#[test]
fn format_words() {
    // Table 53 by hand: base, multiple and divisor of each rate.
    let rates = [
        (8_000, 0x0500),
        (11_025, 0x4300),
        (16_000, 0x0200),
        (22_050, 0x4100),
        (32_000, 0x0A00),
        (44_100, 0x4000),
        (48_000, 0x0000),
        (88_200, 0x4800),
        (96_000, 0x0800),
        (176_400, 0x5800),
        (192_000, 0x1800),
    ];
    for (rate, base) in rates {
        for (bits, size, bytes) in [(16, 0x10, 2), (24, 0x30, 4), (32, 0x40, 4)] {
            for channels in 1..=16 {
                let format = Format::new(rate, bits, channels).unwrap();
                assert_eq!(u32::from(format.word()), base | size | (channels - 1), "{rate} {bits} {channels}");
                assert_eq!(format.frame_bytes(), bytes * channels);
                assert_eq!(format.channels(), channels);
            }
        }
        // The word says the rate: base times multiple by divisor.
        let hz = if base & 0x4000 != 0 { 44_100 } else { 48_000 };
        assert_eq!(hz * ((base >> 11 & 7) + 1) / ((base >> 8 & 7) + 1), rate);
    }
    for (rate, bits, channels) in [
        (48_000, 16, 0),
        (48_000, 16, 17),
        (48_000, 0, 2),
        (48_000, 8, 2),
        (48_000, 33, 2),
        (0, 16, 2),
        (47_999, 16, 2),
        (384_000, 16, 2),
        (u32::MAX, u32::MAX, u32::MAX),
    ] {
        assert_eq!(Format::new(rate, bits, channels), None, "{rate} {bits} {channels}");
    }
}

/// The codec of one converter and one pin whose answers were measured: 1 dB
/// steps up to 0x4A, which is 0 dB, and a mute.
#[test]
fn measured_codec() {
    let mut sim = Sim::new();
    let dac = sim.widget(0, STEREO | OWN_FORMAT, &[]);
    sim.amplifier(dac, OUT_AMP, 3, 0x4A, 0x4A);
    sim.node(dac).parameters[0x0A] = 0x0002_01E0;
    sim.node(dac).parameters[0x0B] = 1;
    sim.pin(0, OUT, config(0, LINE, 1, 0), &[dac]);
    assert_eq!(sim.nodes[2].parameters[0x12], 0x8003_4A4A);

    let outputs = check(&mut sim);
    assert_eq!(routes(&outputs), [(Kind::Line, 3, 2)]);
    let output = &outputs[0];
    assert_eq!(output.volume, Volume { quietest: -7400, loudest: 0, step: 100 });
    assert!(output.plays(48_000, 16) && output.plays(44_100, 16) && output.plays(96_000, 16));
    assert!(!output.plays(48_000, 24) && !output.plays(48_000, 32) && !output.plays(192_000, 16));

    output.open(&mut sim, cd(), 1).unwrap();
    for (asked, given, gain) in [
        (0, 0, 0x4A),
        (1, 0, 0x4A),
        (i32::MAX, 0, 0x4A),
        (-49, 0, 0x4A),
        (-50, -100, 0x49), // halfway: the quieter one
        (-51, -100, 0x49),
        (-100, -100, 0x49),
        (-7349, -7300, 1),
        (-7400, -7400, 0),
        (i32::MIN, -7400, 0),
    ] {
        assert_eq!(output.set_volume(&mut sim, asked), given, "asked for {asked}");
        assert_eq!(sim.node(dac).set.output, [(false, gain); 2]);
        only(&sim, 3, 2, 1, given);
    }
    // Every answer to a wrong request, and that it changes nothing.
    let before = sim.verbs;
    assert_eq!(output.open(&mut sim, cd(), 0), Err(Error::Stream));
    assert_eq!(output.open(&mut sim, cd(), 16), Err(Error::Stream));
    for (rate, bits, channels) in [(48_000, 24, 2), (192_000, 16, 2), (48_000, 16, 1), (48_000, 16, 6)] {
        let format = Format::new(rate, bits, channels).unwrap();
        assert_eq!(output.open(&mut sim, format, 1), Err(Error::Format));
    }
    assert_eq!(sim.verbs, before);
}

#[test]
fn no_amplifier_at_all() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    sim.pin(0, OUT, config(2, SPEAKER, 1, 0), &[dac]);
    let outputs = check(&mut sim);
    assert_eq!(outputs[0].volume, Volume::default());
    outputs[0].open(&mut sim, cd(), 1).unwrap();
    let before = sim.verbs;
    assert_eq!(outputs[0].set_volume(&mut sim, -1000), 0);
    assert_eq!(sim.verbs, before);
}

#[test]
fn amplifier_at_the_pin_only() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let pin = sim.pin(0, OUT | IN, config(0, LINE, 1, 0), &[dac]);
    sim.amplifier(pin, OUT_AMP, 1, 100, 80);
    // The pin's input amplifier is for what comes in: not touched.
    sim.amplifier(pin, IN_AMP, 39, 3, 0);
    let outputs = check(&mut sim);
    assert_eq!(outputs[0].volume, Volume { quietest: -4000, loudest: 1000, step: 50 });
}

#[test]
fn amplifiers_at_a_mixers_inputs_only() {
    let mut sim = Sim::new();
    let (a, b) = (sim.converter(), sim.converter());
    let mic = sim.pin(0, IN, config(0, MIC, 3, 0), &[]);
    let mixer = sim.widget(2, STEREO, &[mic, b, a]);
    sim.amplifier(mixer, IN_AMP, 5, 31, 23);
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[mixer]);
    let outputs = check(&mut sim);
    assert_eq!(routes(&outputs), [(Kind::Line, pin as u8, b as u8)]);
    assert_eq!(outputs[0].volume, Volume { quietest: -3450, loudest: 1200, step: 150 });
    // Even with the microphone on (a recording program) only the stream is
    // heard: its input is muted, not just its pin off.
    outputs[0].open(&mut sim, cd(), 7).unwrap();
    sim.node(mic).set.pin = 0x20;
    sim.node(a).set.stream = 0x20;
    only(&sim, pin as u8, b as u8, 7, 0);
}

#[test]
fn a_mixer_without_amplifiers() {
    let mut sim = Sim::new();
    let mic = sim.pin(POWER, IN, config(0, MIC, 3, 0), &[]);
    let dac = sim.converter();
    let other = sim.converter();
    let mixer = sim.widget(2, STEREO, &[mic, dac, other]);
    sim.amplifier(mixer, OUT_AMP, 3, 64, 64);
    sim.pin(0, OUT, config(2, SPEAKER, 1, 0), &[mixer]);
    let outputs = check(&mut sim);
    assert_eq!(outputs[0].volume.quietest, -6400);
}

#[test]
fn a_selector_with_an_amplifier() {
    let mut sim = Sim::new();
    let mic = sim.pin(0, IN, config(0, MIC, 3, 0), &[]);
    let dac = sim.converter();
    let selector = sim.widget(3, STEREO, &[mic, dac]);
    sim.amplifier(selector, OUT_AMP, 2, 0x57, 0x57);
    sim.amplifier(selector, IN_AMP, 39, 3, 0);
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[selector]);
    let outputs = check(&mut sim);
    // The input amplifier only makes louder: no use as a volume.
    assert_eq!(outputs[0].volume, Volume { quietest: -0x57 * 75, loudest: 0, step: 75 });
    assert_eq!(outputs[0].pin, pin as u8);
}

#[test]
fn the_volume_is_the_amplifier_that_goes_lowest() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    sim.amplifier(dac, OUT_AMP, 3, 30, 30);
    let mixer = sim.widget(2, STEREO, &[dac]);
    sim.amplifier(mixer, IN_AMP, 3, 127, 20); // wide, but mostly upwards
    sim.amplifier(mixer, OUT_AMP, 3, 0, 0); // fixed
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[mixer]);
    sim.amplifier(pin, OUT_AMP, 1, 60, 60); // as low, but behind the first
    let outputs = check(&mut sim);
    assert_eq!(outputs[0].volume, Volume { quietest: -3000, loudest: 0, step: 100 });
    outputs[0].open(&mut sim, cd(), 1).unwrap();
    outputs[0].set_volume(&mut sim, -700);
    assert_eq!(sim.node(dac).set.output[0], (false, 23));
}

#[test]
fn group_defaults_and_own_parameters() {
    let mut sim = Sim::new();
    sim.nodes[1].parameters[0x12] = 1 << 31 | 1 << 16 | 40 << 8 | 40;
    sim.nodes[1].parameters[0x0D] = 1 << 31 | 7 << 16 | 10 << 8 | 5;
    // All from the group.
    let plain = sim.widget(0, STEREO | OUT_AMP, &[]);
    // Its own rates; formats not given, so the group's.
    let own = sim.widget(0, STEREO | OUT_AMP | OWN_FORMAT, &[]);
    sim.node(own).parameters[0x0A] = 0x000A_0060;
    // Its own zero parameters: again the group's.
    let empty = sim.widget(0, STEREO | OWN_FORMAT, &[]);
    // Only compressed formats: never used.
    let ac3 = sim.widget(0, STEREO | OWN_FORMAT, &[]);
    sim.node(ac3).parameters[0x0B] = 4;
    // Takes nothing we could send: 8 bits.
    let bytes = sim.widget(0, STEREO | OWN_FORMAT, &[]);
    sim.node(bytes).parameters[0x0A] = 0x0001_0040;
    let mixer = sim.widget(2, STEREO | IN_AMP, &[ac3, plain]);
    sim.pin(0, OUT, config(0, LINE, 1, 0), &[mixer]);
    sim.pin(0, OUT, config(0, LINE, 2, 0), &[ac3, bytes, own]);
    sim.pin(0, OUT, config(0, LINE, 3, 0), &[empty]);
    sim.pin(0, OUT, config(0, LINE, 4, 0), &[ac3, bytes]);
    let outputs = check(&mut sim.clone());
    let converters: Vec<_> = outputs.iter().map(|o| u32::from(o.converter)).collect();
    assert_eq!(converters, [plain, own, empty]);
    assert_eq!(outputs[0].volume, Volume { quietest: -2000, loudest: 0, step: 50 });
    // Bits of the PCM parameter against rates and sizes (table 139).
    for (i, rate) in [32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000].into_iter().enumerate() {
        for (bits, bit) in [(16, 17), (24, 19), (32, 20)] {
            for output in &outputs {
                let pcm = if u32::from(output.converter) == own { 0x000A_0060 } else { PCM };
                assert_eq!(output.plays(rate, bits), pcm >> (4 + i) & pcm >> bit & 1 != 0, "{rate} {bits}");
            }
        }
    }
    // A group that knows no PCM leaves only the converter that does.
    sim.nodes[1].parameters[0x0B] = 0;
    sim.node(own).parameters[0x0B] = 1;
    assert_eq!(routes(&check(&mut sim)), [(Kind::Line, 9, own as u8)]);
}

#[test]
fn chains_of_selectors_and_the_shortest_path() {
    let mut sim = Sim::new();
    let (far, near) = (sim.converter(), sim.converter());
    let mut chain = far;
    for _ in 0..MAX_PATH - 2 {
        chain = sim.widget(3, STEREO | POWER, &[0x7F, chain]);
        sim.amplifier(chain, OUT_AMP, 3, 10, 7);
    }
    // The longest path taken, through every selector's second input.
    let line = sim.pin(0, OUT, config(0, LINE, 1, 0), &[chain]);
    let outputs = check(&mut sim);
    assert_eq!(routes(&outputs), [(Kind::Line, line as u8, far as u8)]);
    // One selector more is too far.
    let longer = sim.widget(3, STEREO, &[chain]);
    sim.pin(0, OUT, config(0, LINE, 2, 0), &[longer]);
    assert_eq!(check(&mut sim).len(), 1);
    // With a converter nearby that one is taken, though last in the list.
    let one = sim.widget(3, STEREO, &[longer, near]);
    let pin = sim.pin(0, OUT, config(0, LINE, 3, 0), &[chain, longer, one]);
    assert_eq!(routes(&check(&mut sim))[1], (Kind::Line, pin as u8, near as u8));
}

/// A laptop: speaker and headphones that can both use either of two
/// converters through mixers, a microphone in every mix, power control and
/// external amplifiers.
fn laptop() -> Sim {
    let mut sim = Sim::new();
    let (a, b) = (sim.widget(0, STEREO | POWER, &[]), sim.widget(0, STEREO | POWER, &[]));
    for dac in [a, b] {
        sim.amplifier(dac, OUT_AMP, 2, 0x57, 0x57);
    }
    let mic = sim.pin(POWER | UNSOL, IN | PRESENCE, config(0, MIC, 3, 0), &[]);
    let first = sim.widget(2, STEREO | POWER, &[a, mic]);
    let second = sim.widget(2, STEREO | POWER, &[mic, b, a]);
    for mixer in [first, second] {
        sim.amplifier(mixer, IN_AMP, 0, 0, 0);
    }
    let speaker = sim.pin(POWER, OUT | EAPD, config(2, SPEAKER, 1, 0), &[first, second]);
    let jack = OUT | IN | EAPD | HP_DRIVE | PRESENCE;
    let phones = sim.pin(POWER | UNSOL, jack, config(0, HEADPHONES, 2, 0), &[first, second]);
    for pin in [speaker, phones] {
        sim.amplifier(pin, OUT_AMP, 0, 0, 0);
    }
    sim
}

#[test]
fn speaker_and_headphones() {
    let mut sim = laptop();
    let outputs = check(&mut sim);
    // Each its own converter, as there are two at the same distance.
    assert_eq!(routes(&outputs), [(Kind::Speaker, 7, 2), (Kind::Headphones, 8, 3)]);
    let [speaker, phones] = &outputs[..] else { panic!() };
    assert!(!speaker.senses() && phones.senses());
    // The jack listens on while closed; what need not is asleep.
    assert_eq!((2..=8).map(|n| sim.state(n)).collect::<Vec<_>>(), [3, 3, 0, 3, 3, 3, 0]);
    phones.open(&mut sim, cd(), 1).unwrap();
    assert!(driven(&sim, 8));
    phones.close(&mut sim);
    assert!(!driven(&sim, 8));
    speaker.open(&mut sim, cd(), 1).unwrap();
    assert_eq!(sim.node(7).set.pin, 0x40);
}

#[test]
fn one_converter_for_two_outputs() {
    let mut sim = Sim::new();
    let dac = sim.widget(0, STEREO | POWER, &[]);
    let selector = sim.widget(3, STEREO | POWER, &[dac]);
    sim.amplifier(selector, OUT_AMP, 3, 80, 80);
    sim.pin(POWER, OUT | HP_DRIVE, config(0, HEADPHONES, 1, 5), &[selector]);
    sim.pin(POWER, OUT, config(2, SPEAKER, 1, 0), &[selector]);
    let outputs = check(&mut sim);
    assert_eq!(routes(&outputs), [(Kind::Speaker, 5, 2), (Kind::Headphones, 4, 2)]);
}

#[test]
fn which_pins_are_outputs_and_their_order() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let digital = sim.widget(0, STEREO | DIGITAL, &[]);
    let list = &[dac][..];
    // The order asked for is not the order of the nodes.
    let spdif = sim.pin(DIGITAL, OUT, config(0, SPDIF, 4, 0), &[digital]);
    let rear = sim.pin(0, OUT, config(0, LINE, 2, 1), list);
    let unset = sim.pin(0, OUT, config(0, LINE, 0, 0), list);
    let front = sim.pin(0, OUT, config(0, LINE, 2, 0), list);
    let front_phones = sim.pin(0, OUT, config(0, HEADPHONES, 2, 9), list);
    let lone = sim.pin(0, OUT, config(0, LINE, 15, 0), list);
    let lone_too = sim.pin(0, OUT, config(0, LINE, 15, 0), list);
    let first = sim.pin(0, OUT, config(0, LINE, 1, 7), list);
    let speaker = sim.pin(0, OUT, config(3, SPEAKER, 9, 0), list);
    // None of these.
    sim.pin(0, OUT, config(1, SPEAKER, 1, 0), list); // not connected
    sim.pin(0, IN, config(0, LINE, 1, 0), list); // no output
    sim.pin(0, OUT, config(0, MIC, 1, 0), list);
    sim.pin(DIGITAL, OUT | HDMI, config(0, 5, 5, 0), &[digital]);
    sim.pin(DIGITAL, OUT | DP, config(0, 5, 6, 0), &[digital]);
    sim.pin(0, OUT, config(0, LINE, 5, 0), &[digital]); // analog pin, digital converter
    sim.pin(DIGITAL, OUT, config(0, SPDIF, 6, 0), list); // and the reverse
    let outputs = check(&mut sim);
    let pins: Vec<_> = outputs.iter().map(|o| u32::from(o.pin)).collect();
    assert_eq!(pins, [speaker, front_phones, first, front, lone, lone_too, unset, spdif]);
    assert!(!pins.contains(&rear));
    // Without its front pin the association's next one stands for it.
    sim.node(front).config = config(1, LINE, 2, 0);
    let pins: Vec<_> = check(&mut sim).iter().map(|o| u32::from(o.pin)).collect();
    assert_eq!(pins, [speaker, front_phones, first, rear, lone, lone_too, unset, spdif]);
}

#[test]
fn digital_output() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let eight_channels = 3 << 13;
    let digital = sim.widget(0, STEREO | DIGITAL | STRIPE | POWER | eight_channels, &[]);
    let selector = sim.widget(3, STEREO | DIGITAL, &[dac, digital]);
    sim.pin(DIGITAL, OUT, config(0, SPDIF, 1, 0), &[dac, selector]);
    let outputs = check(&mut sim);
    assert_eq!(routes(&outputs), [(Kind::Digital, 5, 3)]);
    // 32 bits would be raw S/PDIF subframes (7.3.3.9).
    assert!(outputs[0].plays(48_000, 24) && !outputs[0].plays(48_000, 32));
    assert_eq!(outputs[0].open(&mut sim, Format::new(48_000, 32, 2).unwrap(), 1), Err(Error::Format));
    outputs[0].open(&mut sim, cd(), 1).unwrap();
    let set = &sim.node(digital).set;
    assert_eq!((set.digital, set.stripe, set.channels), (1, 0, 1));
}

#[test]
fn mono_widgets() {
    let mut sim = Sim::new();
    // A mono converter is no use; a mono pin plays the left channel.
    let mono = sim.widget(0, 0, &[]);
    let dac = sim.converter();
    let pin = sim.pin(0, OUT, config(2, SPEAKER, 1, 0), &[mono, dac]);
    sim.node(pin).parameters[9] &= !STEREO;
    assert_eq!(routes(&check(&mut sim)), [(Kind::Speaker, pin as u8, dac as u8)]);
}

/// The inputs a pin with this list ends up with, by the crate's reading.
fn inputs(long: bool, entries: &[u32]) -> Vec<u8> {
    let mut sim = Sim::new();
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[2]);
    sim.node(pin).entries = entries.to_vec();
    sim.node(pin).parameters[0x0E] = entries.len() as u32 | u32::from(long) << 7;
    let codec = Codec::read(&mut sim).unwrap();
    codec.groups[0].widgets[0].inputs.clone()
}

#[test]
fn connection_lists() {
    let short = |entries: &[u32]| inputs(false, entries);
    let long = |entries: &[u32]| inputs(true, entries);
    assert_eq!(short(&[5]), [5]);
    assert_eq!(short(&[5, 9, 7, 8, 3]), [5, 9, 7, 8, 3]);
    assert_eq!(short(&[5, 0x89]), [5, 6, 7, 8, 9]);
    assert_eq!(short(&[20, 2, 0x84, 11, 0x8C]), [20, 2, 3, 4, 11, 12]);
    // A range that crosses into the next answer.
    assert_eq!(short(&[20, 21, 22, 2, 0x84, 9]), [20, 21, 22, 2, 3, 4, 9]);
    assert_eq!(long(&[5, 9, 7]), [5, 9, 7]);
    assert_eq!(long(&[20, 2, 0x8004, 3]), [20, 2, 3, 4, 3]);
    // Marks that make no range: the first entry, backwards, to itself, and
    // two in a row (7.1.2).
    assert_eq!(short(&[0x85, 6]), [5, 6]);
    assert_eq!(short(&[9, 0x85, 3]), [9, 5, 3]);
    assert_eq!(short(&[9, 0x89]), [9, 9]);
    assert_eq!(short(&[2, 0x84, 0x86]), [2, 3, 4, 6]);
    // Nodes no verb reaches keep their place in the list.
    assert_eq!(long(&[0x0102, 3, 0x7FFF, 0x0085]), [0, 3, 0, 0]);
    assert_eq!(long(&[126, 0x8081, 4]), [126, 127, 0, 0, 4]);
    assert_eq!(short(&[0, 3]), [0, 3]);
    // No list grows past what a connection index can say.
    assert_eq!(long(&[1, 0xFFFF]).len(), 256);
    assert_eq!(short(&[1, 0xFF].repeat(60)).len(), 256);
    assert_eq!(inputs(false, &[]), []);
}

#[test]
fn ranges_choose_the_right_input() {
    for long in [false, true] {
        let mut sim = Sim::new();
        let mics: Vec<_> = (0..4).map(|i| sim.pin(0, IN, config(0, MIC, 3, i), &[])).collect();
        let dac = sim.converter();
        // Seven inputs in three entries, the converter the fifth or sixth.
        let mixer = sim.widget(2, STEREO, &[mics[2], mics[0]]);
        sim.amplifier(mixer, IN_AMP, 3, 20, 10);
        let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[mics[0]]);
        let mark = if long { 0x8000 } else { 0x80 };
        for (node, entries) in [(mixer, vec![mics[2], mics[0], mark | dac]), (pin, vec![mics[0], mark | mixer])] {
            sim.node(node).parameters[0x0E] = entries.len() as u32 | u32::from(long) << 7;
            sim.node(node).entries = entries;
        }
        assert_eq!(sim.node(mixer).sources(), [4, 2, 3, 4, 5, 6]);
        // The pin could take the converter itself: that is shorter.
        let outputs = check(&mut sim);
        assert_eq!(routes(&outputs), [(Kind::Line, pin as u8, dac as u8)]);
        assert_eq!(outputs[0].volume, Volume::default());
        // Without that choice it goes through the mixer's sixth input.
        sim.node(pin).entries = vec![mics[3], mixer];
        assert_eq!(check(&mut sim)[0].volume.quietest, -1000);
    }
}

#[test]
fn inputs_whose_amplifier_no_verb_reaches() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let other = sim.converter();
    // 17 inputs: the last one's amplifier has no number.
    let far = sim.widget(2, STEREO, &[[other; 16].as_slice(), &[dac]].concat());
    sim.amplifier(far, IN_AMP, 3, 20, 10);
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[far]);
    let outputs = read(&mut sim);
    assert_eq!(outputs[0].converter, other as u8);
    // Nothing but that input: no path, rather than one that may be muted.
    sim.node(far).entries[..16].fill(0x7F);
    assert_eq!(read(&mut sim), []);
    // Without amplifiers there is nothing to reach. A selector's 200th
    // input is as good as any.
    let selector = sim.widget(3, STEREO, &[&[0x7F; 100][..], &[dac]].concat());
    sim.node(pin).entries = vec![selector];
    assert_eq!(check(&mut sim)[0].converter, dac as u8);
}

#[test]
fn loops() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    // Mixer 3 hears itself and mixer 4, which hears mixer 3.
    let one = sim.widget(2, STEREO, &[3, 4, dac]);
    let two = sim.widget(2, STEREO, &[4, one]);
    for mixer in [one, two] {
        sim.amplifier(mixer, IN_AMP, 3, 20, 10);
    }
    sim.pin(0, OUT, config(0, LINE, 1, 0), &[5, two]);
    // Two selectors that only have each other, and a pin with them.
    let a = sim.widget(3, STEREO, &[7]);
    let b = sim.widget(3, STEREO, &[a]);
    sim.pin(0, OUT, config(0, LINE, 2, 0), &[b, 0, 99]);
    assert_eq!((one, two, a, b), (3, 4, 6, 7));
    assert_eq!(routes(&check(&mut sim)), [(Kind::Line, 5, 2)]);
}

#[test]
fn never_through_a_pin_or_other_widgets() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let through = sim.pin(0, OUT | IN, config(0, MIC, 1, 0), &[dac]);
    let unknown = sim.widget(15, STEREO, &[dac]);
    let recorder = sim.widget(1, STEREO, &[dac]);
    sim.pin(0, OUT, config(0, LINE, 1, 0), &[through, unknown, recorder, 1, 0]);
    assert_eq!(check(&mut sim).len(), 0);
}

#[test]
fn jacks() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let pin = |sim: &mut Sim, capabilities, features, config| {
        sim.pin(capabilities | POWER, OUT | features, config, &[dac]);
    };
    pin(&mut sim, UNSOL, PRESENCE, config(0, LINE, 1, 0));
    pin(&mut sim, 0, PRESENCE | TRIGGER | 1, config(0, LINE, 2, 0));
    pin(&mut sim, UNSOL, 0, config(0, LINE, 3, 0));
    pin(&mut sim, UNSOL, PRESENCE, config(0, LINE, 4, 0) | 1 << 8); // the circuit cannot
    pin(&mut sim, UNSOL, PRESENCE, config(2, LINE, 5, 0)); // built in
    pin(&mut sim, UNSOL, PRESENCE, config(3, LINE, 6, 0)); // the jack beside it
    let outputs = check(&mut sim);
    let senses: Vec<_> = outputs.iter().map(Output::senses).collect();
    assert_eq!(senses, [true, true, false, false, false, false]);
    // Closed, and also while another output plays.
    for playing in [None, Some(&outputs[3])] {
        if let Some(output) = playing {
            output.open(&mut sim, cd(), 1).unwrap();
        }
        for (i, output) in outputs.iter().enumerate() {
            assert_eq!(output.watch(&mut sim, 0x2A), i == 0);
            assert!(!output.watch(&mut sim, 64));
            for present in [false, true] {
                // An impedance that is still being measured does not matter.
                sim.node(output.pin.into()).sense = u32::from(present) << 31 | 0x7FFF_FFFF;
                assert_eq!(output.plugged(&mut sim), (i < 2).then_some(present));
            }
        }
        assert_eq!(sim.nodes[3].set.unsolicited, 0xAA);
        assert_eq!(sim.faults, [""; 0]);
    }
    sim.answers = 0;
    assert_eq!(outputs[0].plugged(&mut sim), None);
    assert!(!outputs[0].watch(&mut sim, 1));
}

#[test]
fn a_jack_that_cannot_report_is_asked() {
    // What a codec with these pins needs: (capabilities, features, connected).
    let needs = |pins: &[(u32, u32, u32)], answers: bool| {
        let mut sim = Sim::new();
        let dac = sim.converter();
        for (i, &(capabilities, features, connected)) in pins.iter().enumerate() {
            sim.pin(capabilities, OUT | features, config(connected, LINE, i as u32 + 1, 0), &[dac]);
        }
        let outputs = read(&mut sim);
        assert_eq!(outputs.len(), pins.len());
        if !answers {
            sim.answers = 0;
        }
        Jacks::of(outputs.iter().map(|o| (o.senses(), o.watch(&mut sim, 1))))
    };
    let (reports, mute, built_in) = ((UNSOL, PRESENCE, 0), (0, PRESENCE, 0), (UNSOL, PRESENCE, 2));
    assert_eq!(needs(&[], true), Jacks::Silent);
    assert_eq!(needs(&[built_in], true), Jacks::Silent);
    assert_eq!(needs(&[built_in, reports, reports], true), Jacks::Report);
    assert_eq!(needs(&[mute], true), Jacks::Ask);
    assert_eq!(needs(&[reports, mute, built_in], true), Jacks::Ask);
    assert_eq!(needs(&[mute, reports], true), Jacks::Ask);
    // Its reports could not be turned on.
    assert_eq!(needs(&[reports], false), Jacks::Ask);
}

#[test]
fn extended_power_states_and_power_widgets() {
    // With EPSS at the group every widget has a power state, reported or
    // not, and one reset would keep all settings.
    let mut sim = Sim::new();
    sim.nodes[1].parameters[0x0F] |= EPSS;
    let dac = sim.converter();
    let mixer = sim.widget(2, STEREO, &[dac]);
    let pin = sim.pin(UNSOL, OUT | PRESENCE, config(0, LINE, 1, 0), &[mixer]);
    sim.node(pin).set.unsolicited = 0xBF;
    check(&mut sim);
    assert_eq!(sim.node(pin).set.unsolicited, 0, "left on by one reset only");
    assert_eq!([sim.state(2), sim.state(3), sim.state(4)], [3, 3, 0]);

    let mut sim = Sim::new();
    let dac = sim.converter();
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[dac]);
    sim.widget(5, 0, &[dac, pin]);
    assert_eq!(check(&mut sim).len(), 1);
}

#[test]
fn a_refused_power_state_is_asked_for_again() {
    let mut sim = laptop();
    for node in [1, 2, 5, 7] {
        sim.node(node).refusals = 3;
    }
    check(&mut sim);
}

#[test]
fn power_that_never_settles() {
    let mut sim = laptop();
    let outputs = read(&mut sim);
    sim.wake = None;
    for output in &outputs {
        let before = (sim.verbs, sim.time);
        assert_eq!(output.open(&mut sim, cd(), 1), Err(Error::Power));
        assert!(sim.verbs - before.0 < 300 && sim.time - before.1 <= 200_000);
        silent(&sim);
    }
    // Once it does, all is well.
    sim.wake = Some(100);
    outputs[0].open(&mut sim, cd(), 1).unwrap();
    only(&sim, outputs[0].pin, outputs[0].converter, 1, 0);

    let mut sim = laptop();
    sim.wake = None;
    assert_eq!(Codec::read(&mut sim).err(), Some(Error::Power));
    assert!(sim.verbs < 300 && sim.time <= 200_000);
}

#[test]
fn codecs_with_nothing_to_play() {
    // A modem.
    let mut sim = laptop();
    sim.nodes[1].parameters[5] = 2;
    assert_eq!(Codec::read(&mut sim).err(), Some(Error::NoAudio));
    // No function group.
    let mut sim = Sim::new();
    sim.nodes[0].parameters[4] = 0;
    assert_eq!(Codec::read(&mut sim).err(), Some(Error::NoAudio));
    // No widgets.
    let mut sim = Sim::new();
    let codec = Codec::read(&mut sim).unwrap();
    assert_eq!((codec.vendor, codec.revision), (0x1234_5678, 0x0010_0203));
    assert_eq!(codec.outputs(), []);
}

/// What a codec that cannot be read says about the rings it was asked through.
#[test]
fn only_silence_speaks_against_the_rings() {
    let error = |change: fn(&mut Sim)| {
        let mut sim = laptop();
        change(&mut sim);
        (Codec::read(&mut sim).unwrap_err(), sim.answers > 0)
    };
    let modem = error(|sim| sim.nodes[1].parameters[5] = 2);
    let asleep = error(|sim| sim.wake = None);
    let halfway = error(|sim| sim.answers = 20);
    let deaf = error(|sim| sim.answers = 0);
    let expected = [(modem, Error::NoAudio, false), (asleep, Error::Power, false), (halfway, Error::NoAnswer, false), (deaf, Error::NoAnswer, true)];
    for ((error, heard), kind, dead) in expected {
        assert_eq!(error, kind);
        assert_eq!(rings_are_dead(error, heard), dead, "{error:?}");
    }
    // Whatever an earlier codec heard counts as well; that no codec was
    // heard says nothing against a modem.
    assert!(!rings_are_dead(Error::NoAnswer, true));
    assert!(!rings_are_dead(Error::NoAudio, false) && !rings_are_dead(Error::Power, false));
}

#[test]
fn a_codec_that_falls_silent() {
    let fresh = laptop();
    let mut sim = fresh.clone();
    let outputs = read(&mut sim);
    let (whole, idle) = (sim.verbs, sim.clone());
    for answers in 0..whole {
        let mut sim = fresh.clone();
        sim.answers = answers;
        assert_eq!(Codec::read(&mut sim).err(), Some(Error::NoAnswer), "after {answers}");
        assert_eq!(sim.verbs, answers + 1 + u64::from(sim.verbs > answers + 1));
    }
    for output in &outputs {
        let mut sim = idle.clone();
        output.open(&mut sim, cd(), 1).unwrap();
        let whole = sim.verbs - idle.verbs;
        for nth in 1..=whole {
            // For ever: an error, and an end.
            let mut sim = idle.clone();
            sim.answers = idle.verbs + nth - 1;
            assert_eq!(output.open(&mut sim, cd(), 1), Err(Error::NoAnswer), "verb {nth}");
            assert!(sim.verbs < idle.verbs + whole + 20);
            output.set_volume(&mut sim, -100);
            output.close(&mut sim);
            // One verb lost: an error, and closed again.
            let mut sim = idle.clone();
            sim.lose = idle.verbs + nth;
            assert_eq!(output.open(&mut sim, cd(), 1), Err(Error::NoAnswer), "verb {nth}");
            silent(&sim);
            output.open(&mut sim, cd(), 2).unwrap();
            only(&sim, output.pin, output.converter, 2, 0);
        }
    }
}

/// Nothing is heard at any point of opening and closing: the stream does not
/// run yet, but switching clicks. The pin's amplifier is the last to open.
#[test]
fn opens_without_a_click() {
    let mut sim = laptop();
    let outputs = read(&mut sim);
    for output in &outputs {
        let idle = sim.clone();
        output.open(&mut sim, cd(), 1).unwrap();
        for nth in 0..sim.verbs - idle.verbs {
            let mut cut = idle.clone();
            cut.answers = idle.verbs + nth;
            let _ = output.open(&mut cut, cd(), 1);
            silent(&cut);
        }
        let open = sim.clone();
        output.close(&mut sim);
        for nth in 1..=sim.verbs - open.verbs {
            let mut cut = open.clone();
            cut.answers = open.verbs + nth;
            output.close(&mut cut);
            silent(&cut);
        }
    }
}

/// The tracer itself: it hears what it should when nobody tidied up.
#[test]
fn the_tracer_hears() {
    let mut sim = Sim::new();
    let dac = sim.converter();
    let mic = sim.pin(0, IN, config(0, MIC, 3, 0), &[]);
    let mixer = sim.widget(2, STEREO, &[mic, dac, 4]);
    sim.amplifier(mixer, IN_AMP, 3, 20, 10);
    let pin = sim.pin(0, OUT, config(0, LINE, 1, 0), &[mixer]) as usize;
    sim.nodes[1].power_actual = 0;
    sim.node(mixer).set.inputs = [[(false, 4), (false, 10)]; 16];
    let stream = |channel| Source::Stream { stream: 1, channel, converter: 2 };
    let outside = Source::Outside { pin: 3 };
    let feedback = Source::Feedback;
    let left = [(pin, 0, stream(0), -600), (pin, 0, outside, -600), (pin, 0, feedback, -600)];
    let right = [(pin, 1, stream(1), 0), (pin, 1, outside, 0), (pin, 1, feedback, 0)];
    assert_eq!(heard(&sim), [left, right].concat());
    sim.node(mixer).set.inputs[0] = [(true, 0); 2];
    sim.node(mixer).set.inputs[2] = [(true, 0); 2];
    assert_eq!(heard(&sim), [left[0], right[0]]);
}
