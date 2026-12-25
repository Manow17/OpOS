//! Direct3D 11 to 11.4: the structures programs pass.

use core::ffi::c_void;
use crate::common::{D3D_CBUFFER_TYPE, D3D_MIN_PRECISION, D3D_NAME, D3D_PRIMITIVE, D3D_PRIMITIVE_TOPOLOGY, D3D_REGISTER_COMPONENT_TYPE, D3D_RESOURCE_RETURN_TYPE, D3D_SHADER_INPUT_TYPE, D3D_SHADER_VARIABLE_CLASS, D3D_SHADER_VARIABLE_TYPE, D3D_SRV_DIMENSION, D3D_TESSELLATOR_DOMAIN, D3D_TESSELLATOR_OUTPUT_PRIMITIVE, D3D_TESSELLATOR_PARTITIONING};
use crate::dxgi::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use crate::windows::BOOL;
use super::numbers::*;

structures! {
    struct D3D11_DEPTH_STENCIL_DESC {
        DepthEnable: BOOL,
        DepthWriteMask: D3D11_DEPTH_WRITE_MASK,
        DepthFunc: D3D11_COMPARISON_FUNC,
        StencilEnable: BOOL,
        StencilReadMask: u8,
        StencilWriteMask: u8,
        FrontFace: D3D11_DEPTH_STENCILOP_DESC,
        BackFace: D3D11_DEPTH_STENCILOP_DESC,
    }
    struct D3D11_BLEND_DESC {
        AlphaToCoverageEnable: BOOL,
        IndependentBlendEnable: BOOL,
        RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC; 8],
    }
    struct D3D11_RASTERIZER_DESC {
        FillMode: D3D11_FILL_MODE,
        CullMode: D3D11_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: i32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        ScissorEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
    }
    struct D3D11_BUFFER_DESC {
        ByteWidth: u32,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
        StructureByteStride: u32,
    }
    struct D3D11_TEXTURE1D_DESC {
        Width: u32,
        MipLevels: u32,
        ArraySize: u32,
        Format: DXGI_FORMAT,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    struct D3D11_TEXTURE2D_DESC {
        Width: u32,
        Height: u32,
        MipLevels: u32,
        ArraySize: u32,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    struct D3D11_TEXTURE3D_DESC {
        Width: u32,
        Height: u32,
        Depth: u32,
        MipLevels: u32,
        Format: DXGI_FORMAT,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
    }
    union D3D11_SHADER_RESOURCE_VIEW_DESC_UNION {
        Buffer: D3D11_BUFFER_SRV,
        Texture1D: D3D11_TEX1D_SRV,
        Texture1DArray: D3D11_TEX1D_ARRAY_SRV,
        Texture2D: D3D11_TEX2D_SRV,
        Texture2DArray: D3D11_TEX2D_ARRAY_SRV,
        Texture2DMS: D3D11_TEX2DMS_SRV,
        Texture2DMSArray: D3D11_TEX2DMS_ARRAY_SRV,
        Texture3D: D3D11_TEX3D_SRV,
        TextureCube: D3D11_TEXCUBE_SRV,
        TextureCubeArray: D3D11_TEXCUBE_ARRAY_SRV,
        BufferEx: D3D11_BUFFEREX_SRV,
    }
    struct D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D_SRV_DIMENSION,
        u: D3D11_SHADER_RESOURCE_VIEW_DESC_UNION,
    }
    union D3D11_RENDER_TARGET_VIEW_DESC_UNION {
        Buffer: D3D11_BUFFER_RTV,
        Texture1D: D3D11_TEX1D_RTV,
        Texture1DArray: D3D11_TEX1D_ARRAY_RTV,
        Texture2D: D3D11_TEX2D_RTV,
        Texture2DArray: D3D11_TEX2D_ARRAY_RTV,
        Texture2DMS: D3D11_TEX2DMS_RTV,
        Texture2DMSArray: D3D11_TEX2DMS_ARRAY_RTV,
        Texture3D: D3D11_TEX3D_RTV,
    }
    struct D3D11_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D11_RTV_DIMENSION,
        u: D3D11_RENDER_TARGET_VIEW_DESC_UNION,
    }
    union D3D11_DEPTH_STENCIL_VIEW_DESC_UNION {
        Texture1D: D3D11_TEX1D_DSV,
        Texture1DArray: D3D11_TEX1D_ARRAY_DSV,
        Texture2D: D3D11_TEX2D_DSV,
        Texture2DArray: D3D11_TEX2D_ARRAY_DSV,
        Texture2DMS: D3D11_TEX2DMS_DSV,
        Texture2DMSArray: D3D11_TEX2DMS_ARRAY_DSV,
    }
    struct D3D11_DEPTH_STENCIL_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D11_DSV_DIMENSION,
        Flags: u32,
        u: D3D11_DEPTH_STENCIL_VIEW_DESC_UNION,
    }
    union D3D11_UNORDERED_ACCESS_VIEW_DESC_UNION {
        Buffer: D3D11_BUFFER_UAV,
        Texture1D: D3D11_TEX1D_UAV,
        Texture1DArray: D3D11_TEX1D_ARRAY_UAV,
        Texture2D: D3D11_TEX2D_UAV,
        Texture2DArray: D3D11_TEX2D_ARRAY_UAV,
        Texture3D: D3D11_TEX3D_UAV,
    }
    struct D3D11_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D11_UAV_DIMENSION,
        u: D3D11_UNORDERED_ACCESS_VIEW_DESC_UNION,
    }
    struct D3D11_SAMPLER_DESC {
        Filter: D3D11_FILTER,
        AddressU: D3D11_TEXTURE_ADDRESS_MODE,
        AddressV: D3D11_TEXTURE_ADDRESS_MODE,
        AddressW: D3D11_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D11_COMPARISON_FUNC,
        BorderColor: [f32; 4],
        MinLOD: f32,
        MaxLOD: f32,
    }
    struct D3D11_QUERY_DESC {
        Query: D3D11_QUERY,
        MiscFlags: u32,
    }
    struct D3D11_COUNTER_DESC {
        Counter: D3D11_COUNTER,
        MiscFlags: u32,
    }
    struct D3D11_CLASS_INSTANCE_DESC {
        InstanceId: u32,
        InstanceIndex: u32,
        TypeId: u32,
        ConstantBuffer: u32,
        BaseConstantBufferOffset: u32,
        BaseTexture: u32,
        BaseSampler: u32,
        Created: BOOL,
    }
    struct D3D11_MAPPED_SUBRESOURCE {
        pData: *mut c_void,
        RowPitch: u32,
        DepthPitch: u32,
    }
    struct D3D11_VIEWPORT {
        TopLeftX: f32,
        TopLeftY: f32,
        Width: f32,
        Height: f32,
        MinDepth: f32,
        MaxDepth: f32,
    }
    struct D3D11_BOX {
        left: u32,
        top: u32,
        front: u32,
        right: u32,
        bottom: u32,
        back: u32,
    }
    struct D3D11_SUBRESOURCE_DATA {
        pSysMem: *const c_void,
        SysMemPitch: u32,
        SysMemSlicePitch: u32,
    }
    struct D3D11_INPUT_ELEMENT_DESC {
        SemanticName: *const u8,
        SemanticIndex: u32,
        Format: DXGI_FORMAT,
        InputSlot: u32,
        AlignedByteOffset: u32,
        InputSlotClass: D3D11_INPUT_CLASSIFICATION,
        InstanceDataStepRate: u32,
    }
    struct D3D11_SO_DECLARATION_ENTRY {
        Stream: u32,
        SemanticName: *const u8,
        SemanticIndex: u32,
        StartComponent: u8,
        ComponentCount: u8,
        OutputSlot: u8,
    }
    struct D3D11_COUNTER_INFO {
        LastDeviceDependentCounter: D3D11_COUNTER,
        NumSimultaneousCounters: u32,
        NumDetectableParallelUnits: u8,
    }
    struct D3D11_BLEND_DESC1 {
        AlphaToCoverageEnable: BOOL,
        IndependentBlendEnable: BOOL,
        RenderTarget: [D3D11_RENDER_TARGET_BLEND_DESC1; 8],
    }
    struct D3D11_RASTERIZER_DESC1 {
        FillMode: D3D11_FILL_MODE,
        CullMode: D3D11_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: i32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        ScissorEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
        ForcedSampleCount: u32,
    }
    struct D3D11_TILED_RESOURCE_COORDINATE {
        X: u32,
        Y: u32,
        Z: u32,
        Subresource: u32,
    }
    struct D3D11_TILE_REGION_SIZE {
        NumTiles: u32,
        bUseBox: BOOL,
        Width: u32,
        Height: u16,
        Depth: u16,
    }
    struct D3D11_PACKED_MIP_DESC {
        NumStandardMips: u8,
        NumPackedMips: u8,
        NumTilesForPackedMips: u32,
        StartTileIndexInOverallResource: u32,
    }
    struct D3D11_TILE_SHAPE {
        WidthInTexels: u32,
        HeightInTexels: u32,
        DepthInTexels: u32,
    }
    struct D3D11_SUBRESOURCE_TILING {
        WidthInTiles: u32,
        HeightInTiles: u16,
        DepthInTiles: u16,
        StartTileIndexInOverallResource: u32,
    }
    struct D3D11_TEXTURE2D_DESC1 {
        Width: u32,
        Height: u32,
        MipLevels: u32,
        ArraySize: u32,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
        TextureLayout: D3D11_TEXTURE_LAYOUT,
    }
    struct D3D11_TEXTURE3D_DESC1 {
        Width: u32,
        Height: u32,
        Depth: u32,
        MipLevels: u32,
        Format: DXGI_FORMAT,
        Usage: D3D11_USAGE,
        BindFlags: u32,
        CPUAccessFlags: u32,
        MiscFlags: u32,
        TextureLayout: D3D11_TEXTURE_LAYOUT,
    }
    struct D3D11_RASTERIZER_DESC2 {
        FillMode: D3D11_FILL_MODE,
        CullMode: D3D11_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: i32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        ScissorEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
        ForcedSampleCount: u32,
        ConservativeRaster: D3D11_CONSERVATIVE_RASTERIZATION_MODE,
    }
    union D3D11_SHADER_RESOURCE_VIEW_DESC1_UNION {
        Buffer: D3D11_BUFFER_SRV,
        Texture1D: D3D11_TEX1D_SRV,
        Texture1DArray: D3D11_TEX1D_ARRAY_SRV,
        Texture2D: D3D11_TEX2D_SRV1,
        Texture2DArray: D3D11_TEX2D_ARRAY_SRV1,
        Texture2DMS: D3D11_TEX2DMS_SRV,
        Texture2DMSArray: D3D11_TEX2DMS_ARRAY_SRV,
        Texture3D: D3D11_TEX3D_SRV,
        TextureCube: D3D11_TEXCUBE_SRV,
        TextureCubeArray: D3D11_TEXCUBE_ARRAY_SRV,
        BufferEx: D3D11_BUFFEREX_SRV,
    }
    struct D3D11_SHADER_RESOURCE_VIEW_DESC1 {
        Format: DXGI_FORMAT,
        ViewDimension: D3D_SRV_DIMENSION,
        u: D3D11_SHADER_RESOURCE_VIEW_DESC1_UNION,
    }
    union D3D11_RENDER_TARGET_VIEW_DESC1_UNION {
        Buffer: D3D11_BUFFER_RTV,
        Texture1D: D3D11_TEX1D_RTV,
        Texture1DArray: D3D11_TEX1D_ARRAY_RTV,
        Texture2D: D3D11_TEX2D_RTV1,
        Texture2DArray: D3D11_TEX2D_ARRAY_RTV1,
        Texture2DMS: D3D11_TEX2DMS_RTV,
        Texture2DMSArray: D3D11_TEX2DMS_ARRAY_RTV,
        Texture3D: D3D11_TEX3D_RTV,
    }
    struct D3D11_RENDER_TARGET_VIEW_DESC1 {
        Format: DXGI_FORMAT,
        ViewDimension: D3D11_RTV_DIMENSION,
        u: D3D11_RENDER_TARGET_VIEW_DESC1_UNION,
    }
    union D3D11_UNORDERED_ACCESS_VIEW_DESC1_UNION {
        Buffer: D3D11_BUFFER_UAV,
        Texture1D: D3D11_TEX1D_UAV,
        Texture1DArray: D3D11_TEX1D_ARRAY_UAV,
        Texture2D: D3D11_TEX2D_UAV1,
        Texture2DArray: D3D11_TEX2D_ARRAY_UAV1,
        Texture3D: D3D11_TEX3D_UAV,
    }
    struct D3D11_UNORDERED_ACCESS_VIEW_DESC1 {
        Format: DXGI_FORMAT,
        ViewDimension: D3D11_UAV_DIMENSION,
        u: D3D11_UNORDERED_ACCESS_VIEW_DESC1_UNION,
    }
    struct D3D11_QUERY_DESC1 {
        Query: D3D11_QUERY,
        MiscFlags: u32,
        ContextType: D3D11_CONTEXT_TYPE,
    }
    struct D3D11_SHADER_TYPE_DESC {
        Class: D3D_SHADER_VARIABLE_CLASS,
        Type: D3D_SHADER_VARIABLE_TYPE,
        Rows: u32,
        Columns: u32,
        Elements: u32,
        Members: u32,
        Offset: u32,
        Name: *const u8,
    }
    struct D3D11_SHADER_VARIABLE_DESC {
        Name: *const u8,
        StartOffset: u32,
        Size: u32,
        uFlags: u32,
        DefaultValue: *mut c_void,
        StartTexture: u32,
        TextureSize: u32,
        StartSampler: u32,
        SamplerSize: u32,
    }
    struct D3D11_SHADER_BUFFER_DESC {
        Name: *const u8,
        Type: D3D_CBUFFER_TYPE,
        Variables: u32,
        Size: u32,
        uFlags: u32,
    }
    struct D3D11_SHADER_DESC {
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
        InputPrimitive: D3D_PRIMITIVE,
        PatchConstantParameters: u32,
        cGSInstanceCount: u32,
        cControlPoints: u32,
        HSOutputPrimitive: D3D_TESSELLATOR_OUTPUT_PRIMITIVE,
        HSPartitioning: D3D_TESSELLATOR_PARTITIONING,
        TessellatorDomain: D3D_TESSELLATOR_DOMAIN,
        cBarrierInstructions: u32,
        cInterlockedInstructions: u32,
        cTextureStoreInstructions: u32,
    }
    struct D3D11_SHADER_INPUT_BIND_DESC {
        Name: *const u8,
        Type: D3D_SHADER_INPUT_TYPE,
        BindPoint: u32,
        BindCount: u32,
        uFlags: u32,
        ReturnType: D3D_RESOURCE_RETURN_TYPE,
        Dimension: D3D_SRV_DIMENSION,
        NumSamples: u32,
    }
    struct D3D11_SIGNATURE_PARAMETER_DESC {
        SemanticName: *const u8,
        SemanticIndex: u32,
        Register: u32,
        SystemValueType: D3D_NAME,
        ComponentType: D3D_REGISTER_COMPONENT_TYPE,
        Mask: u8,
        ReadWriteMask: u8,
        Stream: u32,
        MinPrecision: D3D_MIN_PRECISION,
    }
    struct D3D11_DRAW_INSTANCED_INDIRECT_ARGS {
        VertexCountPerInstance: u32,
        InstanceCount: u32,
        StartVertexLocation: u32,
        StartInstanceLocation: u32,
    }
    struct D3D11_DRAW_INDEXED_INSTANCED_INDIRECT_ARGS {
        IndexCountPerInstance: u32,
        InstanceCount: u32,
        StartIndexLocation: u32,
        BaseVertexLocation: i32,
        StartInstanceLocation: u32,
    }
    struct D3D11_QUERY_DATA_TIMESTAMP_DISJOINT {
        Frequency: u64,
        Disjoint: BOOL,
    }
    struct D3D11_QUERY_DATA_PIPELINE_STATISTICS {
        IAVertices: u64,
        IAPrimitives: u64,
        VSInvocations: u64,
        GSInvocations: u64,
        GSPrimitives: u64,
        CInvocations: u64,
        CPrimitives: u64,
        PSInvocations: u64,
        HSInvocations: u64,
        DSInvocations: u64,
        CSInvocations: u64,
    }
    struct D3D11_QUERY_DATA_SO_STATISTICS {
        NumPrimitivesWritten: u64,
        PrimitivesStorageNeeded: u64,
    }
    struct D3D11_FEATURE_DATA_THREADING {
        DriverConcurrentCreates: BOOL,
        DriverCommandLists: BOOL,
    }
    struct D3D11_FEATURE_DATA_DOUBLES {
        DoublePrecisionFloatShaderOps: BOOL,
    }
    struct D3D11_FEATURE_DATA_FORMAT_SUPPORT {
        InFormat: DXGI_FORMAT,
        OutFormatSupport: u32,
    }
    struct D3D11_FEATURE_DATA_FORMAT_SUPPORT2 {
        InFormat: DXGI_FORMAT,
        OutFormatSupport2: u32,
    }
    struct D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS {
        ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS {
        OutputMergerLogicOp: BOOL,
        UAVOnlyRenderingForcedSampleCount: BOOL,
        DiscardAPIsSeenByDriver: BOOL,
        FlagsForUpdateAndCopySeenByDriver: BOOL,
        ClearView: BOOL,
        CopyWithOverlap: BOOL,
        ConstantBufferPartialUpdate: BOOL,
        ConstantBufferOffsetting: BOOL,
        MapNoOverwriteOnDynamicConstantBuffer: BOOL,
        MapNoOverwriteOnDynamicBufferSRV: BOOL,
        MultisampleRTVWithForcedSampleCountOne: BOOL,
        SAD4ShaderInstructions: BOOL,
        ExtendedDoublesShaderInstructions: BOOL,
        ExtendedResourceSharing: BOOL,
    }
    struct D3D11_FEATURE_DATA_ARCHITECTURE_INFO {
        TileBasedDeferredRenderer: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D9_OPTIONS {
        FullNonPow2TextureSupport: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D9_SHADOW_SUPPORT {
        SupportsDepthAsTextureWithLessEqualComparisonFilter: BOOL,
    }
    struct D3D11_FEATURE_DATA_SHADER_MIN_PRECISION_SUPPORT {
        PixelShaderMinPrecision: u32,
        AllOtherShaderStagesMinPrecision: u32,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS1 {
        TiledResourcesTier: D3D11_TILED_RESOURCES_TIER,
        MinMaxFiltering: BOOL,
        ClearViewAlsoSupportsDepthOnlyFormats: BOOL,
        MapOnDefaultBuffers: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D9_SIMPLE_INSTANCING_SUPPORT {
        SimpleInstancingSupported: BOOL,
    }
    struct D3D11_FEATURE_DATA_MARKER_SUPPORT {
        Profile: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D9_OPTIONS1 {
        FullNonPow2TextureSupported: BOOL,
        DepthAsTextureWithLessEqualComparisonFilterSupported: BOOL,
        SimpleInstancingSupported: BOOL,
        TextureCubeFaceRenderTargetWithNonCubeDepthStencilSupported: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS2 {
        PSSpecifiedStencilRefSupported: BOOL,
        TypedUAVLoadAdditionalFormats: BOOL,
        ROVsSupported: BOOL,
        ConservativeRasterizationTier: D3D11_CONSERVATIVE_RASTERIZATION_TIER,
        TiledResourcesTier: D3D11_TILED_RESOURCES_TIER,
        MapOnDefaultTextures: BOOL,
        StandardSwizzle: BOOL,
        UnifiedMemoryArchitecture: BOOL,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS3 {
        VPAndRTArrayIndexFromAnyShaderFeedingRasterizer: BOOL,
    }
    struct D3D11_FEATURE_DATA_GPU_VIRTUAL_ADDRESS_SUPPORT {
        MaxGPUVirtualAddressBitsPerResource: u32,
        MaxGPUVirtualAddressBitsPerProcess: u32,
    }
    struct D3D11_FEATURE_DATA_SHADER_CACHE {
        SupportFlags: u32,
    }
    struct D3D11_FEATURE_DATA_DISPLAYABLE {
        DisplayableTexture: BOOL,
        SharedResourceTier: D3D11_SHARED_RESOURCE_TIER,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS5 {
        SharedResourceTier: D3D11_SHARED_RESOURCE_TIER,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS6 {
        ShaderAccessRestrictedResourceTier: D3D11_SHADER_ACCESS_RESTRICTED_RESOURCE_TIER,
    }
    struct D3D11_FEATURE_DATA_D3D11_OPTIONS4 {
        ExtendedNV12SharedTextureSupported: BOOL,
    }
    struct D3D11_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D11_STENCIL_OP,
        StencilDepthFailOp: D3D11_STENCIL_OP,
        StencilPassOp: D3D11_STENCIL_OP,
        StencilFunc: D3D11_COMPARISON_FUNC,
    }
    struct D3D11_RENDER_TARGET_BLEND_DESC {
        BlendEnable: BOOL,
        SrcBlend: D3D11_BLEND,
        DestBlend: D3D11_BLEND,
        BlendOp: D3D11_BLEND_OP,
        SrcBlendAlpha: D3D11_BLEND,
        DestBlendAlpha: D3D11_BLEND,
        BlendOpAlpha: D3D11_BLEND_OP,
        RenderTargetWriteMask: u8,
    }
    struct D3D11_BUFFER_SRV {
        FirstElement: u32, // or ElementOffset
        NumElements: u32, // or ElementWidth
    }
    struct D3D11_TEX1D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D11_TEX1D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D11_TEX2D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2DMS_SRV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D11_TEX2DMS_ARRAY_SRV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX3D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D11_TEXCUBE_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
    }
    struct D3D11_TEXCUBE_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        First2DArrayFace: u32,
        NumCubes: u32,
    }
    struct D3D11_BUFFEREX_SRV {
        FirstElement: u32,
        NumElements: u32,
        Flags: u32,
    }
    struct D3D11_BUFFER_RTV {
        FirstElement: u32, // or ElementOffset
        NumElements: u32, // or ElementWidth
    }
    struct D3D11_TEX1D_RTV {
        MipSlice: u32,
    }
    struct D3D11_TEX1D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2D_RTV {
        MipSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2DMS_RTV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D11_TEX2DMS_ARRAY_RTV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX3D_RTV {
        MipSlice: u32,
        FirstWSlice: u32,
        WSize: u32,
    }
    struct D3D11_TEX1D_DSV {
        MipSlice: u32,
    }
    struct D3D11_TEX1D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2D_DSV {
        MipSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2DMS_DSV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D11_TEX2DMS_ARRAY_DSV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_BUFFER_UAV {
        FirstElement: u32,
        NumElements: u32,
        Flags: u32,
    }
    struct D3D11_TEX1D_UAV {
        MipSlice: u32,
    }
    struct D3D11_TEX1D_ARRAY_UAV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX2D_UAV {
        MipSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_UAV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D11_TEX3D_UAV {
        MipSlice: u32,
        FirstWSlice: u32,
        WSize: u32,
    }
    struct D3D11_RENDER_TARGET_BLEND_DESC1 {
        BlendEnable: BOOL,
        LogicOpEnable: BOOL,
        SrcBlend: D3D11_BLEND,
        DestBlend: D3D11_BLEND,
        BlendOp: D3D11_BLEND_OP,
        SrcBlendAlpha: D3D11_BLEND,
        DestBlendAlpha: D3D11_BLEND,
        BlendOpAlpha: D3D11_BLEND_OP,
        LogicOp: D3D11_LOGIC_OP,
        RenderTargetWriteMask: u8,
    }
    struct D3D11_TEX2D_SRV1 {
        MostDetailedMip: u32,
        MipLevels: u32,
        PlaneSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_SRV1 {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
    }
    struct D3D11_TEX2D_RTV1 {
        MipSlice: u32,
        PlaneSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_RTV1 {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
    }
    struct D3D11_TEX2D_UAV1 {
        MipSlice: u32,
        PlaneSlice: u32,
    }
    struct D3D11_TEX2D_ARRAY_UAV1 {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
    }
}
