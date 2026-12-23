//! The sound card's buffer as the mixing thread holds it: opened when the
//! first stream runs, closed when nothing has played for a while.

use core::cell::Cell;
use opos_audioclient::nt::{self, Handle, Mapped};
use opos_mixer::Device;
use opos_winabi::audio::*;
use opos_winabi::plain::Plain;

/// Longest wait for a period: a card that says nothing for this long has
/// failed.
const SILENT_CARD: u32 = 1_000;

/// An open output. The fields are dropped in this order: closing the handle
/// stops the card, then the buffer goes.
pub struct Output {
    handle: Handle,
    buffer: Mapped,
    bits: u32,
    /// The output that was asked for; what plays may be the null card.
    pub asked: u32,
    /// The mixer device's serial when `wait` last looked.
    serial: Cell<u32>,
}

impl Output {
    /// Opens output `id`, stopped and silent; if it cannot play the mix, the
    /// null card where there is one, so that programs go on.
    pub fn open(id: u32) -> Result<Output, i32> {
        let handle = nt::open(RENDER)?;
        let outputs: Outputs = nt::ask(&handle, OUTPUTS, &[])?;
        let all = &outputs.outputs[..outputs.count.min(MAX_OUTPUTS as u32) as usize];
        let named = all.iter().filter(|o| o.id == id);
        let nobody = all.iter().filter(|o| o.kind == KIND_NULL && o.id != id);
        let mut error = nt::status::NOT_FOUND;
        for o in named.chain(nobody) {
            match Output::on(&handle, o) {
                Ok((buffer, bits)) => return Ok(Output { handle, buffer, bits, asked: id, serial: Cell::new(0) }),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    /// Opens `o` in the best format it has.
    fn on(handle: &Handle, o: &opos_winabi::audio::Output) -> Result<(Mapped, u32), i32> {
        let bits = [BITS_32, BITS_24, BITS_16].into_iter().find(|b| o.bits & b != 0).ok_or(nt::status::INVALID_PARAMETER)?;
        let how = OpenOutput { output: o.id, rate: RATE, bits, period: PERIOD, periods: PERIODS, reserved: 0 };
        let opened: OpenedOutput = nt::ask(handle, OPEN, how.as_bytes())?;
        let buffer = Mapped::new(opened.section)?;
        // Volumes are the mixer's: the amplifier leaves the samples alone.
        if o.quietest < o.loudest {
            let _: i32 = nt::ask(handle, AMPLIFIER, 0i32.clamp(o.quietest, o.loudest).as_bytes())?;
        }
        Ok((buffer, bits))
    }

    /// The buffer for the engine, which must be closed before `self` goes.
    pub fn device(&self) -> Option<Device> {
        // SAFETY: the view is ours alone and as long as `self`.
        unsafe { Device::new(self.buffer.base, self.buffer.bytes, self.bits) }
    }

    pub fn start(&self) -> Result<(), i32> {
        nt::tell(&self.handle, START, &[])
    }

    /// Where the card is now.
    pub fn now(&self) -> Result<OutputNow, i32> {
        nt::ask(&self.handle, WAIT, WaitOutput { periods: 0, serial: 0, timeout: 0 }.as_bytes())
    }

    /// Waits until more than `periods` have been played; an error if that
    /// does not happen.
    pub fn wait(&self, periods: u64) -> Result<OutputNow, i32> {
        let end = nt::now() + u64::from(SILENT_CARD) * 10_000;
        loop {
            // It also returns when the serial moves, which is the other
            // thread's business: then only its new value counts.
            let now: OutputNow = nt::ask(&self.handle, WAIT, WaitOutput { periods, serial: self.serial.get(), timeout: SILENT_CARD }.as_bytes())?;
            self.serial.set(now.serial);
            if now.periods > periods {
                return Ok(now);
            }
            if now.time >= end {
                return Err(nt::status::NO_SUCH_DEVICE);
            }
        }
    }
}
