//! The volumes of a program: its sessions' (ISimpleAudioVolume), their
//! channels' (IChannelAudioVolume), which are faces of `session.rs`'s
//! object, and one stream's (IAudioStreamVolume).
//!
//! All are factors of the samples. The kernel multiplies a session's volume
//! in, and any program may set it; the channels' volumes are this
//! process's own and reach the kernel through each stream, multiplied with
//! the stream's (`Inner::apply_volumes`).
//!
//! Measured on Windows 11 (`wasvol.c`): both have the mix's channels, also
//! for a stream of one channel, and all are 1 at first; a channel past the
//! last and any other count are E_INVALIDARG, after a null pointer.

use crate::client::Shared;
use crate::object::{destroy, face, give, new, of};
use crate::session::{Session, context, result};
use crate::state::{self, CHANNELS, Key};
use core::ffi::c_void;
use core::mem::offset_of;
use opos_com::{E_INVALIDARG, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};
use opos_winabi::audio::MAX_CHANNELS;

const IID_STREAM_VOLUME: Guid = guid("93014887-242D-4068-8A15-CF5E93B90FE3");

/// Whether `v` is a volume; what is not a number is none.
pub fn is_volume(v: f32) -> bool {
    (0.0..=1.0).contains(&v)
}

/// The channels' volumes of this process's session `id`, for
/// `Inner::apply_volumes`.
pub fn channel_volumes(id: [u8; 16]) -> [f32; MAX_CHANNELS] {
    state::channels(Key { id, process: crate::os::process_id() })
}

/// The volumes a program gives for all channels.
///
/// # Safety
/// `volumes` is null or `count` numbers.
unsafe fn read_all(count: u32, volumes: *const f32) -> Result<[f32; CHANNELS as usize], i32> {
    if volumes.is_null() {
        return Err(E_POINTER);
    }
    if count != CHANNELS {
        return Err(E_INVALIDARG);
    }
    // SAFETY: the caller's word; the count is checked.
    let all = unsafe { (volumes as *const [f32; CHANNELS as usize]).read_unaligned() };
    if all.iter().all(|&v| is_volume(v)) { Ok(all) } else { Err(E_INVALIDARG) }
}

/// Gives a program all channels' volumes.
///
/// # Safety
/// `out` is null or has room for `count` numbers.
unsafe fn write_all(all: &[f32; MAX_CHANNELS], count: u32, out: *mut f32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    if count != CHANNELS {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word; the count is checked.
    unsafe { core::ptr::copy_nonoverlapping(all.as_ptr(), out, CHANNELS as usize) };
    S_OK
}

/// Gives a program one channel's volume.
///
/// # Safety
/// `out` is null or can be written.
unsafe fn write_one(all: &[f32; MAX_CHANNELS], channel: u32, out: *mut f32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    let volume = if channel < CHANNELS { all[channel as usize] } else { 0.0 };
    // SAFETY: the caller's word.
    unsafe { out.write(volume) };
    if channel < CHANNELS { S_OK } else { E_INVALIDARG }
}

unsafe extern "system" fn get_channel_count(_this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(CHANNELS) };
    S_OK
}

// -------------------------------------------------- ISimpleAudioVolume ----

#[repr(C)]
pub struct SimpleTable {
    base: Unknown,
    set_volume: unsafe extern "system" fn(*mut c_void, f32, *const Guid) -> i32,
    get_volume: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32,
    set_mute: unsafe extern "system" fn(*mut c_void, i32, *const Guid) -> i32,
    get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
}

pub static SIMPLE_VOLUME: SimpleTable = SimpleTable { base: UNKNOWN, set_volume, get_volume, set_mute, get_mute };

unsafe extern "system" fn set_volume(this: *mut c_void, volume: f32, by: *const Guid) -> i32 {
    if !is_volume(volume) {
        return E_INVALIDARG;
    }
    // SAFETY: a session's face; null or a GUID.
    unsafe { result(state::set_level(of::<Session>(this).key, |l| l.volume = volume, context(by))) }
}

unsafe extern "system" fn get_volume(this: *mut c_void, out: *mut f32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; `out` is checked.
    unsafe {
        match of::<Session>(this).now() {
            Ok((s, _)) => out.write(s.level.volume),
            Err(e) => return e,
        }
    }
    S_OK
}

unsafe extern "system" fn set_mute(this: *mut c_void, mute: i32, by: *const Guid) -> i32 {
    // SAFETY: a session's face; null or a GUID.
    unsafe { result(state::set_level(of::<Session>(this).key, |l| l.muted = u32::from(mute != 0), context(by))) }
}

unsafe extern "system" fn get_mute(this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a session's face; `out` is checked.
    unsafe {
        match of::<Session>(this).now() {
            Ok((s, _)) => out.write(i32::from(s.level.muted != 0)),
            Err(e) => return e,
        }
    }
    S_OK
}

// ------------------------- IChannelAudioVolume and IAudioStreamVolume ----

/// The two differ only in the context a session's channels are set with.
#[repr(C)]
pub struct ChannelTable {
    base: Unknown,
    get_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    set_channel: unsafe extern "system" fn(*mut c_void, u32, f32, *const Guid) -> i32,
    get_channel: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
    set_all: unsafe extern "system" fn(*mut c_void, u32, *const f32, *const Guid) -> i32,
    get_all: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
}

pub static CHANNEL_VOLUME: ChannelTable = ChannelTable { base: UNKNOWN, get_channel_count, set_channel, get_channel, set_all, get_all };

unsafe extern "system" fn set_channel(this: *mut c_void, channel: u32, volume: f32, by: *const Guid) -> i32 {
    if channel >= CHANNELS || !is_volume(volume) {
        return E_INVALIDARG;
    }
    // SAFETY: a session's face; null or a GUID.
    unsafe { result(state::set_channels(of::<Session>(this).key, Some(channel), &[volume], context(by))) }
}

unsafe extern "system" fn get_channel(this: *mut c_void, channel: u32, out: *mut f32) -> i32 {
    // SAFETY: a session's face; `out` as `write_one` wants it.
    unsafe { write_one(&state::channels(of::<Session>(this).key), channel, out) }
}

unsafe extern "system" fn set_all(this: *mut c_void, count: u32, volumes: *const f32, by: *const Guid) -> i32 {
    // SAFETY: a session's face; `count` numbers; null or a GUID.
    unsafe { result(read_all(count, volumes).and_then(|all| state::set_channels(of::<Session>(this).key, None, &all, context(by)))) }
}

unsafe extern "system" fn get_all(this: *mut c_void, count: u32, out: *mut f32) -> i32 {
    // SAFETY: a session's face; `out` as `write_all` wants it.
    unsafe { write_all(&state::channels(of::<Session>(this).key), count, out) }
}

#[repr(C)]
struct StreamVolume {
    head: Head,
    face: Face<StreamTable>,
    client: Shared,
}

#[repr(C)]
struct StreamTable {
    base: Unknown,
    get_channel_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    set_channel: unsafe extern "system" fn(*mut c_void, u32, f32) -> i32,
    get_channel: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
    set_all: unsafe extern "system" fn(*mut c_void, u32, *const f32) -> i32,
    get_all: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> i32,
}

static STREAM_VOLUME: StreamTable = StreamTable {
    base: UNKNOWN,
    get_channel_count,
    set_channel: set_stream_channel,
    get_channel: get_stream_channel,
    set_all: set_stream_all,
    get_all: get_stream_all,
};
static STREAM_KIND: Kind = Kind { faces: &[(IID_STREAM_VOLUME, offset_of!(StreamVolume, face))], destroy: destroy::<StreamVolume> };

/// A client's IAudioStreamVolume; `out` can be written.
pub fn stream(client: Shared, out: *mut *mut c_void) -> i32 {
    let v = new(|head| StreamVolume { head: crate::object::head(&STREAM_KIND), face: face(&STREAM_VOLUME, head), client });
    // SAFETY: a new object; the caller's `out`.
    unsafe { give(&raw mut (*v).face as *mut c_void, &IID_STREAM_VOLUME, out) }
}

unsafe extern "system" fn set_stream_channel(this: *mut c_void, channel: u32, volume: f32) -> i32 {
    if channel >= CHANNELS || !is_volume(volume) {
        return E_INVALIDARG;
    }
    // SAFETY: a stream volume's face.
    let client = unsafe { &of::<StreamVolume>(this).client };
    client.stream_volume().lock()[channel as usize] = volume;
    client.apply_volumes()
}

unsafe extern "system" fn get_stream_channel(this: *mut c_void, channel: u32, out: *mut f32) -> i32 {
    // SAFETY: a stream volume's face; `out` as `write_one` wants it.
    unsafe {
        let all = *of::<StreamVolume>(this).client.stream_volume().lock();
        write_one(&all, channel, out)
    }
}

unsafe extern "system" fn set_stream_all(this: *mut c_void, count: u32, volumes: *const f32) -> i32 {
    // SAFETY: a stream volume's face; `count` numbers.
    let (client, all) = unsafe { (&of::<StreamVolume>(this).client, read_all(count, volumes)) };
    match all {
        Ok(all) => {
            client.stream_volume().lock()[..all.len()].copy_from_slice(&all);
            client.apply_volumes()
        }
        Err(e) => e,
    }
}

unsafe extern "system" fn get_stream_all(this: *mut c_void, count: u32, out: *mut f32) -> i32 {
    // SAFETY: a stream volume's face; `out` as `write_all` wants it.
    unsafe {
        let all = *of::<StreamVolume>(this).client.stream_volume().lock();
        write_all(&all, count, out)
    }
}
