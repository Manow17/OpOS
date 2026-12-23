//! IPropertyStore of a device: its names, kind and format.
//!
//! Measured on Windows 11 (`wasprops.c`, and 24 endpoints of one PC): a key
//! that is not there is S_OK and VT_EMPTY; GetAt looks at the index before
//! the pointer; every reading is a copy for PropVariantClear; a store
//! opened only for writing gives no values. The friendly name is made of
//! the two others, `Speakers (the card's name)`. The device format is what
//! the device plays, in integers, while the mix is in floats.
//!
//! Nothing can be changed: Windows keeps that to administrators.

use crate::endpoint::{Endpoint, braces};
use crate::object::{destroy, face, head, new, of};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::offset_of;
use opos_com::{E_ACCESSDENIED, E_INVALIDARG, E_OUTOFMEMORY, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid};
use opos_winabi::audio::{BITS_24, BITS_32, KIND_DIGITAL, KIND_HEADPHONES, KIND_LINE, RATE};

const IID_IPROPERTY_STORE: Guid = guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99");

const STGM_WRITE: u32 = 1;
pub const STGM_READWRITE: u32 = 2;

const VT_EMPTY: u16 = 0;
const VT_UI4: u16 = 19;
const VT_LPWSTR: u16 = 31;
const VT_BLOB: u16 = 65;
const VT_CLSID: u16 = 72;

/// A PROPERTYKEY.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    group: Guid,
    id: u32,
}

const DEVICE: Guid = guid("A45C254E-DF1C-4EFD-8020-67D146A850E0");
const ENDPOINT: Guid = guid("1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E");
const DEVICE_DESC: Key = Key { group: DEVICE, id: 2 };
const FRIENDLY_NAME: Key = Key { group: DEVICE, id: 14 };
const ENUMERATOR_NAME: Key = Key { group: DEVICE, id: 24 };
const INTERFACE_NAME: Key = Key { group: guid("026E516E-B814-414B-83CD-856D6FEF4822"), id: 2 };
const INTERFACE_PATH: Key = Key { group: guid("9C119480-DDC2-4954-A150-5BD240D454AD"), id: 1 };
const CONTAINER_ID: Key = Key { group: guid("8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C"), id: 2 };
const ICON_PATH: Key = Key { group: guid("259ABFFC-50A7-47CE-AF08-68C9A7D73366"), id: 12 };
const FORM_FACTOR: Key = Key { group: ENDPOINT, id: 0 };
const ASSOCIATION: Key = Key { group: ENDPOINT, id: 2 };
const ENDPOINT_GUID: Key = Key { group: ENDPOINT, id: 4 };
const EVENT_DRIVEN: Key = Key { group: ENDPOINT, id: 7 };
const JACK_SUBTYPE: Key = Key { group: ENDPOINT, id: 8 };
const DEVICE_FORMAT: Key = Key { group: guid("F19F064D-082C-4E27-BC73-6882A1BB8E4C"), id: 0 };

/// The container of all that is part of the computer itself.
const COMPUTER: Guid = guid("00000000-0000-0000-FFFF-FFFFFFFFFFFF");
const NO_GUID: Guid = guid("00000000-0000-0000-0000-000000000000");
/// KSDATAFORMAT_SUBTYPE_PCM.
const PCM: Guid = guid("00000001-0000-0010-8000-00AA00389B71");

enum Value {
    Number(u32),
    /// Without a zero.
    Text(Vec<u16>),
    Guid(Guid),
    Blob(Vec<u8>),
}

/// A PROPVARIANT: its type, and 16 bytes that the type explains.
#[repr(C)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    data: [u64; 2],
}

#[repr(C)]
struct StoreTable {
    base: Unknown,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *mut Key) -> i32,
    get_value: unsafe extern "system" fn(*mut c_void, *const Key, *mut Variant) -> i32,
    set_value: unsafe extern "system" fn(*mut c_void, *const Key, *const Variant) -> i32,
    commit: unsafe extern "system" fn(*mut c_void) -> i32,
}

#[repr(C)]
struct Store {
    head: Head,
    face: Face<StoreTable>,
    readable: bool,
    values: Vec<(Key, Value)>,
}

static TABLE: StoreTable = StoreTable { base: UNKNOWN, get_count, get_at, get_value, set_value, commit };
static KIND: Kind = Kind { faces: &[(IID_IPROPERTY_STORE, offset_of!(Store, face))], destroy: destroy::<Store> };

/// A new store's IPropertyStore, with one reference. `mode` is one of the
/// three STGM_* modes.
pub fn create(what: &Endpoint, mode: u32) -> *mut c_void {
    let store = new(|at| Store { head: head(&KIND), face: face(&TABLE, at), readable: mode != STGM_WRITE, values: values(what) });
    // SAFETY: the object just made.
    unsafe { &raw mut (*store).face as *mut c_void }
}

/// What a kind of output is called, its EndpointFormFactor, its jack's
/// KSNODETYPE_* and its icon in mmres.dll.
fn looks(kind: u32) -> (&'static str, u32, Guid, &'static str) {
    match kind {
        KIND_LINE => ("Line Out", 2, const { guid("DFF21FE3-F70F-11D0-B917-00A0C9223196") }, "-3012"),
        KIND_HEADPHONES => ("Headphones", 3, const { guid("DFF21CE2-F70F-11D0-B917-00A0C9223196") }, "-3011"),
        KIND_DIGITAL => ("Digital Output", 8, const { guid("DFF21FE5-F70F-11D0-B917-00A0C9223196") }, "-3013"),
        _ => ("Speakers", 1, const { guid("DFF21CE1-F70F-11D0-B917-00A0C9223196") }, "-3010"),
    }
}

fn values(what: &Endpoint) -> Vec<(Key, Value)> {
    let (kind, form, jack, icon) = looks(what.output.kind);
    let mut card: Vec<u16> = what.output.name.iter().copied().take_while(|c| *c != 0).collect();
    if card.is_empty() {
        card = text("High Definition Audio Device");
    }
    let friendly = [text(kind), text(" ("), card.clone(), text(")")].concat();
    let icon = [text("%windir%\\system32\\mmres.dll,"), text(icon)].concat();
    alloc::vec![
        (DEVICE_DESC, Value::Text(text(kind))),
        (INTERFACE_NAME, Value::Text(card)),
        (FRIENDLY_NAME, Value::Text(friendly)),
        (ENUMERATOR_NAME, Value::Text(text("HDAUDIO"))),
        (INTERFACE_PATH, Value::Text(what.path())),
        (CONTAINER_ID, Value::Guid(COMPUTER)),
        (ICON_PATH, Value::Text(icon)),
        (FORM_FACTOR, Value::Number(form)),
        (ASSOCIATION, Value::Text(braces(&NO_GUID, true).to_vec())),
        (ENDPOINT_GUID, Value::Text(braces(&what.guid, true).to_vec())),
        (EVENT_DRIVEN, Value::Number(1)),
        (JACK_SUBTYPE, Value::Text(braces(&jack, true).to_vec())),
        (DEVICE_FORMAT, Value::Blob(format(what.output.bits))),
    ]
}

fn text(ascii: &str) -> Vec<u16> {
    ascii.encode_utf16().collect()
}

/// The WAVEFORMATEXTENSIBLE the mixer drives the device with: stereo at the
/// mix's rate, in the longest samples the device takes (`bits`: BITS_*).
fn format(bits: u32) -> Vec<u8> {
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
    const CHANNELS: u16 = 2;
    const FRONT_LEFT_AND_RIGHT: u32 = 3;
    let (container, valid): (u16, u16) = match bits {
        b if b & BITS_32 != 0 => (32, 32),
        b if b & BITS_24 != 0 => (32, 24),
        _ => (16, 16),
    };
    let frame = CHANNELS * container / 8;
    let mut out = Vec::with_capacity(40);
    for word in [WAVE_FORMAT_EXTENSIBLE, CHANNELS] {
        out.extend(word.to_le_bytes());
    }
    for long in [RATE, RATE * u32::from(frame)] {
        out.extend(long.to_le_bytes());
    }
    for word in [frame, container, 22, valid] {
        out.extend(word.to_le_bytes());
    }
    out.extend(FRONT_LEFT_AND_RIGHT.to_le_bytes());
    out.extend(guid_bytes(&PCM));
    out
}

/// A GUID as it lies in memory.
fn guid_bytes(g: &Guid) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&g.a.to_le_bytes());
    out[4..6].copy_from_slice(&g.b.to_le_bytes());
    out[6..8].copy_from_slice(&g.c.to_le_bytes());
    out[8..].copy_from_slice(&g.d);
    out
}

unsafe extern "system" fn get_count(this: *mut c_void, out: *mut u32) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living store, and the caller's pointer.
    unsafe { out.write(of::<Store>(this).values.len() as u32) };
    S_OK
}

/// An index past the end (the key is left alone), then no place for the key.
unsafe extern "system" fn get_at(this: *mut c_void, index: u32, out: *mut Key) -> i32 {
    // SAFETY: a living store.
    let Some((key, _)) = unsafe { of::<Store>(this) }.values.get(index as usize) else { return E_INVALIDARG };
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointer.
    unsafe { out.write(*key) };
    S_OK
}

unsafe extern "system" fn get_value(this: *mut c_void, key: *const Key, out: *mut Variant) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a living store, and the caller's pointers (a null key faults
    // on Windows too).
    unsafe {
        out.write(Variant { kind: VT_EMPTY, reserved: [0; 3], data: [0; 2] });
        let store = of::<Store>(this);
        if !store.readable {
            return E_ACCESSDENIED;
        }
        let Some((_, value)) = store.values.iter().find(|v| v.0 == *key) else { return S_OK };
        let (kind, data) = match value {
            Value::Number(n) => (VT_UI4, Some([u64::from(*n), 0])),
            Value::Text(t) => (VT_LPWSTR, copy(t.iter().chain(&[0]).flat_map(|c| c.to_le_bytes())).map(|p| [p, 0])),
            Value::Guid(g) => (VT_CLSID, copy(guid_bytes(g).into_iter()).map(|p| [p, 0])),
            Value::Blob(b) => (VT_BLOB, copy(b.iter().copied()).map(|p| [b.len() as u64, p])),
        };
        let Some(data) = data else { return E_OUTOFMEMORY };
        out.write(Variant { kind, reserved: [0; 3], data });
    }
    S_OK
}

/// The bytes in memory that PropVariantClear frees: its address.
fn copy(bytes: impl Iterator<Item = u8> + Clone) -> Option<u64> {
    let p = opos_com::alloc(bytes.clone().count()) as *mut u8;
    if p.is_null() {
        return None;
    }
    for (i, b) in bytes.enumerate() {
        // SAFETY: as many bytes as were counted.
        unsafe { p.add(i).write(b) };
    }
    Some(p as u64)
}

unsafe extern "system" fn set_value(_this: *mut c_void, _key: *const Key, _value: *const Variant) -> i32 {
    E_ACCESSDENIED
}

unsafe extern "system" fn commit(_this: *mut c_void) -> i32 {
    S_OK
}
