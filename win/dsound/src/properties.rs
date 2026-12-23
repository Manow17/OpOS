//! IKsPropertySet, which every buffer gives: the way to a sound card's own
//! extensions. There are none, as on Windows without such a card.

use crate::object::{IUNKNOWN, given, result};
use crate::*;
use core::ffi::c_void;

pub static PROPERTIES: tables::PropertySet = tables::PropertySet { unknown: IUNKNOWN, get, set, query_support };

unsafe extern "system" fn get(_this: *mut c_void, _set: *const Guid, _id: u32, _instance: *const c_void, _bytes: u32, _data: *mut c_void, _room: u32, _written: *mut u32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn set(_this: *mut c_void, _set: *const Guid, _id: u32, _instance: *const c_void, _bytes: u32, _data: *const c_void, _size: u32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn query_support(_this: *mut c_void, _set: *const Guid, _id: u32, support: *mut u32) -> i32 {
    result(given(support).and(Err(E_NOTIMPL)))
}
