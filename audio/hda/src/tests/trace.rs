//! What can be heard: works out from a simulated codec's settings alone
//! which sound reaches which pin and how loud. It knows nothing of paths.

use super::sim::{Class, DIGITAL, EAPD, HP_DRIVE, IN_AMP, OUT, OUT_AMP, STEREO, Sim};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Source {
    /// This channel of a stream on the link, through this converter.
    Stream { stream: u32, channel: u32, converter: usize },
    /// What is plugged into this pin.
    Outside { pin: usize },
    /// A loop of unmuted widgets.
    Feedback,
}

/// One sound at one pin's left (0) or right (1) channel, with its gain in
/// hundredths of a dB.
pub type Heard = (usize, usize, Source, i32);

/// Everything all pins play, in order.
pub fn heard(sim: &Sim) -> Vec<Heard> {
    let mut all = Vec::new();
    for (at, node) in sim.nodes.iter().enumerate() {
        if node.kind() != 4 || node.parameters[0x0C] & OUT == 0 || node.set.pin & 0x40 == 0 || sim.state(at) != 0 {
            continue;
        }
        if node.parameters[0x0C] & EAPD != 0 && node.set.eapd & 2 == 0 {
            continue;
        }
        for channel in 0..if node.has(STEREO) { 2 } else { 1 } {
            let sounds = through(sim, at, channel, true, &mut Vec::new());
            all.extend(sounds.into_iter().map(|(source, gain)| (at, channel, source, gain)));
        }
    }
    all.sort();
    all
}

/// The sounds one channel of a widget gives; of a pin, when `out`, those it
/// plays and else those it brings in.
fn through(sim: &Sim, at: usize, channel: usize, out: bool, above: &mut Vec<usize>) -> Vec<(Source, i32)> {
    if above.contains(&at) {
        return vec![(Source::Feedback, 0)];
    }
    let node = &sim.nodes[at];
    if sim.state(at) != 0 || !matches!(node.class, Class::Widget(_)) {
        return Vec::new();
    }
    // 7.1.3: a mono widget feeds both channels, and hears the left one.
    let channel = if node.has(STEREO) { channel } else { 0 };
    above.push(at);
    let sources = node.sources();
    let input = |index: usize, above: &mut Vec<usize>| {
        let mut sounds = match sources.get(index) {
            Some(&source) if (source as usize) < sim.nodes.len() => through(sim, source as usize, channel, false, above),
            _ => Vec::new(),
        };
        if node.has(IN_AMP) && matches!(node.kind(), 2 | 3) {
            // An amplifier no verb reaches stays as it came out of reset.
            let set = node.set.inputs[index.min(15)][channel];
            amplify(&mut sounds, sim.gains(at, 0x0D), set);
        }
        sounds
    };
    let mut sounds = match node.kind() {
        0 if node.set.stream >> 4 == 0 || node.has(DIGITAL) && node.set.digital & 1 == 0 => Vec::new(),
        0 => {
            let (stream, first) = (node.set.stream >> 4, node.set.stream & 15);
            vec![(Source::Stream { stream, channel: first + channel as u32, converter: at }, 0)]
        }
        2 => (0..sources.len()).flat_map(|index| input(index, above)).collect(),
        3 => input(node.set.select, above),
        4 if out => input(node.set.select, above),
        4 if node.set.pin & 0x20 != 0 => vec![(Source::Outside { pin: at }, 0)],
        _ => Vec::new(),
    };
    above.pop();
    if node.has(OUT_AMP) && (node.kind() != 4 || out) {
        amplify(&mut sounds, sim.gains(at, 0x12), node.set.output[channel]);
    }
    sounds
}

fn amplify(sounds: &mut Vec<(Source, i32)>, capabilities: u32, (mute, gain): (bool, u32)) {
    if mute && capabilities >> 31 != 0 {
        sounds.clear();
    }
    let step = ((capabilities >> 16 & 0x7F) as i32 + 1) * 25;
    let steps = gain as i32 - (capabilities & 0x7F) as i32;
    for sound in sounds {
        sound.1 += steps * step;
    }
}

/// Asserts that this pin plays the stream through this converter, left and
/// right, at this gain, and that nothing else is heard anywhere.
#[track_caller]
pub fn only(sim: &Sim, pin: u8, converter: u8, stream: u8, gain: i32) {
    let sound = |channel: usize| {
        let source = Source::Stream { stream: stream.into(), channel: channel as u32, converter: converter.into() };
        (usize::from(pin), channel, source, gain)
    };
    let channels = if sim.nodes[usize::from(pin)].has(STEREO) { 2 } else { 1 };
    assert_eq!(heard(sim), (0..channels).map(sound).collect::<Vec<_>>());
}

#[track_caller]
pub fn silent(sim: &Sim) {
    assert_eq!(heard(sim), []);
}

/// Whether the pin drives headphones.
pub fn driven(sim: &Sim, pin: u8) -> bool {
    let node = &sim.nodes[usize::from(pin)];
    node.parameters[0x0C] & HP_DRIVE != 0 && node.set.pin & 0x80 != 0
}
