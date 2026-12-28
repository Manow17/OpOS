//! A container's parts: one taken out, one put in, some left away.

use crate::{blob, given, sound};
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_com::E_FAIL;
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;
use opos_dxcontainer::{Container, Name, Part, names, write};

// D3D_BLOB_PART.
const INPUTS: u32 = 0;
const OUTPUTS: u32 = 1;
const INPUTS_AND_OUTPUTS: u32 = 2;
const PATCH: u32 = 3;
const SIGNATURES: u32 = 4;
const DEBUG_INFO: u32 = 5;
const LEGACY: u32 = 6;
const XNA_PREPASS: u32 = 7;
const XNA: u32 = 8;
const PDB: u32 = 9;
const PRIVATE_DATA: u32 = 10;
const ROOT_SIGNATURE: u32 = 11;
const DEBUG_NAME: u32 = 12;
/// What only Microsoft's own test compilers write.
const TESTS: core::ops::RangeInclusive<u32> = 0x8000..=0x8003;

// D3DCOMPILER_STRIP_FLAGS. The third, for test parts, finds nothing.
const STRIP_REFLECTION: u32 = 1;
const STRIP_DEBUG: u32 = 2;
const STRIP_PRIVATE: u32 = 8;
const STRIP_ROOT_SIGNATURE: u32 = 16;

const LIBRARY: Name = *b"LIBH";
const DEBUG_NAMES: Name = *b"ILDN";
const PRIV: Name = *b"PRIV";
const SPDB: Name = *b"SPDB";
/// A signature's names, the newest first.
const IN: &[Name] = &[names::ISG1, names::ISGN];
const OUT: &[Name] = &[names::OSG1, names::OSG5, names::OSGN];
const OF_PATCH: &[Name] = &[names::PSG1, names::PCSG];

/// The part a program asks for: its bytes, or a container of its own.
pub fn get(c: &Container, part: u32) -> Result<Vec<u8>, i32> {
    let bytes = |name| c.part(name).map(<[u8]>::to_vec).ok_or(E_FAIL);
    let inside = |all: &[&[Name]]| {
        let found: Option<Vec<Part>> = all.iter().map(|choices| choices.iter().find_map(|&name| Some(Part { name, data: c.part(name)? }))).collect();
        found.map(|parts| write(&parts)).ok_or(E_FAIL)
    };
    match part {
        INPUTS => inside(&[IN]),
        OUTPUTS => inside(&[OUT]),
        INPUTS_AND_OUTPUTS => inside(&[IN, OUT]),
        PATCH => inside(&[OF_PATCH]),
        SIGNATURES => inside(&[IN, OUT, OF_PATCH]),
        ROOT_SIGNATURE => inside(&[&[names::RTS0]]),
        DEBUG_INFO => bytes(names::SDBG),
        LEGACY => bytes(crate::reflect::AON9),
        XNA_PREPASS => bytes(*b"XNAP"),
        XNA => bytes(*b"XNAS"),
        PDB => bytes(SPDB),
        PRIVATE_DATA => bytes(PRIV),
        DEBUG_NAME => bytes(DEBUG_NAMES),
        p if TESTS.contains(&p) => Err(E_FAIL),
        _ => Err(D3DERR_INVALIDCALL),
    }
}

/// The container with a part of these bytes, in place of its own.
pub fn set(c: &Container, part: u32, data: &[u8]) -> Result<Vec<u8>, i32> {
    let (name, data) = match part {
        PRIVATE_DATA => (PRIV, data),
        DEBUG_NAME => (DEBUG_NAMES, data),
        ROOT_SIGNATURE => (names::RTS0, sound(data).and_then(|c| c.part(names::RTS0)).ok_or(D3DERR_INVALIDCALL)?),
        _ => return Err(D3DERR_INVALIDCALL),
    };
    // A name that comes twice gives its first part both times, as Windows does.
    let kept = c.parts().filter(|p| p.name != name).map(|p| Part { data: c.part(p.name).unwrap_or(p.data), ..p });
    Ok(write(&kept.chain([Part { name, data }]).collect::<Vec<_>>()))
}

pub fn strip(c: &Container, flags: u32) -> Vec<u8> {
    let library = c.part(LIBRARY).is_some();
    let goes = |name| match name {
        names::RDEF | names::STAT => flags & STRIP_REFLECTION != 0 && !library,
        names::SDBG | SPDB => flags & STRIP_DEBUG != 0,
        PRIV => flags & STRIP_PRIVATE != 0,
        names::RTS0 => flags & STRIP_ROOT_SIGNATURE != 0,
        _ => false,
    };
    write(&c.parts().filter(|p| !goes(p.name)).collect::<Vec<_>>())
}

/// What a function makes of a program's container.
///
/// # Safety
/// `data` is null or has `size` bytes; `out` is null or can be written.
unsafe fn make(data: *const u8, size: usize, flags: u32, out: *mut *mut c_void, how: impl FnOnce(&Container) -> Result<Vec<u8>, i32>) -> i32 {
    // SAFETY: the caller's word.
    let done = unsafe {
        blob::give(out, || match sound(given(data, size)?) {
            Some(c) if flags == 0 => how(&c),
            _ => Err(D3DERR_INVALIDCALL),
        })
    };
    crate::code(done)
}

/// D3DGetBlobPart.
///
/// # Safety
/// `data` is null or has `size` bytes; `out` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetBlobPart(data: *const u8, size: usize, part: u32, flags: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(data, size, flags, out, |c| get(c, part)) }
}

/// D3DSetBlobPart.
///
/// # Safety
/// `data` is null or has `size` bytes, `part_data` `part_size`; `out` is null
/// or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DSetBlobPart(data: *const u8, size: usize, part: u32, flags: u32, part_data: *const u8, part_size: usize, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(data, size, flags, out, |c| set(c, part, given(part_data, part_size)?)) }
}

/// D3DStripShader.
///
/// # Safety
/// `data` is null or has `size` bytes; `out` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DStripShader(data: *const u8, size: usize, flags: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { make(data, size, 0, out, |c| Ok(strip(c, flags))) }
}

macro_rules! parts {
    ($($name:ident = $part:expr;)*) => { $(
        #[doc = concat!(stringify!($name), ": that part alone.")]
        ///
        /// # Safety
        /// `data` is null or has `size` bytes; `out` is null or can be written.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(data: *const u8, size: usize, out: *mut *mut c_void) -> i32 {
            // SAFETY: the caller's word.
            unsafe { D3DGetBlobPart(data, size, $part, 0, out) }
        }
    )* };
}

parts! {
    D3DGetInputSignatureBlob = INPUTS;
    D3DGetOutputSignatureBlob = OUTPUTS;
    D3DGetInputAndOutputSignatureBlob = INPUTS_AND_OUTPUTS;
    D3DGetDebugInfo = DEBUG_INFO;
}
