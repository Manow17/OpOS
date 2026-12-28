//! Reflection: what a container says of its shader.
//!
//! * `read.rs`: [`Reflection`], all of it, read without trust; disassembly
//!   begins with it too.
//! * `objects.rs`: the interfaces of Direct3D 11 and 12 over it.

mod objects;
mod read;

pub(crate) use read::AON9;
pub use read::{Binding, Buffer, Kind, Member, Name, Parameter, Reflection, Variable, stat};

use crate::{given, whole};
use core::ffi::c_void;
use opos_com::{E_FAIL, E_INVALIDARG, Guid, IID_IUNKNOWN};
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;

/// D3DReflect, for the interfaces of Direct3D 11 and 12. Direct3D 10's are
/// refused, as Windows's own DLL does.
///
/// # Safety
/// `data` is null or has `size` bytes, `iid` is null or an IID; `out` is null
/// or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DReflect(data: *const u8, size: usize, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    let made = || {
        // SAFETY: the caller's word.
        let (bytes, iid) = unsafe { (given(data, size)?, iid.as_ref().filter(|&iid| *iid != IID_IUNKNOWN).ok_or(E_INVALIDARG)?) };
        let c = whole(bytes).ok_or(D3DERR_INVALIDCALL)?;
        // SAFETY: as above.
        let out = unsafe { out.as_mut() }.filter(|_| c.sum_holds()).ok_or(E_FAIL)?;
        let said = Reflection::read(&c).ok_or(E_INVALIDARG)?;
        *out = objects::Shader::new(said).give(iid).ok_or(E_INVALIDARG)?;
        Ok(())
    };
    crate::code(made())
}
