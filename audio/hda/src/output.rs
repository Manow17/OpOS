//! An output: a pin, the converter that feeds it and everything between.
//!
//! One output plays at a time. Outputs may share widgets, so `open` relies on
//! nothing another one left behind: it sets all there is to set on its path.

use alloc::vec::Vec;

use crate::graph::Amplifier;
use crate::path::{AMPLIFIED_INPUTS, Hop};
use crate::verb::{Side, eapd, pin, power, widget};
use crate::{Error, Format, Link, Verb, ask, settle};

/// What an output is, by its pin's configuration default.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Speaker,
    Headphones,
    Line,
    Digital,
}

/// The range of an output's volume amplifier, in hundredths of a dB; all 0:
/// it has none.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Volume {
    pub quietest: i32,
    pub loudest: i32,
    pub step: i32,
}

/// A usable output pin with its path.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Output {
    pub kind: Kind,
    pub pin: u8,
    pub converter: u8,
    pub volume: Volume,
    group: u8,
    /// From the converter to the pin, at most [`crate::path::MAX_PATH`].
    path: Vec<Step>,
    /// The amplifier `volume` is about.
    fader: Option<Fader>,
    /// The converter's sizes and rates (7.3.4.7).
    pcm: u32,
    /// The converter's and the pin's widget capabilities, and the pin's own.
    converter_capabilities: u32,
    pin_capabilities: u32,
    pin_features: u32,
    senses: bool,
}

/// One widget of a path, as `open` sets it.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Step {
    node: u8,
    power: bool,
    sleeps: bool,
    /// The input to choose, where there is a choice.
    select: Option<u8>,
    /// The input the sound takes, and its amplifier.
    input: Option<(u8, Amplifier)>,
    /// The inputs with amplifiers whose sound comes through unless muted: a
    /// mixer's, as far as verbs reach them.
    mixed: u8,
    output: Option<Amplifier>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Fader {
    node: u8,
    side: Side,
    amplifier: Amplifier,
}

impl Output {
    pub(crate) fn new(kind: Kind, group: u8, path: &[Hop]) -> Output {
        let (converter, pin) = (path[0].widget, path[path.len() - 1].widget);
        let steps: Vec<Step> = path.iter().map(Step::new).collect();
        let fader = fader(&steps);
        Output {
            kind,
            pin: pin.node,
            converter: converter.node,
            volume: fader.map_or(Volume::default(), |f| f.volume()),
            group,
            path: steps,
            fader,
            pcm: converter.pcm,
            converter_capabilities: converter.capabilities,
            pin_capabilities: pin.capabilities,
            pin_features: pin.pin,
            senses: pin.senses(),
        }
    }

    /// Whether the converter takes stereo PCM at this rate and size, any of
    /// those [`Format::new`] knows. A digital converter never takes 32 bits:
    /// to it they are raw S/PDIF subframes, not samples (7.3.3.9).
    pub fn plays(&self, rate: u32, bits: u32) -> bool {
        Format::new(rate, bits, 2).is_some_and(|format| self.takes(format))
    }

    fn takes(&self, format: Format) -> bool {
        const SIZE_CODE: u16 = 7 << 4;
        const RAW: u16 = 4 << 4;
        let raw = self.is_digital() && format.word() & SIZE_CODE == RAW;
        format.channels() == 2 && !raw && format.fits(self.pcm)
    }

    /// How many widgets are on the path.
    #[cfg(test)]
    pub(crate) fn length(&self) -> usize {
        self.path.len()
    }

    fn is_digital(&self) -> bool {
        self.converter_capabilities & widget::DIGITAL != 0
    }

    /// Powers up the path, routes it, sets each of its amplifiers to 0 dB and
    /// puts the converter on a stream (1 to 15, stereo, from channel 0). The
    /// controller's stream should not run yet. If this fails, the output is
    /// closed again.
    pub fn open(&self, link: &mut dyn Link, format: Format, stream: u8) -> Result<(), Error> {
        if !self.takes(format) {
            return Err(Error::Format);
        }
        if !(1..=15).contains(&stream) {
            return Err(Error::Stream);
        }
        let opened = self.set_up(link, format, stream);
        if opened.is_err() {
            self.close(link);
        }
        opened
    }

    fn set_up(&self, link: &mut dyn Link, format: Format, stream: u8) -> Result<(), Error> {
        ask(link, Verb::set_power_state(self.group, power::D0))?;
        let powered = || self.path.iter().filter(|s| s.power).map(|s| s.node);
        for node in powered() {
            ask(link, Verb::set_power_state(node, power::D0))?;
        }
        settle(link, core::iter::once(self.group).chain(powered()))?;

        // The pin's own amplifier stays muted until all else is done, so
        // that nothing that is switched below can be heard.
        let pin_amplifier = self.path.last().and_then(|pin| pin.output);
        if pin_amplifier.is_some() {
            ask(link, Verb::set_amplifier(self.pin, Side::Output, true, 0))?;
        }
        for step in &self.path {
            step.route(link)?;
            if let Some(amplifier) = step.output.filter(|_| step.node != self.pin) {
                ask(link, Verb::set_amplifier(step.node, Side::Output, false, amplifier.unity()))?;
            }
        }

        ask(link, Verb::set_format(self.converter, format.word()))?;
        if self.is_digital() {
            ask(link, Verb::set_digital(self.converter, DIGITAL_ENABLE))?;
        }
        if self.converter_capabilities & widget::STRIPE != 0 {
            ask(link, Verb::set_stripe(self.converter, 0))?;
        }
        if widget::channels(self.converter_capabilities) > 2 {
            ask(link, Verb::set_channel_count(self.converter, 1))?;
        }
        ask(link, Verb::set_stream(self.converter, stream, 0))?;

        let drive = self.kind == Kind::Headphones && self.pin_features & pin::HEADPHONE_DRIVE != 0;
        let control = if drive { pin::OUT_ENABLE | pin::HEADPHONE_ENABLE } else { pin::OUT_ENABLE };
        ask(link, Verb::set_pin(self.pin, control))?;
        self.external_amplifier(link, true)?;
        if let Some(amplifier) = pin_amplifier {
            ask(link, Verb::set_amplifier(self.pin, Side::Output, false, amplifier.unity()))?;
        }
        Ok(())
    }

    /// Silences the pin, takes the converter off its stream and lets the path
    /// sleep. A codec that no longer answers is told everything all the same.
    pub fn close(&self, link: &mut dyn Link) {
        if self.path.last().is_some_and(|pin| pin.output.is_some()) {
            let _ = link.ask(Verb::set_amplifier(self.pin, Side::Output, true, 0));
        }
        let _ = self.external_amplifier(link, false);
        let _ = link.ask(Verb::set_pin(self.pin, 0));
        let _ = link.ask(Verb::set_stream(self.converter, 0, 0));
        if self.is_digital() {
            let _ = link.ask(Verb::set_digital(self.converter, 0));
        }
        for step in self.path.iter().rev().filter(|s| s.sleeps) {
            let _ = link.ask(Verb::set_power_state(step.node, power::D3));
        }
    }

    /// Switches the amplifier behind the codec, where the pin controls one.
    /// The two other bits of that control stay as the codec has them.
    fn external_amplifier(&self, link: &mut dyn Link, on: bool) -> Result<(), Error> {
        if self.pin_features & pin::EAPD == 0 {
            return Ok(());
        }
        let bits = ask(link, Verb::eapd(self.pin))? as u8;
        let bits = if on { bits | eapd::ON } else { bits & !eapd::ON };
        ask(link, Verb::set_eapd(self.pin, bits)).map(|_| ())
    }

    /// Sets the volume of an open output (`open` sets 0 dB); gives the
    /// nearest value it could, in hundredths of a dB. 0 without an amplifier.
    pub fn set_volume(&self, link: &mut dyn Link, value: i32) -> i32 {
        let Some(fader) = self.fader else {
            return 0;
        };
        let (gain, value) = fader.nearest(value);
        let _ = link.ask(Verb::set_amplifier(fader.node, fader.side, false, gain));
        value
    }

    /// Whether the jack can tell if something is plugged in. Never for what
    /// is built in.
    pub fn senses(&self) -> bool {
        self.senses
    }

    /// Turns on unsolicited responses with this 6-bit tag, open or closed;
    /// false if the pin has none.
    pub fn watch(&self, link: &mut dyn Link, tag: u8) -> bool {
        self.senses
            && self.pin_capabilities & widget::UNSOLICITED != 0
            && tag < 64
            && link.ask(Verb::enable_unsolicited(self.pin, tag)).is_some()
    }

    /// Whether something is plugged in, open or closed; None if the jack
    /// cannot tell or the codec did not answer. This needs no trigger, even
    /// where the pin says one is required: that is for measuring impedance,
    /// while presence is always up to date (7.3.3.15, 7.3.4.9).
    pub fn plugged(&self, link: &mut dyn Link) -> Option<bool> {
        if !self.senses {
            return None;
        }
        const PRESENT: u32 = 1 << 31;
        link.ask(Verb::pin_sense(self.pin)).map(|sense| sense & PRESENT != 0)
    }
}

/// Lets data through a digital converter; the other bits of the byte at 0
/// say: PCM, consumer use, valid (7.3.3.9).
const DIGITAL_ENABLE: u8 = 1;

impl Step {
    fn new(hop: &Hop) -> Step {
        let widget = hop.widget;
        let kind = widget.kind();
        // "Input" on a pin is what comes into the codec (7.3.4.10), and a
        // converter's input is the link: neither is on the way out.
        let inner = matches!(kind, widget::MIXER | widget::SELECTOR);
        let amplified = if inner { widget.inputs.len().min(AMPLIFIED_INPUTS) } else { 0 };
        Step {
            node: widget.node,
            power: widget.power,
            sleeps: widget.sleeps(),
            select: (matches!(kind, widget::PIN | widget::SELECTOR) && widget.inputs.len() > 1).then_some(hop.input),
            input: widget.input_amplifier.filter(|_| inner).map(|amplifier| (hop.input, amplifier)),
            mixed: if kind == widget::MIXER { amplified as u8 } else { 0 },
            output: widget.output_amplifier,
        }
    }

    /// Lets through the input the sound takes and nothing else.
    fn route(&self, link: &mut dyn Link) -> Result<(), Error> {
        if let Some(input) = self.select {
            ask(link, Verb::select(self.node, input))?;
        }
        let Some((used, amplifier)) = self.input else {
            return Ok(());
        };
        for other in (0..self.mixed).filter(|&i| i != used) {
            ask(link, Verb::set_amplifier(self.node, Side::Input(other), true, 0))?;
        }
        ask(link, Verb::set_amplifier(self.node, Side::Input(used), false, amplifier.unity())).map(|_| ())
    }
}

/// The amplifier for the volume: of those on the path the one that goes
/// furthest below 0 dB, and of equals the one nearest the converter.
fn fader(path: &[Step]) -> Option<Fader> {
    let mut best: Option<Fader> = None;
    for step in path {
        let input = step.input.map(|(index, amplifier)| (Side::Input(index), amplifier));
        let output = step.output.map(|amplifier| (Side::Output, amplifier));
        for (side, amplifier) in input.into_iter().chain(output) {
            let fader = Fader { node: step.node, side, amplifier };
            let quietest = fader.volume().quietest;
            if amplifier.steps > 0 && quietest < best.map_or(0, |b| b.volume().quietest) {
                best = Some(fader);
            }
        }
    }
    best
}

impl Fader {
    fn volume(&self) -> Volume {
        let Amplifier { steps, step, zero } = self.amplifier;
        Volume { quietest: -(zero as i32) * step, loudest: (steps as i32 - zero as i32) * step, step }
    }

    /// The setting nearest to a value, the quieter of two, and its value.
    fn nearest(&self, value: i32) -> (u8, i32) {
        let Volume { quietest, loudest, step } = self.volume();
        let above = value.clamp(quietest, loudest) - quietest;
        let gain = (above + (step - 1) / 2) / step;
        (gain as u8, quietest + gain * step)
    }
}
