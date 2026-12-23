//! IAudioCaptureClient, and the mix on its way to a loopback client.
//!
//! The kernel gives the mix as it is, floats at 48 kHz in stereo; here it is
//! cut into packets of a period and brought to the client's format. Whole
//! numbers are rounded, without the noise Windows adds.
//!
//! Measured on Windows 11 (`wasloop.c`): the order of the checks; that a
//! packet released with 0 frames comes again; that positions are the mix's
//! frames whatever the client's rate, and go on over Reset; that a packet
//! before which something is missing, the first one too, has
//! DATA_DISCONTINUITY; and that a full buffer keeps the oldest.

use crate::client::Shared;
use crate::format::{Format, MIX_CHANNELS};
use crate::hr;
use crate::object::{destroy, face, new, of};
use crate::os::{Lock, Pages};
use alloc::boxed::Box;
use alloc::collections::VecDeque;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use opos_audio::{Matrix, Ramp, Resampler, Sample, from_f32, to_f32};
use opos_audioclient::Stream;
use opos_com::{E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};
use opos_winabi::audio::{LOST, PERIOD, RATE, StreamInfo};

pub const IID_CAPTURE: Guid = guid("C8ADBD64-E71E-48A0-A4DE-185C395CD317");

const DATA_DISCONTINUITY: u32 = 1; // AUDCLNT_BUFFERFLAGS_*

const STEREO: usize = MIX_CHANNELS as usize;
/// Bytes of a frame of the mix.
pub const MIX_FRAME: usize = STEREO * Sample::F32.bytes();

/// The client's frames for `mixed` frames of the mix, rounded down.
fn scaled(mixed: u32, rate: u32) -> u32 {
    (u64::from(mixed) * u64::from(rate) / u64::from(RATE)) as u32
}

/// What GetBuffer gives.
#[derive(Clone, Copy)]
struct Packet {
    frames: u32,
    flags: u32,
    /// Of its first frame.
    position: u64,
    time: u64,
}

/// The program's side of a loopback stream.
pub struct Packets {
    /// The packet's samples, in the client's format.
    memory: Pages,
    format: Format,
    /// Frames the kernel's ring holds.
    ring: u32,
    state: Lock<State>,
}

struct State {
    /// The packet made last, until the program releases it.
    packet: Option<Packet>,
    held: bool,
    /// Frames taken from the ring since the last reset, and frames of the
    /// mix that found it full before them.
    read: u64,
    missed: u64,
    /// `StreamInfo::starved` as last seen.
    dropped: u64,
    /// Where something is missing: a place in the ring, counted as `read`
    /// is, and how many frames.
    gaps: VecDeque<(u64, u64)>,
    /// The next frame comes after a gap.
    broken: bool,
    /// Where the next frame lies in the mix, and when the last packet was.
    position: u64,
    time: u64,
    /// To the client's rate, if it is another one.
    resampler: Option<Resampler>,
    /// A period: of the mix as bytes and as samples, at the client's rate,
    /// and with its channels.
    bytes: Box<[u8]>,
    mixed: Box<[f32]>,
    paced: Box<[f32]>,
    spread: Box<[f32]>,
}

impl Packets {
    pub fn new(format: Format, ring: u32) -> Option<Packets> {
        // The resampler may give one frame more now and then.
        let frames = scaled(PERIOD, format.rate).max(PERIOD) as usize + 2;
        let period = PERIOD as usize;
        let resampler = (format.rate != RATE).then(|| Resampler::new(STEREO, RATE, format.rate));
        let state = State {
            packet: None,
            held: false,
            read: 0,
            missed: 0,
            dropped: 0,
            gaps: VecDeque::new(),
            broken: false,
            position: 0,
            time: 0,
            resampler,
            bytes: alloc::vec![0; period * MIX_FRAME].into(),
            mixed: alloc::vec![0.0; period * STEREO].into(),
            paced: alloc::vec![0.0; frames * STEREO].into(),
            spread: alloc::vec![0.0; frames * format.channels as usize].into(),
        };
        Some(Packets { memory: Pages::new(frames * format.block as usize)?, format, ring, state: Lock::new(state) })
    }

    /// Frames waiting, in the client's rate.
    pub fn padding(&self, stream: &Stream) -> u32 {
        let s = self.state.lock();
        s.packet.map_or(0, |p| p.frames) + scaled(stream.padding(), self.format.rate)
    }

    /// The stream is about to start: what comes next does not join what the
    /// ring still holds.
    pub fn starts(&self, stream: &Stream) {
        let mut s = self.state.lock();
        let end = s.read + u64::from(stream.padding());
        s.gaps.push_back((end, 0));
    }

    /// Empties the stopped stream, unless the program holds a packet.
    pub fn reset(&self, stream: &Stream) -> Result<(), i32> {
        let mut s = self.state.lock();
        if s.held {
            return Err(hr::BUFFER_OPERATION_PENDING);
        }
        stream.reset().map_err(crate::hresult)?;
        s.packet = None;
        (s.read, s.missed, s.dropped) = (0, 0, 0);
        s.gaps.clear();
        if let Some(r) = &mut s.resampler {
            r.reset();
        }
        Ok(())
    }

    fn next_size(&self, stream: &Stream) -> Result<u32, i32> {
        Ok(self.next(&mut self.state.lock(), stream)?.map_or(0, |p| p.frames))
    }

    fn get(&self, stream: &Stream) -> Result<Option<Packet>, i32> {
        let mut s = self.state.lock();
        if s.held {
            return Err(hr::OUT_OF_ORDER);
        }
        let packet = self.next(&mut s, stream)?;
        s.held = packet.is_some();
        Ok(packet)
    }

    fn release(&self, frames: u32) -> i32 {
        let mut s = self.state.lock();
        let Some(packet) = s.packet.filter(|_| s.held) else {
            return if frames == 0 { S_OK } else { hr::OUT_OF_ORDER };
        };
        if frames != 0 {
            if frames != packet.frames {
                return hr::INVALID_SIZE;
            }
            s.packet = None;
        }
        s.held = false;
        S_OK
    }

    /// The packet the program has not released yet, else a new one if a
    /// period has come. A lost stream says so once it is empty.
    fn next(&self, s: &mut State, stream: &Stream) -> Result<Option<Packet>, i32> {
        while s.packet.is_none() {
            while let Some((_, count)) = s.gaps.front().copied().filter(|&(at, _)| at <= s.read) {
                s.gaps.pop_front();
                s.position += count;
                s.missed += count;
                s.broken = true;
            }
            let frames = s.gaps.front().map_or(PERIOD, |&(at, _)| (at - s.read).min(u64::from(PERIOD)) as u32);
            if stream.padding() < frames {
                let info = stream.info().map_err(crate::hresult)?;
                return if info.state == LOST { Err(hr::DEVICE_INVALIDATED) } else { Ok(None) };
            }
            let bytes = frames as usize * MIX_FRAME;
            let (a, b) = stream.ready();
            // SAFETY: these frames are ours until `consume`: the lock around
            // `State` lets one thread at a time read.
            let (a, b) = unsafe { (&*a, &*b) };
            let first = a.len().min(bytes);
            s.bytes[..first].copy_from_slice(&a[..first]);
            s.bytes[first..bytes].copy_from_slice(&b[..bytes - first]);
            stream.consume(frames);
            let info = stream.info().map_err(crate::hresult)?;
            // The ring can only have been full up to here.
            if info.starved > s.dropped {
                s.gaps.push_back((s.read + u64::from(self.ring), info.starved - s.dropped));
                s.dropped = info.starved;
            }
            let given = self.convert(s, frames);
            if given != 0 {
                let time = heard(&info, s.read + s.missed).max(s.time);
                let flags = if s.broken { DATA_DISCONTINUITY } else { 0 };
                s.packet = Some(Packet { frames: given, flags, position: s.position, time });
                (s.time, s.broken) = (time, false);
            }
            s.read += u64::from(frames);
            s.position += u64::from(frames);
        }
        Ok(s.packet)
    }

    /// Brings `frames` frames of the mix to the client's format; how many
    /// there are then.
    fn convert(&self, s: &mut State, frames: u32) -> u32 {
        let State { resampler, bytes, mixed, paced, spread, .. } = s;
        let mixed = &mut mixed[..frames as usize * STEREO];
        to_f32(Sample::F32, &bytes[..frames as usize * MIX_FRAME], mixed);
        let stereo = match resampler {
            Some(r) => {
                let (_, given) = r.run(mixed, paced);
                &paced[..given * STEREO]
            }
            None => &*mixed,
        };
        let given = stereo.len() / STEREO;
        let channels = self.format.channels as usize;
        let samples = if channels == STEREO {
            stereo
        } else {
            let out = &mut spread[..given * channels];
            out.fill(0.0);
            if channels == 1 {
                Matrix::standard(STEREO, 0, 1).mix(Ramp { from: 1.0, to: 1.0 }, stereo, out);
            } else {
                // The front pair is first in every layout.
                for (from, to) in stereo.chunks_exact(STEREO).zip(out.chunks_exact_mut(channels)) {
                    to[..STEREO].copy_from_slice(from);
                }
            }
            &*out
        };
        // SAFETY: the memory has room for a period, and no packet is out.
        let out = unsafe { core::slice::from_raw_parts_mut(self.memory.start(), given * self.format.block as usize) };
        from_f32(self.format.sample, samples, out);
        given as u32
    }
}

/// When frame `n` of those mixed since the last reset is heard.
fn heard(info: &StreamInfo, n: u64) -> u64 {
    info.time.saturating_sub(info.played.saturating_sub(n) * 10_000_000 / u64::from(RATE))
}

// -------------------------------------------------------- the object ----

#[repr(C)]
struct Capture {
    head: Head,
    face: Face<Table>,
    client: Shared,
}

#[repr(C)]
struct Table {
    base: Unknown,
    get_buffer: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32, *mut u64, *mut u64) -> i32,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    get_next_packet_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
}

static TABLE: Table = Table { base: UNKNOWN, get_buffer, release_buffer, get_next_packet_size };
static KIND: Kind = Kind {
    faces: &[(IID_CAPTURE, offset_of!(Capture, face)), (crate::client::IID_AGILE, offset_of!(Capture, face))],
    destroy: destroy::<Capture>,
};

/// A loopback client's IAudioCaptureClient, with one reference.
pub fn service(client: Shared) -> *mut Head {
    new(|head| Capture { head: crate::object::head(&KIND), face: face(&TABLE, head), client }) as *mut Head
}

unsafe extern "system" fn get_buffer(this: *mut c_void, data: *mut *mut u8, frames: *mut u32, flags: *mut u32, position: *mut u64, time: *mut u64) -> i32 {
    if data.is_null() || frames.is_null() || flags.is_null() {
        return E_POINTER;
    }
    // SAFETY: a capture client's face, by COM's rules; the pointers are
    // checked, here and below.
    unsafe {
        data.write(null_mut());
        frames.write(0);
        let client = &of::<Capture>(this).client;
        let packets = match client.packets() {
            Ok(p) => p,
            Err(e) => return e,
        };
        let packet = match packets.get(client.stream()) {
            Ok(Some(p)) => p,
            Ok(None) => return hr::BUFFER_EMPTY,
            Err(e) => return e,
        };
        data.write(packets.memory.start());
        frames.write(packet.frames);
        flags.write(packet.flags);
        if !position.is_null() {
            position.write(packet.position);
        }
        if !time.is_null() {
            time.write(packet.time);
        }
    }
    S_OK
}

unsafe extern "system" fn release_buffer(this: *mut c_void, frames: u32) -> i32 {
    // SAFETY: a capture client's face, by COM's rules.
    match unsafe { &of::<Capture>(this).client }.packets() {
        Ok(p) => p.release(frames),
        Err(e) => e,
    }
}

unsafe extern "system" fn get_next_packet_size(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a capture client's face, by COM's rules; `out` is checked.
    unsafe {
        let client = &of::<Capture>(this).client;
        match client.packets().and_then(|p| p.next_size(client.stream())) {
            Ok(n) => out.write(n),
            Err(e) => return e,
        }
    }
    S_OK
}
