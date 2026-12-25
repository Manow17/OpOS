//! What objects with an IDispatch use to answer it: their type description's
//! own methods, and the arguments of a call.

use crate::kind::{DISP_E_BADVARTYPE, DISP_E_PARAMNOTFOUND};
use crate::value::Place;
use crate::variant::{self, Variant};
use core::ffi::c_void;
use opos_com::{E_INVALIDARG, S_OK, Unknown};

/// DISPPARAMS: the arguments from the last to the first; the named ones,
/// which come first here, with their numbers.
#[repr(C)]
pub struct Params {
    arguments: *const Variant,
    names: *const i32,
    count: u32,
    named: u32,
}

/// ITypeInfo's table up to what is called here.
#[repr(C)]
struct TypeInfo {
    base: Unknown,
    /// GetTypeAttr to GetImplTypeFlags.
    others: [usize; 7],
    get_ids_of_names: unsafe extern "system" fn(*mut c_void, *const *const u16, u32, *mut i32) -> i32,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, i32, u16, *mut Params, *mut Variant, *mut c_void, *mut u32) -> i32,
}

/// # Safety
/// `info` is null or a living ITypeInfo, which judges the rest.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispGetIDsOfNames(info: *mut c_void, names: *const *const u16, count: u32, ids: *mut i32) -> i32 {
    if info.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { ((**(info as *const *const TypeInfo)).get_ids_of_names)(info, names, count, ids) }
}

/// # Safety
/// As [`DispGetIDsOfNames`]; `object` is what `info` describes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispInvoke(
    object: *mut c_void,
    info: *mut c_void,
    member: i32,
    flags: u16,
    params: *mut Params,
    result: *mut Variant,
    exception: *mut c_void,
    wrong: *mut u32,
) -> i32 {
    if info.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's word.
    unsafe { ((**(info as *const *const TypeInfo)).invoke)(info, object, member, flags, params, result, exception, wrong) }
}

/// The argument at a position counted from the first (0), or with that name,
/// as a value of type `vt`. `wrong` gets the place of one that does not fit.
///
/// # Safety
/// `params` is null or a DISPPARAMS; `out` is an initialized VARIANT;
/// `wrong` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DispGetParam(params: *const Params, position: u32, vt: u16, out: *mut Variant, wrong: *mut u32) -> i32 {
    const LOCALE_USER_DEFAULT: u32 = 0x400;
    // SAFETY: the caller's word; `at` is below the number of arguments.
    unsafe {
        let Some(params) = params.as_ref() else { return E_INVALIDARG };
        let at = if position < params.count.saturating_sub(params.named) {
            Some(params.count - 1 - position)
        } else {
            (0..params.named.min(params.count)).find(|&i| params.names.add(i as usize).read() == position as i32)
        };
        let Some(at) = at else { return DISP_E_PARAMNOTFOUND };
        let place = Place { lcid: LOCALE_USER_DEFAULT, words: false, flags: 0 };
        match variant::change(&*params.arguments.add(at as usize), vt, &place) {
            Ok(new) => {
                variant::clear(&mut *out);
                out.write(new);
                S_OK
            }
            Err(e) => {
                if e != DISP_E_BADVARTYPE && !wrong.is_null() {
                    wrong.write(at);
                }
                e
            }
        }
    }
}
