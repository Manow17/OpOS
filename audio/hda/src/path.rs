//! Choosing outputs, and the way from each output pin back to a converter.
//!
//! The search goes backwards through connection lists, breadth first, so the
//! first converters it meets are the nearest. It passes selectors and mixers
//! only: a pin on the way would play what is plugged into it, and the other
//! widgets do not pass sound on.

use alloc::vec::Vec;

use crate::format::any_fits;
use crate::graph::{Group, Widget};
use crate::output::{Kind, Output};
use crate::verb::{config, pin, widget};

/// The widgets of the longest path taken, the converter and the pin included.
pub(crate) const MAX_PATH: usize = 10;

/// The inputs whose amplifiers a verb reaches: its index has four bits.
pub(crate) const AMPLIFIED_INPUTS: usize = 16;

/// A widget on a path and which of its inputs the sound comes from.
pub(crate) struct Hop<'a> {
    pub widget: &'a Widget,
    pub input: u8,
}

/// The usable outputs of all groups, in order.
pub(crate) fn outputs(groups: &[Group]) -> Vec<Output> {
    let mut pins: Vec<_> = groups
        .iter()
        .flat_map(|group| group.widgets.iter().map(move |pin| (group, pin)))
        .filter_map(|(group, pin)| Some((kind(pin)?, group, pin)))
        .collect();
    // Association 0 means the defaults were never filled in: last of all.
    let rank = |pin: &Widget| (config::association(pin.config).wrapping_sub(1) & 15, config::sequence(pin.config));
    pins.sort_by_key(|&(kind, group, pin)| (kind, rank(pin), group.node, pin.node));

    let mut outputs: Vec<Output> = Vec::new();
    // Who is listed already, and with which converter.
    let mut listed: Vec<(Kind, u8, u32)> = Vec::new();
    let mut taken = Vec::new();
    for (kind, group, pin) in pins {
        // The pins of one association are one device's channels, the front
        // pair first. Association 15 is shared by independent devices, and 0
        // says nothing (7.3.3.31).
        let association = config::association(pin.config);
        let place = (kind, group.node, association);
        if (1..15).contains(&association) && listed.contains(&place) {
            continue;
        }
        if let Some(path) = find(group, pin, &taken) {
            let output = Output::new(kind, group.node, &path);
            listed.push(place);
            taken.push(output.converter);
            outputs.push(output);
        }
    }
    outputs
}

/// What an output pin is for; None: it is no output of ours.
fn kind(widget: &Widget) -> Option<Kind> {
    if widget.kind() != widget::PIN
        || widget.pin & pin::OUTPUT == 0
        || widget.pin & (pin::HDMI | pin::DISPLAY_PORT) != 0
        || config::connectivity(widget.config) == config::NOTHING
    {
        return None;
    }
    match config::device(widget.config) {
        config::SPEAKER => Some(Kind::Speaker),
        config::HEADPHONES => Some(Kind::Headphones),
        config::LINE_OUT => Some(Kind::Line),
        config::SPDIF_OUT | config::DIGITAL_OUT => Some(Kind::Digital),
        _ => None,
    }
}

/// Whether this converter can feed the pin: stereo, PCM, and analog or
/// digital as the pin is.
fn feeds(converter: &Widget, pin: &Widget) -> bool {
    converter.kind() == widget::CONVERTER
        && widget::channels(converter.capabilities) >= 2
        && converter.has(widget::DIGITAL) == pin.has(widget::DIGITAL)
        && any_fits(converter.pcm)
}

/// The shortest path to the pin, from the converter on. Among converters
/// equally near, the first that is not in `taken`, else the first.
fn find<'a>(group: &'a Group, pin: &'a Widget, taken: &[u8]) -> Option<Vec<Hop<'a>>> {
    /// A widget the search has reached, and the one it feeds: that one's
    /// place in the list and the input there.
    struct Reached<'a> {
        widget: &'a Widget,
        sink: usize,
        input: u8,
    }
    let mut reached = Vec::from([Reached { widget: pin, sink: 0, input: 0 }]);
    let mut converters = Vec::new();
    let mut seen = [false; 256];
    seen[pin.node as usize] = true;
    let mut level = 0..1;
    for _ in 1..MAX_PATH {
        for sink in level.clone() {
            let widget = reached[sink].widget;
            // An input whose amplifier no verb reaches might stay muted.
            let amplified = widget.input_amplifier.is_some() && widget.kind() != widget::PIN;
            let usable = if amplified { AMPLIFIED_INPUTS } else { widget.inputs.len() };
            for (input, &node) in widget.inputs.iter().enumerate().take(usable) {
                let Some(source) = group.widget(node).filter(|_| !seen[node as usize]) else {
                    continue;
                };
                if feeds(source, pin) {
                    converters.push(reached.len());
                } else if !matches!(source.kind(), widget::MIXER | widget::SELECTOR) {
                    continue;
                }
                seen[node as usize] = true;
                reached.push(Reached { widget: source, sink, input: input as u8 });
            }
        }
        if !converters.is_empty() {
            break;
        }
        level = level.end..reached.len();
    }
    let free = converters.iter().find(|&&at| !taken.contains(&reached[at].widget.node));
    let mut at = *free.or(converters.first())?;
    let mut path = Vec::from([Hop { widget: reached[at].widget, input: 0 }]);
    while at != 0 {
        let Reached { sink, input, .. } = reached[at];
        path.push(Hop { widget: reached[sink].widget, input });
        at = sink;
    }
    Some(path)
}
