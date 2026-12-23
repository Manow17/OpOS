//! The outputs as programs know them: endpoints with an id, a state, and
//! one of them the default.
//!
//! An id is `{0.0.0.00000000}.` and a GUID in braces, in small letters
//! (measured; the third number is 1 for a microphone, of which there are
//! none). Programs keep ids in their settings, so the GUID is made from the
//! output's number and name, which are the same after a restart.

use crate::os::wide;
use alloc::vec::Vec;
use opos_audioclient::Control;
use opos_com::{Guid, guid};
use opos_winabi::audio::Output;

pub const E_NOTFOUND: i32 = 0x8007_0490_u32 as i32;

pub const DEVICE_STATE_ACTIVE: u32 = 1;
pub const DEVICE_STATE_NOTPRESENT: u32 = 4;
pub const DEVICE_STATE_UNPLUGGED: u32 = 8;

/// DEVINTERFACE_AUDIO_RENDER, the class of all outputs.
pub const RENDER_CLASS: Guid = guid("E6327CAD-DCEC-4949-AE8A-991E976A79D2");

/// Where the GUID begins in an id.
const GUID_AT: usize = 17;
const ID_HEAD: [u16; GUID_AT] = wide(b"{0.0.0.00000000}.");
const PATH_HEAD: [u16; 17] = wide(b"\\\\?\\SWD#MMDEVAPI#");

/// An endpoint's id, NUL-terminated.
pub type Id = [u16; 56];

/// An output as it was when it was looked at.
#[derive(Clone, Copy)]
pub struct Endpoint {
    pub output: Output,
    pub guid: Guid,
    pub id: Id,
    /// DEVICE_STATE_*.
    pub state: u32,
}

impl Endpoint {
    /// `plays`: sound goes there now. Such an output is active even if its
    /// jack says that nothing is plugged in: without another one, the system
    /// plays there all the same.
    fn new(output: &Output, plays: bool) -> Endpoint {
        let guid = guid_of(output);
        let mut id = [0; 56];
        id[..GUID_AT].copy_from_slice(&ID_HEAD);
        id[GUID_AT..55].copy_from_slice(&braces(&guid, false));
        let state = if plays || output.plugged != 0 { DEVICE_STATE_ACTIVE } else { DEVICE_STATE_UNPLUGGED };
        Endpoint { output: *output, guid, id, state }
    }

    /// The id without its zero.
    pub fn id_text(&self) -> &[u16] {
        &self.id[..55]
    }

    /// The path of its device interface, which ActivateAudioInterfaceAsync
    /// takes.
    pub fn path(&self) -> Vec<u16> {
        [&PATH_HEAD[..], self.id_text(), &[u16::from(b'#')][..], &braces(&RENDER_CLASS, false)[..]].concat()
    }
}

/// All endpoints at one moment.
pub struct Endpoints {
    /// The change number: anything newer may differ.
    pub serial: u32,
    pub all: Vec<Endpoint>,
    default: Option<usize>,
}

impl Endpoints {
    /// The endpoints now; none if the system cannot say.
    pub fn now() -> Endpoints {
        Control::open().and_then(|c| Endpoints::read(&c)).unwrap_or(Endpoints { serial: 0, all: Vec::new(), default: None })
    }

    /// The endpoints, or an NTSTATUS.
    pub fn read(control: &Control) -> Result<Endpoints, i32> {
        // The levels first: their serial is then the older one.
        let levels = control.levels(&mut [])?;
        let outputs = control.outputs()?;
        let there = &outputs.outputs[..outputs.outputs.len().min(outputs.count as usize)];
        let all = there.iter().map(|o| Endpoint::new(o, o.id == levels.output)).collect();
        let default = there.iter().position(|o| o.id == levels.output);
        Ok(Endpoints { serial: levels.serial, all, default })
    }

    /// What plays now, for every role.
    pub fn default(&self) -> Option<&Endpoint> {
        self.default.map(|i| &self.all[i])
    }

    /// The endpoint with this id, in capital or small letters.
    pub fn find(&self, id: &[u16]) -> Option<&Endpoint> {
        self.all.iter().find(|e| same_text(e.id_text(), id))
    }
}

/// A GUID that an output keeps: two 64-bit FNV-1a hashes of its number and
/// its name, marked as a GUID of its maker's own kind (version 8).
fn guid_of(output: &Output) -> Guid {
    let name = output.name.iter().take_while(|c| **c != 0);
    let bytes = output.id.to_le_bytes().into_iter().chain(name.flat_map(|c| c.to_le_bytes()));
    let hash = |start: u64| bytes.clone().fold(start, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01B3));
    let (x, mut d) = (hash(0xCBF2_9CE4_8422_2325), hash(0x9E37_79B9_7F4A_7C15).to_be_bytes());
    d[0] = d[0] & 0x3F | 0x80;
    Guid { a: (x >> 32) as u32, b: (x >> 16) as u16, c: x as u16 & 0x0FFF | 0x8000, d }
}

/// A GUID as text, in braces.
pub fn braces(guid: &Guid, capitals: bool) -> [u16; 38] {
    let digits = if capitals { b"0123456789ABCDEF" } else { b"0123456789abcdef" };
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&guid.a.to_be_bytes());
    bytes[4..6].copy_from_slice(&guid.b.to_be_bytes());
    bytes[6..8].copy_from_slice(&guid.c.to_be_bytes());
    bytes[8..].copy_from_slice(&guid.d);
    let mut out = [u16::from(b'-'); 38];
    (out[0], out[37]) = (u16::from(b'{'), u16::from(b'}'));
    let mut at = 1;
    for (i, b) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            at += 1; // the dash that is there
        }
        out[at] = u16::from(digits[usize::from(b >> 4)]);
        out[at + 1] = u16::from(digits[usize::from(b & 15)]);
        at += 2;
    }
    out
}

/// Whether two texts are the same but for ASCII's capital letters.
pub fn same_text(a: &[u16], b: &[u16]) -> bool {
    let small = |c: &u16| if (0x41..=0x5A).contains(c) { c + 32 } else { *c };
    a.len() == b.len() && a.iter().map(small).eq(b.iter().map(small))
}

/// A program's text, without its zero.
///
/// # Safety
/// `text` is NUL-terminated and lives as long as `'a`.
pub unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    // SAFETY: the caller's word: there is a zero to stop at.
    unsafe {
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        core::slice::from_raw_parts(text, len)
    }
}
