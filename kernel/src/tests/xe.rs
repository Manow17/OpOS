//! Intel's Xe-LP driver (Phase 8 piece 20): which chips it takes, and the
//! GPU's tests of every engine (`tests/gpu.rs`) over it, in Xe's own
//! commands. They need `opos.xe=model`, and pass at once without.

use super::gpu::{Commands, EVERY_ENGINE, rig::Rig};
use super::{TestResult, Tests};
use crate::drivers::xe::{is_wanted, model::broken};
use crate::fwcfg;
use crate::gpu::{Choice, abi, adapter};
use alloc::format;
use alloc::vec::Vec;

pub const TESTS: Tests = &[("xe_which_chips", which_chips), ("xe_only_when_there", only_when_there), ("xe_every_engine_tests", every_engine)];

/// A chip taken for a relative of a documented one, as the PC's own, only
/// with `try`; others never.
fn which_chips() -> TestResult {
    for (device, wanted) in [(0x4C8A, [true, false, true]), (0xA780, [false, false, true]), (0x1912, [false; 3])] {
        let is = [Choice::Proven, Choice::Off, Choice::Try].map(|c| is_wanted(device, c));
        if is != wanted {
            return Err(format!("{device:04x} is used: {is:?}, not {wanted:?}"));
        }
    }
    Ok(())
}

fn on_the_model() -> bool {
    fwcfg::value("opos.xe") == Some("model")
}

/// QEMU has no such chip: without the model there is no such adapter.
fn only_when_there() -> TestResult {
    let all = adapter::list();
    let xe = all.list[..all.count as usize].iter().filter(|a| a.kind == abi::KIND_XE).count();
    if xe != usize::from(on_the_model()) { Err(format!("{xe} adapter(s) of Xe-LP")) } else { Ok(()) }
}

fn every_engine() -> TestResult {
    if !on_the_model() {
        return Ok(());
    }
    let rig = Rig::new(&XeCommands)?;
    for (name, test) in EVERY_ENGINE {
        kprintln!("  over Xe-LP: {}", name);
        test(&rig).map_err(|e| format!("{name}: {e}"))?;
        if let Some(rule) = broken() {
            return Err(format!("{name}: a rule of the manual is broken: {rule}"));
        }
    }
    Ok(())
}

/// Commands of Intel's volume 2a that the render and the copy engine both
/// know; the pages are its.
struct XeCommands;

const MI_BATCH_BUFFER_END: u32 = 0x0A << 23;
/// Polls (bit 15) until memory is at least the word given (1 in 14:12);
/// p.1041.
const MI_SEMAPHORE_WAIT: u32 = 0x1C << 23 | 1 << 15 | 1 << 12 | 3;
/// Four bytes; the engine waits for them (p.977).
const MI_COPY_MEM_MEM: u32 = 0x2E << 23 | 3;
/// On eight bytes (1 in 20:19), with the operand here (18), and the engine
/// waits until it is done (17). MI_STORE_DATA_IMM does not say when it is
/// (p.1051), and what follows may read it. P.959.
const MI_ATOMIC: u32 = 0x2F << 23 | 1 << 19 | 1 << 18 | 1 << 17 | 9;
const MOVE: u32 = 0x24 << 8;
const OR: u32 = 0x22 << 8;
/// In the device's own addresses (bit 8).
const MI_BATCH_BUFFER_START: u32 = 0x31 << 23 | 1 << 8 | 1;

fn halves(v: u64) -> [u32; 2] {
    [v as u32, (v >> 32) as u32]
}

fn atomic(p: &mut Vec<u32>, what: u32, to: u64, operand: u64) {
    let ([low, high], [first, second]) = (halves(to), halves(operand));
    // The words of the operand and of a second one, by turns.
    p.extend([MI_ATOMIC | what, low, high, first, 0, second, 0, 0, 0, 0, 0]);
}

impl Commands for XeCommands {
    fn kind(&self) -> u32 {
        abi::KIND_XE
    }

    /// An unsuccessful MI_SEMAPHORE_WAIT changes contexts.
    fn lets_by(&self) -> bool {
        true
    }

    /// The manual describes the register of bits 47:44 (volume 2c-1 p.906)
    /// and none of the others.
    fn fault_bits(&self) -> u64 {
        0xF << 44
    }

    fn write(&self, p: &mut Vec<u32>, to: u64, value: u64) {
        atomic(p, MOVE, to, value);
    }

    fn copy(&self, p: &mut Vec<u32>, to: u64, from: u64) {
        for half in [0, 4] {
            let ([low, high], [from_low, from_high]) = (halves(to + half), halves(from + half));
            p.extend([MI_COPY_MEM_MEM, low, high, from_low, from_high]);
        }
        // Behind both, at the same place: what follows finds them there.
        atomic(p, OR, to, 0);
    }

    fn wait(&self, p: &mut Vec<u32>, at: u64, value: u64) {
        let [low, high] = halves(at);
        p.extend([MI_SEMAPHORE_WAIT, value as u32, low, high, 0]);
    }

    fn hang(&self, p: &mut Vec<u32>, here: u64) {
        let [low, high] = halves(here);
        p.extend([MI_BATCH_BUFFER_START, low, high]);
    }

    fn end(&self, p: &mut Vec<u32>) {
        p.push(MI_BATCH_BUFFER_END);
        if p.len() % 2 != 0 {
            p.push(0);
        }
    }
}
