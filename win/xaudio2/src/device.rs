//! The outputs as XAudio2 names them.

use crate::abi::{DeviceDetails, E_INVALID_CALL, E_INVALIDARG, Extensible, GLOBAL_DEFAULT_DEVICE, TAG_EXTENSIBLE, TAG_FLOAT, WaveFormat, subtype};
use opos_audioclient::Control;
use opos_winabi::audio::{Output, RATE};

/// The mix: what a mastering voice gets that names no channels or rate.
pub const CHANNELS: u32 = 2;
pub const DEVICE_RATE: u32 = RATE;

/// What identifiers of rendering devices begin with; a GUID follows.
const RENDER: &str = "{0.0.0.00000000}.{";

/// Whether a mastering voice may be made on device `id`: MMDevice's
/// identifier or the interface path around it. There is one mixer, so all of
/// them lead to it.
///
/// # Safety
/// `id` is null (the default device) or a zero-terminated string.
pub unsafe fn known(id: *const u16) -> Result<(), i32> {
    if id.is_null() {
        return Ok(());
    }
    let mut matched = 0;
    for i in 0.. {
        // SAFETY: up to the terminating zero.
        let c = unsafe { id.add(i).read_unaligned() };
        if c == 0 {
            break;
        }
        matched = match RENDER.as_bytes()[matched] {
            want if c == u16::from(want) => matched + 1,
            _ => usize::from(c == u16::from(b'{')),
        };
        if matched == RENDER.len() {
            return Ok(());
        }
    }
    Err(E_INVALIDARG)
}

/// 2.7's list of devices: the default one first, which has every role.
pub fn count() -> u32 {
    let outputs = Control::open().and_then(|c| c.outputs());
    outputs.map_or(1, |o| o.count.max(1))
}

pub fn details(index: u32) -> Result<DeviceDetails, i32> {
    if index >= count() {
        return Err(E_INVALID_CALL);
    }
    let outputs = Control::open().and_then(|c| c.outputs()).ok();
    let output = outputs.as_ref().filter(|o| index < o.count).map(|o| &o.outputs[index as usize]);
    let block = (CHANNELS * 4) as u16;
    let mut d = DeviceDetails {
        id: [0; 256],
        name: [0; 256],
        role: if index == 0 { GLOBAL_DEFAULT_DEVICE } else { 0 },
        format: WaveFormat { tag: TAG_EXTENSIBLE, channels: CHANNELS as u16, rate: DEVICE_RATE, bytes_per_second: DEVICE_RATE * u32::from(block), block, bits: 32, extra: size_of::<Extensible>() as u16 },
        extensible: Extensible { valid_bits: 32, mask: 3, sub: subtype(TAG_FLOAT) },
    };
    d.id = identifier(output.map_or(0, |o| o.id));
    d.name = name(output);
    Ok(d)
}

/// `{0.0.0.00000000}.{4F70534F-0000-0000-0000-0000xxxxxxxx}`, x the output's
/// number: the same for as long as the system runs.
fn identifier(output: u32) -> [u16; 256] {
    let mut out = [0; 256];
    let text = RENDER.bytes().chain(*b"4F70534F-0000-0000-0000-0000");
    let number = (0..8).rev().map(|i| b"0123456789ABCDEF"[(output >> (4 * i)) as usize & 15]);
    for (o, c) in out.iter_mut().zip(text.chain(number).chain(*b"}")) {
        *o = c.into();
    }
    out
}

fn name(output: Option<&Output>) -> [u16; 256] {
    let mut out = [0; 256];
    match output {
        Some(o) => out[..63].copy_from_slice(&o.name[..63]),
        None => out.iter_mut().zip("Speakers".encode_utf16()).for_each(|(o, c)| *o = c),
    }
    out
}
