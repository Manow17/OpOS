//! The audio devices (Phase 7): what the kernel (`kernel/src/audio/`), the
//! mixer (`audiodg.exe`) and the audio DLLs (through `opos-audioclient`)
//! say to each other. ARCHITECTURE.md, "Audio devices", has the rules.
//!
//! * [`RENDER`], interface A: the device's cyclic buffer, filled with
//!   integer samples by the mixer; the device repeats it for ever.
//! * [`STREAM`], interface B: a program's stream. Opening it makes one,
//!   closing its handle ends it; its samples go through a [`Ring`].
//! * [`CONTROL`]: volumes and sessions, for any process.
//! * [`MIXER`]: the mixer's side of the streams.
//!
//! Every call is NtDeviceIoControlFile, always synchronous, with lengths
//! that are exactly the structures'. Reserved fields are zero. Times are
//! QueryPerformanceCounter's in units of 100 ns. An `f32` passes through
//! the kernel as 32 bits: who reads one treats what is not a number as 0
//! and clamps the rest.

pub const RENDER: &str = "\\Device\\Audio\\Render"; // interface A, the mixer's
pub const MIXER: &str = "\\Device\\Audio\\Mixer"; // interface B, the mixer's side
pub const STREAM: &str = "\\Device\\Audio\\Stream"; // interface B, a program's stream
pub const CONTROL: &str = "\\Device\\Audio\\Control"; // interface B, volumes and sessions
pub const DEVICE_TYPE: u32 = 0x8001;
const fn code(f: u32) -> u32 { (DEVICE_TYPE << 16) | (f << 2) | 3 }

pub const RATE: u32 = 48_000; // the mix: f32, stereo
pub const PERIOD: u32 = 480; // frames mixed at a time (10 ms)
pub const PERIODS: u32 = 4; // of the device's buffer
pub const AHEAD: u32 = 2; // periods the mixer keeps filled
pub const MAX_OUTPUTS: usize = 8;
pub const MAX_CHANNELS: usize = 8;
pub const MAX_STREAMS: usize = 256;
pub const MAX_SESSIONS: usize = 64;
pub const MAX_RING_BYTES: u32 = 4 << 20;

// ---- RENDER ----------------------------------------------------------
pub const OUTPUTS: u32 = code(1); // out: Outputs (CONTROL answers it too)
pub const OPEN: u32 = code(2); // in: OpenOutput, out: OpenedOutput
pub const START: u32 = code(3); // STREAM too
pub const STOP: u32 = code(4); // STREAM too
pub const WAIT: u32 = code(5); // in: WaitOutput, out: OutputNow
pub const AMPLIFIER: u32 = code(6); // in: i32, out: i32 (hundredths of a dB)
pub const CANCEL: u32 = code(7); // CONTROL too

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Output {
    /// Card << 8 | output of the card; lasts while the system runs.
    pub id: u32,
    /// KIND_*.
    pub kind: u32,
    /// 0 or 1; 1 where a jack cannot tell.
    pub plugged: u32,
    /// Bit i: RATES[i].
    pub rates: u32,
    /// BITS_*.
    pub bits: u32,
    /// The amplifier's range, hundredths of a dB.
    pub quietest: i32,
    pub loudest: i32,
    pub reserved: u32,
    /// Zero-terminated.
    pub name: [u16; 64],
}

pub const KIND_NULL: u32 = 0; // plays in time and is heard by nobody
pub const KIND_SPEAKER: u32 = 1;
pub const KIND_HEADPHONES: u32 = 2;
pub const KIND_LINE: u32 = 3;
pub const KIND_DIGITAL: u32 = 4;
pub const RATES: [u32; 6] = [32_000, 44_100, 48_000, 88_200, 96_000, 192_000];
pub const BITS_16: u32 = 1; // i16
pub const BITS_24: u32 = 2; // i32, the low 8 bits zero
pub const BITS_32: u32 = 4; // i32

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Outputs {
    /// Moves when an output, a stream or a level changes; CONTROL and MIXER
    /// give the same one.
    pub serial: u32,
    pub count: u32,
    pub outputs: [Output; MAX_OUTPUTS],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OpenOutput {
    pub output: u32,
    pub rate: u32,
    /// One BITS_*.
    pub bits: u32,
    /// Frames; period * frame size is a multiple of 128 bytes.
    pub period: u32,
    /// 2 to 16.
    pub periods: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OpenedOutput {
    /// Handle: the cyclic buffer, zeroed, stereo, from offset 0.
    pub section: u64,
    pub bytes: u32,
    /// Bytes of a frame: 4 or 8.
    pub frame: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WaitOutput {
    /// Return once more than this many have been played.
    pub periods: u64,
    /// Or once the serial is not this one.
    pub serial: u32,
    /// Or after this many ms (u32::MAX: no limit).
    pub timeout: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OutputNow {
    /// Played since OPEN.
    pub periods: u64,
    /// When the last one's interrupt came.
    pub period_time: u64,
    /// Frames played since OPEN.
    pub position: u64,
    /// When the position was read.
    pub time: u64,
    pub serial: u32,
    /// Of the periods, how many came late.
    pub late: u32,
}

// ---- STREAM ----------------------------------------------------------
pub const FORMAT: u32 = code(16); // in: StreamFormat, out: StreamOpened; once
pub const EVENT: u32 = code(17); // in: u64, an event's handle or 0
pub const RESET: u32 = code(18); // stopped streams only: both counters to 0
pub const VOLUME: u32 = code(19); // in: [f32; MAX_CHANNELS], 0 to 1
pub const INFO: u32 = code(20); // out: StreamInfo

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamFormat {
    /// 1,000 to 200,000.
    pub rate: u32,
    /// 1 to MAX_CHANNELS.
    pub channels: u32,
    /// SPEAKER_* bits, 0: the usual ones for the count.
    pub mask: u32,
    /// SAMPLE_*.
    pub sample: u32,
    /// Frames, any number; at most MAX_RING_BYTES in bytes.
    pub ring: u32,
    /// LOOPBACK.
    pub flags: u32,
    /// A GUID; zeros: the process's own session.
    pub session: [u8; 16],
}

pub const SAMPLE_U8: u32 = 1;
pub const SAMPLE_I16: u32 = 2;
pub const SAMPLE_I24: u32 = 3; // 3 bytes
pub const SAMPLE_I32: u32 = 4;
pub const SAMPLE_F32: u32 = 5;
pub const LOOPBACK: u32 = 1; // the program reads what the mixer mixed

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamOpened {
    /// Handle: a Ring page, then the samples at RING_DATA.
    pub section: u64,
    /// Of the section.
    pub bytes: u32,
    /// Bytes of a frame.
    pub frame: u32,
    pub id: u32,
    pub reserved: u32,
}

pub const RING_DATA: usize = 4096;

#[repr(C)]
pub struct Ring {
    /// Frames ever written.
    pub written: core::sync::atomic::AtomicU64,
    _pad: [u64; 7],
    /// Frames ever read.
    pub read: core::sync::atomic::AtomicU64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamInfo {
    /// The stream's own frames mixed so far.
    pub played: u64,
    /// When the last of them is heard, mostly in the future.
    pub time: u64,
    /// Mixed frames of silence while it had nothing.
    pub starved: u64,
    /// STOPPED, RUNNING or LOST (no mixer, no output).
    pub state: u32,
    pub reserved: u32,
}

pub const STOPPED: u32 = 0;
pub const RUNNING: u32 = 1;
pub const LOST: u32 = 2;

// ---- CONTROL ---------------------------------------------------------
pub const LEVELS: u32 = code(32); // out: Levels, then its Sessions
pub const SET_MASTER: u32 = code(33); // in: Level
pub const SET_SESSION: u32 = code(34); // in: SessionLevel
pub const NAME_SESSION: u32 = code(35); // in: SessionName
pub const SET_OUTPUT: u32 = code(36); // in: u32, an output's id or DEFAULT
pub const WAIT_CHANGE: u32 = code(37); // in: WaitChange, out: u32 serial
pub const DEFAULT: u32 = u32::MAX; // headphones if plugged in, else the first

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Level {
    /// 0 to 1, a factor of the samples.
    pub volume: f32,
    pub muted: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Levels {
    pub serial: u32,
    /// Session records that follow.
    pub count: u32,
    pub master: Level,
    /// What SET_OUTPUT gave.
    pub chosen: u32,
    /// What plays now.
    pub output: u32,
    /// Of the last period, after the master volume.
    pub peak: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Session {
    pub id: [u8; 16],
    pub process: u32,
    /// Streams that run.
    pub active: u32,
    pub level: Level,
    pub peak: [f32; 2],
    /// NAME_SESSION's, else empty.
    pub name: [u16; 64],
    /// The process's file name, by the kernel.
    pub program: [u16; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SessionLevel {
    pub id: [u8; 16],
    pub process: u32,
    pub reserved: u32,
    pub level: Level,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SessionName {
    /// Of the calling process.
    pub id: [u8; 16],
    pub name: [u16; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WaitChange {
    pub serial: u32,
    pub timeout: u32,
}

// ---- MIXER -----------------------------------------------------------
pub const STREAMS: u32 = code(48); // out: Streams, then its MixStreams
pub const DONE: u32 = code(49); // in: Mixed, then StreamDones; out: u32 serial

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Streams {
    pub serial: u32,
    pub count: u32,
    pub master: Level,
    /// To play on: SET_OUTPUT's, resolved.
    pub output: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MixStream {
    /// The kernel's copy, checked.
    pub format: StreamFormat,
    /// A handle of the mixer's, the same in every answer.
    pub section: u64,
    /// Never used again.
    pub id: u32,
    /// Moves with RESET.
    pub epoch: u32,
    /// STOPPED or RUNNING.
    pub state: u32,
    pub reserved: u32,
    /// As last stored: a new mixer goes on from them, and from Ring.read.
    pub played: u64,
    pub starved: u64,
    pub volume: [f32; MAX_CHANNELS],
    pub session: Level,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mixed {
    /// When the frame `played` counts to is heard.
    pub time: u64,
    pub peak: [f32; 2],
    /// Periods missed since the last call because the interrupt came late.
    pub late_host: u32,
    /// The same, where it came in time and the mixer did not.
    pub late_own: u32,
    pub count: u32,
    /// `Streams.serial` of the list this pass used: STOP and RESET wait for
    /// a pass at or past their own change.
    pub serial: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct StreamDone {
    pub played: u64,
    pub starved: u64,
    pub id: u32,
    pub epoch: u32,
    pub peak: [f32; 2],
}

// No structure has hidden padding: each is as long as its fields.
const _: () = {
    assert!(size_of::<Output>() == 160);
    assert!(size_of::<Outputs>() == 1288);
    assert!(size_of::<OpenOutput>() == 24);
    assert!(size_of::<OpenedOutput>() == 16);
    assert!(size_of::<WaitOutput>() == 16);
    assert!(size_of::<OutputNow>() == 40);
    assert!(size_of::<StreamFormat>() == 40);
    assert!(size_of::<StreamOpened>() == 24);
    assert!(size_of::<Ring>() == 72);
    assert!(size_of::<StreamInfo>() == 32);
    assert!(size_of::<Level>() == 8);
    assert!(size_of::<Levels>() == 32);
    assert!(size_of::<Session>() == 296);
    assert!(size_of::<SessionLevel>() == 32);
    assert!(size_of::<SessionName>() == 144);
    assert!(size_of::<WaitChange>() == 8);
    assert!(size_of::<Streams>() == 24);
    assert!(size_of::<MixStream>() == 120);
    assert!(size_of::<Mixed>() == 32);
    assert!(size_of::<StreamDone>() == 32);
};
