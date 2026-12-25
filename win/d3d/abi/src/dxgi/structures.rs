//! DXGI: the structures programs pass.

use crate::windows::{BOOL, LUID, POINT, RECT};
use super::numbers::*;

structures! {
    struct DXGI_SURFACE_DESC {
        Width: u32,
        Height: u32,
        Format: DXGI_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC,
    }
    struct DXGI_MAPPED_RECT {
        Pitch: i32,
        pBits: *mut u8,
    }
    struct DXGI_ADAPTER_DESC {
        Description: [u16; 128],
        VendorId: u32,
        DeviceId: u32,
        SubSysId: u32,
        Revision: u32,
        DedicatedVideoMemory: usize,
        DedicatedSystemMemory: usize,
        SharedSystemMemory: usize,
        AdapterLuid: LUID,
    }
    struct DXGI_OUTPUT_DESC {
        DeviceName: [u16; 32],
        DesktopCoordinates: RECT,
        AttachedToDesktop: BOOL,
        Rotation: DXGI_MODE_ROTATION,
        Monitor: usize,
    }
    struct DXGI_MODE_DESC {
        Width: u32,
        Height: u32,
        RefreshRate: DXGI_RATIONAL,
        Format: DXGI_FORMAT,
        ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER,
        Scaling: DXGI_MODE_SCALING,
    }
    struct DXGI_GAMMA_CONTROL_CAPABILITIES {
        ScaleAndOffsetSupported: BOOL,
        MaxConvertedValue: f32,
        MinConvertedValue: f32,
        NumGammaControlPoints: u32,
        ControlPointPositions: [f32; 1025],
    }
    struct DXGI_GAMMA_CONTROL {
        Scale: DXGI_RGB,
        Offset: DXGI_RGB,
        GammaCurve: [DXGI_RGB; 1025],
    }
    struct DXGI_FRAME_STATISTICS {
        PresentCount: u32,
        PresentRefreshCount: u32,
        SyncRefreshCount: u32,
        SyncQPCTime: i64,
        SyncGPUTime: i64,
    }
    struct DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC,
        SampleDesc: DXGI_SAMPLE_DESC,
        BufferUsage: u32,
        BufferCount: u32,
        OutputWindow: usize,
        Windowed: BOOL,
        SwapEffect: DXGI_SWAP_EFFECT,
        Flags: u32,
    }
    struct DXGI_SHARED_RESOURCE {
        Handle: usize,
    }
    struct DXGI_ADAPTER_DESC1 {
        Description: [u16; 128],
        VendorId: u32,
        DeviceId: u32,
        SubSysId: u32,
        Revision: u32,
        DedicatedVideoMemory: usize,
        DedicatedSystemMemory: usize,
        SharedSystemMemory: usize,
        AdapterLuid: LUID,
        Flags: u32,
    }
    struct DXGI_SWAP_CHAIN_DESC1 {
        Width: u32,
        Height: u32,
        Format: DXGI_FORMAT,
        Stereo: BOOL,
        SampleDesc: DXGI_SAMPLE_DESC,
        BufferUsage: u32,
        BufferCount: u32,
        Scaling: DXGI_SCALING,
        SwapEffect: DXGI_SWAP_EFFECT,
        AlphaMode: DXGI_ALPHA_MODE,
        Flags: u32,
    }
    struct DXGI_SWAP_CHAIN_FULLSCREEN_DESC {
        RefreshRate: DXGI_RATIONAL,
        ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER,
        Scaling: DXGI_MODE_SCALING,
        Windowed: BOOL,
    }
    struct DXGI_PRESENT_PARAMETERS {
        DirtyRectsCount: u32,
        pDirtyRects: *mut RECT,
        pScrollRect: *mut RECT,
        pScrollOffset: *mut POINT,
    }
    struct DXGI_ADAPTER_DESC2 {
        Description: [u16; 128],
        VendorId: u32,
        DeviceId: u32,
        SubSysId: u32,
        Revision: u32,
        DedicatedVideoMemory: usize,
        DedicatedSystemMemory: usize,
        SharedSystemMemory: usize,
        AdapterLuid: LUID,
        Flags: u32,
        GraphicsPreemptionGranularity: DXGI_GRAPHICS_PREEMPTION_GRANULARITY,
        ComputePreemptionGranularity: DXGI_COMPUTE_PREEMPTION_GRANULARITY,
    }
    struct DXGI_MODE_DESC1 {
        Width: u32,
        Height: u32,
        RefreshRate: DXGI_RATIONAL,
        Format: DXGI_FORMAT,
        ScanlineOrdering: DXGI_MODE_SCANLINE_ORDER,
        Scaling: DXGI_MODE_SCALING,
        Stereo: BOOL,
    }
    struct DXGI_MATRIX_3X2_F {
        _11: f32,
        _12: f32,
        _21: f32,
        _22: f32,
        _31: f32,
        _32: f32,
    }
    struct DXGI_ADAPTER_DESC3 {
        Description: [u16; 128],
        VendorId: u32,
        DeviceId: u32,
        SubSysId: u32,
        Revision: u32,
        DedicatedVideoMemory: usize,
        DedicatedSystemMemory: usize,
        SharedSystemMemory: usize,
        AdapterLuid: LUID,
        Flags: DXGI_ADAPTER_FLAG3,
        GraphicsPreemptionGranularity: DXGI_GRAPHICS_PREEMPTION_GRANULARITY,
        ComputePreemptionGranularity: DXGI_COMPUTE_PREEMPTION_GRANULARITY,
    }
    struct DXGI_OUTPUT_DESC1 {
        DeviceName: [u16; 32],
        DesktopCoordinates: RECT,
        AttachedToDesktop: BOOL,
        Rotation: DXGI_MODE_ROTATION,
        Monitor: usize,
        BitsPerColor: u32,
        ColorSpace: DXGI_COLOR_SPACE_TYPE,
        RedPrimary: [f32; 2],
        GreenPrimary: [f32; 2],
        BluePrimary: [f32; 2],
        WhitePoint: [f32; 2],
        MinLuminance: f32,
        MaxLuminance: f32,
        MaxFullFrameLuminance: f32,
    }
    struct DXGI_SAMPLE_DESC {
        Count: u32,
        Quality: u32,
    }
    struct DXGI_RATIONAL {
        Numerator: u32,
        Denominator: u32,
    }
    struct DXGI_RGB {
        Red: f32,
        Green: f32,
        Blue: f32,
    }
}
