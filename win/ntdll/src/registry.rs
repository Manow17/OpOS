//! Reading the registry: `RtlQueryRegistryValues`, `RtlCheckRegistryKey`,
//! `RtlFormatCurrentUserKeyPath` and `NtOpenKeyEx`.
//!
//! Measured on Windows 11 (k32rtlreg.c):
//! * A default counts as the value, expanded and split like one; a value that
//!   is missing without one is passed over, or an error with
//!   RTL_QUERY_REGISTRY_REQUIRED if there is no default. A key that is
//!   missing is always an error. A value without data is a missing one, and
//!   a default without any an error.
//! * A list gets one more NUL behind it, handed on whole or not.
//! * A direct query that finds no room changes nothing and succeeds.
//! * A callback's STATUS_BUFFER_TOO_SMALL is no error, any other is.

use crate::ldr::UnicodeString;
use crate::nt::{NtClose, NtDeleteValueKey, NtEnumerateValueKey, NtOpenKey, NtQueryValueKey};
use crate::strings::{MOST_UNITS, count, create};
use crate::teb;
use alloc::vec::Vec;
use opos_rtl::{environ, nls};
use opos_winabi::params as PP;

const STATUS_SUCCESS: i32 = 0;
const STATUS_BUFFER_OVERFLOW: i32 = 0x8000_0005u32 as i32;
const STATUS_NO_MORE_ENTRIES: i32 = 0x8000_001Au32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023u32 as i32;
const STATUS_OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
const STATUS_DATA_OVERRUN: i32 = 0xC000_003Cu32 as i32;
const STATUS_INVALID_PARAMETER_4: i32 = 0xC000_00F2u32 as i32;

const KEY_READ: u32 = 0x2_0019;
const KEY_SET_VALUE: u32 = 0x2;

const REG_NONE: u32 = 0;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_MULTI_SZ: u32 = 7;

/// OBJECT_ATTRIBUTES.
#[repr(C)]
pub(crate) struct Attributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

impl Attributes {
    /// For `name`, of any case, from the open object `root` or 0.
    pub(crate) fn new(root: usize, name: &UnicodeString) -> Attributes {
        const CASE_INSENSITIVE: u32 = 0x40;
        Attributes { length: size_of::<Attributes>() as u32, root, name, attributes: CASE_INSENSITIVE, security: 0, qos: 0 }
    }
}

/// An open key, closed when it goes.
struct Key(usize);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's.
        unsafe { NtClose(self.0) };
    }
}

/// A string over `text`, which has to stay as long as it is used.
fn string(text: &[u16]) -> UnicodeString {
    let length = (text.len().min(MOST_UNITS) * 2) as u16;
    UnicodeString { length, maximum: length, buffer: text.as_ptr().cast_mut() }
}

impl Key {
    fn open(root: usize, path: &[u16], access: u32) -> Result<Key, i32> {
        let name = string(path);
        let attributes = Attributes::new(root, &name);
        let mut key = 0usize;
        // SAFETY: valid pointers.
        let status = unsafe { NtOpenKey(&raw mut key as usize, access as usize, &raw const attributes as usize) };
        if status < 0 { Err(status) } else { Ok(Key(key)) }
    }
}

// ----------------------------------------------------------------- paths ----

/// The key of the current user, whom OpOS has only one of.
const USER: &str = "\\REGISTRY\\USER\\.DEFAULT";

/// # Safety
/// `out` is writable; RtlFreeUnicodeString frees the string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFormatCurrentUserKeyPath(out: *mut UnicodeString) -> i32 {
    let path: Vec<u16> = USER.encode_utf16().collect();
    // SAFETY: the caller's contract.
    unsafe { create(out, &path, true) }
}

/// Opens `path`, which is relative to one of the places RTL_REGISTRY_ has
/// names for, or to a key (RTL_REGISTRY_HANDLE).
///
/// # Safety
/// `path` is null or ends with a NUL, or is a key with RTL_REGISTRY_HANDLE.
unsafe fn open(relative_to: u32, path: *const u16, access: u32) -> Result<Key, i32> {
    const HANDLE: u32 = 0x4000_0000;
    const OPTIONAL: u32 = 0x8000_0000;
    const PLACES: [&str; 6] = [
        "",
        "\\Registry\\Machine\\System\\CurrentControlSet\\Services",
        "\\Registry\\Machine\\System\\CurrentControlSet\\Control",
        "\\Registry\\Machine\\Software\\Microsoft\\Windows NT\\CurrentVersion",
        "\\Registry\\Machine\\Hardware\\DeviceMap",
        USER,
    ];
    if relative_to & HANDLE != 0 {
        return Key::open(path as usize, &[], access);
    }
    let place = PLACES.get((relative_to & !OPTIONAL) as usize).ok_or(STATUS_INVALID_PARAMETER)?;
    // SAFETY: the caller's contract.
    let path: &[u16] = if path.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(path, count(path)) } };
    let mut whole: Vec<u16> = place.encode_utf16().collect();
    if !whole.is_empty() && !path.is_empty() {
        whole.push(b'\\'.into());
    }
    whole.extend_from_slice(path);
    Key::open(0, &whole, access)
}

/// Whether there is such a key.
///
/// # Safety
/// `path` is null or ends with a NUL, or is a key with RTL_REGISTRY_HANDLE.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCheckRegistryKey(relative_to: u32, path: *const u16) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { open(relative_to, path, KEY_READ) }.map_or_else(|status| status, |_| STATUS_SUCCESS)
}

/// NtOpenKey with options: that the key is a link (there are none) or
/// volatile changes nothing, opening for backup needs a privilege that no
/// program has.
///
/// # Safety
/// As NtOpenKey.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtOpenKeyEx(out: usize, access: usize, attributes: usize, options: u32) -> i32 {
    const BACKUP_RESTORE: u32 = 0x4;
    const OPEN_LINK: u32 = 0x8;
    const DONT_VIRTUALIZE: u32 = 0x10;
    if options & !(BACKUP_RESTORE | OPEN_LINK | DONT_VIRTUALIZE) != 0 {
        return STATUS_INVALID_PARAMETER_4;
    }
    if options & BACKUP_RESTORE != 0 {
        return STATUS_ACCESS_DENIED;
    }
    // SAFETY: the caller's contract.
    unsafe { NtOpenKey(out, access, attributes) }
}

// ---------------------------------------------------------------- values ----

/// Data at an address any type may have.
struct Data {
    space: Vec<u64>,
    length: usize,
}

impl Data {
    fn new(bytes: &[u8]) -> Data {
        // A NUL behind it, for texts that lack theirs.
        let mut space = alloc::vec![0u64; bytes.len() / 8 + 1];
        for (to, from) in space.iter_mut().zip(bytes.chunks(8)) {
            let mut word = [0; 8];
            word[..from.len()].copy_from_slice(from);
            *to = u64::from_le_bytes(word);
        }
        Data { space, length: bytes.len() }
    }

    fn of_text(text: &[u16]) -> Data {
        Data::new(&text.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()).collect::<Vec<u8>>())
    }

    fn as_ptr(&self) -> *const u8 {
        self.space.as_ptr().cast()
    }

    /// The characters in it.
    fn units(&self) -> &[u16] {
        // SAFETY: the space holds that many characters.
        unsafe { core::slice::from_raw_parts(self.space.as_ptr().cast::<u16>(), self.length / 2) }
    }

    /// The text in it, without the NUL at its end.
    fn text(&self) -> &[u16] {
        let units = self.units();
        units.strip_suffix(&[0]).unwrap_or(units)
    }

    /// The texts of a list, empty ones too: each that starts before the two
    /// NULs at the end.
    fn texts(&self) -> impl Iterator<Item = &[u16]> {
        let (units, mut at) = (self.units(), 0);
        core::iter::from_fn(move || {
            let rest = units.get(at..).filter(|rest| rest.len() > 2)?;
            let text = &rest[..rest.iter().position(|&c| c == 0).unwrap_or(rest.len())];
            at += text.len() + 1;
            Some(text)
        })
    }
}

/// A value with its name.
struct Value {
    name: Vec<u16>,
    kind: u32,
    data: Data,
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The structure that `query` writes to a buffer (address, length, where the
/// length goes), with as much room as it needs.
fn fetch(query: impl Fn(usize, usize, usize) -> i32) -> Result<Vec<u8>, i32> {
    let mut b = alloc::vec![0u8; 256];
    loop {
        let mut length = 0u32;
        let status = query(b.as_mut_ptr() as usize, b.len(), &raw mut length as usize);
        match status {
            STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL => b.resize(length as usize, 0),
            _ if status < 0 => return Err(status),
            _ => return Ok(b),
        }
    }
}

impl Value {
    fn new(name: &[u16], kind: u32, bytes: &[u8]) -> Value {
        let data = if kind == REG_MULTI_SZ && !bytes.is_empty() { Data::new(&[bytes, &[0, 0]].concat()) } else { Data::new(bytes) };
        Value { name: name.to_vec(), kind, data }
    }
}

impl Key {
    /// The value `name`.
    fn value(&self, name: &[u16]) -> Result<Value, i32> {
        /// KeyValuePartialInformation: index, type, length, data.
        const PARTIAL: usize = 2;
        let wanted = string(name);
        // SAFETY: valid pointers; the buffer has its length.
        let b = fetch(|at, length, needed| unsafe { NtQueryValueKey(self.0, &raw const wanted as usize, PARTIAL, at, length, needed) })?;
        Ok(Value::new(name, u32_at(&b, 4), &b[12..12 + u32_at(&b, 8) as usize]))
    }

    /// All values.
    fn values(&self) -> Result<Vec<Value>, i32> {
        /// KeyValueFullInformation: index, type, the data's place and length,
        /// the name's length, the name.
        const FULL: usize = 1;
        let mut all = Vec::new();
        loop {
            // SAFETY: the buffer has its length.
            let b = match fetch(|at, length, needed| unsafe { NtEnumerateValueKey(self.0, all.len(), FULL, at, length, needed) }) {
                Ok(b) => b,
                Err(STATUS_NO_MORE_ENTRIES) => return Ok(all),
                Err(status) => return Err(status),
            };
            let [kind, start, length, name] = [4, 8, 12, 16].map(|at| u32_at(&b, at) as usize);
            let name: Vec<u16> = b[20..20 + name].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            all.push(Value::new(&name, kind as u32, &b[start..start + length]));
        }
    }
}

// --------------------------------------------------------------- queries ----

/// Flags of a query table's entry (RTL_QUERY_REGISTRY_).
mod flag {
    pub const SUBKEY: u32 = 0x1;
    pub const TOPKEY: u32 = 0x2;
    pub const REQUIRED: u32 = 0x4;
    pub const NOVALUE: u32 = 0x8;
    pub const NOEXPAND: u32 = 0x10;
    pub const DIRECT: u32 = 0x20;
    pub const DELETE: u32 = 0x40;
    pub const NOSTRING: u32 = 0x80;
    pub const TYPECHECK: u32 = 0x100;
}

type Routine = unsafe extern "system" fn(name: *const u16, kind: u32, data: *const u8, length: u32, context: usize, entry_context: usize) -> i32;

/// RTL_QUERY_REGISTRY_TABLE.
#[repr(C)]
pub struct Entry {
    routine: Option<Routine>,
    flags: u32,
    name: *const u16,
    context: usize,
    default_kind: u32,
    default: *const u8,
    default_length: u32,
}

impl Entry {
    fn has(&self, flags: u32) -> bool {
        self.flags & flags != 0
    }

    /// The type of the default; its upper byte is the type a direct query
    /// wants.
    fn default_kind(&self) -> u32 {
        if self.has(flag::TYPECHECK) { self.default_kind & 0xFF_FFFF } else { self.default_kind }
    }

    /// The default value; a text's length may be left out.
    ///
    /// # Safety
    /// There is a default, as its type and length say.
    unsafe fn default(&self) -> Data {
        // SAFETY: the caller's contract: texts end with a NUL, lists with two.
        unsafe {
            let length = match (self.default_kind(), self.default_length) {
                (REG_SZ | REG_EXPAND_SZ, 0) => 2 * count(self.default.cast::<u16>()) + 2,
                (REG_MULTI_SZ, 0) => {
                    let list = self.default.cast::<u16>();
                    2 * (0..).take_while(|&i| list.add(i).read() != 0 || list.add(i + 1).read() != 0).count() + 4
                }
                (_, length) => length as usize,
            };
            Data::new(core::slice::from_raw_parts(self.default, length))
        }
    }
}

/// What the entries of one call have in common.
struct Query {
    context: usize,
    /// A block of variables, null for the process's.
    environment: *const u16,
}

impl Query {
    /// The variable `name`.
    fn variable(&self, name: &[u16]) -> Option<Vec<u16>> {
        // SAFETY: a block of texts, each with a NUL, that ends with an empty
        // one: the process's or, by the caller's contract, this one.
        unsafe {
            let mut at = if self.environment.is_null() { teb::get::<*const u16>(teb::process_parameters(), PP::ENVIRONMENT) } else { self.environment };
            while !at.is_null() && at.read() != 0 {
                let text = core::slice::from_raw_parts(at, count(at));
                if let Some((known, [EQUALS, value @ ..])) = text.split_at_checked(name.len())
                    && known.iter().zip(name).all(|(&a, &b)| nls::upper(a) == nls::upper(b))
                {
                    return Some(value.to_vec());
                }
                at = at.add(text.len() + 1);
            }
        }
        None
    }

    /// Hands a value on as `entry` wants it: with its variables replaced, and
    /// a list one text at a time.
    ///
    /// # Safety
    /// The entry is as RtlQueryRegistryValues wants it.
    unsafe fn hand_on(&self, entry: &Entry, value: &Value) -> i32 {
        let pass = |kind: u32, data: &Data| {
            // SAFETY: the caller's contract.
            let status = unsafe { if entry.has(flag::DIRECT) { store(entry, kind, data) } else { self.call(entry, &value.name, kind, data) } };
            if status == STATUS_BUFFER_TOO_SMALL { STATUS_SUCCESS } else { status }
        };
        if entry.has(flag::DIRECT) && entry.has(flag::TYPECHECK) && entry.default_kind >> 24 != value.kind {
            return STATUS_OBJECT_TYPE_MISMATCH;
        }
        match value.kind {
            REG_EXPAND_SZ if !entry.has(flag::NOEXPAND) => pass(REG_SZ, &Data::of_text(&environ::expand(value.data.text(), |name| self.variable(name)))),
            REG_MULTI_SZ if !entry.has(flag::NOEXPAND) => {
                value.data.texts().map(|text| pass(REG_SZ, &Data::of_text(text))).find(|&status| status < 0).unwrap_or(STATUS_SUCCESS)
            }
            kind => pass(kind, &value.data),
        }
    }

    /// Hands on the value found for `entry`, or its default if there is none
    /// or one without data.
    ///
    /// # Safety
    /// The entry is as RtlQueryRegistryValues wants it.
    unsafe fn found(&self, entry: &Entry, name: &[u16], value: Option<&Value>) -> i32 {
        match value.filter(|value| value.data.length != 0) {
            // SAFETY: the caller's contract.
            Some(value) => unsafe { self.hand_on(entry, value) },
            None if entry.default_kind() == REG_NONE => {
                if entry.has(flag::REQUIRED) { STATUS_OBJECT_NAME_NOT_FOUND } else { STATUS_SUCCESS }
            }
            None if entry.default.is_null() => STATUS_DATA_OVERRUN,
            // SAFETY: the caller's contract.
            None => unsafe { self.hand_on(entry, &Value { name: name.to_vec(), kind: entry.default_kind(), data: entry.default() }) },
        }
    }

    /// Calls the entry's function with a value.
    ///
    /// # Safety
    /// The entry is as RtlQueryRegistryValues wants it.
    unsafe fn call(&self, entry: &Entry, name: &[u16], kind: u32, data: &Data) -> i32 {
        let Some(routine) = entry.routine else { return STATUS_SUCCESS };
        let name = [name, &[0]].concat();
        // SAFETY: the caller's contract; the name and the data stay until it
        // returns.
        unsafe { routine(name.as_ptr(), kind, data.as_ptr(), data.length as u32, self.context, entry.context) }
    }

    /// Does what `entry` asks for, in `key`.
    ///
    /// # Safety
    /// The entry is as RtlQueryRegistryValues wants it.
    unsafe fn entry(&self, key: &Key, entry: &Entry) -> i32 {
        // SAFETY: the caller's contract.
        unsafe {
            if entry.has(flag::NOVALUE) {
                let Some(routine) = entry.routine else { return STATUS_SUCCESS };
                return routine(entry.name, entry.default_kind, entry.default, entry.default_length, self.context, entry.context);
            }
            if entry.name.is_null() || entry.has(flag::SUBKEY) {
                let values = match key.values() {
                    Ok(values) => values,
                    Err(status) => return status,
                };
                if values.is_empty() && entry.has(flag::REQUIRED) {
                    return STATUS_OBJECT_NAME_NOT_FOUND;
                }
                return values.iter().map(|value| self.found(entry, &value.name, Some(value))).find(|&status| status < 0).unwrap_or(STATUS_SUCCESS);
            }
            let name = core::slice::from_raw_parts(entry.name, count(entry.name));
            let value = match key.value(name) {
                Ok(value) => Some(value),
                Err(STATUS_OBJECT_NAME_NOT_FOUND) => None,
                Err(status) => return status,
            };
            let status = self.found(entry, name, value.as_ref());
            if status >= 0 && value.is_some() && entry.has(flag::DELETE) {
                let name = string(name);
                return NtDeleteValueKey(key.0, &raw const name as usize);
            }
            status
        }
    }
}

/// The character between a variable's name and its value.
const EQUALS: u16 = b'=' as u16;

/// Stores a value where the entry's context says, if there is room: a text
/// as a string, up to four bytes as they are; for more a signed length is
/// there, negative for the data only, positive for its length and type too.
///
/// # Safety
/// The context is as RtlQueryRegistryValues wants it.
unsafe fn store(entry: &Entry, kind: u32, data: &Data) -> i32 {
    // SAFETY: the caller's contract; the sizes are compared.
    unsafe {
        if matches!(kind, REG_SZ | REG_EXPAND_SZ | REG_MULTI_SZ) {
            if entry.has(flag::NOSTRING) {
                return STATUS_SUCCESS;
            }
            let (out, text) = (entry.context as *mut UnicodeString, data.text());
            if (*out).buffer.is_null() {
                return create(out, text, true);
            }
            let length = size_of_val(text);
            if length + 2 <= usize::from((*out).maximum) {
                (*out).buffer.copy_from_nonoverlapping(text.as_ptr(), text.len());
                (*out).buffer.add(text.len()).write(0);
                (*out).length = length as u16;
            }
            return STATUS_SUCCESS;
        }
        let out = entry.context as *mut u8;
        let mut at = 0;
        if data.length > 4 {
            let room = out.cast::<i32>().read_unaligned();
            at = if room < 0 { 0 } else { 8 };
            if (room.unsigned_abs() as usize) < at + data.length {
                return STATUS_SUCCESS;
            }
            if at != 0 {
                out.cast::<[u32; 2]>().write_unaligned([data.length as u32, kind]);
            }
        }
        out.add(at).copy_from_nonoverlapping(data.as_ptr(), data.length);
    }
    STATUS_SUCCESS
}

/// Asks for the values in `table`, whose last entry has neither a function
/// nor the flags for a subkey or a direct query.
///
/// # Safety
/// `path` is null or ends with a NUL, or is a key with RTL_REGISTRY_HANDLE;
/// the table's names, defaults and places for answers are as its flags say;
/// `environment` is null or a block of variables.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlQueryRegistryValues(relative_to: u32, path: *const u16, table: *const Entry, context: usize, environment: *const u16) -> i32 {
    let query = Query { context, environment };
    // SAFETY: the caller's contract.
    let entries: Vec<&Entry> = unsafe { (0..).map(|i| &*table.add(i)).take_while(|e| e.routine.is_some() || e.has(flag::SUBKEY | flag::DIRECT)).collect() };
    let deletes = entries.iter().any(|entry| entry.has(flag::DELETE));
    let access = if deletes { KEY_READ | KEY_SET_VALUE } else { KEY_READ };
    // SAFETY: the caller's contract.
    let top = match unsafe { open(relative_to, path, access) } {
        Ok(key) => key,
        Err(status) => return status,
    };
    let mut sub: Option<Key> = None;
    for entry in entries {
        if entry.has(flag::DIRECT) && (entry.name.is_null() || entry.has(flag::SUBKEY) || entry.routine.is_some()) {
            return STATUS_INVALID_PARAMETER;
        }
        if entry.has(flag::SUBKEY | flag::TOPKEY) {
            sub = None;
        }
        if entry.has(flag::SUBKEY) {
            if entry.name.is_null() {
                return STATUS_INVALID_PARAMETER;
            }
            // SAFETY: the caller's contract.
            let name = unsafe { core::slice::from_raw_parts(entry.name, count(entry.name)) };
            sub = match Key::open(top.0, name, access) {
                Ok(key) => Some(key),
                Err(status) => return status,
            };
            if entry.routine.is_none() {
                continue;
            }
        }
        // SAFETY: the caller's contract.
        let status = unsafe { query.entry(sub.as_ref().unwrap_or(&top), entry) };
        if status < 0 {
            return status;
        }
    }
    STATUS_SUCCESS
}
