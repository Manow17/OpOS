//! DXGI: its interfaces.

use crate::d3d9::D3DCOLORVALUE;
use crate::interface::IUnknown;
use crate::windows::{BOOL, LUID, RECT};
use crate::{Guid, guid};
use super::numbers::*;
use super::structures::*;

interfaces! {
    IDXGIObject: IUnknown = guid("aec22fb8-76f3-4639-9be0-28eb43a67a2e"); {
        fn SetPrivateData(name: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(name: *const Guid, unknown: *const c_void) -> i32;
        fn GetPrivateData(name: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn GetParent(riid: *const Guid, parent: *mut *mut c_void) -> i32;
    }
    IDXGIDeviceSubObject: IDXGIObject = guid("3d3e0379-f9de-4d58-bb6c-18d62992f1a6"); {
        fn GetDevice(riid: *const Guid, device: *mut *mut c_void) -> i32;
    }
    IDXGIResource: IDXGIDeviceSubObject = guid("035f3ab4-482e-4e50-b41f-8a7f8bd8960b"); {
        fn GetSharedHandle(shared_handle: *mut usize) -> i32;
        fn GetUsage(usage: *mut u32) -> i32;
        fn SetEvictionPriority(eviction_priority: u32) -> i32;
        fn GetEvictionPriority(eviction_priority: *mut u32) -> i32;
    }
    IDXGIKeyedMutex: IDXGIDeviceSubObject = guid("9d8e1289-d7b3-465f-8126-250e349af85d"); {
        fn AcquireSync(key: u64, milliseconds: u32) -> i32;
        fn ReleaseSync(key: u64) -> i32;
    }
    IDXGISurface: IDXGIDeviceSubObject = guid("cafcb56c-6ac3-4889-bf47-9e23bbd260ec"); {
        fn GetDesc(desc: *mut DXGI_SURFACE_DESC) -> i32;
        fn Map(locked_rect: *mut DXGI_MAPPED_RECT, map_flags: u32) -> i32;
        fn Unmap() -> i32;
    }
    IDXGISurface1: IDXGISurface = guid("4ae63092-6327-4c1b-80ae-bfe12ea32b86"); {
        fn GetDC(discard: BOOL, hdc: *mut usize) -> i32;
        fn ReleaseDC(dirty_rect: *mut RECT) -> i32;
    }
    IDXGIAdapter: IDXGIObject = guid("2411e7e1-12ac-4ccf-bd14-9798e8534dc0"); {
        fn EnumOutputs(output: u32, output_1: *mut *mut c_void) -> i32;
        fn GetDesc(desc: *mut DXGI_ADAPTER_DESC) -> i32;
        fn CheckInterfaceSupport(interface_name: *const Guid, umd_version: *mut i64) -> i32;
    }
    IDXGIOutput: IDXGIObject = guid("ae02eedb-c735-4690-8d52-5a8dc20213aa"); {
        fn GetDesc(desc: *mut DXGI_OUTPUT_DESC) -> i32;
        fn GetDisplayModeList(enum_format: DXGI_FORMAT, flags: u32, num_modes: *mut u32, desc: *mut DXGI_MODE_DESC) -> i32;
        fn FindClosestMatchingMode(mode_to_match: *const DXGI_MODE_DESC, closest_match: *mut DXGI_MODE_DESC, concerned_device: *mut c_void) -> i32;
        fn WaitForVBlank() -> i32;
        fn TakeOwnership(device: *mut c_void, exclusive: BOOL) -> i32;
        fn ReleaseOwnership();
        fn GetGammaControlCapabilities(gamma_caps: *mut DXGI_GAMMA_CONTROL_CAPABILITIES) -> i32;
        fn SetGammaControl(array: *const DXGI_GAMMA_CONTROL) -> i32;
        fn GetGammaControl(array: *mut DXGI_GAMMA_CONTROL) -> i32;
        fn SetDisplaySurface(scanout_surface: *mut c_void) -> i32;
        fn GetDisplaySurfaceData(destination: *mut c_void) -> i32;
        fn GetFrameStatistics(stats: *mut DXGI_FRAME_STATISTICS) -> i32;
    }
    IDXGISwapChain: IDXGIDeviceSubObject = guid("310d36a0-d2e7-4c0a-aa04-6a9d23b8886a"); {
        fn Present(sync_interval: u32, flags: u32) -> i32;
        fn GetBuffer(buffer: u32, riid: *const Guid, surface: *mut *mut c_void) -> i32;
        fn SetFullscreenState(fullscreen: BOOL, target: *mut c_void) -> i32;
        fn GetFullscreenState(fullscreen: *mut BOOL, target: *mut *mut c_void) -> i32;
        fn GetDesc(desc: *mut DXGI_SWAP_CHAIN_DESC) -> i32;
        fn ResizeBuffers(buffer_count: u32, width: u32, height: u32, new_format: DXGI_FORMAT, swap_chain_flags: u32) -> i32;
        fn ResizeTarget(new_target_parameters: *const DXGI_MODE_DESC) -> i32;
        fn GetContainingOutput(output: *mut *mut c_void) -> i32;
        fn GetFrameStatistics(stats: *mut DXGI_FRAME_STATISTICS) -> i32;
        fn GetLastPresentCount(last_present_count: *mut u32) -> i32;
    }
    IDXGIFactory: IDXGIObject = guid("7b7166ec-21c7-44ae-b21a-c9ae321ae369"); {
        fn EnumAdapters(adapter: u32, adapter_1: *mut *mut c_void) -> i32;
        fn MakeWindowAssociation(window_handle: usize, flags: u32) -> i32;
        fn GetWindowAssociation(window_handle: *mut usize) -> i32;
        fn CreateSwapChain(device: *mut c_void, desc: *mut DXGI_SWAP_CHAIN_DESC, swap_chain: *mut *mut c_void) -> i32;
        fn CreateSoftwareAdapter(module: usize, adapter: *mut *mut c_void) -> i32;
    }
    IDXGIDevice: IDXGIObject = guid("54ec77fa-1377-44e6-8c32-88fd5f44c84c"); {
        fn GetAdapter(adapter: *mut *mut c_void) -> i32;
        fn CreateSurface(desc: *const DXGI_SURFACE_DESC, num_surfaces: u32, usage: u32, shared_resource: *const DXGI_SHARED_RESOURCE, surface: *mut *mut c_void) -> i32;
        fn QueryResourceResidency(resources: *const *mut c_void, residency_status: *mut DXGI_RESIDENCY, num_resources: u32) -> i32;
        fn SetGPUThreadPriority(priority: i32) -> i32;
        fn GetGPUThreadPriority(priority: *mut i32) -> i32;
    }
    IDXGIFactory1: IDXGIFactory = guid("770aae78-f26f-4dba-a829-253c83d1b387"); {
        fn EnumAdapters1(adapter: u32, adapter_1: *mut *mut c_void) -> i32;
        fn IsCurrent() -> BOOL;
    }
    IDXGIAdapter1: IDXGIAdapter = guid("29038f61-3839-4626-91fd-086879011a05"); {
        fn GetDesc1(desc: *mut DXGI_ADAPTER_DESC1) -> i32;
    }
    IDXGIDevice1: IDXGIDevice = guid("77db970f-6276-48ba-ba28-070143b4392c"); {
        fn SetMaximumFrameLatency(max_latency: u32) -> i32;
        fn GetMaximumFrameLatency(max_latency: *mut u32) -> i32;
    }
    IDXGISurface2: IDXGISurface1 = guid("aba496dd-b617-4cb8-a866-bc44d7eb1fa2"); {
        fn GetResource(riid: *const Guid, parent_resource: *mut *mut c_void, subresource_index: *mut u32) -> i32;
    }
    IDXGIResource1: IDXGIResource = guid("30961379-4609-4a41-998e-54fe567ee0c1"); {
        fn CreateSubresourceSurface(index: u32, surface: *mut *mut c_void) -> i32;
        fn CreateSharedHandle(attributes: *const c_void, access: u32, name: *const u16, handle: *mut usize) -> i32;
    }
    IDXGIDevice2: IDXGIDevice1 = guid("05008617-fbfd-4051-a790-144884b4f6a9"); {
        fn OfferResources(num_resources: u32, resources: *const *mut c_void, priority: DXGI_OFFER_RESOURCE_PRIORITY) -> i32;
        fn ReclaimResources(num_resources: u32, resources: *const *mut c_void, discarded: *mut BOOL) -> i32;
        fn EnqueueSetEvent(event: usize) -> i32;
    }
    IDXGISwapChain1: IDXGISwapChain = guid("790a45f7-0d42-4876-983a-0a55cfe6f4aa"); {
        fn GetDesc1(desc: *mut DXGI_SWAP_CHAIN_DESC1) -> i32;
        fn GetFullscreenDesc(desc: *mut DXGI_SWAP_CHAIN_FULLSCREEN_DESC) -> i32;
        fn GetHwnd(hwnd: *mut usize) -> i32;
        fn GetCoreWindow(refiid: *const Guid, unk: *mut *mut c_void) -> i32;
        fn Present1(sync_interval: u32, present_flags: u32, present_parameters: *const DXGI_PRESENT_PARAMETERS) -> i32;
        fn IsTemporaryMonoSupported() -> BOOL;
        fn GetRestrictToOutput(restrict_to_output: *mut *mut c_void) -> i32;
        fn SetBackgroundColor(color: *const D3DCOLORVALUE) -> i32;
        fn GetBackgroundColor(color: *mut D3DCOLORVALUE) -> i32;
        fn SetRotation(rotation: DXGI_MODE_ROTATION) -> i32;
        fn GetRotation(rotation: *mut DXGI_MODE_ROTATION) -> i32;
    }
    IDXGIFactory2: IDXGIFactory1 = guid("50c83a1c-e072-4c48-87b0-3630fa36a6d0"); {
        fn IsWindowedStereoEnabled() -> BOOL;
        fn CreateSwapChainForHwnd(device: *mut c_void, wnd: usize, desc: *const DXGI_SWAP_CHAIN_DESC1, fullscreen_desc: *const DXGI_SWAP_CHAIN_FULLSCREEN_DESC, restrict_to_output: *mut c_void, swap_chain: *mut *mut c_void) -> i32;
        fn CreateSwapChainForCoreWindow(device: *mut c_void, window: *mut c_void, desc: *const DXGI_SWAP_CHAIN_DESC1, restrict_to_output: *mut c_void, swap_chain: *mut *mut c_void) -> i32;
        fn GetSharedResourceAdapterLuid(resource: usize, luid: *mut LUID) -> i32;
        fn RegisterStereoStatusWindow(window_handle: usize, msg: u32, cookie: *mut u32) -> i32;
        fn RegisterStereoStatusEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterStereoStatus(cookie: u32);
        fn RegisterOcclusionStatusWindow(window_handle: usize, msg: u32, cookie: *mut u32) -> i32;
        fn RegisterOcclusionStatusEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterOcclusionStatus(cookie: u32);
        fn CreateSwapChainForComposition(device: *mut c_void, desc: *const DXGI_SWAP_CHAIN_DESC1, restrict_to_output: *mut c_void, swap_chain: *mut *mut c_void) -> i32;
    }
    IDXGIAdapter2: IDXGIAdapter1 = guid("0aa1ae0a-fa0e-4b84-8644-e05ff8e5acb5"); {
        fn GetDesc2(desc: *mut DXGI_ADAPTER_DESC2) -> i32;
    }
    IDXGIOutput1: IDXGIOutput = guid("00cddea8-939b-4b83-a340-a685226666cc"); {
        fn GetDisplayModeList1(enum_format: DXGI_FORMAT, flags: u32, num_modes: *mut u32, desc: *mut DXGI_MODE_DESC1) -> i32;
        fn FindClosestMatchingMode1(mode_to_match: *const DXGI_MODE_DESC1, closest_match: *mut DXGI_MODE_DESC1, concerned_device: *mut c_void) -> i32;
        fn GetDisplaySurfaceData1(destination: *mut c_void) -> i32;
        fn DuplicateOutput(device: *mut c_void, output_duplication: *mut *mut c_void) -> i32;
    }
    IDXGIDevice3: IDXGIDevice2 = guid("6007896c-3244-4afd-bf18-a6d3beda5023"); {
        fn Trim();
    }
    IDXGISwapChain2: IDXGISwapChain1 = guid("a8be2ac4-199f-4946-b331-79599fb98de7"); {
        fn SetSourceSize(width: u32, height: u32) -> i32;
        fn GetSourceSize(width: *mut u32, height: *mut u32) -> i32;
        fn SetMaximumFrameLatency(max_latency: u32) -> i32;
        fn GetMaximumFrameLatency(max_latency: *mut u32) -> i32;
        fn GetFrameLatencyWaitableObject() -> usize;
        fn SetMatrixTransform(matrix: *const DXGI_MATRIX_3X2_F) -> i32;
        fn GetMatrixTransform(matrix: *mut DXGI_MATRIX_3X2_F) -> i32;
    }
    IDXGIOutput2: IDXGIOutput1 = guid("595e39d1-2724-4663-99b1-da969de28364"); {
        fn SupportsOverlays() -> BOOL;
    }
    IDXGIFactory3: IDXGIFactory2 = guid("25483823-cd46-4c7d-86ca-47aa95b837bd"); {
        fn GetCreationFlags() -> u32;
    }
    IDXGIOutput3: IDXGIOutput2 = guid("8a6bb301-7e7e-41f4-a8e0-5b32f7f99b18"); {
        fn CheckOverlaySupport(enum_format: DXGI_FORMAT, concerned_device: *mut c_void, flags: *mut u32) -> i32;
    }
    IDXGISwapChain3: IDXGISwapChain2 = guid("94d99bdb-f1f8-4ab0-b236-7da0170edab1"); {
        fn GetCurrentBackBufferIndex() -> u32;
        fn CheckColorSpaceSupport(color_space: DXGI_COLOR_SPACE_TYPE, color_space_support: *mut u32) -> i32;
        fn SetColorSpace1(color_space: DXGI_COLOR_SPACE_TYPE) -> i32;
        fn ResizeBuffers1(buffer_count: u32, width: u32, height: u32, format: DXGI_FORMAT, swap_chain_flags: u32, creation_node_mask: *const u32, present_queue: *const *mut c_void) -> i32;
    }
    IDXGIOutput4: IDXGIOutput3 = guid("dc7dca35-2196-414d-9f53-617884032a60"); {
        fn CheckOverlayColorSpaceSupport(format: DXGI_FORMAT, color_space: DXGI_COLOR_SPACE_TYPE, concerned_device: *mut c_void, flags: *mut u32) -> i32;
    }
    IDXGIFactory4: IDXGIFactory3 = guid("1bc6ea02-ef36-464f-bf0c-21ca39e5168a"); {
        fn EnumAdapterByLuid(adapter_luid: LUID, riid: *const Guid, adapter: *mut *mut c_void) -> i32;
        fn EnumWarpAdapter(riid: *const Guid, adapter: *mut *mut c_void) -> i32;
    }
    IDXGIAdapter3: IDXGIAdapter2 = guid("645967a4-1392-4310-a798-8053ce3e93fd"); {
        fn RegisterHardwareContentProtectionTeardownStatusEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterHardwareContentProtectionTeardownStatus(cookie: u32);
        fn QueryVideoMemoryInfo(node_index: u32, memory_segment_group: DXGI_MEMORY_SEGMENT_GROUP, video_memory_info: *mut c_void) -> i32;
        fn SetVideoMemoryReservation(node_index: u32, memory_segment_group: DXGI_MEMORY_SEGMENT_GROUP, reservation: u64) -> i32;
        fn RegisterVideoMemoryBudgetChangeNotificationEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterVideoMemoryBudgetChangeNotification(cookie: u32);
    }
    IDXGIOutput5: IDXGIOutput4 = guid("80a07424-ab52-42eb-833c-0c42fd282d98"); {
        fn DuplicateOutput1(device: *mut c_void, flags: u32, supported_formats_count: u32, supported_formats: *const DXGI_FORMAT, output_duplication: *mut *mut c_void) -> i32;
    }
    IDXGISwapChain4: IDXGISwapChain3 = guid("3d585d5a-bd4a-489e-b1f4-3dbcb6452ffb"); {
        fn SetHDRMetaData(kind: DXGI_HDR_METADATA_TYPE, size: u32, meta_data: *mut c_void) -> i32;
    }
    IDXGIDevice4: IDXGIDevice3 = guid("95b4f95f-d8da-4ca4-9ee6-3b76d5968a10"); {
        fn OfferResources1(num_resources: u32, resources: *const *mut c_void, priority: DXGI_OFFER_RESOURCE_PRIORITY, flags: u32) -> i32;
        fn ReclaimResources1(num_resources: u32, resources: *const *mut c_void, results: *mut DXGI_RECLAIM_RESOURCE_RESULTS) -> i32;
    }
    IDXGIFactory5: IDXGIFactory4 = guid("7632e1f5-ee65-4dca-87fd-84cd75f8838d"); {
        fn CheckFeatureSupport(feature: DXGI_FEATURE, feature_support_data: *mut c_void, feature_support_data_size: u32) -> i32;
    }
    IDXGIAdapter4: IDXGIAdapter3 = guid("3c8d99d1-4fbf-4181-a82c-af66bf7bd24e"); {
        fn GetDesc3(desc: *mut DXGI_ADAPTER_DESC3) -> i32;
    }
    IDXGIOutput6: IDXGIOutput5 = guid("068346e8-aaec-4b84-add7-137f513f77a1"); {
        fn GetDesc1(desc: *mut DXGI_OUTPUT_DESC1) -> i32;
        fn CheckHardwareCompositionSupport(flags: *mut u32) -> i32;
    }
    IDXGIFactory6: IDXGIFactory5 = guid("c1b6694f-ff09-44a9-b03c-77900a0a1d17"); {
        fn EnumAdapterByGpuPreference(adapter: u32, gpu_preference: DXGI_GPU_PREFERENCE, riid: *const Guid, adapter_3: *mut *mut c_void) -> i32;
    }
    IDXGIFactory7: IDXGIFactory6 = guid("a4966eed-76db-44da-84c1-ee9a7afb20a8"); {
        fn RegisterAdaptersChangedEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterAdaptersChangedEvent(cookie: u32) -> i32;
    }
}
