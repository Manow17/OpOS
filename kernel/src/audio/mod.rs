//! The audio devices (Phase 7, interfaces A and B): `\Device\Audio\Render`
//! over any [`Card`], the programs' streams with their shared rings,
//! volumes and sessions, and the mixer's side (`opos_winabi::audio`).
//!
//! Piece 1 put the interface here: the cards' trait and the seams other
//! files call. There is no device yet, so opening one of the names gives
//! STATUS_OBJECT_NAME_NOT_FOUND and `opos-audioclient` keeps its own time.
//! Piece 5 builds the devices, the null card and the mixer's start.

// Until piece 5 opens the devices and piece 4 registers a card.
#![allow(dead_code)]

use crate::ntstatus::*;
use crate::proc::Process;
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::audio as abi;

/// A sound card: `drivers/hda.rs`, and the null card. One output at a time.
pub trait Card: Send + Sync {
    /// The outputs, always in the same order; `audio` makes the ids.
    fn outputs(&self) -> Vec<abi::Output>;
    /// Whether the buffer's frames must lie below 4 GiB.
    fn low_memory(&self) -> bool;
    /// `frames`: the buffer's pages in order, zeroed, kept until `close`.
    fn open(&self, how: &abi::OpenOutput, frames: &[u64]) -> Result<(), NtStatus>;
    fn start(&self) -> Result<(), NtStatus>;
    fn stop(&self);
    fn close(&self);
    /// Frames played since `open` and when that was so; never goes back.
    fn position(&self) -> (u64, u64);
    /// Sets the amplifier (hundredths of a dB); what it could give.
    fn amplifier(&self, value: i32) -> i32;
}

static CARDS: SpinLock<Vec<Arc<dyn Card>>> = SpinLock::new(Vec::new());

/// Adds a card, at start-up; the first is card 0.
pub fn register(card: Arc<dyn Card>) {
    CARDS.lock().push(card);
}

/// A period of `card`'s buffer has been played, at `time` (in units of
/// 100 ns): from the card's interrupt.
pub fn period(_card: &dyn Card, _time: u64) {}

/// An output of `card` was plugged in or unplugged: from any context.
pub fn plugged(_card: &dyn Card) {}

/// After the cards' drivers have started.
pub fn init() {}

/// An open handle to one of the audio devices.
pub enum Handle {
    Render,
    Mixer,
    Stream,
    Control,
}

/// NtCreateFile on `name`: None if it is not an audio device's.
pub fn open(_p: &Arc<Process>, name: &str) -> Option<Result<Arc<Handle>, NtStatus>> {
    [abi::RENDER, abi::MIXER, abi::STREAM, abi::CONTROL].iter().any(|d| name.eq_ignore_ascii_case(d)).then_some(Err(OBJECT_NAME_NOT_FOUND))
}

/// NtDeviceIoControlFile on a handle: bytes in, bytes out, how many.
pub fn ioctl(_h: &Arc<Handle>, _p: &Arc<Process>, _code: u32, _inp: &[u8], _out: &mut [u8]) -> Result<usize, NtStatus> {
    Err(INVALID_DEVICE_REQUEST)
}
