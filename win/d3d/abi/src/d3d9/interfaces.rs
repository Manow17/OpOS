//! Direct3D 9: its interfaces.

use crate::interface::IUnknown;
use crate::windows::{BOOL, LUID, PALETTEENTRY, POINT, RECT, RGNDATA};
use crate::{Guid, guid};
use super::numbers::*;
use super::structures::*;

interfaces! {
    IDirect3D9: IUnknown = guid("81bdcbca-64d4-426d-ae8d-ad0147f4275c"); {
        fn RegisterSoftwareDevice(initialize_function: *mut c_void) -> i32;
        fn GetAdapterCount() -> u32;
        fn GetAdapterIdentifier(adapter: u32, flags: u32, identifier: *mut D3DADAPTER_IDENTIFIER9) -> i32;
        fn GetAdapterModeCount(adapter: u32, format: D3DFORMAT) -> u32;
        fn EnumAdapterModes(adapter: u32, format: D3DFORMAT, mode: u32, mode_3: *mut D3DDISPLAYMODE) -> i32;
        fn GetAdapterDisplayMode(adapter: u32, mode: *mut D3DDISPLAYMODE) -> i32;
        fn CheckDeviceType(adapter: u32, device_type: D3DDEVTYPE, adapter_format: D3DFORMAT, back_buffer_format: D3DFORMAT, windowed: BOOL) -> i32;
        fn CheckDeviceFormat(adapter: u32, device_type: D3DDEVTYPE, adapter_format: D3DFORMAT, usage: u32, r_type: D3DRESOURCETYPE, check_format: D3DFORMAT) -> i32;
        fn CheckDeviceMultiSampleType(adapter: u32, device_type: D3DDEVTYPE, surface_format: D3DFORMAT, windowed: BOOL, multi_sample_type: D3DMULTISAMPLE_TYPE, quality_levels: *mut u32) -> i32;
        fn CheckDepthStencilMatch(adapter: u32, device_type: D3DDEVTYPE, adapter_format: D3DFORMAT, render_target_format: D3DFORMAT, depth_stencil_format: D3DFORMAT) -> i32;
        fn CheckDeviceFormatConversion(adapter: u32, device_type: D3DDEVTYPE, source_format: D3DFORMAT, target_format: D3DFORMAT) -> i32;
        fn GetDeviceCaps(adapter: u32, device_type: D3DDEVTYPE, caps: *mut D3DCAPS9) -> i32;
        fn GetAdapterMonitor(adapter: u32) -> usize;
        fn CreateDevice(adapter: u32, device_type: D3DDEVTYPE, focus_window: usize, behavior_flags: u32, presentation_parameters: *mut D3DPRESENT_PARAMETERS, returned_device_interface: *mut *mut c_void) -> i32;
    }
    IDirect3DDevice9: IUnknown = guid("d0223b96-bf7a-43fd-92bd-a43b0d82b9eb"); {
        fn TestCooperativeLevel() -> i32;
        fn GetAvailableTextureMem() -> u32;
        fn EvictManagedResources() -> i32;
        fn GetDirect3D(d3d9: *mut *mut c_void) -> i32;
        fn GetDeviceCaps(caps: *mut D3DCAPS9) -> i32;
        fn GetDisplayMode(swap_chain: u32, mode: *mut D3DDISPLAYMODE) -> i32;
        fn GetCreationParameters(parameters: *mut D3DDEVICE_CREATION_PARAMETERS) -> i32;
        fn SetCursorProperties(x_hot_spot: u32, y_hot_spot: u32, cursor_bitmap: *mut c_void) -> i32;
        fn SetCursorPosition(x: i32, y: i32, flags: u32);
        fn ShowCursor(show: BOOL) -> BOOL;
        fn CreateAdditionalSwapChain(presentation_parameters: *mut D3DPRESENT_PARAMETERS, swap_chain: *mut *mut c_void) -> i32;
        fn GetSwapChain(swap_chain: u32, swap_chain_1: *mut *mut c_void) -> i32;
        fn GetNumberOfSwapChains() -> u32;
        fn Reset(presentation_parameters: *mut D3DPRESENT_PARAMETERS) -> i32;
        fn Present(source_rect: *const RECT, dest_rect: *const RECT, dest_window_override: usize, dirty_region: *const RGNDATA) -> i32;
        fn GetBackBuffer(swap_chain: u32, back_buffer: u32, kind: D3DBACKBUFFER_TYPE, back_buffer_3: *mut *mut c_void) -> i32;
        fn GetRasterStatus(swap_chain: u32, raster_status: *mut D3DRASTER_STATUS) -> i32;
        fn SetDialogBoxMode(enable_dialogs: BOOL) -> i32;
        fn SetGammaRamp(swap_chain: u32, flags: u32, ramp: *const D3DGAMMARAMP);
        fn GetGammaRamp(swap_chain: u32, ramp: *mut D3DGAMMARAMP);
        fn CreateTexture(width: u32, height: u32, levels: u32, usage: u32, format: D3DFORMAT, pool: D3DPOOL, texture: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateVolumeTexture(width: u32, height: u32, depth: u32, levels: u32, usage: u32, format: D3DFORMAT, pool: D3DPOOL, volume_texture: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateCubeTexture(edge_length: u32, levels: u32, usage: u32, format: D3DFORMAT, pool: D3DPOOL, cube_texture: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateVertexBuffer(length: u32, usage: u32, fvf: u32, pool: D3DPOOL, vertex_buffer: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateIndexBuffer(length: u32, usage: u32, format: D3DFORMAT, pool: D3DPOOL, index_buffer: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateRenderTarget(width: u32, height: u32, format: D3DFORMAT, multi_sample: D3DMULTISAMPLE_TYPE, multisample_quality: u32, lockable: BOOL, surface: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn CreateDepthStencilSurface(width: u32, height: u32, format: D3DFORMAT, multi_sample: D3DMULTISAMPLE_TYPE, multisample_quality: u32, discard: BOOL, surface: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn UpdateSurface(source_surface: *mut c_void, source_rect: *const RECT, destination_surface: *mut c_void, dest_point: *const POINT) -> i32;
        fn UpdateTexture(source_texture: *mut c_void, destination_texture: *mut c_void) -> i32;
        fn GetRenderTargetData(render_target: *mut c_void, dest_surface: *mut c_void) -> i32;
        fn GetFrontBufferData(swap_chain: u32, dest_surface: *mut c_void) -> i32;
        fn StretchRect(source_surface: *mut c_void, source_rect: *const RECT, dest_surface: *mut c_void, dest_rect: *const RECT, filter: D3DTEXTUREFILTERTYPE) -> i32;
        fn ColorFill(surface: *mut c_void, rect: *const RECT, color: u32) -> i32;
        fn CreateOffscreenPlainSurface(width: u32, height: u32, format: D3DFORMAT, pool: D3DPOOL, surface: *mut *mut c_void, shared_handle: *mut usize) -> i32;
        fn SetRenderTarget(render_target_index: u32, render_target: *mut c_void) -> i32;
        fn GetRenderTarget(render_target_index: u32, render_target: *mut *mut c_void) -> i32;
        fn SetDepthStencilSurface(new_z_stencil: *mut c_void) -> i32;
        fn GetDepthStencilSurface(z_stencil_surface: *mut *mut c_void) -> i32;
        fn BeginScene() -> i32;
        fn EndScene() -> i32;
        fn Clear(count: u32, rects: *const D3DRECT, flags: u32, color: u32, z: f32, stencil: u32) -> i32;
        fn SetTransform(state: D3DTRANSFORMSTATETYPE, matrix: *const D3DMATRIX) -> i32;
        fn GetTransform(state: D3DTRANSFORMSTATETYPE, matrix: *mut D3DMATRIX) -> i32;
        fn MultiplyTransform(a0: D3DTRANSFORMSTATETYPE, a1: *const D3DMATRIX) -> i32;
        fn SetViewport(viewport: *const D3DVIEWPORT9) -> i32;
        fn GetViewport(viewport: *mut D3DVIEWPORT9) -> i32;
        fn SetMaterial(material: *const D3DMATERIAL9) -> i32;
        fn GetMaterial(material: *mut D3DMATERIAL9) -> i32;
        fn SetLight(index: u32, a1: *const D3DLIGHT9) -> i32;
        fn GetLight(index: u32, a1: *mut D3DLIGHT9) -> i32;
        fn LightEnable(index: u32, enable: BOOL) -> i32;
        fn GetLightEnable(index: u32, enable: *mut BOOL) -> i32;
        fn SetClipPlane(index: u32, plane: *const f32) -> i32;
        fn GetClipPlane(index: u32, plane: *mut f32) -> i32;
        fn SetRenderState(state: D3DRENDERSTATETYPE, value: u32) -> i32;
        fn GetRenderState(state: D3DRENDERSTATETYPE, value: *mut u32) -> i32;
        fn CreateStateBlock(kind: D3DSTATEBLOCKTYPE, sb: *mut *mut c_void) -> i32;
        fn BeginStateBlock() -> i32;
        fn EndStateBlock(sb: *mut *mut c_void) -> i32;
        fn SetClipStatus(clip_status: *const D3DCLIPSTATUS9) -> i32;
        fn GetClipStatus(clip_status: *mut D3DCLIPSTATUS9) -> i32;
        fn GetTexture(stage: u32, texture: *mut *mut c_void) -> i32;
        fn SetTexture(stage: u32, texture: *mut c_void) -> i32;
        fn GetTextureStageState(stage: u32, kind: D3DTEXTURESTAGESTATETYPE, value: *mut u32) -> i32;
        fn SetTextureStageState(stage: u32, kind: D3DTEXTURESTAGESTATETYPE, value: u32) -> i32;
        fn GetSamplerState(sampler: u32, kind: D3DSAMPLERSTATETYPE, value: *mut u32) -> i32;
        fn SetSamplerState(sampler: u32, kind: D3DSAMPLERSTATETYPE, value: u32) -> i32;
        fn ValidateDevice(num_passes: *mut u32) -> i32;
        fn SetPaletteEntries(palette_number: u32, entries: *const PALETTEENTRY) -> i32;
        fn GetPaletteEntries(palette_number: u32, entries: *mut PALETTEENTRY) -> i32;
        fn SetCurrentTexturePalette(palette_number: u32) -> i32;
        fn GetCurrentTexturePalette(palette_number: *mut u32) -> i32;
        fn SetScissorRect(rect: *const RECT) -> i32;
        fn GetScissorRect(rect: *mut RECT) -> i32;
        fn SetSoftwareVertexProcessing(software: BOOL) -> i32;
        fn GetSoftwareVertexProcessing() -> BOOL;
        fn SetNPatchMode(segments: f32) -> i32;
        fn GetNPatchMode() -> f32;
        fn DrawPrimitive(primitive_type: D3DPRIMITIVETYPE, start_vertex: u32, primitive_count: u32) -> i32;
        fn DrawIndexedPrimitive(a0: D3DPRIMITIVETYPE, base_vertex_index: i32, min_vertex_index: u32, num_vertices: u32, start_index: u32, prim_count: u32) -> i32;
        fn DrawPrimitiveUP(primitive_type: D3DPRIMITIVETYPE, primitive_count: u32, vertex_stream_zero_data: *const c_void, vertex_stream_zero_stride: u32) -> i32;
        fn DrawIndexedPrimitiveUP(primitive_type: D3DPRIMITIVETYPE, min_vertex_index: u32, num_vertices: u32, primitive_count: u32, index_data: *const c_void, index_data_format: D3DFORMAT, vertex_stream_zero_data: *const c_void, vertex_stream_zero_stride: u32) -> i32;
        fn ProcessVertices(src_start_index: u32, dest_index: u32, vertex_count: u32, dest_buffer: *mut c_void, vertex_decl: *mut c_void, flags: u32) -> i32;
        fn CreateVertexDeclaration(vertex_elements: *const D3DVERTEXELEMENT9, decl: *mut *mut c_void) -> i32;
        fn SetVertexDeclaration(decl: *mut c_void) -> i32;
        fn GetVertexDeclaration(decl: *mut *mut c_void) -> i32;
        fn SetFVF(fvf: u32) -> i32;
        fn GetFVF(fvf: *mut u32) -> i32;
        fn CreateVertexShader(function: *const u32, shader: *mut *mut c_void) -> i32;
        fn SetVertexShader(shader: *mut c_void) -> i32;
        fn GetVertexShader(shader: *mut *mut c_void) -> i32;
        fn SetVertexShaderConstantF(start_register: u32, constant_data: *const f32, vector4f_count: u32) -> i32;
        fn GetVertexShaderConstantF(start_register: u32, constant_data: *mut f32, vector4f_count: u32) -> i32;
        fn SetVertexShaderConstantI(start_register: u32, constant_data: *const i32, vector4i_count: u32) -> i32;
        fn GetVertexShaderConstantI(start_register: u32, constant_data: *mut i32, vector4i_count: u32) -> i32;
        fn SetVertexShaderConstantB(start_register: u32, constant_data: *const BOOL, bool_count: u32) -> i32;
        fn GetVertexShaderConstantB(start_register: u32, constant_data: *mut BOOL, bool_count: u32) -> i32;
        fn SetStreamSource(stream_number: u32, stream_data: *mut c_void, offset_in_bytes: u32, stride: u32) -> i32;
        fn GetStreamSource(stream_number: u32, stream_data: *mut *mut c_void, offset_in_bytes: *mut u32, stride: *mut u32) -> i32;
        fn SetStreamSourceFreq(stream_number: u32, setting: u32) -> i32;
        fn GetStreamSourceFreq(stream_number: u32, setting: *mut u32) -> i32;
        fn SetIndices(index_data: *mut c_void) -> i32;
        fn GetIndices(index_data: *mut *mut c_void) -> i32;
        fn CreatePixelShader(function: *const u32, shader: *mut *mut c_void) -> i32;
        fn SetPixelShader(shader: *mut c_void) -> i32;
        fn GetPixelShader(shader: *mut *mut c_void) -> i32;
        fn SetPixelShaderConstantF(start_register: u32, constant_data: *const f32, vector4f_count: u32) -> i32;
        fn GetPixelShaderConstantF(start_register: u32, constant_data: *mut f32, vector4f_count: u32) -> i32;
        fn SetPixelShaderConstantI(start_register: u32, constant_data: *const i32, vector4i_count: u32) -> i32;
        fn GetPixelShaderConstantI(start_register: u32, constant_data: *mut i32, vector4i_count: u32) -> i32;
        fn SetPixelShaderConstantB(start_register: u32, constant_data: *const BOOL, bool_count: u32) -> i32;
        fn GetPixelShaderConstantB(start_register: u32, constant_data: *mut BOOL, bool_count: u32) -> i32;
        fn DrawRectPatch(handle: u32, num_segs: *const f32, rect_patch_info: *const D3DRECTPATCH_INFO) -> i32;
        fn DrawTriPatch(handle: u32, num_segs: *const f32, tri_patch_info: *const D3DTRIPATCH_INFO) -> i32;
        fn DeletePatch(handle: u32) -> i32;
        fn CreateQuery(kind: D3DQUERYTYPE, query: *mut *mut c_void) -> i32;
    }
    IDirect3DStateBlock9: IUnknown = guid("b07c4fe5-310d-4ba8-a23c-4f0f206f218b"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn Capture() -> i32;
        fn Apply() -> i32;
    }
    IDirect3DSwapChain9: IUnknown = guid("794950f2-adfc-458a-905e-10a10b0b503b"); {
        fn Present(source_rect: *const RECT, dest_rect: *const RECT, dest_window_override: usize, dirty_region: *const RGNDATA, flags: u32) -> i32;
        fn GetFrontBufferData(dest_surface: *mut c_void) -> i32;
        fn GetBackBuffer(back_buffer: u32, kind: D3DBACKBUFFER_TYPE, back_buffer_2: *mut *mut c_void) -> i32;
        fn GetRasterStatus(raster_status: *mut D3DRASTER_STATUS) -> i32;
        fn GetDisplayMode(mode: *mut D3DDISPLAYMODE) -> i32;
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn GetPresentParameters(presentation_parameters: *mut D3DPRESENT_PARAMETERS) -> i32;
    }
    IDirect3DResource9: IUnknown = guid("05eec05d-8f7d-4362-b999-d1baf357c704"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn SetPrivateData(refguid: *const Guid, data: *const c_void, size_of_data: u32, flags: u32) -> i32;
        fn GetPrivateData(refguid: *const Guid, data: *mut c_void, size_of_data: *mut u32) -> i32;
        fn FreePrivateData(refguid: *const Guid) -> i32;
        fn SetPriority(priority: u32) -> u32;
        fn GetPriority() -> u32;
        fn PreLoad();
        fn GetType() -> D3DRESOURCETYPE;
    }
    IDirect3DVertexDeclaration9: IUnknown = guid("dd13c59c-36fa-4098-a8fb-c7ed39dc8546"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn GetDeclaration(element: *mut D3DVERTEXELEMENT9, num_elements: *mut u32) -> i32;
    }
    IDirect3DVertexShader9: IUnknown = guid("efc5557e-6265-4613-8a94-43857889eb36"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn GetFunction(a0: *mut c_void, size_of_data: *mut u32) -> i32;
    }
    IDirect3DPixelShader9: IUnknown = guid("6d3bdbdc-5b02-4415-b852-ce5e8bccb289"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn GetFunction(a0: *mut c_void, size_of_data: *mut u32) -> i32;
    }
    IDirect3DBaseTexture9: IDirect3DResource9 = guid("580ca87e-1d3c-4d54-991d-b7d3e3c298ce"); {
        fn SetLOD(lod_new: u32) -> u32;
        fn GetLOD() -> u32;
        fn GetLevelCount() -> u32;
        fn SetAutoGenFilterType(filter_type: D3DTEXTUREFILTERTYPE) -> i32;
        fn GetAutoGenFilterType() -> D3DTEXTUREFILTERTYPE;
        fn GenerateMipSubLevels();
    }
    IDirect3DTexture9: IDirect3DBaseTexture9 = guid("85c31227-3de5-4f00-9b3a-f11ac38c18b5"); {
        fn GetLevelDesc(level: u32, desc: *mut D3DSURFACE_DESC) -> i32;
        fn GetSurfaceLevel(level: u32, surface_level: *mut *mut c_void) -> i32;
        fn LockRect(level: u32, locked_rect: *mut D3DLOCKED_RECT, rect: *const RECT, flags: u32) -> i32;
        fn UnlockRect(level: u32) -> i32;
        fn AddDirtyRect(dirty_rect: *const RECT) -> i32;
    }
    IDirect3DVolumeTexture9: IDirect3DBaseTexture9 = guid("2518526c-e789-4111-a7b9-47ef328d13e6"); {
        fn GetLevelDesc(level: u32, desc: *mut D3DVOLUME_DESC) -> i32;
        fn GetVolumeLevel(level: u32, volume_level: *mut *mut c_void) -> i32;
        fn LockBox(level: u32, locked_volume: *mut D3DLOCKED_BOX, box_: *const D3DBOX, flags: u32) -> i32;
        fn UnlockBox(level: u32) -> i32;
        fn AddDirtyBox(dirty_box: *const D3DBOX) -> i32;
    }
    IDirect3DCubeTexture9: IDirect3DBaseTexture9 = guid("fff32f81-d953-473a-9223-93d652aba93f"); {
        fn GetLevelDesc(level: u32, desc: *mut D3DSURFACE_DESC) -> i32;
        fn GetCubeMapSurface(face_type: D3DCUBEMAP_FACES, level: u32, cube_map_surface: *mut *mut c_void) -> i32;
        fn LockRect(face_type: D3DCUBEMAP_FACES, level: u32, locked_rect: *mut D3DLOCKED_RECT, rect: *const RECT, flags: u32) -> i32;
        fn UnlockRect(face_type: D3DCUBEMAP_FACES, level: u32) -> i32;
        fn AddDirtyRect(face_type: D3DCUBEMAP_FACES, dirty_rect: *const RECT) -> i32;
    }
    IDirect3DVertexBuffer9: IDirect3DResource9 = guid("b64bb1b5-fd70-4df6-bf91-19d0a12455e3"); {
        fn Lock(offset_to_lock: u32, size_to_lock: u32, data: *mut *mut c_void, flags: u32) -> i32;
        fn Unlock() -> i32;
        fn GetDesc(desc: *mut D3DVERTEXBUFFER_DESC) -> i32;
    }
    IDirect3DIndexBuffer9: IDirect3DResource9 = guid("7c9dd65e-d3f7-4529-acee-785830acde35"); {
        fn Lock(offset_to_lock: u32, size_to_lock: u32, data: *mut *mut c_void, flags: u32) -> i32;
        fn Unlock() -> i32;
        fn GetDesc(desc: *mut D3DINDEXBUFFER_DESC) -> i32;
    }
    IDirect3DSurface9: IDirect3DResource9 = guid("0cfbaf3a-9ff6-429a-99b3-a2796af8b89b"); {
        fn GetContainer(riid: *const Guid, container: *mut *mut c_void) -> i32;
        fn GetDesc(desc: *mut D3DSURFACE_DESC) -> i32;
        fn LockRect(locked_rect: *mut D3DLOCKED_RECT, rect: *const RECT, flags: u32) -> i32;
        fn UnlockRect() -> i32;
        fn GetDC(hdc: *mut usize) -> i32;
        fn ReleaseDC(hdc: usize) -> i32;
    }
    IDirect3DVolume9: IUnknown = guid("24f416e6-1f67-4aa7-b88e-d33f6f3128a1"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn SetPrivateData(refguid: *const Guid, data: *const c_void, size_of_data: u32, flags: u32) -> i32;
        fn GetPrivateData(refguid: *const Guid, data: *mut c_void, size_of_data: *mut u32) -> i32;
        fn FreePrivateData(refguid: *const Guid) -> i32;
        fn GetContainer(riid: *const Guid, container: *mut *mut c_void) -> i32;
        fn GetDesc(desc: *mut D3DVOLUME_DESC) -> i32;
        fn LockBox(locked_volume: *mut D3DLOCKED_BOX, box_: *const D3DBOX, flags: u32) -> i32;
        fn UnlockBox() -> i32;
    }
    IDirect3DQuery9: IUnknown = guid("d9771460-a695-4f26-bbd3-27b840b541cc"); {
        fn GetDevice(device: *mut *mut c_void) -> i32;
        fn GetType() -> D3DQUERYTYPE;
        fn GetDataSize() -> u32;
        fn Issue(issue_flags: u32) -> i32;
        fn GetData(data: *mut c_void, size: u32, get_data_flags: u32) -> i32;
    }
    IDirect3D9Ex: IDirect3D9 = guid("02177241-69fc-400c-8ff1-93a44df6861d"); {
        fn GetAdapterModeCountEx(adapter: u32, filter: *const D3DDISPLAYMODEFILTER) -> u32;
        fn EnumAdapterModesEx(adapter: u32, filter: *const D3DDISPLAYMODEFILTER, mode: u32, mode_3: *mut D3DDISPLAYMODEEX) -> i32;
        fn GetAdapterDisplayModeEx(adapter: u32, mode: *mut D3DDISPLAYMODEEX, rotation: *mut D3DDISPLAYROTATION) -> i32;
        fn CreateDeviceEx(adapter: u32, device_type: D3DDEVTYPE, focus_window: usize, behavior_flags: u32, presentation_parameters: *mut D3DPRESENT_PARAMETERS, fullscreen_display_mode: *mut D3DDISPLAYMODEEX, returned_device_interface: *mut *mut c_void) -> i32;
        fn GetAdapterLUID(adapter: u32, luid: *mut LUID) -> i32;
    }
    IDirect3DDevice9Ex: IDirect3DDevice9 = guid("b18b10ce-2649-405a-870f-95f777d4313a"); {
        fn SetConvolutionMonoKernel(width: u32, height: u32, rows: *mut f32, columns: *mut f32) -> i32;
        fn ComposeRects(src: *mut c_void, dst: *mut c_void, src_rect_descs: *mut c_void, num_rects: u32, dst_rect_descs: *mut c_void, operation: D3DCOMPOSERECTSOP, xoffset: i32, yoffset: i32) -> i32;
        fn PresentEx(source_rect: *const RECT, dest_rect: *const RECT, dest_window_override: usize, dirty_region: *const RGNDATA, flags: u32) -> i32;
        fn GetGPUThreadPriority(priority: *mut i32) -> i32;
        fn SetGPUThreadPriority(priority: i32) -> i32;
        fn WaitForVBlank(swap_chain: u32) -> i32;
        fn CheckResourceResidency(resource_array: *mut *mut c_void, num_resources: u32) -> i32;
        fn SetMaximumFrameLatency(max_latency: u32) -> i32;
        fn GetMaximumFrameLatency(max_latency: *mut u32) -> i32;
        fn CheckDeviceState(destination_window: usize) -> i32;
        fn CreateRenderTargetEx(width: u32, height: u32, format: D3DFORMAT, multi_sample: D3DMULTISAMPLE_TYPE, multisample_quality: u32, lockable: BOOL, surface: *mut *mut c_void, shared_handle: *mut usize, usage: u32) -> i32;
        fn CreateOffscreenPlainSurfaceEx(width: u32, height: u32, format: D3DFORMAT, pool: D3DPOOL, surface: *mut *mut c_void, shared_handle: *mut usize, usage: u32) -> i32;
        fn CreateDepthStencilSurfaceEx(width: u32, height: u32, format: D3DFORMAT, multi_sample: D3DMULTISAMPLE_TYPE, multisample_quality: u32, discard: BOOL, surface: *mut *mut c_void, shared_handle: *mut usize, usage: u32) -> i32;
        fn ResetEx(presentation_parameters: *mut D3DPRESENT_PARAMETERS, fullscreen_display_mode: *mut D3DDISPLAYMODEEX) -> i32;
        fn GetDisplayModeEx(swap_chain: u32, mode: *mut D3DDISPLAYMODEEX, rotation: *mut D3DDISPLAYROTATION) -> i32;
    }
    IDirect3DSwapChain9Ex: IDirect3DSwapChain9 = guid("91886caf-1c3d-4d2e-a0ab-3e4c7d8d3303"); {
        fn GetLastPresentCount(last_present_count: *mut u32) -> i32;
        fn GetPresentStats(presentation_statistics: *mut D3DPRESENTSTATS) -> i32;
        fn GetDisplayModeEx(mode: *mut D3DDISPLAYMODEEX, rotation: *mut D3DDISPLAYROTATION) -> i32;
    }
}
