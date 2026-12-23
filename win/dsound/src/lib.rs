//! OpOS's dsound.dll (Phase 7 piece 16): DirectSound, whose buffers are
//! mixed here, in the program, into one stream to the system's mixer.
//!
//! * `engine.rs`: everything that can change, behind one lock; the stream
//!   and the thread that mixes a pass every 10 ms;
//! * `mix.rs`: one buffer's playing: cursors, loops, rates, gains;
//! * `space.rs`: where a sound in space is heard, and how loud;
//! * `format.rs`, `memory.rs`: a buffer's format, its bytes and locks;
//! * `object.rs`, `tables.rs`: COM objects and the interfaces' tables;
//! * `outputs.rs`, `device.rs`: DirectSoundCreate and enumeration;
//!   IDirectSound(8);
//! * `buffer.rs`, `primary.rs`, `spatial.rs`, `properties.rs`: the
//!   interfaces of buffers and of the listener;
//! * `capture.rs`: recording, which has no device; `factory.rs`: classes.
//!
//! What every call answers was measured on Windows 11 with silent buffers;
//! `win/tests/c/ds*.c` compare it. Not here: effects (SetFX knows none),
//! recording, and writing to the primary buffer.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

mod buffer;
mod capture;
mod device;
mod engine;
mod factory;
mod format;
mod memory;
mod mix;
mod object;
mod outputs;
mod primary;
mod properties;
mod space;
mod spatial;
mod sys;
mod tables;

use core::ops::RangeInclusive;
use format::Wave;
use opos_com::{CLASS_E_NOAGGREGATION, E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_OUTOFMEMORY, Guid, REGDB_E_CLASSNOTREG, S_OK, guid};
#[cfg(not(test))]
use {opos_dllmem as _, opos_dllrt as _};

/// The heap this DLL's Rust code comes from.
#[cfg(not(test))]
#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

/// The DLL entry point.
#[cfg(not(test))]
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

// ------------------------------------------------- dsound.h's numbers ----

const DS_NO_VIRTUALIZATION: i32 = 0x0878_000A;
const DSERR_ALLOCATED: i32 = 0x8878_000A_u32 as i32;
const DSERR_CONTROLUNAVAIL: i32 = 0x8878_001E_u32 as i32;
const DSERR_INVALIDCALL: i32 = 0x8878_0032_u32 as i32;
const DSERR_PRIOLEVELNEEDED: i32 = 0x8878_0046_u32 as i32;
const DSERR_BADFORMAT: i32 = 0x8878_0064_u32 as i32;
const DSERR_NODRIVER: i32 = 0x8878_0078_u32 as i32;
const DSERR_ALREADYINITIALIZED: i32 = 0x8878_0082_u32 as i32;
const DSERR_UNINITIALIZED: i32 = 0x8878_00AA_u32 as i32;
const DSERR_BUFFERTOOSMALL: i32 = 0x8878_00B4_u32 as i32;
const DSERR_DS8_REQUIRED: i32 = 0x8878_00BE_u32 as i32;
const DSERR_OBJECTNOTFOUND: i32 = 0x8878_1161_u32 as i32;

const DSSCL_NORMAL: u32 = 1;
const DSSCL_PRIORITY: u32 = 2;
const DSSCL_EXCLUSIVE: u32 = 3;
const DSSCL_WRITEPRIMARY: u32 = 4;

const DSBCAPS_PRIMARYBUFFER: u32 = 0x1;
const DSBCAPS_STATIC: u32 = 0x2;
const DSBCAPS_LOCHARDWARE: u32 = 0x4;
const DSBCAPS_LOCSOFTWARE: u32 = 0x8;
const DSBCAPS_CTRL3D: u32 = 0x10;
const DSBCAPS_CTRLFREQUENCY: u32 = 0x20;
const DSBCAPS_CTRLPAN: u32 = 0x40;
const DSBCAPS_CTRLVOLUME: u32 = 0x80;
const DSBCAPS_CTRLPOSITIONNOTIFY: u32 = 0x100;
const DSBCAPS_CTRLFX: u32 = 0x200;
const DSBCAPS_STICKYFOCUS: u32 = 0x4000;
const DSBCAPS_GLOBALFOCUS: u32 = 0x8000;
const DSBCAPS_MUTE3DATMAXDISTANCE: u32 = 0x2_0000;
const DSBCAPS_LOCDEFER: u32 = 0x4_0000;
const DSBCAPS_TRUEPLAYPOSITION: u32 = 0x8_0000;
/// All there are, with DSBCAPS_GETCURRENTPOSITION2, which changes nothing.
const DSBCAPS_ALL: u32 = 0xF_C3FF;

const DSBPLAY_LOOPING: u32 = 0x1;
const DSBPLAY_LOCHARDWARE: u32 = 0x2;
const DSBPLAY_LOCSOFTWARE: u32 = 0x4;
const DSBPLAY_TERMINATEBY_TIME: u32 = 0x8;
const DSBPLAY_TERMINATEBY_DISTANCE: u32 = 0x10;
const DSBPLAY_TERMINATEBY_PRIORITY: u32 = 0x20;

const DSBLOCK_FROMWRITECURSOR: u32 = 1;
const DSBLOCK_ENTIREBUFFER: u32 = 2;

const DSBPN_OFFSETSTOP: u32 = u32::MAX;

/// SetVolume's and SetPan's ranges, in hundredths of a decibel.
const VOLUMES: RangeInclusive<i32> = -10_000..=0;
const PANS: RangeInclusive<i32> = -10_000..=10_000;

const GUID_NULL: Guid = guid("00000000-0000-0000-0000-000000000000");
const DS3DALG_NO_VIRTUALIZATION: Guid = guid("C241333F-1C1B-11D2-94F5-00C04FC28ACA");
const DS3DALG_HRTF_FULL: Guid = guid("C2413340-1C1B-11D2-94F5-00C04FC28ACA");
const DS3DALG_HRTF_LIGHT: Guid = guid("C2413342-1C1B-11D2-94F5-00C04FC28ACA");

const IID_DIRECT_SOUND: Guid = guid("279AFA83-4981-11CE-A521-0020AF0BE560");
const IID_DIRECT_SOUND8: Guid = guid("C50A7E93-F395-4834-9EF6-7FA99DE50966");
const IID_BUFFER: Guid = guid("279AFA85-4981-11CE-A521-0020AF0BE560");
const IID_BUFFER8: Guid = guid("6825A449-7524-4D82-920F-50E36AB3AB1E");
const IID_LISTENER: Guid = guid("279AFA84-4981-11CE-A521-0020AF0BE560");
const IID_BUFFER3D: Guid = guid("279AFA86-4981-11CE-A521-0020AF0BE560");
const IID_NOTIFY: Guid = guid("B0210783-89CD-11D0-AF08-00A0C925CD16");
const IID_PROPERTY_SET: Guid = guid("31EFAC30-515C-11D0-A9AA-00AA0061BE93");
const IID_CAPTURE: Guid = guid("B0210781-89CD-11D0-AF08-00A0C925CD16");
const IID_FULL_DUPLEX: Guid = guid("EDCB4C7A-DAAB-4216-A42E-6C50596DDC1D");
