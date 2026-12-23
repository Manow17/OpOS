//! WAVEFORMATEX as DirectSound reads it.
//!
//! Windows checks a format twice, and a program can tell the two apart by
//! what is left in its pointer: [`Wave::read`] finds what makes no sense at
//! all, [`Wave::playable`] what no buffer can be made of. The rules and
//! their order were measured on Windows 11 (`win/tests/c/dscreate.c`).

use crate::mix::Format;
use crate::{DSERR_BADFORMAT, E_INVALIDARG, E_NOTIMPL};
use alloc::vec::Vec;
use opos_audio::Sample;
use opos_com::{Guid, guid};

const PCM: u16 = 1;
const FLOAT: u16 = 3;
const EXTENSIBLE: u16 = 0xFFFE;
/// The sub-format of tag `n` is this with `n` in its first field.
const SUBFORMAT: Guid = guid("00000000-0000-0010-8000-00AA00389B71");

/// Bytes of a WAVEFORMATEX, and of what WAVEFORMATEXTENSIBLE adds.
const PLAIN: usize = 18;
const MORE: usize = 22;

/// A format a program gave.
#[derive(Clone)]
pub struct Wave {
    /// As GetFormat gives it back.
    bytes: Vec<u8>,
}

impl Wave {
    /// What every primary buffer starts with: 22,050 Hz, stereo, 8 bits.
    pub fn primary() -> Wave {
        let mut bytes = Vec::with_capacity(PLAIN);
        for (value, size) in [(1, 2), (2, 2), (22_050, 4), (44_100, 4), (2, 2), (8, 2), (0u32, 2)] {
            bytes.extend_from_slice(&value.to_le_bytes()[..size]);
        }
        Wave { bytes }
    }

    /// Reads and checks a program's format.
    ///
    /// # Safety
    /// `p` is null or points to a WAVEFORMATEX with the `cbSize` bytes that
    /// follow it if its tag is WAVE_FORMAT_EXTENSIBLE.
    pub unsafe fn read(p: *const u8) -> Result<Wave, i32> {
        if p.is_null() {
            return Err(E_INVALIDARG);
        }
        // SAFETY: the caller's word. Without the extensible tag the bytes
        // that follow, and their number, mean nothing.
        let bytes = unsafe {
            let tag = (p as *const u16).read_unaligned();
            let more = if tag == EXTENSIBLE { (p.add(16) as *const u16).read_unaligned() } else { 0 };
            core::slice::from_raw_parts(p, PLAIN + usize::from(more))
        };
        let mut wave = Wave { bytes: bytes.to_vec() };
        if wave.tag() != EXTENSIBLE {
            wave.bytes[16..PLAIN].fill(0);
        }
        if wave.sound() { Ok(wave) } else { Err(E_INVALIDARG) }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// nBlockAlign.
    pub fn frame(&self) -> u32 {
        u32::from(self.u16(12))
    }

    pub fn channels(&self) -> u32 {
        u32::from(self.u16(2))
    }

    pub fn rate(&self) -> u32 {
        self.u32(4)
    }

    /// nAvgBytesPerSec.
    pub fn bytes_per_second(&self) -> u32 {
        self.u32(8)
    }

    pub fn is_extensible(&self) -> bool {
        self.tag() == EXTENSIBLE
    }

    /// 8 or 16-bit PCM or 32-bit float in one or two channels: what buffers
    /// with effects can hold.
    pub fn takes_effects(&self) -> bool {
        let sample = match self.kind() {
            Some(PCM) => self.bits() <= 16,
            kind => kind == Some(FLOAT),
        };
        sample && self.channels() <= 2
    }

    /// The format as the mixer knows it.
    pub fn playable(&self) -> Result<Format, i32> {
        let (channels, mask, valid) = if self.is_extensible() { (self.channels(), self.u32(20), self.u16(18)) } else { (self.channels(), 0, 0) };
        if channels > 2 && (!self.is_extensible() || mask != 0 && mask.count_ones() < channels) {
            return Err(E_INVALIDARG);
        }
        let sample = match (self.kind(), self.bits()) {
            (Some(FLOAT), _) => Sample::F32,
            (Some(PCM), 8) => Sample::U8,
            (Some(PCM), 16) => Sample::I16,
            (Some(PCM), 24) => Sample::I24,
            (Some(PCM), _) => Sample::I32,
            _ => return Err(E_NOTIMPL),
        };
        let whole = valid == 0 || valid == self.bits();
        let part = matches!((sample, valid), (Sample::I24, 20) | (Sample::I32, 20 | 24));
        if !whole && !part {
            return Err(E_INVALIDARG);
        }
        if channels > 2 && mask == 0 {
            return Err(DSERR_BADFORMAT);
        }
        Ok(Format { sample, channels, mask, rate: self.rate() })
    }

    /// PCM or FLOAT, by the tag or the sub-format; `None` for the rest,
    /// which `sound` lets pass and `playable` refuses.
    fn kind(&self) -> Option<u16> {
        let tag = if self.is_extensible() {
            let sub = self.sub_format();
            if (Guid { a: 0, ..sub }) != SUBFORMAT {
                return None;
            }
            sub.a
        } else {
            u32::from(self.tag())
        };
        [PCM, FLOAT].into_iter().find(|&t| u32::from(t) == tag)
    }

    /// Whether the fields agree with each other.
    fn sound(&self) -> bool {
        if self.is_extensible() {
            if self.bytes.len() < PLAIN + MORE {
                return false;
            }
            let none = Guid { a: 0, b: 0, c: 0, d: [0; 8] };
            if self.sub_format() == none || self.u16(18) > self.bits() || self.u32(20).count_ones() > self.channels() {
                return false;
            }
        }
        let bits = match self.kind() {
            Some(PCM) => matches!(self.bits(), 8 | 16 | 24 | 32),
            Some(_) => self.bits() == 32,
            None => return true,
        };
        let frame = self.channels() * u32::from(self.bits()) / 8;
        let (exact, given) = (u64::from(self.rate()) * u64::from(frame), u64::from(self.bytes_per_second()));
        bits && frame != 0 && (100..=200_000).contains(&self.rate()) && self.frame() == frame && exact.abs_diff(given) * 20 <= exact
    }

    fn tag(&self) -> u16 {
        self.u16(0)
    }

    fn bits(&self) -> u16 {
        self.u16(14)
    }

    fn sub_format(&self) -> Guid {
        let d = &self.bytes[32..40];
        Guid { a: self.u32(24), b: self.u16(28), c: self.u16(30), d: [d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]] }
    }

    fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.bytes[at], self.bytes[at + 1]])
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from(self.u16(at)) | u32::from(self.u16(at + 2)) << 16
    }
}
