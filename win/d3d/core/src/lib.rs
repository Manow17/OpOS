//! OpOS's opd3d.dll: DXGI, Direct3D 9 to 12 and the shader compiler in one
//! DLL, so that a process has one GPU, one crew and one cache of shaders. The
//! names programs know (`win/d3d/dll`) forward here. ARCHITECTURE.md, "Where
//! the parts run (Phase 9)".
//!
//! Each runtime's crate exports its own functions (`no_mangle`).
//! Loading does nothing: the GPU is opened by the first factory or device.
//!
//! With the feature `host` it runs beside a program on Windows
//! (`cargo xtask d3d`).

#![cfg_attr(not(feature = "host"), no_std)]

use opos_d3d_compiler as _;
use opos_d3d_d3d11 as _;
use opos_d3d_d3d12 as _;
use opos_d3d_d3d9 as _;
use opos_d3d_dxgi as _;

#[cfg(not(feature = "host"))]
mod own {
    use opos_dllrt as _;

    #[global_allocator]
    static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;
    opos_dllmem::no_unwinding!();

    /// The DLL entry point.
    #[unsafe(no_mangle)]
    pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
        1
    }
}
