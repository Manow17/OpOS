//! Direct3D 10 and 10.1: the structures programs pass.

use core::ffi::c_void;
use crate::common::{D3D_CBUFFER_TYPE, D3D_NAME, D3D_PRIMITIVE_TOPOLOGY, D3D_REGISTER_COMPONENT_TYPE, D3D_RESOURCE_RETURN_TYPE, D3D_SHADER_INPUT_TYPE, D3D_SHADER_VARIABLE_CLASS, D3D_SHADER_VARIABLE_TYPE, D3D_SRV_DIMENSION};
use crate::dxgi::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use crate::windows::BOOL;
use super::numbers::*;

structures! {
    struct D3D10_DEPTH_STENCIL_DESC {
        DepthEnable: BOOL,
        DepthWriteMask: D3D10_DEPTH_WRITE_MASK,
        DepthFunc: D3D10_COMPARISON_FUNC,
        StencilEnable: BOOL,
        StencilReadMask: u8,
        StencilWriteMask: u8,
        FrontFace: D3D10_DEPTH_STENCILOP_DESC,
        BackFace: D3D10_DEPTH_STENCILOP_DESC,
    }
    struct D3D10_BLEND_DESC {
        AlphaToCoverageEnable: BOOL,
        BlendEnable: [BOOL; 8],
        SrcBlend: D3D10_BLEND,
        DestBlend: D3D10_BLEND,
        BlendOp: D3D10_BLEND_OP,
        SrcBlendAlpha: D3D10_BLEND,
        DestBlendAlpha: D3D10_BLEND,
        BlendOpAlpha: D3D10_BLEND_OP,
        RenderTargetWriteMask: [u8; 8],
    }
    struct D3D10_RASTERIZER_DESC {
        FillMode: D3D10_FILL_MODE,
        CullMode: D3D10_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: i32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        ScissorEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
    }
    struct D3D10_BUFFER_DESC {
        ByteWidth: u32,
        Usage: D3D10_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    struct D3D10_TEXTURE1D_DESC {
        Width: u32,
        MipLevels: u32,
        ArraySize: u32,
        Format: DXGI_FORMAT,
        Usage: D3D10_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    struct D3D10_MAPPED_TEXTURE2D {
        pData: *mut c_void,
        RowPitch: u32,
    }
    struct D3D10_TEXTURE2D_DESC {
        Width: u32,
        Height: u32,
        MipLevels: u32,
        ArraySize: u32,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        Usage: D3D10_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    struct D3D10_MAPPED_TEXTURE3D {
        pData: *mut c_void,
        RowPitch: u32,
        DepthPitch: u32,
    }
    struct D3D10_TEXTURE3D_DESC {
        Width: u32,
        Height: u32,
        Depth: u32,
        MipLevels: u32,
        Format: DXGI_FORMAT,
        Usage: D3D10_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    union D3D10_SHADER_RESOURCE_VIEW_DESC_UNION {
        Buffer: D3D10_BUFFER_SRV,
        Texture1D: D3D10_TEX1D_SRV,
        Texture1DArray: D3D10_TEX1D_ARRAY_SRV,
        Texture2D: D3D10_TEX2D_SRV,
        Texture2DArray: D3D10_TEX2D_ARRAY_SRV,
        Texture2DMS: D3D10_TEX2DMS_SRV,
        Texture2DMSArray: D3D10_TEX2DMS_ARRAY_SRV,
        Texture3D: D3D10_TEX3D_SRV,
        TextureCube: D3D10_TEXCUBE_SRV,
    }
    struct D3D10_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D_SRV_DIMENSION,
        u: D3D10_SHADER_RESOURCE_VIEW_DESC_UNION,
    }
    union D3D10_RENDER_TARGET_VIEW_DESC_UNION {
        Buffer: D3D10_BUFFER_RTV,
        Texture1D: D3D10_TEX1D_RTV,
        Texture1DArray: D3D10_TEX1D_ARRAY_RTV,
        Texture2D: D3D10_TEX2D_RTV,
        Texture2DArray: D3D10_TEX2D_ARRAY_RTV,
        Texture2DMS: D3D10_TEX2DMS_RTV,
        Texture2DMSArray: D3D10_TEX2DMS_ARRAY_RTV,
        Texture3D: D3D10_TEX3D_RTV,
    }
    struct D3D10_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D10_RTV_DIMENSION,
        u: D3D10_RENDER_TARGET_VIEW_DESC_UNION,
    }
    union D3D10_DEPTH_STENCIL_VIEW_DESC_UNION {
        Texture1D: D3D10_TEX1D_DSV,
        Texture1DArray: D3D10_TEX1D_ARRAY_DSV,
        Texture2D: D3D10_TEX2D_DSV,
        Texture2DArray: D3D10_TEX2D_ARRAY_DSV,
        Texture2DMS: D3D10_TEX2DMS_DSV,
        Texture2DMSArray: D3D10_TEX2DMS_ARRAY_DSV,
    }
    struct D3D10_DEPTH_STENCIL_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D10_DSV_DIMENSION,
        u: D3D10_DEPTH_STENCIL_VIEW_DESC_UNION,
    }
    struct D3D10_SAMPLER_DESC {
        Filter: D3D10_FILTER,
        AddressU: D3D10_TEXTURE_ADDRESS_MODE,
        AddressV: D3D10_TEXTURE_ADDRESS_MODE,
        AddressW: D3D10_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D10_COMPARISON_FUNC,
        BorderColor: [f32; 4],
        MinLOD: f32,
        MaxLOD: f32,
    }
    struct D3D10_QUERY_DESC {
        Query: D3D10_QUERY,
        MiscFlags: u32,
    }
    struct D3D10_COUNTER_DESC {
        Counter: D3D10_COUNTER,
        MiscFlags: u32,
    }
    struct D3D10_VIEWPORT {
        TopLeftX: i32,
        TopLeftY: i32,
        Width: u32,
        Height: u32,
        MinDepth: f32,
        MaxDepth: f32,
    }
    struct D3D10_BOX {
        left: u32,
        top: u32,
        front: u32,
        right: u32,
        bottom: u32,
        back: u32,
    }
    struct D3D10_SUBRESOURCE_DATA {
        pSysMem: *const c_void,
        SysMemPitch: u32,
        SysMemSlicePitch: u32,
    }
    struct D3D10_INPUT_ELEMENT_DESC {
        SemanticName: *const u8,
        SemanticIndex: u32,
        Format: DXGI_FORMAT,
        InputSlot: u32,
        AlignedByteOffset: u32,
        InputSlotClass: D3D10_INPUT_CLASSIFICATION,
        InstanceDataStepRate: u32,
    }
    struct D3D10_SO_DECLARATION_ENTRY {
        SemanticName: *const u8,
        SemanticIndex: u32,
        StartComponent: u8,
        ComponentCount: u8,
        OutputSlot: u8,
    }
    struct D3D10_COUNTER_INFO {
        LastDeviceDependentCounter: D3D10_COUNTER,
        NumSimultaneousCounters: u32,
        NumDetectableParallelUnits: u8,
    }
    struct D3D10_SHADER_TYPE_DESC {
        Class: D3D_SHADER_VARIABLE_CLASS,
        Type: D3D_SHADER_VARIABLE_TYPE,
        Rows: u32,
        Columns: u32,
        Elements: u32,
        Members: u32,
        Offset: u32,
    }
    struct D3D10_SHADER_VARIABLE_DESC {
        Name: *const u8,
        StartOffset: u32,
        Size: u32,
        uFlags: u32,
        DefaultValue: *mut c_void,
    }
    struct D3D10_SHADER_BUFFER_DESC {
        Name: *const u8,
        Type: D3D_CBUFFER_TYPE,
        Variables: u32,
        Size: u32,
        uFlags: u32,
    }
    struct D3D10_SHADER_DESC {
        Version: u32,
        Creator: *const u8,
        Flags: u32,
        ConstantBuffers: u32,
        BoundResources: u32,
        InputParameters: u32,
        OutputParameters: u32,
        InstructionCount: u32,
        TempRegisterCount: u32,
        TempArrayCount: u32,
        DefCount: u32,
        DclCount: u32,
        TextureNormalInstructions: u32,
        TextureLoadInstructions: u32,
        TextureCompInstructions: u32,
        TextureBiasInstructions: u32,
        TextureGradientInstructions: u32,
        FloatInstructionCount: u32,
        IntInstructionCount: u32,
        UintInstructionCount: u32,
        StaticFlowControlCount: u32,
        DynamicFlowControlCount: u32,
        MacroInstructionCount: u32,
        ArrayInstructionCount: u32,
        CutInstructionCount: u32,
        EmitInstructionCount: u32,
        GSOutputTopology: D3D_PRIMITIVE_TOPOLOGY,
        GSMaxOutputVertexCount: u32,
    }
    struct D3D10_SHADER_INPUT_BIND_DESC {
        Name: *const u8,
        Type: D3D_SHADER_INPUT_TYPE,
        BindPoint: u32,
        BindCount: u32,
        uFlags: u32,
        ReturnType: D3D_RESOURCE_RETURN_TYPE,
        Dimension: D3D_SRV_DIMENSION,
        NumSamples: u32,
    }
    struct D3D10_SIGNATURE_PARAMETER_DESC {
        SemanticName: *const u8,
        SemanticIndex: u32,
        Register: u32,
        SystemValueType: D3D_NAME,
        ComponentType: D3D_REGISTER_COMPONENT_TYPE,
        Mask: u8,
        ReadWriteMask: u8,
    }
    struct D3D10_BLEND_DESC1 {
        AlphaToCoverageEnable: BOOL,
        IndependentBlendEnable: BOOL,
        RenderTarget: [D3D10_RENDER_TARGET_BLEND_DESC1; 8],
    }
    union D3D10_SHADER_RESOURCE_VIEW_DESC1_UNION {
        Buffer: D3D10_BUFFER_SRV,
        Texture1D: D3D10_TEX1D_SRV,
        Texture1DArray: D3D10_TEX1D_ARRAY_SRV,
        Texture2D: D3D10_TEX2D_SRV,
        Texture2DArray: D3D10_TEX2D_ARRAY_SRV,
        Texture2DMS: D3D10_TEX2DMS_SRV,
        Texture2DMSArray: D3D10_TEX2DMS_ARRAY_SRV,
        Texture3D: D3D10_TEX3D_SRV,
        TextureCube: D3D10_TEXCUBE_SRV,
        TextureCubeArray: D3D10_TEXCUBE_ARRAY_SRV1,
    }
    struct D3D10_SHADER_RESOURCE_VIEW_DESC1 {
        Format: DXGI_FORMAT,
        ViewDimension: D3D_SRV_DIMENSION,
        u: D3D10_SHADER_RESOURCE_VIEW_DESC1_UNION,
    }
    struct D3D10_QUERY_DATA_TIMESTAMP_DISJOINT {
        Frequency: u64,
        Disjoint: BOOL,
    }
    struct D3D10_QUERY_DATA_PIPELINE_STATISTICS {
        IAVertices: u64,
        IAPrimitives: u64,
        VSInvocations: u64,
        GSInvocations: u64,
        GSPrimitives: u64,
        CInvocations: u64,
        CPrimitives: u64,
        PSInvocations: u64,
    }
    struct D3D10_QUERY_DATA_SO_STATISTICS {
        NumPrimitivesWritten: u64,
        PrimitivesStorageNeeded: u64,
    }
    struct D3D10_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D10_STENCIL_OP,
        StencilDepthFailOp: D3D10_STENCIL_OP,
        StencilPassOp: D3D10_STENCIL_OP,
        StencilFunc: D3D10_COMPARISON_FUNC,
    }
    struct D3D10_BUFFER_SRV {
        FirstElement: u32, // or ElementOffset
        NumElements: u32, // or ElementWidth
    }
    struct D3D10_TEX1D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D10_TEX1D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D10_TEX2D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2DMS_SRV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D10_TEX2DMS_ARRAY_SRV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX3D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D10_TEXCUBE_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D10_BUFFER_RTV {
        FirstElement: u32, // or ElementOffset
        NumElements: u32, // or ElementWidth
    }
    struct D3D10_TEX1D_RTV {
        MipSlice: u32,
    }
    struct D3D10_TEX1D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2D_RTV {
        MipSlice: u32,
    }
    struct D3D10_TEX2D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2DMS_RTV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D10_TEX2DMS_ARRAY_RTV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX3D_RTV {
        MipSlice: u32,
        FirstWSlice: u32,
        WSize: u32,
    }
    struct D3D10_TEX1D_DSV {
        MipSlice: u32,
    }
    struct D3D10_TEX1D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2D_DSV {
        MipSlice: u32,
    }
    struct D3D10_TEX2D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_TEX2DMS_DSV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D10_TEX2DMS_ARRAY_DSV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D10_RENDER_TARGET_BLEND_DESC1 {
        BlendEnable: BOOL,
        SrcBlend: D3D10_BLEND,
        DestBlend: D3D10_BLEND,
        BlendOp: D3D10_BLEND_OP,
        SrcBlendAlpha: D3D10_BLEND,
        DestBlendAlpha: D3D10_BLEND,
        BlendOpAlpha: D3D10_BLEND_OP,
        RenderTargetWriteMask: u8,
    }
    struct D3D10_TEXCUBE_ARRAY_SRV1 {
        MostDetailedMip: u32,
        MipLevels: u32,
        First2DArrayFace: u32,
        NumCubes: u32,
    }
}
