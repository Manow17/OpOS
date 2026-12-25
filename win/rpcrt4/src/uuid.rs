//! UUIDs: made, written, read, compared.
//!
//! Measured on Windows 11 (win/tests/c/uuid.c): a string is exactly 36
//! characters, without braces or spaces, in either case; a null string and a
//! null UUID are the nil one; the order is that of the numbers, field by
//! field, without signs; the hash is the eight 16-bit words XORed.

use crate::sys::*;
use core::ffi::c_void;
use opos_com::{Guid, alloc, free};

const RPC_S_OK: i32 = 0;
const ERROR_NOT_ENOUGH_MEMORY: i32 = 14;
const RPC_S_INVALID_STRING_UUID: i32 = 1705;
const RPC_S_UUID_LOCAL_ONLY: i32 = 1824;

const NIL: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };
/// The characters of a UUID as text, and where its `-` are.
const LENGTH: usize = 36;
const DASHES: [usize; 4] = [8, 13, 18, 23];

/// A character of a string: `u8` or `u16`.
trait Unit: Copy {
    fn of(c: u8) -> Self;
    fn number(self) -> u16;
}

impl Unit for u8 {
    fn of(c: u8) -> u8 {
        c
    }
    fn number(self) -> u16 {
        self.into()
    }
}

impl Unit for u16 {
    fn of(c: u8) -> u16 {
        c.into()
    }
    fn number(self) -> u16 {
        self
    }
}

/// The caller's UUID, nil for null.
///
/// # Safety
/// `uuid` is null or readable.
unsafe fn read(uuid: *const Guid) -> Guid {
    // SAFETY: the caller's pointer.
    if uuid.is_null() { NIL } else { unsafe { uuid.read_unaligned() } }
}

/// The sixteen bytes as they are written: the numbers' high bytes first.
fn in_order(g: &Guid) -> [u8; 16] {
    let mut out = [0; 16];
    out[..4].copy_from_slice(&g.a.to_be_bytes());
    out[4..6].copy_from_slice(&g.b.to_be_bytes());
    out[6..8].copy_from_slice(&g.c.to_be_bytes());
    out[8..].copy_from_slice(&g.d);
    out
}

/// The UUID of sixteen bytes in the order of [`in_order`].
fn from_order(b: &[u8; 16]) -> Guid {
    let [a0, a1, a2, a3, b0, b1, c0, c1, d @ ..] = *b;
    Guid { a: u32::from_be_bytes([a0, a1, a2, a3]), b: u16::from_be_bytes([b0, b1]), c: u16::from_be_bytes([c0, c1]), d }
}

/// Stores a status, where one is asked for.
///
/// # Safety
/// `status` is null or writable.
unsafe fn done(status: *mut i32) {
    if !status.is_null() {
        // SAFETY: the caller's pointer.
        unsafe { status.write(RPC_S_OK) };
    }
}

/// UuidCreate: a random one (version 4).
///
/// # Safety
/// `uuid` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreate(uuid: *mut Guid) -> i32 {
    let mut b = [0; 16];
    opos_dllrt::gen_random(&mut b);
    b[6] = b[6] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    // SAFETY: the caller's pointer.
    unsafe { uuid.write_unaligned(from_order(&b)) };
    RPC_S_OK
}

/// What UuidCreateSequential counts with: the last time, and the clock
/// sequence and the node, random for this process.
struct Clock {
    last: u64,
    tail: Option<[u8; 8]>,
}

static CLOCK: Lock<Clock> = Lock::new(Clock { last: 0, tail: None });

/// UuidCreateSequential: from the time (version 1). The node is a random
/// one, never a network card's address, so the answer is
/// RPC_S_UUID_LOCAL_ONLY, as on a Windows without a card.
///
/// # Safety
/// `uuid` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreateSequential(uuid: *mut Guid) -> i32 {
    /// From 15 October 1582, where these UUIDs begin to count, to 1601.
    const FROM_1582: u64 = 0x14_6BF3_3E42_C000;
    let mut now = 0_u64;
    // SAFETY: a FILETIME is these eight bytes.
    unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
    let mut clock = CLOCK.lock();
    // Each is one later than the one before, at least.
    let time = (now + FROM_1582).max(clock.last + 1);
    clock.last = time;
    let tail = *clock.tail.get_or_insert_with(|| {
        let mut tail = [0; 8];
        opos_dllrt::gen_random(&mut tail);
        tail[0] = tail[0] & 0x3F | 0x80;
        // The bit that no card's address has.
        tail[2] |= 1;
        tail
    });
    drop(clock);
    let made = Guid { a: time as u32, b: (time >> 32) as u16, c: (time >> 48) as u16 & 0x0FFF | 0x1000, d: tail };
    // SAFETY: the caller's pointer.
    unsafe { uuid.write_unaligned(made) };
    RPC_S_UUID_LOCAL_ONLY
}

/// UuidCreateNil.
///
/// # Safety
/// `uuid` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCreateNil(uuid: *mut Guid) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { uuid.write_unaligned(NIL) };
    RPC_S_OK
}

/// A UUID as text in memory for RpcStringFree.
///
/// # Safety
/// `uuid` is null or readable, `text` writable.
unsafe fn to_text<C: Unit>(uuid: *const Guid, text: *mut *mut C) -> i32 {
    // SAFETY: the caller's pointers; the block takes the text and its NUL.
    unsafe {
        let bytes = in_order(&read(uuid));
        let to: *mut C = alloc((LENGTH + 1) * size_of::<C>()).cast();
        if to.is_null() {
            return ERROR_NOT_ENOUGH_MEMORY;
        }
        let mut digits = bytes.iter().flat_map(|b| [b >> 4, b & 15]);
        for i in 0..LENGTH {
            let c = if DASHES.contains(&i) { b'-' } else { b"0123456789abcdef"[usize::from(digits.next().unwrap_or(0))] };
            to.add(i).write(C::of(c));
        }
        to.add(LENGTH).write(C::of(0));
        text.write(to);
    }
    RPC_S_OK
}

/// UuidToStringA.
///
/// # Safety
/// `uuid` is readable, `text` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidToStringA(uuid: *const Guid, text: *mut *mut u8) -> i32 {
    // SAFETY: the caller's word.
    unsafe { to_text(uuid, text) }
}

/// UuidToStringW.
///
/// # Safety
/// `uuid` is readable, `text` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidToStringW(uuid: *const Guid, text: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { to_text(uuid, text) }
}

/// Reads a UUID from text; one that is wrong stores nothing.
///
/// # Safety
/// `text` is null or NUL-terminated, `uuid` writable.
unsafe fn from_text<C: Unit>(text: *const C, uuid: *mut Guid) -> i32 {
    let mut bytes = [0; 16];
    if !text.is_null() {
        let mut digits = 0;
        for i in 0..=LENGTH {
            // SAFETY: the characters before this one were not the NUL.
            let c = unsafe { text.add(i).read() }.number();
            let right = match i {
                LENGTH => c == 0,
                _ if DASHES.contains(&i) => c == u16::from(b'-'),
                _ => match u8::try_from(c).ok().and_then(|c| char::from(c).to_digit(16)) {
                    Some(digit) => {
                        bytes[digits / 2] = bytes[digits / 2] << 4 | digit as u8;
                        digits += 1;
                        true
                    }
                    None => false,
                },
            };
            if !right {
                return RPC_S_INVALID_STRING_UUID;
            }
        }
    }
    // SAFETY: the caller's pointer.
    unsafe { uuid.write_unaligned(from_order(&bytes)) };
    RPC_S_OK
}

/// UuidFromStringA.
///
/// # Safety
/// `text` is null or NUL-terminated, `uuid` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidFromStringA(text: *const u8, uuid: *mut Guid) -> i32 {
    // SAFETY: the caller's word.
    unsafe { from_text(text, uuid) }
}

/// UuidFromStringW.
///
/// # Safety
/// `text` is null or NUL-terminated, `uuid` writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidFromStringW(text: *const u16, uuid: *mut Guid) -> i32 {
    // SAFETY: the caller's word.
    unsafe { from_text(text, uuid) }
}

/// Frees a string of this DLL's and forgets it.
///
/// # Safety
/// `text` is null or points to null or such a string.
unsafe fn free_text<C>(text: *mut *mut C) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        if !text.is_null() && !text.read().is_null() {
            free(text.read().cast::<c_void>());
            text.write(core::ptr::null_mut());
        }
    }
    RPC_S_OK
}

/// RpcStringFreeA.
///
/// # Safety
/// `text` points to null or a string this DLL made.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcStringFreeA(text: *mut *mut u8) -> i32 {
    // SAFETY: the caller's word.
    unsafe { free_text(text) }
}

/// RpcStringFreeW.
///
/// # Safety
/// `text` points to null or a string this DLL made.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RpcStringFreeW(text: *mut *mut u16) -> i32 {
    // SAFETY: the caller's word.
    unsafe { free_text(text) }
}

/// UuidCompare: -1, 0 or 1.
///
/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidCompare(a: *const Guid, b: *const Guid, status: *mut i32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        done(status);
        in_order(&read(a)).cmp(&in_order(&read(b))) as i32
    }
}

/// UuidEqual.
///
/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidEqual(a: *const Guid, b: *const Guid, status: *mut i32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        done(status);
        (read(a) == read(b)).into()
    }
}

/// UuidIsNil.
///
/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidIsNil(uuid: *const Guid, status: *mut i32) -> i32 {
    // SAFETY: the caller's pointers.
    unsafe {
        done(status);
        (read(uuid) == NIL).into()
    }
}

/// UuidHash.
///
/// # Safety
/// The pointers are null or valid.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UuidHash(uuid: *const Guid, status: *mut i32) -> u16 {
    // SAFETY: the caller's pointers.
    let g = unsafe {
        done(status);
        read(uuid)
    };
    let tail = g.d.chunks_exact(2).fold(0, |x, w| x ^ u16::from_le_bytes([w[0], w[1]]));
    g.a as u16 ^ (g.a >> 16) as u16 ^ g.b ^ g.c ^ tail
}
