//! Direct3D 9: the structures programs pass.

use core::ffi::c_void;
use crate::Guid;
use crate::windows::BOOL;
use super::numbers::*;

structures! {
    struct D3DADAPTER_IDENTIFIER9 {
        Driver: [u8; 512],
        Description: [u8; 512],
        DeviceName: [u8; 32],
        DriverVersion: i64,
        VendorId: u32,
        DeviceId: u32,
        SubSysId: u32,
        Revision: u32,
        DeviceIdentifier: Guid,
        WHQLLevel: u32,
    }
    struct D3DDISPLAYMODE {
        Width: u32,
        Height: u32,
        RefreshRate: u32,
        Format: D3DFORMAT,
    }
    struct D3DCAPS9 {
        DeviceType: D3DDEVTYPE,
        AdapterOrdinal: u32,
        Caps: u32,
        Caps2: u32,
        Caps3: u32,
        PresentationIntervals: u32,
        CursorCaps: u32,
        DevCaps: u32,
        PrimitiveMiscCaps: u32,
        RasterCaps: u32,
        ZCmpCaps: u32,
        SrcBlendCaps: u32,
        DestBlendCaps: u32,
        AlphaCmpCaps: u32,
        ShadeCaps: u32,
        TextureCaps: u32,
        TextureFilterCaps: u32,
        CubeTextureFilterCaps: u32,
        VolumeTextureFilterCaps: u32,
        TextureAddressCaps: u32,
        VolumeTextureAddressCaps: u32,
        LineCaps: u32,
        MaxTextureWidth: u32,
        MaxTextureHeight: u32,
        MaxVolumeExtent: u32,
        MaxTextureRepeat: u32,
        MaxTextureAspectRatio: u32,
        MaxAnisotropy: u32,
        MaxVertexW: f32,
        GuardBandLeft: f32,
        GuardBandTop: f32,
        GuardBandRight: f32,
        GuardBandBottom: f32,
        ExtentsAdjust: f32,
        StencilCaps: u32,
        FVFCaps: u32,
        TextureOpCaps: u32,
        MaxTextureBlendStages: u32,
        MaxSimultaneousTextures: u32,
        VertexProcessingCaps: u32,
        MaxActiveLights: u32,
        MaxUserClipPlanes: u32,
        MaxVertexBlendMatrices: u32,
        MaxVertexBlendMatrixIndex: u32,
        MaxPointSize: f32,
        MaxPrimitiveCount: u32,
        MaxVertexIndex: u32,
        MaxStreams: u32,
        MaxStreamStride: u32,
        VertexShaderVersion: u32,
        MaxVertexShaderConst: u32,
        PixelShaderVersion: u32,
        PixelShader1xMaxValue: f32,
        DevCaps2: u32,
        MaxNpatchTessellationLevel: f32,
        Reserved5: u32,
        MasterAdapterOrdinal: u32,
        AdapterOrdinalInGroup: u32,
        NumberOfAdaptersInGroup: u32,
        DeclTypes: u32,
        NumSimultaneousRTs: u32,
        StretchRectFilterCaps: u32,
        VS20Caps: D3DVSHADERCAPS2_0,
        PS20Caps: D3DPSHADERCAPS2_0,
        VertexTextureFilterCaps: u32,
        MaxVShaderInstructionsExecuted: u32,
        MaxPShaderInstructionsExecuted: u32,
        MaxVertexShader30InstructionSlots: u32,
        MaxPixelShader30InstructionSlots: u32,
    }
    struct D3DPRESENT_PARAMETERS {
        BackBufferWidth: u32,
        BackBufferHeight: u32,
        BackBufferFormat: D3DFORMAT,
        BackBufferCount: u32,
        MultiSampleType: D3DMULTISAMPLE_TYPE,
        MultiSampleQuality: u32,
        SwapEffect: D3DSWAPEFFECT,
        hDeviceWindow: usize,
        Windowed: BOOL,
        EnableAutoDepthStencil: BOOL,
        AutoDepthStencilFormat: D3DFORMAT,
        Flags: u32,
        FullScreen_RefreshRateInHz: u32,
        PresentationInterval: u32,
    }
    struct D3DDEVICE_CREATION_PARAMETERS {
        AdapterOrdinal: u32,
        DeviceType: D3DDEVTYPE,
        hFocusWindow: usize,
        BehaviorFlags: u32,
    }
    struct D3DRASTER_STATUS {
        InVBlank: BOOL,
        ScanLine: u32,
    }
    struct D3DGAMMARAMP {
        red: [u16; 256],
        green: [u16; 256],
        blue: [u16; 256],
    }
    struct D3DRECT {
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
    }
    struct D3DMATRIX {
        m: [[f32; 4]; 4],
    }
    struct D3DVIEWPORT9 {
        X: u32,
        Y: u32,
        Width: u32,
        Height: u32,
        MinZ: f32,
        MaxZ: f32,
    }
    struct D3DMATERIAL9 {
        Diffuse: D3DCOLORVALUE,
        Ambient: D3DCOLORVALUE,
        Specular: D3DCOLORVALUE,
        Emissive: D3DCOLORVALUE,
        Power: f32,
    }
    struct D3DLIGHT9 {
        Type: D3DLIGHTTYPE,
        Diffuse: D3DCOLORVALUE,
        Specular: D3DCOLORVALUE,
        Ambient: D3DCOLORVALUE,
        Position: D3DVECTOR,
        Direction: D3DVECTOR,
        Range: f32,
        Falloff: f32,
        Attenuation0: f32,
        Attenuation1: f32,
        Attenuation2: f32,
        Theta: f32,
        Phi: f32,
    }
    struct D3DCLIPSTATUS9 {
        ClipUnion: u32,
        ClipIntersection: u32,
    }
    struct D3DVERTEXELEMENT9 {
        Stream: u16,
        Offset: u16,
        Type: u8,
        Method: u8,
        Usage: u8,
        UsageIndex: u8,
    }
    struct D3DRECTPATCH_INFO {
        StartVertexOffsetWidth: u32,
        StartVertexOffsetHeight: u32,
        Width: u32,
        Height: u32,
        Stride: u32,
        Basis: D3DBASISTYPE,
        Degree: D3DDEGREETYPE,
    }
    struct D3DTRIPATCH_INFO {
        StartVertexOffset: u32,
        NumVertices: u32,
        Basis: D3DBASISTYPE,
        Degree: D3DDEGREETYPE,
    }
    struct D3DSURFACE_DESC {
        Format: D3DFORMAT,
        Type: D3DRESOURCETYPE,
        Usage: u32,
        Pool: D3DPOOL,
        MultiSampleType: D3DMULTISAMPLE_TYPE,
        MultiSampleQuality: u32,
        Width: u32,
        Height: u32,
    }
    struct D3DLOCKED_RECT {
        Pitch: i32,
        pBits: *mut c_void,
    }
    struct D3DVOLUME_DESC {
        Format: D3DFORMAT,
        Type: D3DRESOURCETYPE,
        Usage: u32,
        Pool: D3DPOOL,
        Width: u32,
        Height: u32,
        Depth: u32,
    }
    struct D3DLOCKED_BOX {
        RowPitch: i32,
        SlicePitch: i32,
        pBits: *mut c_void,
    }
    struct D3DBOX {
        Left: u32,
        Top: u32,
        Right: u32,
        Bottom: u32,
        Front: u32,
        Back: u32,
    }
    struct D3DVERTEXBUFFER_DESC {
        Format: D3DFORMAT,
        Type: D3DRESOURCETYPE,
        Usage: u32,
        Pool: D3DPOOL,
        Size: u32,
        FVF: u32,
    }
    struct D3DINDEXBUFFER_DESC {
        Format: D3DFORMAT,
        Type: D3DRESOURCETYPE,
        Usage: u32,
        Pool: D3DPOOL,
        Size: u32,
    }
    struct D3DDISPLAYMODEFILTER {
        Size: u32,
        Format: D3DFORMAT,
        ScanLineOrdering: D3DSCANLINEORDERING,
    }
    struct D3DDISPLAYMODEEX {
        Size: u32,
        Width: u32,
        Height: u32,
        RefreshRate: u32,
        Format: D3DFORMAT,
        ScanLineOrdering: D3DSCANLINEORDERING,
    }
    struct D3DPRESENTSTATS {
        PresentCount: u32,
        PresentRefreshCount: u32,
        SyncRefreshCount: u32,
        SyncQPCTime: i64,
        SyncGPUTime: i64,
    }
    struct D3DCOLORVALUE {
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    }
    struct D3DDEVINFO_D3DVERTEXSTATS {
        NumRenderedTriangles: u32,
        NumExtraClippingTriangles: u32,
    }
    struct D3DDEVINFO_VCACHE {
        Pattern: u32,
        OptMethod: u32,
        CacheSize: u32,
        MagicNumber: u32,
    }
    struct D3DDEVINFO_D3D9PIPELINETIMINGS {
        VertexProcessingTimePercent: f32,
        PixelProcessingTimePercent: f32,
        OtherGPUProcessingTimePercent: f32,
        GPUIdleTimePercent: f32,
    }
    struct D3DDEVINFO_D3D9INTERFACETIMINGS {
        WaitingForGPUToUseApplicationResourceTimePercent: f32,
        WaitingForGPUToAcceptMoreCommandsTimePercent: f32,
        WaitingForGPUToStayWithinLatencyTimePercent: f32,
        WaitingForGPUExclusiveResourceTimePercent: f32,
        WaitingForGPUOtherTimePercent: f32,
    }
    struct D3DDEVINFO_D3D9STAGETIMINGS {
        MemoryProcessingPercent: f32,
        ComputationProcessingPercent: f32,
    }
    struct D3DDEVINFO_D3D9BANDWIDTHTIMINGS {
        MaxBandwidthUtilized: f32,
        FrontEndUploadMemoryUtilizedPercent: f32,
        VertexRateUtilizedPercent: f32,
        TriangleSetupRateUtilizedPercent: f32,
        FillRateUtilizedPercent: f32,
    }
    struct D3DDEVINFO_D3D9CACHEUTILIZATION {
        TextureCacheHitRate: f32,
        PostTransformVertexCacheHitRate: f32,
    }
    struct D3DVSHADERCAPS2_0 {
        Caps: u32,
        DynamicFlowControlDepth: i32,
        NumTemps: i32,
        StaticFlowControlDepth: i32,
    }
    struct D3DPSHADERCAPS2_0 {
        Caps: u32,
        DynamicFlowControlDepth: i32,
        NumTemps: i32,
        StaticFlowControlDepth: i32,
        NumInstructionSlots: i32,
    }
    struct D3DVECTOR {
        x: f32,
        y: f32,
        z: f32,
    }
}
