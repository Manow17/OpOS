//! One node of the tree: the root, or none.

use crate::cr;
use opos_shelltext::{Unit, same, utf16};

/// The root's handle on Windows too.
const ROOT: u32 = 1;
/// The root's identifier.
pub const ROOT_ID: &str = r"HTREE\ROOT\0";

/// The root, or the error of a handle that is no node's.
pub fn root(node: u32) -> Result<(), u32> {
    if node == ROOT { Ok(()) } else { Err(cr::INVALID_NODE) }
}

/// The node with an identifier: enumerator, device and instance.
pub fn locate(id: &[u16]) -> Result<u32, u32> {
    if id.is_empty() || same(id, &utf16(ROOT_ID)) {
        return Ok(ROOT);
    }
    let parts = id.split(|&c| c == u16::from(b'\\'));
    let whole = parts.clone().count() == 3 && parts.clone().all(|part| !part.is_empty());
    Err(if whole { cr::NO_SUCH_NODE } else { cr::INVALID_DEVICE_ID })
}

/// Writes a value out.
///
/// # Safety
/// `to` is null or writable.
unsafe fn give<T>(to: *mut T, value: T) -> Result<(), u32> {
    if to.is_null() {
        return Err(cr::INVALID_POINTER);
    }
    // SAFETY: the caller's word.
    unsafe { to.write_unaligned(value) };
    Ok(())
}

/// # Safety
/// `node` is null or writable; `id` is null or NUL-terminated.
unsafe fn find<T: Unit>(node: *mut u32, id: *const T, flags: u32) -> u32 {
    /// Phantoms, cancelled removals, no validation, no waiting.
    const FLAGS: u32 = 0xF;
    // SAFETY: the caller's word.
    unsafe {
        if node.is_null() {
            return cr::INVALID_POINTER;
        }
        if flags & !FLAGS != 0 {
            return cr::INVALID_FLAG;
        }
        let found = locate(&T::read(id));
        node.write(found.unwrap_or(0));
        cr::code(found.map(|_| ()))
    }
}

/// The node of a device; the root for no identifier.
///
/// # Safety
/// `node` is null or writable; `id` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeA(node: *mut u32, id: *const u8, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { find(node, id, flags) }
}

/// # Safety
/// As [`CM_Locate_DevNodeA`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Locate_DevNodeW(node: *mut u32, id: *const u16, flags: u32) -> u32 {
    // SAFETY: the caller's word.
    unsafe { find(node, id, flags) }
}

/// The root has no neighbours.
fn neighbour(to: *mut u32, node: u32) -> u32 {
    if to.is_null() {
        return cr::INVALID_POINTER;
    }
    cr::code(root(node).and(Err(cr::NO_SUCH_NODE)))
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Parent(parent: *mut u32, node: u32, _flags: u32) -> u32 {
    neighbour(parent, node)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Child(child: *mut u32, node: u32, _flags: u32) -> u32 {
    neighbour(child, node)
}

#[unsafe(no_mangle)]
pub extern "system" fn CM_Get_Sibling(sibling: *mut u32, node: u32, _flags: u32) -> u32 {
    neighbour(sibling, node)
}

/// How far below the root.
///
/// # Safety
/// `depth` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Depth(depth: *mut u32, node: u32, _flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(root(node).and_then(|()| unsafe { give(depth, 0) }))
}

/// The identifier's length, without a NUL; 0 for a node that is none.
///
/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_ID_Size(size: *mut u32, node: u32, _flags: u32) -> u32 {
    let found = root(node);
    // SAFETY: the caller's word.
    let given = unsafe { give(size, if found.is_ok() { ROOT_ID.len() as u32 } else { 0 }) };
    cr::code(given.and(found))
}

/// The identifier, cut where it does not fit; the NUL only if there is room
/// left.
///
/// # Safety
/// `to` is null or has `room` units.
unsafe fn id<T: Unit>(node: u32, to: *mut T, room: u32) -> Result<(), u32> {
    root(node)?;
    if to.is_null() {
        return Err(cr::INVALID_POINTER);
    }
    // SAFETY: the caller's word.
    let to = unsafe { core::slice::from_raw_parts_mut(to, room as usize) };
    let id = T::of(&utf16(ROOT_ID));
    let units = id.iter().copied().chain([T::default()]);
    to.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
    if to.len() < id.len() { Err(cr::BUFFER_SMALL) } else { Ok(()) }
}

/// # Safety
/// `to` is null or has `room` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDA(node: u32, to: *mut u8, room: u32, _flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { id(node, to, room) })
}

/// # Safety
/// `to` is null or has `room` units.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_Device_IDW(node: u32, to: *mut u16, room: u32, _flags: u32) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { id(node, to, room) })
}

/// The root runs, without a problem.
///
/// # Safety
/// `state` and `problem` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Status(state: *mut u32, problem: *mut u32, node: u32, _flags: u32) -> u32 {
    const DRIVER_LOADED: u32 = 2;
    const STARTED: u32 = 8;
    // SAFETY: the caller's word.
    cr::code(root(node).and_then(|()| unsafe {
        give(state, DRIVER_LOADED | STARTED)?;
        give(problem, 0)
    }))
}

/// OpOS keeps no properties of the root: each known one has no value.
///
/// # Safety
/// `size` is null or writable.
unsafe fn property(node: u32, which: u32, size: *mut u32) -> Result<(), u32> {
    /// CM_DRP_DEVICEDESC to CM_DRP_BASE_CONTAINERID.
    const KNOWN: core::ops::RangeInclusive<u32> = 1..=0x25;
    root(node)?;
    if size.is_null() {
        return Err(cr::INVALID_POINTER);
    }
    if !KNOWN.contains(&which) {
        return Err(cr::INVALID_PROPERTY);
    }
    // SAFETY: the caller's word.
    unsafe { size.write(0) };
    Err(cr::NO_SUCH_VALUE)
}

/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Registry_PropertyA(
    node: u32,
    which: u32,
    _kind: *mut u32,
    _to: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { property(node, which, size) })
}

/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_Registry_PropertyW(
    node: u32,
    which: u32,
    _kind: *mut u32,
    _to: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    // SAFETY: the caller's word.
    cr::code(unsafe { property(node, which, size) })
}

/// Properties by key: none has a value.
///
/// # Safety
/// `size` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CM_Get_DevNode_PropertyW(
    node: u32,
    key: *const u8,
    _kind: *mut u32,
    _to: *mut u8,
    size: *mut u32,
    _flags: u32,
) -> u32 {
    if key.is_null() || size.is_null() {
        return cr::INVALID_POINTER;
    }
    cr::code(root(node).and_then(|()| {
        // SAFETY: the caller's word.
        unsafe { size.write(0) };
        Err(cr::NO_SUCH_VALUE)
    }))
}

/// The root has no registry key.
#[unsafe(no_mangle)]
pub extern "system" fn CM_Open_DevNode_Key(
    node: u32,
    _access: u32,
    _profile: u32,
    _how: u32,
    key: *mut usize,
    _flags: u32,
) -> u32 {
    if key.is_null() {
        return cr::INVALID_POINTER;
    }
    cr::code(root(node).and(Err(cr::NO_SUCH_KEY)))
}
