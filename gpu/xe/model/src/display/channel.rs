//! The AUX channels (2c1, "DDI_AUX_CTL"; vol 12, "DDI AUX Channel").

use super::{breach, sink};
use crate::Log;

/// Power of each channel's pins: a request in each odd bit, its state below.
pub const POWER: u32 = 0x4_5440;
pub const POWER_2: u32 = 0x4_5444;

const BUSY: u32 = 1 << 31;
const DONE: u32 = 1 << 30;
const INTERRUPT: u32 = 1 << 29;
const LATE: u32 = 1 << 28;
const BROKEN: u32 = 1 << 25;

/// Ports A, B and C, then the six of USB-C.
#[derive(Default)]
pub struct Channel {
    control: u32,
    data: [u8; 20],
    /// The answer, and whether there is one, until the wait is over.
    answer: Option<(sink::Reply, bool)>,
    sink: sink::Sink,
}

/// Which channel a register belongs to.
pub fn find(reg: u32) -> Option<usize> {
    let own = reg & 0xFF;
    ((0x6_4010..0x6_4900).contains(&reg) && (0x10..0x28).contains(&own)).then_some((reg >> 8 & 0xF) as usize).filter(|i| *i < 9)
}

/// The bit of the ports' interrupts that says a channel is done.
pub fn done(channel: usize) -> u32 {
    if channel < 3 { 1 << channel } else { 1 << (channel + 5) }
}

impl Channel {
    /// The first look at a transaction still finds it busy.
    pub fn read(&mut self, own: u32) -> u32 {
        if own != 0x10 {
            let at = (own - 0x14) as usize;
            return u32::from_be_bytes([0, 1, 2, 3].map(|i| self.data[at + i]));
        }
        let value = self.control;
        self.finish();
        value
    }

    fn finish(&mut self) {
        if let Some((reply, there)) = self.answer.take() {
            self.control &= !(BUSY | 0x1F << 20);
            self.control |= DONE;
            if there {
                self.data = reply.bytes;
                self.control |= (reply.size as u32) << 20;
            } else {
                self.control |= LATE;
            }
        }
    }

    /// True if a transaction ended and raises an interrupt.
    pub fn write(&mut self, reg: u32, value: u32, powered: bool, screen: Option<(u32, u32)>, log: &mut Log) -> bool {
        let mut need = |kept: bool, place, rule| {
            if !kept {
                log.note(breach("DDI_AUX_CTL", place, rule, reg, value));
            }
            kept
        };
        if !need(self.answer.is_none(), "2c1:343", "nothing is changed while the channel is busy") {
            return false;
        }
        let own = reg & 0xFF;
        if own != 0x10 {
            let at = (own - 0x14) as usize;
            self.data[at..at + 4].copy_from_slice(&value.to_be_bytes());
            return false;
        }
        // Three bits go away when they are written.
        let kept = self.control & (DONE | LATE | BROKEN) & !value;
        self.control = value & !(BUSY | DONE | LATE | BROKEN) | kept;
        if value & BUSY == 0 {
            return false;
        }
        let size = (value >> 20 & 0x1F) as usize;
        let good = need((1..=20).contains(&size), "2c1:344", "a message has 1 to 20 bytes")
            & need(powered, "2c1:343", "the channel's pins have power before it is used")
            & need(value & 0x1F >= 25, "2c1:345", "at least 25 pulses go before a message")
            & need(value >> 26 & 3 != 0, "2c1:344", "the time to wait is at least 600 us");
        if !good {
            return false;
        }
        let reply = screen.and_then(|size_of| self.sink.answer(&self.data[..size], size_of));
        self.answer = Some((reply.unwrap_or_default(), reply.is_some()));
        self.control |= BUSY;
        // Who waits for the interrupt looks after it.
        let told = value & INTERRUPT != 0;
        if told {
            self.finish();
        }
        told
    }
}
