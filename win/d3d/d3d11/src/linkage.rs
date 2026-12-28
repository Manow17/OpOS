//! Class linkage: which classes stand behind a shader's interfaces. Shaders
//! with interfaces are not translated; the objects are there for programs that
//! make them for every shader.

use crate::child::{self, Child, Class, child, put, same};
use crate::device::Device;
use alloc::vec::Vec;
use core::ffi::{CStr, c_void};
use opos_com::E_INVALIDARG;
use opos_d3d_abi::d3d11::*;
use opos_d3d_abi::{BOOL, Face, Held};

pub struct Linkage {
    pub child: Child,
    face: Face<ID3D11ClassLinkage::Table>,
}

/// A class instance, which no shader knows.
pub struct Instance {
    pub child: Child,
    face: Face<ID3D11ClassInstance::Table>,
    linkage: Held<Linkage>,
    desc: D3D11_CLASS_INSTANCE_DESC,
    /// Without their ends; one of the two is empty.
    name: Vec<u8>,
    kind: Vec<u8>,
}

static INSTANCE: ID3D11ClassInstance::Table = ID3D11ClassInstance::Of::<Instance>::TABLE;

static TABLE: ID3D11ClassLinkage::Table = ID3D11ClassLinkage::Of::<Linkage>::TABLE;

impl Linkage {
    /// A program's; None for null.
    ///
    /// # Safety
    /// `pointer` is null or an interface of a living object.
    pub unsafe fn of(pointer: *mut c_void) -> Result<Option<Held<Linkage>>, i32> {
        if pointer.is_null() {
            return Ok(None);
        }
        // SAFETY: the caller's word.
        unsafe { child::of::<Linkage>(pointer) }.map(|l| Some(Held::of(l))).ok_or(E_INVALIDARG)
    }

    /// # Safety
    /// `name` is null or a string, `out` null or takes a pointer.
    unsafe fn instance(&self, name: *const u8, desc: D3D11_CLASS_INSTANCE_DESC, out: *mut *mut c_void) -> i32 {
        if name.is_null() || out.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: the caller's word.
        let said = unsafe { CStr::from_ptr(name.cast()) }.to_bytes().to_vec();
        let (name, kind) = if desc.Created == BOOL::TRUE { (Vec::new(), said) } else { (said, Vec::new()) };
        let instance = Held::new(|at| Instance { child: Child::new(self.child.device()), face: Face::new(&INSTANCE, at), linkage: Held::of(self), desc, name, kind });
        // SAFETY: the caller's word.
        unsafe { child::give(&instance, &ID3D11ClassInstance::IIDS[0], out) }
    }

    pub fn new(device: &Device) -> Held<Linkage> {
        Held::new(|at| Linkage { child: Child::new(device), face: Face::new(&TABLE, at) })
    }
}

child! { Linkage { face: ID3D11ClassLinkage } }
impl ID3D11ClassLinkage::Methods for Linkage {
    unsafe fn GetClassInstance(&self, name: *const u8, index: u32, out: *mut *mut c_void) -> i32 {
        // SAFETY: the program's pointers.
        unsafe { self.instance(name, D3D11_CLASS_INSTANCE_DESC { InstanceIndex: index, ..Default::default() }, out) }
    }
    unsafe fn CreateClassInstance(&self, name: *const u8, constants: u32, vector: u32, texture: u32, sampler: u32, out: *mut *mut c_void) -> i32 {
        let desc = D3D11_CLASS_INSTANCE_DESC { ConstantBuffer: constants, BaseConstantBufferOffset: vector, BaseTexture: texture, BaseSampler: sampler, Created: true.into(), ..Default::default() };
        // SAFETY: the program's pointers.
        unsafe { self.instance(name, desc, out) }
    }
}
impl Class for Linkage {
    fn is(table: *const c_void) -> bool {
        same(table, &TABLE)
    }
}

child! { Instance { face: ID3D11ClassInstance } }
impl ID3D11ClassInstance::Methods for Instance {
    unsafe fn GetClassLinkage(&self, out: *mut *mut c_void) {
        // SAFETY: the program's pointer.
        unsafe { child::give(&self.linkage, &ID3D11ClassLinkage::IIDS[0], out) };
    }
    unsafe fn GetDesc(&self, desc: *mut D3D11_CLASS_INSTANCE_DESC) {
        // SAFETY: the program's pointer.
        unsafe { put(desc, self.desc) };
    }
    unsafe fn GetInstanceName(&self, out: *mut u8, size: *mut usize) {
        // SAFETY: the program's pointers.
        unsafe { text(&self.name, out, size) }
    }
    unsafe fn GetTypeName(&self, out: *mut u8, size: *mut usize) {
        // SAFETY: the program's pointers.
        unsafe { text(&self.kind, out, size) }
    }
}

/// As much of a text as there is place for, with its end, and the size of all.
///
/// # Safety
/// `size` is null or says how many bytes `out` has, if it is not null.
unsafe fn text(all: &[u8], out: *mut u8, size: *mut usize) {
    // SAFETY: the caller's word.
    let Some(size) = (unsafe { size.as_mut() }) else { return };
    if !out.is_null() && *size != 0 {
        let some = all.len().min(*size - 1);
        // SAFETY: the caller's word: `some` and the end fit.
        unsafe {
            out.copy_from_nonoverlapping(all.as_ptr(), some);
            out.add(some).write(0);
        }
    }
    *size = all.len() + 1;
}
