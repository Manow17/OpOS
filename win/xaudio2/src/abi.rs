//! What programs see of XAudio2: structures (packed, as the headers have
//! them), interface tables, flags and codes, for 2.9, 2.8 and 2.7.

use core::ffi::c_void;
use opos_com::{Guid, Unknown, guid};

pub const S_OK: i32 = 0;
pub const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
pub const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;
pub const E_INVALID_CALL: i32 = 0x8896_0001u32 as i32; // XAUDIO2_E_INVALID_CALL
pub const E_XAPO_CREATION_FAILED: i32 = 0x8896_0003u32 as i32; // XAUDIO2_E_XAPO_CREATION_FAILED

pub const IID_XAUDIO2_9: Guid = guid("2B02E3CF-2E0B-4EC3-BE45-1B2A3FE7210D");
pub const IID_XAUDIO2_7: Guid = guid("8BCF1F58-9FE7-4583-8AC6-E2ADC465C8BB");
pub const IID_EXTENSION: Guid = guid("84AC29BB-D619-44D2-B197-E4ACF7DF3ED6");
pub const IID_XAPO: Guid = guid("A410B984-9839-4819-A0BE-2856AE6B3ADB");
pub const IID_XAPO_PARAMETERS: Guid = guid("26D95C66-80F2-499A-AD54-5AE7F01C6D98");
/// The same two interfaces as programs of 2.7 know them.
pub const IID_XAPO_7: Guid = guid("A90BC001-E897-E897-55E4-9E4700000000");
pub const IID_XAPO_PARAMETERS_7: Guid = guid("A90BC001-E897-E897-55E4-9E4700000001");

pub const MAX_CHANNELS: u32 = 64;
pub const MIN_RATE: u32 = 1_000;
pub const MAX_RATE: u32 = 200_000;
pub const MAX_VOLUME: f32 = 16_777_216.0;
pub const MIN_RATIO: f32 = 1.0 / 1024.0;
pub const MAX_RATIO: f32 = 1024.0;

/// XAUDIO2_MAX_BUFFER_BYTES.
pub const MAX_BUFFER_BYTES: u32 = 0x8000_0000;

pub const VOICE_NOPITCH: u32 = 0x0002;
pub const VOICE_NOSRC: u32 = 0x0004;
pub const VOICE_USEFILTER: u32 = 0x0008;
pub const PLAY_TAILS: u32 = 0x0020;
pub const END_OF_STREAM: u32 = 0x0040;
pub const SEND_USEFILTER: u32 = 0x0080;
pub const VOICE_NOSAMPLESPLAYED: u32 = 0x0100;
pub const NO_VIRTUAL_CLIENT: u32 = 0x1_0000;
pub const INVALID_OPSET: u32 = u32::MAX;

// --------------------------------------------------------- structures ----

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct WaveFormat {
    pub tag: u16,
    pub channels: u16,
    pub rate: u32,
    pub bytes_per_second: u32,
    pub block: u16,
    pub bits: u16,
    /// Bytes that follow (WAVEFORMATEX's cbSize).
    pub extra: u16,
}

pub const TAG_PCM: u16 = 1;
pub const TAG_ADPCM: u16 = 2;
pub const TAG_FLOAT: u16 = 3;
pub const TAG_EXTENSIBLE: u16 = 0xFFFE;

/// What follows WAVEFORMATEX in WAVEFORMATEXTENSIBLE.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Extensible {
    pub valid_bits: u16,
    pub mask: u32,
    pub sub: Guid,
}

/// KSDATAFORMAT_SUBTYPE_*: the tag in front of a common tail.
pub const fn subtype(tag: u16) -> Guid {
    Guid { a: tag as u32, b: 0, c: 0x10, d: [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71] }
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Details {
    pub creation_flags: u32,
    pub active_flags: u32,
    pub channels: u32,
    pub rate: u32,
}

/// XAUDIO2_VOICE_DETAILS of 2.7.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Details7 {
    pub creation_flags: u32,
    pub channels: u32,
    pub rate: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Send {
    pub flags: u32,
    pub voice: *mut c_void,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Sends {
    pub count: u32,
    pub sends: *const Send,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct EffectDescriptor {
    pub effect: *mut c_void,
    pub enabled: i32,
    pub channels: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct EffectChain {
    pub count: u32,
    pub effects: *const EffectDescriptor,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct FilterParameters {
    pub kind: u32,
    pub frequency: f32,
    pub one_over_q: f32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct SourceBuffer {
    pub flags: u32,
    pub bytes: u32,
    pub data: *const u8,
    pub play_begin: u32,
    pub play_length: u32,
    pub loop_begin: u32,
    pub loop_length: u32,
    pub loop_count: u32,
    pub context: *mut c_void,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct VoiceState {
    pub context: *mut c_void,
    pub queued: u32,
    pub played: u64,
}

/// XAUDIO2_PERFORMANCE_DATA.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct Performance {
    pub audio_cycles: u64,
    pub total_cycles: u64,
    pub min_cycles: u32,
    pub max_cycles: u32,
    pub memory: u32,
    pub latency: u32,
    pub glitches: u32,
    pub active_sources: u32,
    pub sources: u32,
    pub active_submixes: u32,
    pub active_resamplers: u32,
    pub active_mixes: u32,
    pub xma_voices: u32,
    pub xma_streams: u32,
}

/// XAUDIO2_DEVICE_DETAILS (2.7), its format a WAVEFORMATEXTENSIBLE.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct DeviceDetails {
    pub id: [u16; 256],
    pub name: [u16; 256],
    pub role: u32,
    pub format: WaveFormat,
    pub extensible: Extensible,
}

pub const GLOBAL_DEFAULT_DEVICE: u32 = 0xF;

/// XAPO_LOCKFORPROCESS_BUFFER_PARAMETERS.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct LockParameters {
    pub format: *const WaveFormat,
    pub frames: u32,
}

/// XAPO_PROCESS_BUFFER_PARAMETERS.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct ProcessParameters {
    pub buffer: *mut c_void,
    pub flags: u32,
    pub frames: u32,
}

pub const BUFFER_SILENT: u32 = 0;
pub const BUFFER_VALID: u32 = 1;

pub const XAPO_INPLACE_SUPPORTED: u32 = 0x10;
pub const XAPO_INPLACE_REQUIRED: u32 = 0x20;

/// XAPO_REGISTRATION_PROPERTIES.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Registration {
    pub clsid: Guid,
    pub name: [u16; 256],
    pub copyright: [u16; 256],
    pub major: u32,
    pub minor: u32,
    pub flags: u32,
    pub min_inputs: u32,
    pub max_inputs: u32,
    pub min_outputs: u32,
    pub max_outputs: u32,
}

const _: () = {
    assert!(size_of::<WaveFormat>() == 18);
    assert!(size_of::<Extensible>() == 22);
    assert!(size_of::<SourceBuffer>() == 44);
    assert!(size_of::<VoiceState>() == 20);
    assert!(size_of::<Performance>() == 64);
    assert!(size_of::<DeviceDetails>() == 1068);
    assert!(size_of::<Registration>() == 1068);
    assert!(size_of::<ProcessParameters>() == 16);
};

// ------------------------------------------------- programs' objects ----

/// IXAPO's table.
#[repr(C)]
pub struct XapoTable {
    pub unknown: Unknown,
    pub registration: unsafe extern "system" fn(*mut c_void, *mut *mut Registration) -> i32,
    pub input_supported: unsafe extern "system" fn(*mut c_void, *const WaveFormat, *const WaveFormat, *mut *mut WaveFormat) -> i32,
    pub output_supported: unsafe extern "system" fn(*mut c_void, *const WaveFormat, *const WaveFormat, *mut *mut WaveFormat) -> i32,
    pub initialize: unsafe extern "system" fn(*mut c_void, *const c_void, u32) -> i32,
    pub reset: unsafe extern "system" fn(*mut c_void),
    pub lock: unsafe extern "system" fn(*mut c_void, u32, *const LockParameters, u32, *const LockParameters) -> i32,
    pub unlock: unsafe extern "system" fn(*mut c_void),
    pub process: unsafe extern "system" fn(*mut c_void, u32, *const ProcessParameters, u32, *mut ProcessParameters, i32),
    pub input_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
    pub output_frames: unsafe extern "system" fn(*mut c_void, u32) -> u32,
}

/// IXAPOParameters' table.
#[repr(C)]
pub struct XapoParametersTable {
    pub unknown: Unknown,
    pub set: unsafe extern "system" fn(*mut c_void, *const c_void, u32),
    pub get: unsafe extern "system" fn(*mut c_void, *mut c_void, u32),
}

/// IXAudio2EngineCallback's table.
#[repr(C)]
pub struct EngineCallbackTable {
    pub pass_start: unsafe extern "system" fn(*mut c_void),
    pub pass_end: unsafe extern "system" fn(*mut c_void),
    pub critical_error: unsafe extern "system" fn(*mut c_void, i32),
}

/// IXAudio2VoiceCallback's table.
#[repr(C)]
pub struct VoiceCallbackTable {
    pub pass_start: unsafe extern "system" fn(*mut c_void, u32),
    pub pass_end: unsafe extern "system" fn(*mut c_void),
    pub stream_end: unsafe extern "system" fn(*mut c_void),
    pub buffer_start: unsafe extern "system" fn(*mut c_void, *mut c_void),
    pub buffer_end: unsafe extern "system" fn(*mut c_void, *mut c_void),
    pub loop_end: unsafe extern "system" fn(*mut c_void, *mut c_void),
    pub error: unsafe extern "system" fn(*mut c_void, *mut c_void, i32),
}

/// The table behind a program's interface pointer.
///
/// # Safety
/// `object` is a living object whose table is a `T`.
pub unsafe fn table<'a, T>(object: *mut c_void) -> &'a T {
    // SAFETY: the caller's contract: an object begins with its table's address.
    unsafe { &**object.cast::<*const T>() }
}
