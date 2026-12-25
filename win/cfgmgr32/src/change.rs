//! What changes devices: started, taken away, given properties. There is
//! only the root, and that is not the programs' to change: they are told
//! what one without an administrator's rights is.

use crate::cr;
use crate::node::root;
use core::ffi::c_void;

/// Nothing is done to a node; `flags` must be among those `known`.
fn change(node: u32, flags: u32, known: u32) -> u32 {
    if flags & !known != 0 {
        return cr::INVALID_FLAG;
    }
    cr::code(root(node).and(Err(cr::ACCESS_DENIED)))
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Setup_DevNode(node: u32, flags: u32) -> u32 {
    /// CM_SETUP_BITS.
    const KNOWN: u32 = 0xF;
    change(node, flags, KNOWN)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Uninstall_DevNode(node: u32, flags: u32) -> u32 {
    change(node, flags, 0)
}

/// Nobody has a veto, for nobody is asked.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Query_And_Remove_SubTreeW(node: u32, _veto: *mut u32, _by: *mut u16, _room: u32, flags: u32) -> u32 {
    /// CM_REMOVE_BITS.
    const KNOWN: u32 = 7;
    change(node, flags, KNOWN)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Set_DevNode_PropertyW(node: u32, key: *const c_void, _kind: u32, value: *const u8, size: u32, flags: u32) -> u32 {
    if key.is_null() {
        return cr::FAILURE;
    }
    if value.is_null() && size > 0 {
        return cr::INVALID_POINTER;
    }
    change(node, flags, 0)
}
