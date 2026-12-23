//! `opos-hda`: the codec side of High Definition Audio, written from Intel's
//! High Definition Audio Specification 1.0a (section numbers below are its;
//! nothing is taken from another driver, and no vendor's codec is special).
//!
//! * [`Clock`]: the position of a playing stream.
//! * [`verb`]: the commands a codec understands (7.3.3).
//! * [`Format`]: the format word that converters and the controller's stream
//!   descriptors share (3.7.1).
//! * [`Codec`]: reading a codec once: its audio function groups, their
//!   widgets, amplifiers and connection lists.
//! * [`Output`]: a pin that can play, with the way back to a converter
//!   (chosen in `path.rs`): opening and closing it, its volume, its jack.
//!
//! The crate does no I/O: the kernel's driver gives it a [`Link`] for each
//! codec, which sends one verb and brings back its response. No `unsafe`, no
//! floating point (the kernel is soft-float), and every answer of a codec is
//! taken as hostile: no answer makes a call panic, or go on without end.
//!
//! **Power.** A function group stays in D0 from [`Codec::read`] on, and so do
//! the pins whose jacks can sense a plug. Only with extended power states
//! (EPSS) must a jack go on reporting in D3; without them D3 may be as deep
//! as D3cold, where no jack detection is required (7.3.3.10, 7.3.4.12).
//! Everything else on a closed path sleeps in D3 where a widget has its own
//! power control, and as a codec may forget its settings there (4.5.8.1),
//! `open` sets everything on the path again.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod clock;
mod format;
mod graph;
mod output;
mod path;
pub mod verb;

#[cfg(test)]
mod tests;

pub use clock::Clock;
pub use format::Format;
pub use graph::Codec;
pub use output::{Kind, Output, Volume};
pub use verb::{Verb, unsolicited_tag};

/// How verbs reach one codec. The driver adds the codec's address.
pub trait Link {
    /// Sends a verb and gives the response; None: the codec did not answer.
    fn ask(&mut self, verb: Verb) -> Option<u32>;
    /// Lets time pass (power states settle).
    fn pause(&mut self, us: u32);
}

/// Why a codec could not be read or an output not opened.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The codec did not answer a verb. Every verb must be answered (7.3.1).
    NoAnswer,
    /// The codec has no audio function group (a modem, for example).
    NoAudio,
    /// A node did not reach D0 in 200 ms, the longest the specification
    /// gives any power state.
    Power,
    /// The converter cannot play this format, or it is not stereo.
    Format,
    /// Not a stream tag: 1 to 15 are; 0 means "no stream" (7.3.3.11).
    Stream,
}

/// Whether a codec that could not be read means that the controller's command
/// rings do not work, so that its immediate command registers must serve.
/// `heard`: some codec has answered a verb through the rings before. Only
/// silence says so: a modem, or a group that does not power up, has answered.
pub fn rings_are_dead(error: Error, heard: bool) -> bool {
    error == Error::NoAnswer && !heard
}

/// How the driver learns that something was plugged in or out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Jacks {
    /// No jack can tell.
    Silent,
    /// Every jack that can tell reports it by itself.
    Report,
    /// One can tell and cannot report (these are two capabilities, 7.3.4.6
    /// and 7.3.4.9): it has to be asked now and then.
    Ask,
}

impl Jacks {
    /// From each output: whether its jack [senses](Output::senses), and
    /// whether its reports are [on](Output::watch). Looks at every one.
    pub fn of(outputs: impl Iterator<Item = (bool, bool)>) -> Jacks {
        let mut jacks = Jacks::Silent;
        for (senses, reports) in outputs {
            if senses && !reports {
                jacks = Jacks::Ask;
            } else if senses && jacks == Jacks::Silent {
                jacks = Jacks::Report;
            }
        }
        jacks
    }
}

/// Power states settle within this many waits of [`SETTLE_US`]: leaving
/// D3cold, the slowest change there is, may take 200 ms (7.3.3.10).
const SETTLE_POLLS: u32 = 200;
const SETTLE_US: u32 = 1000;

/// Sends a verb whose response must come.
fn ask(link: &mut dyn Link, verb: Verb) -> Result<u32, Error> {
    link.ask(verb).ok_or(Error::NoAnswer)
}

/// Waits until every node (told to go to D0 before) says it is there. The
/// nodes share one allowance of time, so a codec that never settles costs
/// 200 ms and not that for each widget.
fn settle(link: &mut dyn Link, nodes: impl Iterator<Item = u8>) -> Result<(), Error> {
    let mut polls = SETTLE_POLLS;
    for node in nodes {
        loop {
            let state = ask(link, Verb::power_state(node))?;
            if verb::power::actual(state) == verb::power::D0 {
                break;
            }
            if polls == 0 {
                return Err(Error::Power);
            }
            polls -= 1;
            // After PS-Error a node stays where it is until it is told
            // again (7.3.3.10).
            if state & verb::power::ERROR != 0 {
                ask(link, Verb::set_power_state(node, verb::power::D0))?;
            }
            link.pause(SETTLE_US);
        }
    }
    Ok(())
}
