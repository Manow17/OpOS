//! What Direct3D 10 to 12 and the compiler share: the structures programs pass.

use core::ffi::c_void;

structures! {
    struct D3D_SHADER_MACRO {
        Name: *const u8,
        Definition: *const u8,
    }
    struct D3D_SHADER_DATA {
        pBytecode: *const c_void,
        BytecodeLength: usize,
    }
}
