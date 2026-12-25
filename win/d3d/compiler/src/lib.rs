//! `opos-d3d-compiler`: d3dcompiler_47.dll's functions. ARCHITECTURE.md, "The shader
//! compiler". Phase 9 piece 22; they refuse until then.

#![no_std]
#![allow(non_snake_case)] // the functions have Microsoft's names

extern crate alloc;

use opos_com::E_NOTIMPL;

opos_d3d_abi::refuses! {
    D3DAssemble -> i32 = E_NOTIMPL;
    D3DCompile -> i32 = E_NOTIMPL;
    D3DCompile2 -> i32 = E_NOTIMPL;
    D3DCompileFromFile -> i32 = E_NOTIMPL;
    D3DCompressShaders -> i32 = E_NOTIMPL;
    D3DCreateBlob -> i32 = E_NOTIMPL;
    D3DCreateFunctionLinkingGraph -> i32 = E_NOTIMPL;
    D3DCreateLinker -> i32 = E_NOTIMPL;
    D3DDecompressShaders -> i32 = E_NOTIMPL;
    D3DDisassemble -> i32 = E_NOTIMPL;
    D3DDisassemble10Effect -> i32 = E_NOTIMPL;
    D3DDisassemble11Trace -> i32 = E_NOTIMPL;
    D3DDisassembleRegion -> i32 = E_NOTIMPL;
    D3DGetBlobPart -> i32 = E_NOTIMPL;
    D3DGetDebugInfo -> i32 = E_NOTIMPL;
    D3DGetInputAndOutputSignatureBlob -> i32 = E_NOTIMPL;
    D3DGetInputSignatureBlob -> i32 = E_NOTIMPL;
    D3DGetOutputSignatureBlob -> i32 = E_NOTIMPL;
    D3DGetTraceInstructionOffsets -> i32 = E_NOTIMPL;
    D3DLoadModule -> i32 = E_NOTIMPL;
    D3DPreprocess -> i32 = E_NOTIMPL;
    D3DReadFileToBlob -> i32 = E_NOTIMPL;
    D3DReflect -> i32 = E_NOTIMPL;
    D3DReflectLibrary -> i32 = E_NOTIMPL;
    D3DSetBlobPart -> i32 = E_NOTIMPL;
    D3DStripShader -> i32 = E_NOTIMPL;
    D3DWriteBlobToFile -> i32 = E_NOTIMPL;
}
