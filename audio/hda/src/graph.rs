//! Reading a codec: the root node, the audio function groups and their
//! widgets (7.1, 7.2, 7.3.4). It is read once; parameters never change.

use alloc::vec::Vec;

use crate::output::Output;
use crate::verb::{LAST_NODE, config, parameter, pin, power, widget};
use crate::{Error, Link, Verb, ask, path, settle};

/// Inputs of one widget: a connection index has eight bits.
const MAX_INPUTS: usize = 256;

/// A codec's audio function groups and all their widgets.
#[derive(Clone, Debug)]
pub struct Codec {
    /// The vendor's id in bits 31:16, the device's below.
    pub vendor: u32,
    /// The specification's version in bits 23:16, then revision and stepping.
    pub revision: u32,
    pub(crate) groups: Vec<Group>,
}

/// An audio function group.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub node: u8,
    /// By rising node.
    pub widgets: Vec<Widget>,
}

impl Group {
    pub fn widget(&self, node: u8) -> Option<&Widget> {
        self.widgets.binary_search_by_key(&node, |w| w.node).ok().map(|at| &self.widgets[at])
    }
}

/// What an amplifier can do (7.3.4.10).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Amplifier {
    /// The highest gain setting; 0: the gain is fixed.
    pub steps: u8,
    /// One step, in hundredths of a dB.
    pub step: i32,
    /// The setting that is 0 dB. A codec should name one it has.
    pub zero: u8,
}

impl Amplifier {
    fn new(capabilities: u32) -> Amplifier {
        Amplifier {
            steps: (capabilities >> 8 & 0x7F) as u8,
            step: ((capabilities >> 16 & 0x7F) as i32 + 1) * 25,
            zero: (capabilities & 0x7F) as u8,
        }
    }

    /// The setting for 0 dB, or the nearest there is.
    pub fn unity(&self) -> u8 {
        self.zero.min(self.steps)
    }
}

/// One widget, with a group's defaults filled in where it has none itself.
#[derive(Clone, Debug)]
pub(crate) struct Widget {
    pub node: u8,
    pub capabilities: u32,
    pub input_amplifier: Option<Amplifier>,
    pub output_amplifier: Option<Amplifier>,
    /// Where each input comes from, ranges spelled out; 0: from nothing.
    pub inputs: Vec<u8>,
    /// Whether it has a power state of its own.
    pub power: bool,
    /// A converter's PCM sizes and rates; 0: it takes no PCM.
    pub pcm: u32,
    /// A pin's capabilities and configuration default.
    pub pin: u32,
    pub config: u32,
}

impl Widget {
    pub fn kind(&self) -> u32 {
        widget::kind(self.capabilities)
    }

    pub fn has(&self, capability: u32) -> bool {
        self.capabilities & capability != 0
    }

    /// Whether this is a pin with a jack that can tell if something is
    /// plugged in. A pin may be able to and its circuit not (7.3.3.31). A
    /// built-in device is always there, and with a jack besides it (the
    /// fourth connectivity) presence says nothing about the device.
    pub fn senses(&self) -> bool {
        self.kind() == widget::PIN
            && self.pin & pin::PRESENCE != 0
            && self.config & config::NO_PRESENCE == 0
            && config::connectivity(self.config) == config::JACK
    }

    /// Whether it is put into D3 while unused.
    pub fn sleeps(&self) -> bool {
        self.power && !self.senses()
    }
}

/// What a group says for widgets that do not say it themselves.
struct Defaults {
    pcm: u32,
    formats: u32,
    input_amplifier: u32,
    output_amplifier: u32,
    /// Extended power states: every widget has a power state then, even one
    /// that does not report it (7.3.4.12).
    extended: bool,
}

impl Codec {
    /// Resets the audio function groups, powers them up, reads every widget
    /// and turns all pins off, so that nothing is heard until an output is
    /// opened. Input pins too: a mixer without amplifiers would let a
    /// microphone through to whatever plays.
    pub fn read(link: &mut dyn Link) -> Result<Codec, Error> {
        let vendor = ask(link, Verb::parameter(0, parameter::VENDOR))?;
        let revision = ask(link, Verb::parameter(0, parameter::REVISION))?;
        // A node belongs to one place only (7.1.3). Reading each once keeps
        // the work bounded however a codec's node counts overlap.
        let mut seen = [false; LAST_NODE as usize + 1];
        let mut nodes = Vec::new();
        for node in children(link, 0)? {
            seen[node as usize] = true;
            if ask(link, Verb::parameter(node, parameter::GROUP_TYPE))? & 0xFF == AUDIO_GROUP {
                nodes.push(node);
            }
        }
        if nodes.is_empty() {
            return Err(Error::NoAudio);
        }
        for &node in &nodes {
            // With extended power states one reset keeps all settings and
            // only the second in a row clears them; in D3cold the first is
            // not even answered (7.3.3.33, table 83).
            let _ = link.ask(Verb::reset(node));
            ask(link, Verb::reset(node))?;
            ask(link, Verb::set_power_state(node, power::D0))?;
        }
        settle(link, nodes.iter().copied())?;
        let mut groups = Vec::new();
        for &node in &nodes {
            let defaults = Defaults {
                pcm: ask(link, Verb::parameter(node, parameter::PCM))?,
                formats: ask(link, Verb::parameter(node, parameter::FORMATS))?,
                input_amplifier: ask(link, Verb::parameter(node, parameter::INPUT_AMPLIFIER))?,
                output_amplifier: ask(link, Verb::parameter(node, parameter::OUTPUT_AMPLIFIER))?,
                extended: ask(link, Verb::parameter(node, parameter::POWER_STATES))? & power::EPSS != 0,
            };
            let mut widgets = Vec::new();
            for node in children(link, node)? {
                if !core::mem::replace(&mut seen[node as usize], true) {
                    widgets.push(read_widget(link, node, &defaults)?);
                }
            }
            groups.push(Group { node, widgets });
        }
        quiet(link, &groups)?;
        Ok(Codec { vendor, revision, groups })
    }

    /// The usable output pins, each with its path, always in the same order:
    /// speakers, headphones, line outs, digital, and each kind by
    /// association and sequence.
    pub fn outputs(&self) -> Vec<Output> {
        path::outputs(&self.groups)
    }
}

/// The function group type of an audio function group (table 137).
const AUDIO_GROUP: u32 = 1;

/// The nodes below the root or a group (7.3.4.3), as far as verbs reach.
fn children(link: &mut dyn Link, node: u8) -> Result<core::ops::Range<u8>, Error> {
    let count = ask(link, Verb::parameter(node, parameter::NODES))?;
    let first = (count >> 16 & 0xFF).max(1);
    let end = (first + (count & 0xFF)).min(LAST_NODE as u32 + 1);
    Ok(first.min(end) as u8..end as u8)
}

fn read_widget(link: &mut dyn Link, node: u8, defaults: &Defaults) -> Result<Widget, Error> {
    let capabilities = ask(link, Verb::parameter(node, parameter::WIDGET))?;
    let kind = widget::kind(capabilities);
    let mut amplifier = |present: u32, id: u8, default: u32| -> Result<_, Error> {
        Ok(if capabilities & present == 0 {
            None
        } else if capabilities & widget::OWN_AMPLIFIERS != 0 {
            Some(Amplifier::new(ask(link, Verb::parameter(node, id))?))
        } else {
            Some(Amplifier::new(default))
        })
    };
    let input_amplifier = amplifier(widget::INPUT_AMPLIFIER, parameter::INPUT_AMPLIFIER, defaults.input_amplifier)?;
    let output_amplifier = amplifier(widget::OUTPUT_AMPLIFIER, parameter::OUTPUT_AMPLIFIER, defaults.output_amplifier)?;
    let mut widget = Widget {
        node,
        capabilities,
        input_amplifier,
        output_amplifier,
        inputs: Vec::new(),
        power: kind == widget::POWER_WIDGET
            || capabilities & widget::POWER != 0
            || defaults.extended && kind <= widget::PIN,
        pcm: 0,
        pin: 0,
        config: 0,
    };
    match kind {
        widget::CONVERTER => {
            let mut own = |id: u8, default: u32| -> Result<_, Error> {
                let own = if capabilities & widget::OWN_FORMATS != 0 { ask(link, Verb::parameter(node, id))? } else { 0 };
                Ok(if own != 0 { own } else { default })
            };
            const TAKES_PCM: u32 = 1;
            if own(parameter::FORMATS, defaults.formats)? & TAKES_PCM != 0 {
                widget.pcm = own(parameter::PCM, defaults.pcm)?;
            }
        }
        widget::PIN => {
            widget.pin = ask(link, Verb::parameter(node, parameter::PIN))?;
            widget.config = ask(link, Verb::configuration(node))?;
        }
        _ => {}
    }
    // Only what a path can go through: a power widget's list, for example,
    // names what it powers and not what it hears.
    if matches!(kind, widget::MIXER | widget::SELECTOR | widget::PIN) && widget.has(widget::CONNECTIONS) {
        widget.inputs = read_inputs(link, node)?;
    }
    Ok(widget)
}

/// Reads a connection list, short form or long, and spells out its ranges
/// (7.1.2). An input's place in the result is its connection index. The
/// specification counts list entries for that and says nothing of ranges;
/// but the nodes inside a range can be chosen in no other way.
fn read_inputs(link: &mut dyn Link, node: u8) -> Result<Vec<u8>, Error> {
    let length = ask(link, Verb::parameter(node, parameter::CONNECTIONS))?;
    let count = (length & 0x7F) as u8;
    let (each, width) = if length & 1 << 7 != 0 { (2, 16) } else { (4, 8) };
    let mut inputs = Vec::new();
    // What a range could start from: the entry before, unless it ended one.
    let mut before = None;
    for first in (0..count).step_by(each) {
        let entries = ask(link, Verb::connections(node, first))?;
        for place in 0..each.min((count - first) as usize) {
            let entry = entries >> (place * width) & ((1 << width) - 1);
            let ends_range = entry >> (width - 1) != 0;
            let source = entry & ((1 << (width - 1)) - 1);
            // A range that starts nowhere or runs backwards is none; its
            // entry is then taken as one node.
            let start = before.filter(|&start| ends_range && start < source);
            before = if start.is_some() { None } else { Some(source) };
            for node in start.map_or(source, |start| start + 1)..=source {
                if inputs.len() == MAX_INPUTS {
                    return Ok(inputs);
                }
                // A node no verb reaches still has its place in the list.
                inputs.push(if node <= LAST_NODE as u32 { node as u8 } else { 0 });
            }
        }
    }
    Ok(inputs)
}

/// Turns every pin off, and puts those to sleep that need not listen for a
/// plug. Power widgets hold sway over others (7.2.3.6), so they are woken for
/// good.
fn quiet(link: &mut dyn Link, groups: &[Group]) -> Result<(), Error> {
    let widgets = || groups.iter().flat_map(|g| &g.widgets);
    let pins = || widgets().filter(|w| w.kind() == widget::PIN);
    let woken = || widgets().filter(|w| w.kind() == widget::POWER_WIDGET).chain(pins().filter(|w| w.power));
    for widget in woken() {
        ask(link, Verb::set_power_state(widget.node, power::D0))?;
    }
    // One stubborn pin does not make the others useless; opening it fails.
    match settle(link, woken().map(|w| w.node)) {
        Err(Error::Power) => {}
        settled => settled?,
    }
    for pin in pins() {
        ask(link, Verb::set_pin(pin.node, 0))?;
        if pin.sleeps() {
            ask(link, Verb::set_power_state(pin.node, power::D3))?;
        }
    }
    Ok(())
}
