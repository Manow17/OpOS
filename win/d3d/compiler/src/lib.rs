//! `opos-d3d-compiler`: d3dcompiler_47.dll's functions. ARCHITECTURE.md, "The
//! shader compiler".
//!
//! * `blob.rs`: [`Blob`], the bytes every function gives; `files.rs`: blobs
//!   from files and to them;
//! * `compile.rs`: D3DCompile and D3DPreprocess over `opos-hlsl`;
//!   `include.rs`: the files a source asks for;
//! * `parts.rs`: a container's parts, one by one, and what stripping leaves;
//! * `listing/`: a container as a text;
//! * `reflect/`: what a container says of its shader, read without trust, and
//!   the interfaces that programs ask.
//!
//! What fails gives the codes of Windows's own DLL: the programs of
//! `win/tests/d3d/compiler` compare them.

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;
#[cfg(test)]
extern crate std;

mod blob;
mod compile;
mod files;
mod include;
pub mod listing;
pub mod parts;
pub mod reflect;

use opos_com::E_NOTIMPL;
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;
use opos_dxcontainer::Container;

opos_d3d_abi::refuses! {
    D3DAssemble -> i32 = E_NOTIMPL;
    D3DCompressShaders -> i32 = E_NOTIMPL;
    D3DCreateFunctionLinkingGraph -> i32 = E_NOTIMPL;
    D3DCreateLinker -> i32 = E_NOTIMPL;
    D3DDecompressShaders -> i32 = E_NOTIMPL;
    D3DDisassemble10Effect -> i32 = E_NOTIMPL;
    D3DDisassemble11Trace -> i32 = E_NOTIMPL;
    D3DLoadModule -> i32 = E_NOTIMPL;
    D3DReflectLibrary -> i32 = E_NOTIMPL;
}

/// The bytes a program gave.
///
/// # Safety
/// `data` is null or has `size` bytes, for as long as they are used.
unsafe fn given<'a>(data: *const u8, size: usize) -> Result<&'a [u8], i32> {
    if data.is_null() {
        return Err(D3DERR_INVALIDCALL);
    }
    // SAFETY: the caller's word.
    Ok(unsafe { core::slice::from_raw_parts(data, size) })
}

/// A container that is one from its first to its last byte.
fn whole(bytes: &[u8]) -> Option<Container<'_>> {
    Container::read(bytes).ok().filter(|c| c.bytes().len() == bytes.len())
}

/// One whose sum is right, too.
fn sound(bytes: &[u8]) -> Option<Container<'_>> {
    whole(bytes).filter(Container::sum_holds)
}

/// S_OK or why not.
fn code(done: Result<(), i32>) -> i32 {
    done.err().unwrap_or(opos_com::S_OK)
}
