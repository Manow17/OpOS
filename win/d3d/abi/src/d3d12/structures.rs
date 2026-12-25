//! Direct3D 12: the structures programs pass.

use core::ffi::c_void;
use crate::Guid;
use crate::common::{D3D_CBUFFER_TYPE, D3D_FEATURE_LEVEL, D3D_MIN_PRECISION, D3D_NAME, D3D_PRIMITIVE, D3D_PRIMITIVE_TOPOLOGY, D3D_REGISTER_COMPONENT_TYPE, D3D_RESOURCE_RETURN_TYPE, D3D_ROOT_SIGNATURE_VERSION, D3D_SHADER_INPUT_TYPE, D3D_SHADER_MODEL, D3D_SHADER_VARIABLE_CLASS, D3D_SHADER_VARIABLE_TYPE, D3D_SRV_DIMENSION, D3D_TESSELLATOR_DOMAIN, D3D_TESSELLATOR_OUTPUT_PRIMITIVE, D3D_TESSELLATOR_PARTITIONING};
use crate::dxgi::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use crate::windows::{BOOL, RECT};
use super::numbers::*;

structures! {
    struct D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: u32,
        pParameters: *const D3D12_ROOT_PARAMETER,
        NumStaticSamplers: u32,
        pStaticSamplers: *const D3D12_STATIC_SAMPLER_DESC,
        Flags: D3D12_ROOT_SIGNATURE_FLAGS,
    }
    union D3D12_VERSIONED_ROOT_SIGNATURE_DESC_UNION {
        Desc_1_0: D3D12_ROOT_SIGNATURE_DESC,
        Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1,
        Desc_1_2: D3D12_ROOT_SIGNATURE_DESC2,
    }
    struct D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
        Version: D3D_ROOT_SIGNATURE_VERSION,
        u: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_UNION,
    }
    struct D3D12_HEAP_DESC {
        SizeInBytes: u64,
        Properties: D3D12_HEAP_PROPERTIES,
        Alignment: u64,
        Flags: D3D12_HEAP_FLAGS,
    }
    struct D3D12_RANGE {
        Begin: usize,
        End: usize,
    }
    struct D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION,
        Alignment: u64,
        Width: u64,
        Height: u32,
        DepthOrArraySize: u16,
        MipLevels: u16,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        Layout: D3D12_TEXTURE_LAYOUT,
        Flags: D3D12_RESOURCE_FLAGS,
    }
    struct D3D12_BOX {
        left: u32,
        top: u32,
        front: u32,
        right: u32,
        bottom: u32,
        back: u32,
    }
    struct D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE,
        CPUPageProperty: D3D12_CPU_PAGE_PROPERTY,
        MemoryPoolPreference: D3D12_MEMORY_POOL,
        CreationNodeMask: u32,
        VisibleNodeMask: u32,
    }
    struct D3D12_DESCRIPTOR_HEAP_DESC {
        Type: D3D12_DESCRIPTOR_HEAP_TYPE,
        NumDescriptors: u32,
        Flags: D3D12_DESCRIPTOR_HEAP_FLAGS,
        NodeMask: u32,
    }
    struct D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: usize,
    }
    struct D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: u64,
    }
    union D3D12_TEXTURE_COPY_LOCATION_UNION {
        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT,
        SubresourceIndex: u32,
    }
    struct D3D12_TEXTURE_COPY_LOCATION {
        pResource: *mut c_void,
        Type: D3D12_TEXTURE_COPY_TYPE,
        u: D3D12_TEXTURE_COPY_LOCATION_UNION,
    }
    struct D3D12_TILED_RESOURCE_COORDINATE {
        X: u32,
        Y: u32,
        Z: u32,
        Subresource: u32,
    }
    struct D3D12_TILE_REGION_SIZE {
        NumTiles: u32,
        UseBox: BOOL,
        Width: u32,
        Height: u16,
        Depth: u16,
    }
    struct D3D12_VIEWPORT {
        TopLeftX: f32,
        TopLeftY: f32,
        Width: f32,
        Height: f32,
        MinDepth: f32,
        MaxDepth: f32,
    }
    union D3D12_RESOURCE_BARRIER_UNION {
        Transition: D3D12_RESOURCE_TRANSITION_BARRIER,
        Aliasing: D3D12_RESOURCE_ALIASING_BARRIER,
        UAV: D3D12_RESOURCE_UAV_BARRIER,
    }
    struct D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE,
        Flags: D3D12_RESOURCE_BARRIER_FLAGS,
        u: D3D12_RESOURCE_BARRIER_UNION,
    }
    struct D3D12_INDEX_BUFFER_VIEW {
        BufferLocation: u64,
        SizeInBytes: u32,
        Format: DXGI_FORMAT,
    }
    struct D3D12_VERTEX_BUFFER_VIEW {
        BufferLocation: u64,
        SizeInBytes: u32,
        StrideInBytes: u32,
    }
    struct D3D12_STREAM_OUTPUT_BUFFER_VIEW {
        BufferLocation: u64,
        SizeInBytes: u64,
        BufferFilledSizeLocation: u64,
    }
    struct D3D12_DISCARD_REGION {
        NumRects: u32,
        pRects: *const RECT,
        FirstSubresource: u32,
        NumSubresources: u32,
    }
    struct D3D12_SUBRESOURCE_RANGE_UINT64 {
        Subresource: u32,
        Range: D3D12_RANGE_UINT64,
    }
    struct D3D12_SAMPLE_POSITION {
        X: i8,
        Y: i8,
    }
    struct D3D12_WRITEBUFFERIMMEDIATE_PARAMETER {
        Dest: u64,
        Value: u32,
    }
    struct D3D12_COMMAND_QUEUE_DESC {
        Type: D3D12_COMMAND_LIST_TYPE,
        Priority: i32,
        Flags: D3D12_COMMAND_QUEUE_FLAGS,
        NodeMask: u32,
    }
    struct D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        pRootSignature: *mut c_void,
        VS: D3D12_SHADER_BYTECODE,
        PS: D3D12_SHADER_BYTECODE,
        DS: D3D12_SHADER_BYTECODE,
        HS: D3D12_SHADER_BYTECODE,
        GS: D3D12_SHADER_BYTECODE,
        StreamOutput: D3D12_STREAM_OUTPUT_DESC,
        BlendState: D3D12_BLEND_DESC,
        SampleMask: u32,
        RasterizerState: D3D12_RASTERIZER_DESC,
        DepthStencilState: D3D12_DEPTH_STENCIL_DESC,
        InputLayout: D3D12_INPUT_LAYOUT_DESC,
        IBStripCutValue: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE,
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE,
        NumRenderTargets: u32,
        RTVFormats: [DXGI_FORMAT; 8],
        DSVFormat: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        NodeMask: u32,
        CachedPSO: D3D12_CACHED_PIPELINE_STATE,
        Flags: D3D12_PIPELINE_STATE_FLAGS,
    }
    struct D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: *mut c_void,
        CS: D3D12_SHADER_BYTECODE,
        NodeMask: u32,
        CachedPSO: D3D12_CACHED_PIPELINE_STATE,
        Flags: D3D12_PIPELINE_STATE_FLAGS,
    }
    struct D3D12_CONSTANT_BUFFER_VIEW_DESC {
        BufferLocation: u64,
        SizeInBytes: u32,
    }
    union D3D12_SHADER_RESOURCE_VIEW_DESC_UNION {
        Buffer: D3D12_BUFFER_SRV,
        Texture1D: D3D12_TEX1D_SRV,
        Texture1DArray: D3D12_TEX1D_ARRAY_SRV,
        Texture2D: D3D12_TEX2D_SRV,
        Texture2DArray: D3D12_TEX2D_ARRAY_SRV,
        Texture2DMS: D3D12_TEX2DMS_SRV,
        Texture2DMSArray: D3D12_TEX2DMS_ARRAY_SRV,
        Texture3D: D3D12_TEX3D_SRV,
        TextureCube: D3D12_TEXCUBE_SRV,
        TextureCubeArray: D3D12_TEXCUBE_ARRAY_SRV,
        RaytracingAccelerationStructure: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV,
    }
    struct D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D12_SRV_DIMENSION,
        Shader4ComponentMapping: u32,
        u: D3D12_SHADER_RESOURCE_VIEW_DESC_UNION,
    }
    union D3D12_UNORDERED_ACCESS_VIEW_DESC_UNION {
        Buffer: D3D12_BUFFER_UAV,
        Texture1D: D3D12_TEX1D_UAV,
        Texture1DArray: D3D12_TEX1D_ARRAY_UAV,
        Texture2D: D3D12_TEX2D_UAV,
        Texture2DArray: D3D12_TEX2D_ARRAY_UAV,
        Texture2DMS: D3D12_TEX2DMS_UAV,
        Texture2DMSArray: D3D12_TEX2DMS_ARRAY_UAV,
        Texture3D: D3D12_TEX3D_UAV,
    }
    struct D3D12_UNORDERED_ACCESS_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D12_UAV_DIMENSION,
        u: D3D12_UNORDERED_ACCESS_VIEW_DESC_UNION,
    }
    union D3D12_RENDER_TARGET_VIEW_DESC_UNION {
        Buffer: D3D12_BUFFER_RTV,
        Texture1D: D3D12_TEX1D_RTV,
        Texture1DArray: D3D12_TEX1D_ARRAY_RTV,
        Texture2D: D3D12_TEX2D_RTV,
        Texture2DArray: D3D12_TEX2D_ARRAY_RTV,
        Texture2DMS: D3D12_TEX2DMS_RTV,
        Texture2DMSArray: D3D12_TEX2DMS_ARRAY_RTV,
        Texture3D: D3D12_TEX3D_RTV,
    }
    struct D3D12_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D12_RTV_DIMENSION,
        u: D3D12_RENDER_TARGET_VIEW_DESC_UNION,
    }
    union D3D12_DEPTH_STENCIL_VIEW_DESC_UNION {
        Texture1D: D3D12_TEX1D_DSV,
        Texture1DArray: D3D12_TEX1D_ARRAY_DSV,
        Texture2D: D3D12_TEX2D_DSV,
        Texture2DArray: D3D12_TEX2D_ARRAY_DSV,
        Texture2DMS: D3D12_TEX2DMS_DSV,
        Texture2DMSArray: D3D12_TEX2DMS_ARRAY_DSV,
    }
    struct D3D12_DEPTH_STENCIL_VIEW_DESC {
        Format: DXGI_FORMAT,
        ViewDimension: D3D12_DSV_DIMENSION,
        Flags: D3D12_DSV_FLAGS,
        u: D3D12_DEPTH_STENCIL_VIEW_DESC_UNION,
    }
    struct D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D12_COMPARISON_FUNC,
        BorderColor: [f32; 4],
        MinLOD: f32,
        MaxLOD: f32,
    }
    struct D3D12_RESOURCE_ALLOCATION_INFO {
        SizeInBytes: u64,
        Alignment: u64,
    }
    union D3D12_CLEAR_VALUE_UNION {
        Color: [f32; 4],
        DepthStencil: D3D12_DEPTH_STENCIL_VALUE,
    }
    struct D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT,
        u: D3D12_CLEAR_VALUE_UNION,
    }
    struct D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
        Offset: u64,
        Footprint: D3D12_SUBRESOURCE_FOOTPRINT,
    }
    struct D3D12_QUERY_HEAP_DESC {
        Type: D3D12_QUERY_HEAP_TYPE,
        Count: u32,
        NodeMask: u32,
    }
    struct D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: u32,
        NumArgumentDescs: u32,
        pArgumentDescs: *const D3D12_INDIRECT_ARGUMENT_DESC,
        NodeMask: u32,
    }
    struct D3D12_PACKED_MIP_INFO {
        NumStandardMips: u8,
        NumPackedMips: u8,
        NumTilesForPackedMips: u32,
        StartTileIndexInOverallResource: u32,
    }
    struct D3D12_TILE_SHAPE {
        WidthInTexels: u32,
        HeightInTexels: u32,
        DepthInTexels: u32,
    }
    struct D3D12_SUBRESOURCE_TILING {
        WidthInTiles: u32,
        HeightInTiles: u16,
        DepthInTiles: u16,
        StartTileIndexInOverallResource: u32,
    }
    struct D3D12_PIPELINE_STATE_STREAM_DESC {
        SizeInBytes: usize,
        pPipelineStateSubobjectStream: *mut c_void,
    }
    struct D3D12_PROTECTED_RESOURCE_SESSION_DESC {
        NodeMask: u32,
        Flags: D3D12_PROTECTED_RESOURCE_SESSION_FLAGS,
    }
    struct D3D12_RESOURCE_ALLOCATION_INFO1 {
        Offset: u64,
        Alignment: u64,
        SizeInBytes: u64,
    }
    struct D3D12_PROTECTED_RESOURCE_SESSION_DESC1 {
        NodeMask: u32,
        Flags: D3D12_PROTECTED_RESOURCE_SESSION_FLAGS,
        ProtectionType: Guid,
    }
    struct D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION,
        Alignment: u64,
        Width: u64,
        Height: u32,
        DepthOrArraySize: u16,
        MipLevels: u16,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
        Layout: D3D12_TEXTURE_LAYOUT,
        Flags: D3D12_RESOURCE_FLAGS,
        SamplerFeedbackMipRegion: D3D12_MIP_REGION,
    }
    struct D3D12_RENDER_PASS_RENDER_TARGET_DESC {
        cpuDescriptor: D3D12_CPU_DESCRIPTOR_HANDLE,
        BeginningAccess: D3D12_RENDER_PASS_BEGINNING_ACCESS,
        EndingAccess: D3D12_RENDER_PASS_ENDING_ACCESS,
    }
    struct D3D12_RENDER_PASS_DEPTH_STENCIL_DESC {
        cpuDescriptor: D3D12_CPU_DESCRIPTOR_HANDLE,
        DepthBeginningAccess: D3D12_RENDER_PASS_BEGINNING_ACCESS,
        StencilBeginningAccess: D3D12_RENDER_PASS_BEGINNING_ACCESS,
        DepthEndingAccess: D3D12_RENDER_PASS_ENDING_ACCESS,
        StencilEndingAccess: D3D12_RENDER_PASS_ENDING_ACCESS,
    }
    struct D3D12_SHADER_CACHE_SESSION_DESC {
        Identifier: Guid,
        Mode: D3D12_SHADER_CACHE_MODE,
        Flags: D3D12_SHADER_CACHE_FLAGS,
        MaximumInMemoryCacheSizeBytes: u32,
        MaximumInMemoryCacheEntries: u32,
        MaximumValueFileSizeBytes: u32,
        Version: u64,
    }
    union D3D12_SAMPLER_DESC2_UNION {
        FloatBorderColor: [f32; 4],
        UintBorderColor: [u32; 4],
    }
    struct D3D12_SAMPLER_DESC2 {
        Filter: D3D12_FILTER,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D12_COMPARISON_FUNC,
        u: D3D12_SAMPLER_DESC2_UNION,
        MinLOD: f32,
        MaxLOD: f32,
        Flags: D3D12_SAMPLER_FLAGS,
    }
    union D3D12_BARRIER_GROUP_UNION {
        pGlobalBarriers: *const D3D12_GLOBAL_BARRIER,
        pTextureBarriers: *const D3D12_TEXTURE_BARRIER,
        pBufferBarriers: *const D3D12_BUFFER_BARRIER,
    }
    struct D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE,
        NumBarriers: u32,
        u: D3D12_BARRIER_GROUP_UNION,
    }
    struct D3D12_SHADER_TYPE_DESC {
        Class: D3D_SHADER_VARIABLE_CLASS,
        Type: D3D_SHADER_VARIABLE_TYPE,
        Rows: u32,
        Columns: u32,
        Elements: u32,
        Members: u32,
        Offset: u32,
        Name: *const u8,
    }
    struct D3D12_SHADER_VARIABLE_DESC {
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
    struct D3D12_SHADER_BUFFER_DESC {
        Name: *const u8,
        Type: D3D_CBUFFER_TYPE,
        Variables: u32,
        Size: u32,
        uFlags: u32,
    }
    struct D3D12_SHADER_DESC {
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
    struct D3D12_SHADER_INPUT_BIND_DESC {
        Name: *const u8,
        Type: D3D_SHADER_INPUT_TYPE,
        BindPoint: u32,
        BindCount: u32,
        uFlags: u32,
        ReturnType: D3D_RESOURCE_RETURN_TYPE,
        Dimension: D3D_SRV_DIMENSION,
        NumSamples: u32,
        Space: u32,
        uID: u32,
    }
    struct D3D12_SIGNATURE_PARAMETER_DESC {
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
    struct D3D12_DEPTH_STENCIL_DESC {
        DepthEnable: BOOL,
        DepthWriteMask: D3D12_DEPTH_WRITE_MASK,
        DepthFunc: D3D12_COMPARISON_FUNC,
        StencilEnable: BOOL,
        StencilReadMask: u8,
        StencilWriteMask: u8,
        FrontFace: D3D12_DEPTH_STENCILOP_DESC,
        BackFace: D3D12_DEPTH_STENCILOP_DESC,
    }
    struct D3D12_DEPTH_STENCIL_DESC1 {
        DepthEnable: BOOL,
        DepthWriteMask: D3D12_DEPTH_WRITE_MASK,
        DepthFunc: D3D12_COMPARISON_FUNC,
        StencilEnable: BOOL,
        StencilReadMask: u8,
        StencilWriteMask: u8,
        FrontFace: D3D12_DEPTH_STENCILOP_DESC,
        BackFace: D3D12_DEPTH_STENCILOP_DESC,
        DepthBoundsTestEnable: BOOL,
    }
    struct D3D12_DEPTH_STENCIL_DESC2 {
        DepthEnable: BOOL,
        DepthWriteMask: D3D12_DEPTH_WRITE_MASK,
        DepthFunc: D3D12_COMPARISON_FUNC,
        StencilEnable: BOOL,
        FrontFace: D3D12_DEPTH_STENCILOP_DESC1,
        BackFace: D3D12_DEPTH_STENCILOP_DESC1,
        DepthBoundsTestEnable: BOOL,
    }
    struct D3D12_RASTERIZER_DESC {
        FillMode: D3D12_FILL_MODE,
        CullMode: D3D12_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: i32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
        ForcedSampleCount: u32,
        ConservativeRaster: D3D12_CONSERVATIVE_RASTERIZATION_MODE,
    }
    struct D3D12_RASTERIZER_DESC1 {
        FillMode: D3D12_FILL_MODE,
        CullMode: D3D12_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: f32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        MultisampleEnable: BOOL,
        AntialiasedLineEnable: BOOL,
        ForcedSampleCount: u32,
        ConservativeRaster: D3D12_CONSERVATIVE_RASTERIZATION_MODE,
    }
    struct D3D12_RASTERIZER_DESC2 {
        FillMode: D3D12_FILL_MODE,
        CullMode: D3D12_CULL_MODE,
        FrontCounterClockwise: BOOL,
        DepthBias: f32,
        DepthBiasClamp: f32,
        SlopeScaledDepthBias: f32,
        DepthClipEnable: BOOL,
        LineRasterizationMode: D3D12_LINE_RASTERIZATION_MODE,
        ForcedSampleCount: u32,
        ConservativeRaster: D3D12_CONSERVATIVE_RASTERIZATION_MODE,
    }
    struct D3D12_RT_FORMAT_ARRAY {
        RTFormats: [DXGI_FORMAT; 8],
        NumRenderTargets: u32,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS {
        DoublePrecisionFloatShaderOps: BOOL,
        OutputMergerLogicOp: BOOL,
        MinPrecisionSupport: D3D12_SHADER_MIN_PRECISION_SUPPORT,
        TiledResourcesTier: D3D12_TILED_RESOURCES_TIER,
        ResourceBindingTier: D3D12_RESOURCE_BINDING_TIER,
        PSSpecifiedStencilRefSupported: BOOL,
        TypedUAVLoadAdditionalFormats: BOOL,
        ROVsSupported: BOOL,
        ConservativeRasterizationTier: D3D12_CONSERVATIVE_RASTERIZATION_TIER,
        MaxGPUVirtualAddressBitsPerResource: u32,
        StandardSwizzle64KBSupported: BOOL,
        CrossNodeSharingTier: u32,
        CrossAdapterRowMajorTextureSupported: BOOL,
        VPAndRTArrayIndexFromAnyShaderFeedingRasterizerSupportedWithoutGSEmulation: BOOL,
        ResourceHeapTier: D3D12_RESOURCE_HEAP_TIER,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS1 {
        WaveOps: BOOL,
        WaveLaneCountMin: u32,
        WaveLaneCountMax: u32,
        TotalLaneCount: u32,
        ExpandedComputeResourceStates: BOOL,
        Int64ShaderOps: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS2 {
        DepthBoundsTestSupported: BOOL,
        ProgrammableSamplePositionsTier: D3D12_PROGRAMMABLE_SAMPLE_POSITIONS_TIER,
    }
    struct D3D12_FEATURE_DATA_ROOT_SIGNATURE {
        HighestVersion: D3D_ROOT_SIGNATURE_VERSION,
    }
    struct D3D12_FEATURE_DATA_ARCHITECTURE {
        NodeIndex: u32,
        TileBasedRenderer: BOOL,
        UMA: BOOL,
        CacheCoherentUMA: BOOL,
    }
    struct D3D12_FEATURE_DATA_ARCHITECTURE1 {
        NodeIndex: u32,
        TileBasedRenderer: BOOL,
        UMA: BOOL,
        CacheCoherentUMA: BOOL,
        IsolatedMMU: BOOL,
    }
    struct D3D12_FEATURE_DATA_FEATURE_LEVELS {
        NumFeatureLevels: u32,
        pFeatureLevelsRequested: *const D3D_FEATURE_LEVEL,
        MaxSupportedFeatureLevel: D3D_FEATURE_LEVEL,
    }
    struct D3D12_FEATURE_DATA_SHADER_MODEL {
        HighestShaderModel: D3D_SHADER_MODEL,
    }
    struct D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: DXGI_FORMAT,
        Support1: D3D12_FORMAT_SUPPORT1,
        Support2: D3D12_FORMAT_SUPPORT2,
    }
    struct D3D12_FEATURE_DATA_MULTISAMPLE_QUALITY_LEVELS {
        Format: DXGI_FORMAT,
        SampleCount: u32,
        Flags: D3D12_MULTISAMPLE_QUALITY_LEVEL_FLAGS,
        NumQualityLevels: u32,
    }
    struct D3D12_FEATURE_DATA_FORMAT_INFO {
        Format: DXGI_FORMAT,
        PlaneCount: u8,
    }
    struct D3D12_FEATURE_DATA_GPU_VIRTUAL_ADDRESS_SUPPORT {
        MaxGPUVirtualAddressBitsPerResource: u32,
        MaxGPUVirtualAddressBitsPerProcess: u32,
    }
    struct D3D12_FEATURE_DATA_SHADER_CACHE {
        SupportFlags: D3D12_SHADER_CACHE_SUPPORT_FLAGS,
    }
    struct D3D12_FEATURE_DATA_COMMAND_QUEUE_PRIORITY {
        CommandListType: D3D12_COMMAND_LIST_TYPE,
        Priority: u32,
        PriorityForTypeIsSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS3 {
        CopyQueueTimestampQueriesSupported: BOOL,
        CastingFullyTypedFormatSupported: BOOL,
        WriteBufferImmediateSupportFlags: D3D12_COMMAND_LIST_SUPPORT_FLAGS,
        ViewInstancingTier: D3D12_VIEW_INSTANCING_TIER,
        BarycentricsSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_EXISTING_HEAPS {
        Supported: BOOL,
    }
    struct D3D12_FEATURE_DATA_DISPLAYABLE {
        DisplayableTexture: BOOL,
        SharedResourceCompatibilityTier: D3D12_SHARED_RESOURCE_COMPATIBILITY_TIER,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS4 {
        MSAA64KBAlignedTextureSupported: BOOL,
        SharedResourceCompatibilityTier: D3D12_SHARED_RESOURCE_COMPATIBILITY_TIER,
        Native16BitShaderOpsSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_SERIALIZATION {
        NodeIndex: u32,
        HeapSerializationTier: D3D12_HEAP_SERIALIZATION_TIER,
    }
    struct D3D12_FEATURE_DATA_CROSS_NODE {
        SharingTier: u32,
        AtomicShaderInstructions: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS5 {
        SRVOnlyTiledResourceTier3: BOOL,
        RenderPassesTier: D3D12_RENDER_PASS_TIER,
        RaytracingTier: u32,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS6 {
        AdditionalShadingRatesSupported: BOOL,
        PerPrimitiveShadingRateSupportedWithViewportIndexing: BOOL,
        VariableShadingRateTier: D3D12_VARIABLE_SHADING_RATE_TIER,
        ShadingRateImageTileSize: u32,
        BackgroundProcessingSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS7 {
        MeshShaderTier: D3D12_MESH_SHADER_TIER,
        SamplerFeedbackTier: u32,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS8 {
        UnalignedBlockTexturesSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS9 {
        MeshShaderPipelineStatsSupported: BOOL,
        MeshShaderSupportsFullRangeRenderTargetArrayIndex: BOOL,
        AtomicInt64OnTypedResourceSupported: BOOL,
        AtomicInt64OnGroupSharedSupported: BOOL,
        DerivativesInMeshAndAmplificationShadersSupported: BOOL,
        WaveMMATier: u32,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS10 {
        VariableRateShadingSumCombinerSupported: BOOL,
        MeshShaderPerPrimitiveShadingRateSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS11 {
        AtomicInt64OnDescriptorHeapResourceSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS12 {
        MSPrimitivesPipelineStatisticIncludesCulledPrimitives: u32,
        EnhancedBarriersSupported: BOOL,
        RelaxedFormatCastingSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS13 {
        UnrestrictedBufferTextureCopyPitchSupported: BOOL,
        UnrestrictedVertexElementAlignmentSupported: BOOL,
        InvertedViewportHeightFlipsYSupported: BOOL,
        InvertedViewportDepthFlipsZSupported: BOOL,
        TextureCopyBetweenDimensionsSupported: BOOL,
        AlphaBlendFactorSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS14 {
        AdvancedTextureOpsSupported: BOOL,
        WriteableMSAATexturesSupported: BOOL,
        IndependentFrontAndBackStencilRefMaskSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS15 {
        TriangleFanSupported: BOOL,
        DynamicIndexBufferStripCutSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS16 {
        DynamicDepthBiasSupported: BOOL,
        GPUUploadHeapSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS17 {
        NonNormalizedCoordinateSamplersSupported: BOOL,
        ManualWriteTrackingResourceSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS18 {
        RenderPassesValid: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS19 {
        MismatchingOutputDimensionsSupported: BOOL,
        SupportedSampleCountsWithNoOutputs: u32,
        PointSamplingAddressesNeverRoundUp: BOOL,
        RasterizerDesc2Supported: BOOL,
        NarrowQuadrilateralLinesSupported: BOOL,
        AnisoFilterWithPointMipSupported: BOOL,
        MaxSamplerDescriptorHeapSize: u32,
        MaxSamplerDescriptorHeapSizeWithStaticSamplers: u32,
        MaxViewDescriptorHeapSize: u32,
        ComputeOnlyCustomHeapSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS20 {
        ComputeOnlyWriteWatchSupported: BOOL,
        RecreateAtTier: D3D12_RECREATE_AT_TIER,
    }
    struct D3D12_FEATURE_DATA_D3D12_OPTIONS21 {
        WorkGraphsTier: u32,
        ExecuteIndirectTier: D3D12_EXECUTE_INDIRECT_TIER,
        SampleCmpGradientAndBiasSupported: BOOL,
        ExtendedCommandInfoSupported: BOOL,
    }
    struct D3D12_FEATURE_DATA_PREDICATION {
        Supported: BOOL,
    }
    struct D3D12_FEATURE_DATA_HARDWARE_COPY {
        Supported: BOOL,
    }
    struct D3D12_FEATURE_DATA_APPLICATION_SPECIFIC_DRIVER_STATE {
        Supported: BOOL,
    }
    struct D3D12_FEATURE_DATA_BYTECODE_BYPASS_HASH_SUPPORTED {
        Supported: BOOL,
    }
    struct D3D12_FEATURE_DATA_PLACED_RESOURCE_SUPPORT_INFO {
        Format: DXGI_FORMAT,
        Dimension: D3D12_RESOURCE_DIMENSION,
        DestHeapProperties: D3D12_HEAP_PROPERTIES,
        Supported: BOOL,
    }
    struct D3D12_SUBRESOURCE_INFO {
        Offset: u64,
        RowPitch: u32,
        DepthPitch: u32,
    }
    struct D3D12_SUBRESOURCE_FOOTPRINT {
        Format: DXGI_FORMAT,
        Width: u32,
        Height: u32,
        Depth: u32,
        RowPitch: u32,
    }
    struct D3D12_VIEW_INSTANCING_DESC {
        ViewInstanceCount: u32,
        pViewInstanceLocations: *const D3D12_VIEW_INSTANCE_LOCATION,
        Flags: D3D12_VIEW_INSTANCING_FLAGS,
    }
    struct D3D12_ROOT_DESCRIPTOR_TABLE {
        NumDescriptorRanges: u32,
        pDescriptorRanges: *const D3D12_DESCRIPTOR_RANGE,
    }
    struct D3D12_ROOT_DESCRIPTOR {
        ShaderRegister: u32,
        RegisterSpace: u32,
    }
    struct D3D12_ROOT_DESCRIPTOR_TABLE1 {
        NumDescriptorRanges: u32,
        pDescriptorRanges: *const D3D12_DESCRIPTOR_RANGE1,
    }
    struct D3D12_ROOT_DESCRIPTOR1 {
        ShaderRegister: u32,
        RegisterSpace: u32,
        Flags: D3D12_ROOT_DESCRIPTOR_FLAGS,
    }
    struct D3D12_QUERY_DATA_PIPELINE_STATISTICS {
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
    struct D3D12_QUERY_DATA_PIPELINE_STATISTICS1 {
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
        ASInvocations: u64,
        MSInvocations: u64,
        MSPrimitives: u64,
    }
    struct D3D12_QUERY_DATA_SO_STATISTICS {
        NumPrimitivesWritten: u64,
        PrimitivesStorageNeeded: u64,
    }
    struct D3D12_DRAW_ARGUMENTS {
        VertexCountPerInstance: u32,
        InstanceCount: u32,
        StartVertexLocation: u32,
        StartInstanceLocation: u32,
    }
    struct D3D12_DRAW_INDEXED_ARGUMENTS {
        IndexCountPerInstance: u32,
        InstanceCount: u32,
        StartIndexLocation: u32,
        BaseVertexLocation: i32,
        StartInstanceLocation: u32,
    }
    struct D3D12_DISPATCH_ARGUMENTS {
        ThreadGroupCountX: u32,
        ThreadGroupCountY: u32,
        ThreadGroupCountZ: u32,
    }
    struct D3D12_FEATURE_DATA_PROTECTED_RESOURCE_SESSION_SUPPORT {
        NodeIndex: u32,
        Support: D3D12_PROTECTED_RESOURCE_SESSION_SUPPORT_FLAGS,
    }
    struct D3D12_FEATURE_DATA_PROTECTED_RESOURCE_SESSION_TYPE_COUNT {
        NodeIndex: u32,
        Count: u32,
    }
    struct D3D12_FEATURE_DATA_PROTECTED_RESOURCE_SESSION_TYPES {
        NodeIndex: u32,
        Count: u32,
        pTypes: *mut Guid,
    }
    struct D3D12_FEATURE_DATA_SHADERCACHE_ABI_SUPPORT {
        szAdapterFamily: [u16; 128],
        MinimumABISupportVersion: u64,
        MaximumABISupportVersion: u64,
        CompilerVersion: D3D12_VERSION_NUMBER,
        ApplicationProfileVersion: D3D12_VERSION_NUMBER,
    }
    struct D3D12_SUBRESOURCE_DATA {
        pData: *const c_void,
        RowPitch: isize,
        SlicePitch: isize,
    }
    struct D3D12_MEMCPY_DEST {
        pData: *mut c_void,
        RowPitch: usize,
        SlicePitch: usize,
    }
    struct D3D12_DISPATCH_MESH_ARGUMENTS {
        ThreadGroupCountX: u32,
        ThreadGroupCountY: u32,
        ThreadGroupCountZ: u32,
    }
    union D3D12_ROOT_PARAMETER_UNION {
        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE,
        Constants: D3D12_ROOT_CONSTANTS,
        Descriptor: D3D12_ROOT_DESCRIPTOR,
    }
    struct D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE,
        u: D3D12_ROOT_PARAMETER_UNION,
        ShaderVisibility: D3D12_SHADER_VISIBILITY,
    }
    struct D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D12_COMPARISON_FUNC,
        BorderColor: D3D12_STATIC_BORDER_COLOR,
        MinLOD: f32,
        MaxLOD: f32,
        ShaderRegister: u32,
        RegisterSpace: u32,
        ShaderVisibility: D3D12_SHADER_VISIBILITY,
    }
    struct D3D12_ROOT_SIGNATURE_DESC1 {
        NumParameters: u32,
        pParameters: *const D3D12_ROOT_PARAMETER1,
        NumStaticSamplers: u32,
        pStaticSamplers: *const D3D12_STATIC_SAMPLER_DESC,
        Flags: D3D12_ROOT_SIGNATURE_FLAGS,
    }
    struct D3D12_ROOT_SIGNATURE_DESC2 {
        NumParameters: u32,
        pParameters: *const D3D12_ROOT_PARAMETER1,
        NumStaticSamplers: u32,
        pStaticSamplers: *const D3D12_STATIC_SAMPLER_DESC1,
        Flags: D3D12_ROOT_SIGNATURE_FLAGS,
    }
    struct D3D12_RESOURCE_TRANSITION_BARRIER {
        pResource: *mut c_void,
        Subresource: u32,
        StateBefore: D3D12_RESOURCE_STATES,
        StateAfter: D3D12_RESOURCE_STATES,
    }
    struct D3D12_RESOURCE_ALIASING_BARRIER {
        pResourceBefore: *mut c_void,
        pResourceAfter: *mut c_void,
    }
    struct D3D12_RESOURCE_UAV_BARRIER {
        pResource: *mut c_void,
    }
    struct D3D12_RANGE_UINT64 {
        Begin: u64,
        End: u64,
    }
    struct D3D12_SHADER_BYTECODE {
        pShaderBytecode: *const c_void,
        BytecodeLength: usize,
    }
    struct D3D12_STREAM_OUTPUT_DESC {
        pSODeclaration: *const D3D12_SO_DECLARATION_ENTRY,
        NumEntries: u32,
        pBufferStrides: *const u32,
        NumStrides: u32,
        RasterizedStream: u32,
    }
    struct D3D12_BLEND_DESC {
        AlphaToCoverageEnable: BOOL,
        IndependentBlendEnable: BOOL,
        RenderTarget: [D3D12_RENDER_TARGET_BLEND_DESC; 8],
    }
    struct D3D12_INPUT_LAYOUT_DESC {
        pInputElementDescs: *const D3D12_INPUT_ELEMENT_DESC,
        NumElements: u32,
    }
    struct D3D12_CACHED_PIPELINE_STATE {
        pCachedBlob: *const c_void,
        CachedBlobSizeInBytes: usize,
    }
    struct D3D12_BUFFER_SRV {
        FirstElement: u64,
        NumElements: u32,
        StructureByteStride: u32,
        Flags: D3D12_BUFFER_SRV_FLAGS,
    }
    struct D3D12_TEX1D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEX1D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEX2D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        PlaneSlice: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEX2D_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEX2DMS_SRV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D12_TEX2DMS_ARRAY_SRV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX3D_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEXCUBE_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_TEXCUBE_ARRAY_SRV {
        MostDetailedMip: u32,
        MipLevels: u32,
        First2DArrayFace: u32,
        NumCubes: u32,
        ResourceMinLODClamp: f32,
    }
    struct D3D12_RAYTRACING_ACCELERATION_STRUCTURE_SRV {
        Location: u64,
    }
    struct D3D12_BUFFER_UAV {
        FirstElement: u64,
        NumElements: u32,
        StructureByteStride: u32,
        CounterOffsetInBytes: u64,
        Flags: D3D12_BUFFER_UAV_FLAGS,
    }
    struct D3D12_TEX1D_UAV {
        MipSlice: u32,
    }
    struct D3D12_TEX1D_ARRAY_UAV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX2D_UAV {
        MipSlice: u32,
        PlaneSlice: u32,
    }
    struct D3D12_TEX2D_ARRAY_UAV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
    }
    struct D3D12_TEX2DMS_UAV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D12_TEX2DMS_ARRAY_UAV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX3D_UAV {
        MipSlice: u32,
        FirstWSlice: u32,
        WSize: u32,
    }
    struct D3D12_BUFFER_RTV {
        FirstElement: u64,
        NumElements: u32,
    }
    struct D3D12_TEX1D_RTV {
        MipSlice: u32,
    }
    struct D3D12_TEX1D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX2D_RTV {
        MipSlice: u32,
        PlaneSlice: u32,
    }
    struct D3D12_TEX2D_ARRAY_RTV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
        PlaneSlice: u32,
    }
    struct D3D12_TEX2DMS_RTV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D12_TEX2DMS_ARRAY_RTV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX3D_RTV {
        MipSlice: u32,
        FirstWSlice: u32,
        WSize: u32,
    }
    struct D3D12_TEX1D_DSV {
        MipSlice: u32,
    }
    struct D3D12_TEX1D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX2D_DSV {
        MipSlice: u32,
    }
    struct D3D12_TEX2D_ARRAY_DSV {
        MipSlice: u32,
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_TEX2DMS_DSV {
        UnusedField_NothingToDefine: u32,
    }
    struct D3D12_TEX2DMS_ARRAY_DSV {
        FirstArraySlice: u32,
        ArraySize: u32,
    }
    struct D3D12_DEPTH_STENCIL_VALUE {
        Depth: f32,
        Stencil: u8,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_VertexBuffer {
        Slot: u32,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_Constant {
        RootParameterIndex: u32,
        DestOffsetIn32BitValues: u32,
        Num32BitValuesToSet: u32,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_ConstantBufferView {
        RootParameterIndex: u32,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_ShaderResourceView {
        RootParameterIndex: u32,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_UnorderedAccessView {
        RootParameterIndex: u32,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC_UNION_IncrementingConstant {
        RootParameterIndex: u32,
        DestOffsetIn32BitValues: u32,
    }
    union D3D12_INDIRECT_ARGUMENT_DESC_UNION {
        VertexBuffer: D3D12_INDIRECT_ARGUMENT_DESC_UNION_VertexBuffer,
        Constant: D3D12_INDIRECT_ARGUMENT_DESC_UNION_Constant,
        ConstantBufferView: D3D12_INDIRECT_ARGUMENT_DESC_UNION_ConstantBufferView,
        ShaderResourceView: D3D12_INDIRECT_ARGUMENT_DESC_UNION_ShaderResourceView,
        UnorderedAccessView: D3D12_INDIRECT_ARGUMENT_DESC_UNION_UnorderedAccessView,
        IncrementingConstant: D3D12_INDIRECT_ARGUMENT_DESC_UNION_IncrementingConstant,
    }
    struct D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE,
        u: D3D12_INDIRECT_ARGUMENT_DESC_UNION,
    }
    struct D3D12_MIP_REGION {
        Width: u32,
        Height: u32,
        Depth: u32,
    }
    union D3D12_RENDER_PASS_BEGINNING_ACCESS_UNION {
        Clear: D3D12_RENDER_PASS_BEGINNING_ACCESS_CLEAR_PARAMETERS,
        PreserveLocal: D3D12_RENDER_PASS_BEGINNING_ACCESS_PRESERVE_LOCAL_PARAMETERS,
    }
    struct D3D12_RENDER_PASS_BEGINNING_ACCESS {
        Type: D3D12_RENDER_PASS_BEGINNING_ACCESS_TYPE,
        u: D3D12_RENDER_PASS_BEGINNING_ACCESS_UNION,
    }
    union D3D12_RENDER_PASS_ENDING_ACCESS_UNION {
        Resolve: D3D12_RENDER_PASS_ENDING_ACCESS_RESOLVE_PARAMETERS,
        PreserveLocal: D3D12_RENDER_PASS_ENDING_ACCESS_PRESERVE_LOCAL_PARAMETERS,
    }
    struct D3D12_RENDER_PASS_ENDING_ACCESS {
        Type: D3D12_RENDER_PASS_ENDING_ACCESS_TYPE,
        u: D3D12_RENDER_PASS_ENDING_ACCESS_UNION,
    }
    struct D3D12_GLOBAL_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC,
        SyncAfter: D3D12_BARRIER_SYNC,
        AccessBefore: D3D12_BARRIER_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS,
    }
    struct D3D12_TEXTURE_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC,
        SyncAfter: D3D12_BARRIER_SYNC,
        AccessBefore: D3D12_BARRIER_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS,
        LayoutBefore: D3D12_BARRIER_LAYOUT,
        LayoutAfter: D3D12_BARRIER_LAYOUT,
        pResource: *mut c_void,
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE,
        Flags: D3D12_TEXTURE_BARRIER_FLAGS,
    }
    struct D3D12_BUFFER_BARRIER {
        SyncBefore: D3D12_BARRIER_SYNC,
        SyncAfter: D3D12_BARRIER_SYNC,
        AccessBefore: D3D12_BARRIER_ACCESS,
        AccessAfter: D3D12_BARRIER_ACCESS,
        pResource: *mut c_void,
        Offset: u64,
        Size: u64,
    }
    struct D3D12_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D12_STENCIL_OP,
        StencilDepthFailOp: D3D12_STENCIL_OP,
        StencilPassOp: D3D12_STENCIL_OP,
        StencilFunc: D3D12_COMPARISON_FUNC,
    }
    struct D3D12_DEPTH_STENCILOP_DESC1 {
        StencilFailOp: D3D12_STENCIL_OP,
        StencilDepthFailOp: D3D12_STENCIL_OP,
        StencilPassOp: D3D12_STENCIL_OP,
        StencilFunc: D3D12_COMPARISON_FUNC,
        StencilReadMask: u8,
        StencilWriteMask: u8,
    }
    struct D3D12_VIEW_INSTANCE_LOCATION {
        ViewportArrayIndex: u32,
        RenderTargetArrayIndex: u32,
    }
    struct D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE,
        NumDescriptors: u32,
        BaseShaderRegister: u32,
        RegisterSpace: u32,
        OffsetInDescriptorsFromTableStart: u32,
    }
    struct D3D12_DESCRIPTOR_RANGE1 {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE,
        NumDescriptors: u32,
        BaseShaderRegister: u32,
        RegisterSpace: u32,
        Flags: D3D12_DESCRIPTOR_RANGE_FLAGS,
        OffsetInDescriptorsFromTableStart: u32,
    }
    union D3D12_VERSION_NUMBER {
        Version: u64,
        VersionParts: [u16; 4],
    }
    struct D3D12_ROOT_CONSTANTS {
        ShaderRegister: u32,
        RegisterSpace: u32,
        Num32BitValues: u32,
    }
    union D3D12_ROOT_PARAMETER1_UNION {
        DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1,
        Constants: D3D12_ROOT_CONSTANTS,
        Descriptor: D3D12_ROOT_DESCRIPTOR1,
    }
    struct D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE,
        u: D3D12_ROOT_PARAMETER1_UNION,
        ShaderVisibility: D3D12_SHADER_VISIBILITY,
    }
    struct D3D12_STATIC_SAMPLER_DESC1 {
        Filter: D3D12_FILTER,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE,
        MipLODBias: f32,
        MaxAnisotropy: u32,
        ComparisonFunc: D3D12_COMPARISON_FUNC,
        BorderColor: D3D12_STATIC_BORDER_COLOR,
        MinLOD: f32,
        MaxLOD: f32,
        ShaderRegister: u32,
        RegisterSpace: u32,
        ShaderVisibility: D3D12_SHADER_VISIBILITY,
        Flags: D3D12_SAMPLER_FLAGS,
    }
    struct D3D12_SO_DECLARATION_ENTRY {
        Stream: u32,
        SemanticName: *const u8,
        SemanticIndex: u32,
        StartComponent: u8,
        ComponentCount: u8,
        OutputSlot: u8,
    }
    struct D3D12_RENDER_TARGET_BLEND_DESC {
        BlendEnable: BOOL,
        LogicOpEnable: BOOL,
        SrcBlend: D3D12_BLEND,
        DestBlend: D3D12_BLEND,
        BlendOp: D3D12_BLEND_OP,
        SrcBlendAlpha: D3D12_BLEND,
        DestBlendAlpha: D3D12_BLEND,
        BlendOpAlpha: D3D12_BLEND_OP,
        LogicOp: D3D12_LOGIC_OP,
        RenderTargetWriteMask: u8,
    }
    struct D3D12_INPUT_ELEMENT_DESC {
        SemanticName: *const u8,
        SemanticIndex: u32,
        Format: DXGI_FORMAT,
        InputSlot: u32,
        AlignedByteOffset: u32,
        InputSlotClass: D3D12_INPUT_CLASSIFICATION,
        InstanceDataStepRate: u32,
    }
    struct D3D12_RENDER_PASS_BEGINNING_ACCESS_CLEAR_PARAMETERS {
        ClearValue: D3D12_CLEAR_VALUE,
    }
    struct D3D12_RENDER_PASS_BEGINNING_ACCESS_PRESERVE_LOCAL_PARAMETERS {
        AdditionalWidth: u32,
        AdditionalHeight: u32,
    }
    struct D3D12_RENDER_PASS_ENDING_ACCESS_RESOLVE_PARAMETERS {
        pSrcResource: *mut c_void,
        pDstResource: *mut c_void,
        SubresourceCount: u32,
        pSubresourceParameters: *const D3D12_RENDER_PASS_ENDING_ACCESS_RESOLVE_SUBRESOURCE_PARAMETERS,
        Format: DXGI_FORMAT,
        ResolveMode: D3D12_RESOLVE_MODE,
        PreserveResolveSource: BOOL,
    }
    struct D3D12_RENDER_PASS_ENDING_ACCESS_PRESERVE_LOCAL_PARAMETERS {
        AdditionalWidth: u32,
        AdditionalHeight: u32,
    }
    struct D3D12_BARRIER_SUBRESOURCE_RANGE {
        IndexOrFirstMipLevel: u32,
        NumMipLevels: u32,
        FirstArraySlice: u32,
        NumArraySlices: u32,
        FirstPlane: u32,
        NumPlanes: u32,
    }
    struct D3D12_RENDER_PASS_ENDING_ACCESS_RESOLVE_SUBRESOURCE_PARAMETERS {
        SrcSubresource: u32,
        DstSubresource: u32,
        DstX: u32,
        DstY: u32,
        SrcRect: RECT,
    }
}
