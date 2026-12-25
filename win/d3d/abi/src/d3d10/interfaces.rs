//! Direct3D 10 and 10.1: its interfaces.

use crate::common::{D3D_PRIMITIVE, D3D_PRIMITIVE_TOPOLOGY};
use crate::dxgi::DXGI_FORMAT;
use crate::interface::{IUnknown, Nothing};
use crate::windows::{BOOL, RECT};
use crate::{Guid, guid};
use super::numbers::*;
use super::structures::*;

interfaces! {
    ID3D10DeviceChild: IUnknown = guid("9b7e4c00-342c-4106-a19f-4f2704f689f0"); {
        fn GetDevice(device: *mut *mut c_void);
        fn GetPrivateData(guid: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn SetPrivateData(guid: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(guid: *const Guid, data: *const c_void) -> i32;
    }
    ID3D10DepthStencilState: ID3D10DeviceChild = guid("2b4b1cc8-a4ad-41f8-8322-ca86fc3ec675"); {
        fn GetDesc(desc: *mut D3D10_DEPTH_STENCIL_DESC);
    }
    ID3D10BlendState: ID3D10DeviceChild = guid("edad8d19-8a35-4d6d-8566-2ea276cde161"); {
        fn GetDesc(desc: *mut D3D10_BLEND_DESC);
    }
    ID3D10RasterizerState: ID3D10DeviceChild = guid("a2a07292-89af-4345-be2e-c53d9fbb6e9f"); {
        fn GetDesc(desc: *mut D3D10_RASTERIZER_DESC);
    }
    ID3D10Resource: ID3D10DeviceChild = guid("9b7e4c01-342c-4106-a19f-4f2704f689f0"); {
        fn GetType(kind: *mut D3D10_RESOURCE_DIMENSION);
        fn SetEvictionPriority(eviction_priority: u32);
        fn GetEvictionPriority() -> u32;
    }
    ID3D10Buffer: ID3D10Resource = guid("9b7e4c02-342c-4106-a19f-4f2704f689f0"); {
        fn Map(map_type: D3D10_MAP, map_flags: u32, data: *mut *mut c_void) -> i32;
        fn Unmap();
        fn GetDesc(desc: *mut D3D10_BUFFER_DESC);
    }
    ID3D10Texture1D: ID3D10Resource = guid("9b7e4c03-342c-4106-a19f-4f2704f689f0"); {
        fn Map(subresource: u32, map_type: D3D10_MAP, map_flags: u32, data: *mut *mut c_void) -> i32;
        fn Unmap(subresource: u32);
        fn GetDesc(desc: *mut D3D10_TEXTURE1D_DESC);
    }
    ID3D10Texture2D: ID3D10Resource = guid("9b7e4c04-342c-4106-a19f-4f2704f689f0"); {
        fn Map(subresource: u32, map_type: D3D10_MAP, map_flags: u32, mapped_tex2d: *mut D3D10_MAPPED_TEXTURE2D) -> i32;
        fn Unmap(subresource: u32);
        fn GetDesc(desc: *mut D3D10_TEXTURE2D_DESC);
    }
    ID3D10Texture3D: ID3D10Resource = guid("9b7e4c05-342c-4106-a19f-4f2704f689f0"); {
        fn Map(subresource: u32, map_type: D3D10_MAP, map_flags: u32, mapped_tex3d: *mut D3D10_MAPPED_TEXTURE3D) -> i32;
        fn Unmap(subresource: u32);
        fn GetDesc(desc: *mut D3D10_TEXTURE3D_DESC);
    }
    ID3D10View: ID3D10DeviceChild = guid("c902b03f-60a7-49ba-9936-2a3ab37a7e33"); {
        fn GetResource(resource: *mut *mut c_void);
    }
    ID3D10ShaderResourceView: ID3D10View = guid("9b7e4c07-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_SHADER_RESOURCE_VIEW_DESC);
    }
    ID3D10RenderTargetView: ID3D10View = guid("9b7e4c08-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_RENDER_TARGET_VIEW_DESC);
    }
    ID3D10DepthStencilView: ID3D10View = guid("9b7e4c09-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_DEPTH_STENCIL_VIEW_DESC);
    }
    ID3D10VertexShader: ID3D10DeviceChild = guid("9b7e4c0a-342c-4106-a19f-4f2704f689f0"); {
    }
    ID3D10GeometryShader: ID3D10DeviceChild = guid("6316be88-54cd-4040-ab44-20461bc81f68"); {
    }
    ID3D10PixelShader: ID3D10DeviceChild = guid("4968b601-9d00-4cde-8346-8e7f675819b6"); {
    }
    ID3D10InputLayout: ID3D10DeviceChild = guid("9b7e4c0b-342c-4106-a19f-4f2704f689f0"); {
    }
    ID3D10SamplerState: ID3D10DeviceChild = guid("9b7e4c0c-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_SAMPLER_DESC);
    }
    ID3D10Asynchronous: ID3D10DeviceChild = guid("9b7e4c0d-342c-4106-a19f-4f2704f689f0"); {
        fn Begin();
        fn End();
        fn GetData(data: *mut c_void, data_size: u32, get_data_flags: u32) -> i32;
        fn GetDataSize() -> u32;
    }
    ID3D10Query: ID3D10Asynchronous = guid("9b7e4c0e-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_QUERY_DESC);
    }
    ID3D10Predicate: ID3D10Query = guid("9b7e4c10-342c-4106-a19f-4f2704f689f0"); {
    }
    ID3D10Counter: ID3D10Asynchronous = guid("9b7e4c11-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc(desc: *mut D3D10_COUNTER_DESC);
    }
    ID3D10Device: IUnknown = guid("9b7e4c0f-342c-4106-a19f-4f2704f689f0"); {
        fn VSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn PSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn PSSetShader(pixel_shader: *mut c_void);
        fn PSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn VSSetShader(vertex_shader: *mut c_void);
        fn DrawIndexed(index_count: u32, start_index_location: u32, base_vertex_location: i32);
        fn Draw(vertex_count: u32, start_vertex_location: u32);
        fn PSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn IASetInputLayout(input_layout: *mut c_void);
        fn IASetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: *const *mut c_void, strides: *const u32, offsets: *const u32);
        fn IASetIndexBuffer(index_buffer: *mut c_void, format: DXGI_FORMAT, offset: u32);
        fn DrawIndexedInstanced(index_count_per_instance: u32, instance_count: u32, start_index_location: u32, base_vertex_location: i32, start_instance_location: u32);
        fn DrawInstanced(vertex_count_per_instance: u32, instance_count: u32, start_vertex_location: u32, start_instance_location: u32);
        fn GSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn GSSetShader(shader: *mut c_void);
        fn IASetPrimitiveTopology(topology: D3D_PRIMITIVE_TOPOLOGY);
        fn VSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn VSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn SetPredication(predicate: *mut c_void, predicate_value: BOOL);
        fn GSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn GSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn OMSetRenderTargets(num_views: u32, render_target_views: *const *mut c_void, depth_stencil_view: *mut c_void);
        fn OMSetBlendState(blend_state: *mut c_void, blend_factor: *const f32, sample_mask: u32);
        fn OMSetDepthStencilState(depth_stencil_state: *mut c_void, stencil_ref: u32);
        fn SOSetTargets(num_buffers: u32, so_targets: *const *mut c_void, offsets: *const u32);
        fn DrawAuto();
        fn RSSetState(rasterizer_state: *mut c_void);
        fn RSSetViewports(num_viewports: u32, viewports: *const D3D10_VIEWPORT);
        fn RSSetScissorRects(num_rects: u32, rects: *const RECT);
        fn CopySubresourceRegion(dst_resource: *mut c_void, dst_subresource: u32, dst_x: u32, dst_y: u32, dst_z: u32, src_resource: *mut c_void, src_subresource: u32, src_box: *const D3D10_BOX);
        fn CopyResource(dst_resource: *mut c_void, src_resource: *mut c_void);
        fn UpdateSubresource(dst_resource: *mut c_void, dst_subresource: u32, dst_box: *const D3D10_BOX, src_data: *const c_void, src_row_pitch: u32, src_depth_pitch: u32);
        fn ClearRenderTargetView(render_target_view: *mut c_void, color_rgba: *const f32);
        fn ClearDepthStencilView(depth_stencil_view: *mut c_void, clear_flags: u32, depth: f32, stencil: u8);
        fn GenerateMips(shader_resource_view: *mut c_void);
        fn ResolveSubresource(dst_resource: *mut c_void, dst_subresource: u32, src_resource: *mut c_void, src_subresource: u32, format: DXGI_FORMAT);
        fn VSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn PSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn PSGetShader(pixel_shader: *mut *mut c_void);
        fn PSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn VSGetShader(vertex_shader: *mut *mut c_void);
        fn PSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn IAGetInputLayout(input_layout: *mut *mut c_void);
        fn IAGetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: *mut *mut c_void, strides: *mut u32, offsets: *mut u32);
        fn IAGetIndexBuffer(index_buffer: *mut *mut c_void, format: *mut DXGI_FORMAT, offset: *mut u32);
        fn GSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn GSGetShader(geometry_shader: *mut *mut c_void);
        fn IAGetPrimitiveTopology(topology: *mut D3D_PRIMITIVE_TOPOLOGY);
        fn VSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn VSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn GetPredication(predicate: *mut *mut c_void, predicate_value: *mut BOOL);
        fn GSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn GSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn OMGetRenderTargets(num_views: u32, render_target_views: *mut *mut c_void, depth_stencil_view: *mut *mut c_void);
        fn OMGetBlendState(blend_state: *mut *mut c_void, blend_factor: *mut f32, sample_mask: *mut u32);
        fn OMGetDepthStencilState(depth_stencil_state: *mut *mut c_void, stencil_ref: *mut u32);
        fn SOGetTargets(num_buffers: u32, so_targets: *mut *mut c_void, offsets: *mut u32);
        fn RSGetState(rasterizer_state: *mut *mut c_void);
        fn RSGetViewports(num_viewports: *mut u32, viewports: *mut D3D10_VIEWPORT);
        fn RSGetScissorRects(num_rects: *mut u32, rects: *mut RECT);
        fn GetDeviceRemovedReason() -> i32;
        fn SetExceptionMode(raise_flags: u32) -> i32;
        fn GetExceptionMode() -> u32;
        fn GetPrivateData(guid: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn SetPrivateData(guid: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(guid: *const Guid, data: *const c_void) -> i32;
        fn ClearState();
        fn Flush();
        fn CreateBuffer(desc: *const D3D10_BUFFER_DESC, initial_data: *const D3D10_SUBRESOURCE_DATA, buffer: *mut *mut c_void) -> i32;
        fn CreateTexture1D(desc: *const D3D10_TEXTURE1D_DESC, initial_data: *const D3D10_SUBRESOURCE_DATA, texture1d: *mut *mut c_void) -> i32;
        fn CreateTexture2D(desc: *const D3D10_TEXTURE2D_DESC, initial_data: *const D3D10_SUBRESOURCE_DATA, texture2d: *mut *mut c_void) -> i32;
        fn CreateTexture3D(desc: *const D3D10_TEXTURE3D_DESC, initial_data: *const D3D10_SUBRESOURCE_DATA, texture3d: *mut *mut c_void) -> i32;
        fn CreateShaderResourceView(resource: *mut c_void, desc: *const D3D10_SHADER_RESOURCE_VIEW_DESC, sr_view: *mut *mut c_void) -> i32;
        fn CreateRenderTargetView(resource: *mut c_void, desc: *const D3D10_RENDER_TARGET_VIEW_DESC, rt_view: *mut *mut c_void) -> i32;
        fn CreateDepthStencilView(resource: *mut c_void, desc: *const D3D10_DEPTH_STENCIL_VIEW_DESC, depth_stencil_view: *mut *mut c_void) -> i32;
        fn CreateInputLayout(input_element_descs: *const D3D10_INPUT_ELEMENT_DESC, num_elements: u32, shader_bytecode_with_input_signature: *const c_void, bytecode_length: usize, input_layout: *mut *mut c_void) -> i32;
        fn CreateVertexShader(shader_bytecode: *const c_void, bytecode_length: usize, vertex_shader: *mut *mut c_void) -> i32;
        fn CreateGeometryShader(shader_bytecode: *const c_void, bytecode_length: usize, geometry_shader: *mut *mut c_void) -> i32;
        fn CreateGeometryShaderWithStreamOutput(shader_bytecode: *const c_void, bytecode_length: usize, so_declaration: *const D3D10_SO_DECLARATION_ENTRY, num_entries: u32, output_stream_stride: u32, geometry_shader: *mut *mut c_void) -> i32;
        fn CreatePixelShader(shader_bytecode: *const c_void, bytecode_length: usize, pixel_shader: *mut *mut c_void) -> i32;
        fn CreateBlendState(blend_state_desc: *const D3D10_BLEND_DESC, blend_state: *mut *mut c_void) -> i32;
        fn CreateDepthStencilState(depth_stencil_desc: *const D3D10_DEPTH_STENCIL_DESC, depth_stencil_state: *mut *mut c_void) -> i32;
        fn CreateRasterizerState(rasterizer_desc: *const D3D10_RASTERIZER_DESC, rasterizer_state: *mut *mut c_void) -> i32;
        fn CreateSamplerState(sampler_desc: *const D3D10_SAMPLER_DESC, sampler_state: *mut *mut c_void) -> i32;
        fn CreateQuery(query_desc: *const D3D10_QUERY_DESC, query: *mut *mut c_void) -> i32;
        fn CreatePredicate(predicate_desc: *const D3D10_QUERY_DESC, predicate: *mut *mut c_void) -> i32;
        fn CreateCounter(counter_desc: *const D3D10_COUNTER_DESC, counter: *mut *mut c_void) -> i32;
        fn CheckFormatSupport(format: DXGI_FORMAT, format_support: *mut u32) -> i32;
        fn CheckMultisampleQualityLevels(format: DXGI_FORMAT, sample_count: u32, num_quality_levels: *mut u32) -> i32;
        fn CheckCounterInfo(counter_info: *mut D3D10_COUNTER_INFO);
        fn CheckCounter(desc: *const D3D10_COUNTER_DESC, kind: *mut D3D10_COUNTER_TYPE, active_counters: *mut u32, name: *mut u8, name_length: *mut u32, units: *mut u8, units_length: *mut u32, description: *mut u8, description_length: *mut u32) -> i32;
        fn GetCreationFlags() -> u32;
        fn OpenSharedResource(resource: usize, returned_interface: *const Guid, resource_2: *mut *mut c_void) -> i32;
        fn SetTextFilterSize(width: u32, height: u32);
        fn GetTextFilterSize(width: *mut u32, height: *mut u32);
    }
    ID3D10Multithread: IUnknown = guid("9b7e4e00-342c-4106-a19f-4f2704f689f0"); {
        fn Enter();
        fn Leave();
        fn SetMultithreadProtected(mt_protect: BOOL) -> BOOL;
        fn GetMultithreadProtected() -> BOOL;
    }
    ID3D10ShaderReflectionType: Nothing = guid("c530ad7d-9b16-4395-a979-ba2ecff83add"); {
        fn GetDesc(desc: *mut D3D10_SHADER_TYPE_DESC) -> i32;
        fn GetMemberTypeByIndex(index: u32) -> *mut c_void;
        fn GetMemberTypeByName(name: *const u8) -> *mut c_void;
        fn GetMemberTypeName(index: u32) -> *const u8;
    }
    ID3D10ShaderReflectionVariable: Nothing = guid("1bf63c95-2650-405d-99c1-3636bd1da0a1"); {
        fn GetDesc(desc: *mut D3D10_SHADER_VARIABLE_DESC) -> i32;
        fn GetType() -> *mut c_void;
    }
    ID3D10ShaderReflectionConstantBuffer: Nothing = guid("66c66a94-dddd-4b62-a66a-f0da33c2b4d0"); {
        fn GetDesc(desc: *mut D3D10_SHADER_BUFFER_DESC) -> i32;
        fn GetVariableByIndex(index: u32) -> *mut c_void;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
    }
    ID3D10ShaderReflection: IUnknown = guid("d40e20b6-f8f7-42ad-ab20-4baf8f15dfaa"); {
        fn GetDesc(desc: *mut D3D10_SHADER_DESC) -> i32;
        fn GetConstantBufferByIndex(index: u32) -> *mut c_void;
        fn GetConstantBufferByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDesc(resource_index: u32, desc: *mut D3D10_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetInputParameterDesc(parameter_index: u32, desc: *mut D3D10_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetOutputParameterDesc(parameter_index: u32, desc: *mut D3D10_SIGNATURE_PARAMETER_DESC) -> i32;
    }
    ID3D10BlendState1: ID3D10BlendState = guid("edad8d99-8a35-4d6d-8566-2ea276cde161"); {
        fn GetDesc1(desc: *mut D3D10_BLEND_DESC1);
    }
    ID3D10ShaderResourceView1: ID3D10ShaderResourceView = guid("9b7e4c87-342c-4106-a19f-4f2704f689f0"); {
        fn GetDesc1(desc: *mut D3D10_SHADER_RESOURCE_VIEW_DESC1);
    }
    ID3D10Device1: ID3D10Device = guid("9b7e4c8f-342c-4106-a19f-4f2704f689f0"); {
        fn CreateShaderResourceView1(resource: *mut c_void, desc: *const D3D10_SHADER_RESOURCE_VIEW_DESC1, sr_view: *mut *mut c_void) -> i32;
        fn CreateBlendState1(blend_state_desc: *const D3D10_BLEND_DESC1, blend_state: *mut *mut c_void) -> i32;
        fn GetFeatureLevel() -> D3D10_FEATURE_LEVEL1;
    }
    ID3D10ShaderReflection1: IUnknown = guid("c3457783-a846-47ce-9520-cea6f66e7447"); {
        fn GetDesc(desc: *mut D3D10_SHADER_DESC) -> i32;
        fn GetConstantBufferByIndex(index: u32) -> *mut c_void;
        fn GetConstantBufferByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDesc(resource_index: u32, desc: *mut D3D10_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetInputParameterDesc(parameter_index: u32, desc: *mut D3D10_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetOutputParameterDesc(parameter_index: u32, desc: *mut D3D10_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDescByName(name: *const u8, desc: *mut D3D10_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetMovInstructionCount(count: *mut u32) -> i32;
        fn GetMovcInstructionCount(count: *mut u32) -> i32;
        fn GetConversionInstructionCount(count: *mut u32) -> i32;
        fn GetBitwiseInstructionCount(count: *mut u32) -> i32;
        fn GetGSInputPrimitive(prim: *mut D3D_PRIMITIVE) -> i32;
        fn IsLevel9Shader(level9_shader: *mut BOOL) -> i32;
        fn IsSampleFrequencyShader(sample_frequency: *mut BOOL) -> i32;
    }
}
