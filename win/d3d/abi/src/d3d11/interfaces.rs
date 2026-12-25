//! Direct3D 11 to 11.4: its interfaces.

use crate::common::{D3D_FEATURE_LEVEL, D3D_PRIMITIVE, D3D_PRIMITIVE_TOPOLOGY};
use crate::dxgi::DXGI_FORMAT;
use crate::interface::{IUnknown, Nothing};
use crate::windows::{BOOL, RECT};
use crate::{Guid, guid};
use super::numbers::*;
use super::structures::*;

interfaces! {
    ID3D11DeviceChild: IUnknown = guid("1841e5c8-16b0-489b-bcc8-44cfb0d5deae"); {
        fn GetDevice(device: *mut *mut c_void);
        fn GetPrivateData(guid: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn SetPrivateData(guid: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(guid: *const Guid, data: *const c_void) -> i32;
    }
    ID3D11DepthStencilState: ID3D11DeviceChild = guid("03823efb-8d8f-4e1c-9aa2-f64bb2cbfdf1"); {
        fn GetDesc(desc: *mut D3D11_DEPTH_STENCIL_DESC);
    }
    ID3D11BlendState: ID3D11DeviceChild = guid("75b68faa-347d-4159-8f45-a0640f01cd9a"); {
        fn GetDesc(desc: *mut D3D11_BLEND_DESC);
    }
    ID3D11RasterizerState: ID3D11DeviceChild = guid("9bb4ab81-ab1a-4d8f-b506-fc04200b6ee7"); {
        fn GetDesc(desc: *mut D3D11_RASTERIZER_DESC);
    }
    ID3D11Resource: ID3D11DeviceChild = guid("dc8e63f3-d12b-4952-b47b-5e45026a862d"); {
        fn GetType(resource_dimension: *mut D3D11_RESOURCE_DIMENSION);
        fn SetEvictionPriority(eviction_priority: u32);
        fn GetEvictionPriority() -> u32;
    }
    ID3D11Buffer: ID3D11Resource = guid("48570b85-d1ee-4fcd-a250-eb350722b037"); {
        fn GetDesc(desc: *mut D3D11_BUFFER_DESC);
    }
    ID3D11Texture1D: ID3D11Resource = guid("f8fb5c27-c6b3-4f75-a4c8-439af2ef564c"); {
        fn GetDesc(desc: *mut D3D11_TEXTURE1D_DESC);
    }
    ID3D11Texture2D: ID3D11Resource = guid("6f15aaf2-d208-4e89-9ab4-489535d34f9c"); {
        fn GetDesc(desc: *mut D3D11_TEXTURE2D_DESC);
    }
    ID3D11Texture3D: ID3D11Resource = guid("037e866e-f56d-4357-a8af-9dabbe6e250e"); {
        fn GetDesc(desc: *mut D3D11_TEXTURE3D_DESC);
    }
    ID3D11View: ID3D11DeviceChild = guid("839d1216-bb2e-412b-b7f4-a9dbebe08ed1"); {
        fn GetResource(resource: *mut *mut c_void);
    }
    ID3D11ShaderResourceView: ID3D11View = guid("b0e06fe0-8192-4e1a-b1ca-36d7414710b2"); {
        fn GetDesc(desc: *mut D3D11_SHADER_RESOURCE_VIEW_DESC);
    }
    ID3D11RenderTargetView: ID3D11View = guid("dfdba067-0b8d-4865-875b-d7b4516cc164"); {
        fn GetDesc(desc: *mut D3D11_RENDER_TARGET_VIEW_DESC);
    }
    ID3D11DepthStencilView: ID3D11View = guid("9fdac92a-1876-48c3-afad-25b94f84a9b6"); {
        fn GetDesc(desc: *mut D3D11_DEPTH_STENCIL_VIEW_DESC);
    }
    ID3D11UnorderedAccessView: ID3D11View = guid("28acf509-7f5c-48f6-8611-f316010a6380"); {
        fn GetDesc(desc: *mut D3D11_UNORDERED_ACCESS_VIEW_DESC);
    }
    ID3D11VertexShader: ID3D11DeviceChild = guid("3b301d64-d678-4289-8897-22f8928b72f3"); {
    }
    ID3D11HullShader: ID3D11DeviceChild = guid("8e5c6061-628a-4c8e-8264-bbe45cb3d5dd"); {
    }
    ID3D11DomainShader: ID3D11DeviceChild = guid("f582c508-0f36-490c-9977-31eece268cfa"); {
    }
    ID3D11GeometryShader: ID3D11DeviceChild = guid("38325b96-effb-4022-ba02-2e795b70275c"); {
    }
    ID3D11PixelShader: ID3D11DeviceChild = guid("ea82e40d-51dc-4f33-93d4-db7c9125ae8c"); {
    }
    ID3D11ComputeShader: ID3D11DeviceChild = guid("4f5b196e-c2bd-495e-bd01-1fded38e4969"); {
    }
    ID3D11InputLayout: ID3D11DeviceChild = guid("e4819ddc-4cf0-4025-bd26-5de82a3e07b7"); {
    }
    ID3D11SamplerState: ID3D11DeviceChild = guid("da6fea51-564c-4487-9810-f0d0f9b4e3a5"); {
        fn GetDesc(desc: *mut D3D11_SAMPLER_DESC);
    }
    ID3D11Asynchronous: ID3D11DeviceChild = guid("4b35d0cd-1e15-4258-9c98-1b1333f6dd3b"); {
        fn GetDataSize() -> u32;
    }
    ID3D11Query: ID3D11Asynchronous = guid("d6c00747-87b7-425e-b84d-44d108560afd"); {
        fn GetDesc(desc: *mut D3D11_QUERY_DESC);
    }
    ID3D11Predicate: ID3D11Query = guid("9eb576dd-9f77-4d86-81aa-8bab5fe490e2"); {
    }
    ID3D11Counter: ID3D11Asynchronous = guid("6e8c49fb-a371-4770-b440-29086022b741"); {
        fn GetDesc(desc: *mut D3D11_COUNTER_DESC);
    }
    ID3D11ClassInstance: ID3D11DeviceChild = guid("a6cd7faa-b0b7-4a2f-9436-8662a65797cb"); {
        fn GetClassLinkage(linkage: *mut *mut c_void);
        fn GetDesc(desc: *mut D3D11_CLASS_INSTANCE_DESC);
        fn GetInstanceName(instance_name: *mut u8, buffer_length: *mut usize);
        fn GetTypeName(type_name: *mut u8, buffer_length: *mut usize);
    }
    ID3D11ClassLinkage: ID3D11DeviceChild = guid("ddf57cba-9543-46e4-a12b-f207a0fe7fed"); {
        fn GetClassInstance(class_instance_name: *const u8, instance_index: u32, instance: *mut *mut c_void) -> i32;
        fn CreateClassInstance(class_type_name: *const u8, constant_buffer_offset: u32, constant_vector_offset: u32, texture_offset: u32, sampler_offset: u32, instance: *mut *mut c_void) -> i32;
    }
    ID3D11CommandList: ID3D11DeviceChild = guid("a24bc4d1-769e-43f7-8013-98ff566c18e2"); {
        fn GetContextFlags() -> u32;
    }
    ID3D11DeviceContext: ID3D11DeviceChild = guid("c0bfa96c-e089-44fb-8eaf-26f8796190da"); {
        fn VSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn PSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn PSSetShader(pixel_shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn PSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn VSSetShader(vertex_shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn DrawIndexed(index_count: u32, start_index_location: u32, base_vertex_location: i32);
        fn Draw(vertex_count: u32, start_vertex_location: u32);
        fn Map(resource: *mut c_void, subresource: u32, map_type: D3D11_MAP, map_flags: u32, mapped_resource: *mut D3D11_MAPPED_SUBRESOURCE) -> i32;
        fn Unmap(resource: *mut c_void, subresource: u32);
        fn PSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn IASetInputLayout(input_layout: *mut c_void);
        fn IASetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: *const *mut c_void, strides: *const u32, offsets: *const u32);
        fn IASetIndexBuffer(index_buffer: *mut c_void, format: DXGI_FORMAT, offset: u32);
        fn DrawIndexedInstanced(index_count_per_instance: u32, instance_count: u32, start_index_location: u32, base_vertex_location: i32, start_instance_location: u32);
        fn DrawInstanced(vertex_count_per_instance: u32, instance_count: u32, start_vertex_location: u32, start_instance_location: u32);
        fn GSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn GSSetShader(shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn IASetPrimitiveTopology(topology: D3D_PRIMITIVE_TOPOLOGY);
        fn VSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn VSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn Begin(asynchronous: *mut c_void);
        fn End(asynchronous: *mut c_void);
        fn GetData(asynchronous: *mut c_void, data: *mut c_void, data_size: u32, get_data_flags: u32) -> i32;
        fn SetPredication(predicate: *mut c_void, predicate_value: BOOL);
        fn GSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn GSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn OMSetRenderTargets(num_views: u32, render_target_views: *const *mut c_void, depth_stencil_view: *mut c_void);
        fn OMSetRenderTargetsAndUnorderedAccessViews(num_rt_vs: u32, render_target_views: *const *mut c_void, depth_stencil_view: *mut c_void, uav_start_slot: u32, num_ua_vs: u32, unordered_access_views: *const *mut c_void, uav_initial_counts: *const u32);
        fn OMSetBlendState(blend_state: *mut c_void, blend_factor: *const f32, sample_mask: u32);
        fn OMSetDepthStencilState(depth_stencil_state: *mut c_void, stencil_ref: u32);
        fn SOSetTargets(num_buffers: u32, so_targets: *const *mut c_void, offsets: *const u32);
        fn DrawAuto();
        fn DrawIndexedInstancedIndirect(buffer_for_args: *mut c_void, aligned_byte_offset_for_args: u32);
        fn DrawInstancedIndirect(buffer_for_args: *mut c_void, aligned_byte_offset_for_args: u32);
        fn Dispatch(thread_group_count_x: u32, thread_group_count_y: u32, thread_group_count_z: u32);
        fn DispatchIndirect(buffer_for_args: *mut c_void, aligned_byte_offset_for_args: u32);
        fn RSSetState(rasterizer_state: *mut c_void);
        fn RSSetViewports(num_viewports: u32, viewports: *const D3D11_VIEWPORT);
        fn RSSetScissorRects(num_rects: u32, rects: *const RECT);
        fn CopySubresourceRegion(dst_resource: *mut c_void, dst_subresource: u32, dst_x: u32, dst_y: u32, dst_z: u32, src_resource: *mut c_void, src_subresource: u32, src_box: *const D3D11_BOX);
        fn CopyResource(dst_resource: *mut c_void, src_resource: *mut c_void);
        fn UpdateSubresource(dst_resource: *mut c_void, dst_subresource: u32, dst_box: *const D3D11_BOX, src_data: *const c_void, src_row_pitch: u32, src_depth_pitch: u32);
        fn CopyStructureCount(dst_buffer: *mut c_void, dst_aligned_byte_offset: u32, src_view: *mut c_void);
        fn ClearRenderTargetView(render_target_view: *mut c_void, color_rgba: *const f32);
        fn ClearUnorderedAccessViewUint(unordered_access_view: *mut c_void, values: *const u32);
        fn ClearUnorderedAccessViewFloat(unordered_access_view: *mut c_void, values: *const f32);
        fn ClearDepthStencilView(depth_stencil_view: *mut c_void, clear_flags: u32, depth: f32, stencil: u8);
        fn GenerateMips(shader_resource_view: *mut c_void);
        fn SetResourceMinLOD(resource: *mut c_void, min_lod: f32);
        fn GetResourceMinLOD(resource: *mut c_void) -> f32;
        fn ResolveSubresource(dst_resource: *mut c_void, dst_subresource: u32, src_resource: *mut c_void, src_subresource: u32, format: DXGI_FORMAT);
        fn ExecuteCommandList(command_list: *mut c_void, restore_context_state: BOOL);
        fn HSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn HSSetShader(hull_shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn HSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn HSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn DSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn DSSetShader(domain_shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn DSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn DSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn CSSetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *const *mut c_void);
        fn CSSetUnorderedAccessViews(start_slot: u32, num_ua_vs: u32, unordered_access_views: *const *mut c_void, uav_initial_counts: *const u32);
        fn CSSetShader(compute_shader: *mut c_void, class_instances: *const *mut c_void, num_class_instances: u32);
        fn CSSetSamplers(start_slot: u32, num_samplers: u32, samplers: *const *mut c_void);
        fn CSSetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void);
        fn VSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn PSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn PSGetShader(pixel_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn PSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn VSGetShader(vertex_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn PSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn IAGetInputLayout(input_layout: *mut *mut c_void);
        fn IAGetVertexBuffers(start_slot: u32, num_buffers: u32, vertex_buffers: *mut *mut c_void, strides: *mut u32, offsets: *mut u32);
        fn IAGetIndexBuffer(index_buffer: *mut *mut c_void, format: *mut DXGI_FORMAT, offset: *mut u32);
        fn GSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn GSGetShader(geometry_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn IAGetPrimitiveTopology(topology: *mut D3D_PRIMITIVE_TOPOLOGY);
        fn VSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn VSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn GetPredication(predicate: *mut *mut c_void, predicate_value: *mut BOOL);
        fn GSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn GSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn OMGetRenderTargets(num_views: u32, render_target_views: *mut *mut c_void, depth_stencil_view: *mut *mut c_void);
        fn OMGetRenderTargetsAndUnorderedAccessViews(num_rt_vs: u32, render_target_views: *mut *mut c_void, depth_stencil_view: *mut *mut c_void, uav_start_slot: u32, num_ua_vs: u32, unordered_access_views: *mut *mut c_void);
        fn OMGetBlendState(blend_state: *mut *mut c_void, blend_factor: *mut f32, sample_mask: *mut u32);
        fn OMGetDepthStencilState(depth_stencil_state: *mut *mut c_void, stencil_ref: *mut u32);
        fn SOGetTargets(num_buffers: u32, so_targets: *mut *mut c_void);
        fn RSGetState(rasterizer_state: *mut *mut c_void);
        fn RSGetViewports(num_viewports: *mut u32, viewports: *mut D3D11_VIEWPORT);
        fn RSGetScissorRects(num_rects: *mut u32, rects: *mut RECT);
        fn HSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn HSGetShader(hull_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn HSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn HSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn DSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn DSGetShader(domain_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn DSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn DSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn CSGetShaderResources(start_slot: u32, num_views: u32, shader_resource_views: *mut *mut c_void);
        fn CSGetUnorderedAccessViews(start_slot: u32, num_ua_vs: u32, unordered_access_views: *mut *mut c_void);
        fn CSGetShader(compute_shader: *mut *mut c_void, class_instances: *mut *mut c_void, num_class_instances: *mut u32);
        fn CSGetSamplers(start_slot: u32, num_samplers: u32, samplers: *mut *mut c_void);
        fn CSGetConstantBuffers(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void);
        fn ClearState();
        fn Flush();
        fn GetType() -> D3D11_DEVICE_CONTEXT_TYPE;
        fn GetContextFlags() -> u32;
        fn FinishCommandList(restore_deferred_context_state: BOOL, command_list: *mut *mut c_void) -> i32;
    }
    ID3D11Device: IUnknown = guid("db6f6ddb-ac77-4e88-8253-819df9bbf140"); {
        fn CreateBuffer(desc: *const D3D11_BUFFER_DESC, initial_data: *const D3D11_SUBRESOURCE_DATA, buffer: *mut *mut c_void) -> i32;
        fn CreateTexture1D(desc: *const D3D11_TEXTURE1D_DESC, initial_data: *const D3D11_SUBRESOURCE_DATA, texture1d: *mut *mut c_void) -> i32;
        fn CreateTexture2D(desc: *const D3D11_TEXTURE2D_DESC, initial_data: *const D3D11_SUBRESOURCE_DATA, texture2d: *mut *mut c_void) -> i32;
        fn CreateTexture3D(desc: *const D3D11_TEXTURE3D_DESC, initial_data: *const D3D11_SUBRESOURCE_DATA, texture3d: *mut *mut c_void) -> i32;
        fn CreateShaderResourceView(resource: *mut c_void, desc: *const D3D11_SHADER_RESOURCE_VIEW_DESC, sr_view: *mut *mut c_void) -> i32;
        fn CreateUnorderedAccessView(resource: *mut c_void, desc: *const D3D11_UNORDERED_ACCESS_VIEW_DESC, ua_view: *mut *mut c_void) -> i32;
        fn CreateRenderTargetView(resource: *mut c_void, desc: *const D3D11_RENDER_TARGET_VIEW_DESC, rt_view: *mut *mut c_void) -> i32;
        fn CreateDepthStencilView(resource: *mut c_void, desc: *const D3D11_DEPTH_STENCIL_VIEW_DESC, depth_stencil_view: *mut *mut c_void) -> i32;
        fn CreateInputLayout(input_element_descs: *const D3D11_INPUT_ELEMENT_DESC, num_elements: u32, shader_bytecode_with_input_signature: *const c_void, bytecode_length: usize, input_layout: *mut *mut c_void) -> i32;
        fn CreateVertexShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, vertex_shader: *mut *mut c_void) -> i32;
        fn CreateGeometryShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, geometry_shader: *mut *mut c_void) -> i32;
        fn CreateGeometryShaderWithStreamOutput(shader_bytecode: *const c_void, bytecode_length: usize, so_declaration: *const D3D11_SO_DECLARATION_ENTRY, num_entries: u32, buffer_strides: *const u32, num_strides: u32, rasterized_stream: u32, class_linkage: *mut c_void, geometry_shader: *mut *mut c_void) -> i32;
        fn CreatePixelShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, pixel_shader: *mut *mut c_void) -> i32;
        fn CreateHullShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, hull_shader: *mut *mut c_void) -> i32;
        fn CreateDomainShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, domain_shader: *mut *mut c_void) -> i32;
        fn CreateComputeShader(shader_bytecode: *const c_void, bytecode_length: usize, class_linkage: *mut c_void, compute_shader: *mut *mut c_void) -> i32;
        fn CreateClassLinkage(linkage: *mut *mut c_void) -> i32;
        fn CreateBlendState(blend_state_desc: *const D3D11_BLEND_DESC, blend_state: *mut *mut c_void) -> i32;
        fn CreateDepthStencilState(depth_stencil_desc: *const D3D11_DEPTH_STENCIL_DESC, depth_stencil_state: *mut *mut c_void) -> i32;
        fn CreateRasterizerState(rasterizer_desc: *const D3D11_RASTERIZER_DESC, rasterizer_state: *mut *mut c_void) -> i32;
        fn CreateSamplerState(sampler_desc: *const D3D11_SAMPLER_DESC, sampler_state: *mut *mut c_void) -> i32;
        fn CreateQuery(query_desc: *const D3D11_QUERY_DESC, query: *mut *mut c_void) -> i32;
        fn CreatePredicate(predicate_desc: *const D3D11_QUERY_DESC, predicate: *mut *mut c_void) -> i32;
        fn CreateCounter(counter_desc: *const D3D11_COUNTER_DESC, counter: *mut *mut c_void) -> i32;
        fn CreateDeferredContext(context_flags: u32, deferred_context: *mut *mut c_void) -> i32;
        fn OpenSharedResource(resource: usize, returned_interface: *const Guid, resource_2: *mut *mut c_void) -> i32;
        fn CheckFormatSupport(format: DXGI_FORMAT, format_support: *mut u32) -> i32;
        fn CheckMultisampleQualityLevels(format: DXGI_FORMAT, sample_count: u32, num_quality_levels: *mut u32) -> i32;
        fn CheckCounterInfo(counter_info: *mut D3D11_COUNTER_INFO);
        fn CheckCounter(desc: *const D3D11_COUNTER_DESC, kind: *mut D3D11_COUNTER_TYPE, active_counters: *mut u32, name: *mut u8, name_length: *mut u32, units: *mut u8, units_length: *mut u32, description: *mut u8, description_length: *mut u32) -> i32;
        fn CheckFeatureSupport(feature: D3D11_FEATURE, feature_support_data: *mut c_void, feature_support_data_size: u32) -> i32;
        fn GetPrivateData(guid: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn SetPrivateData(guid: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(guid: *const Guid, data: *const c_void) -> i32;
        fn GetFeatureLevel() -> D3D_FEATURE_LEVEL;
        fn GetCreationFlags() -> u32;
        fn GetDeviceRemovedReason() -> i32;
        fn GetImmediateContext(immediate_context: *mut *mut c_void);
        fn SetExceptionMode(raise_flags: u32) -> i32;
        fn GetExceptionMode() -> u32;
    }
    ID3D11BlendState1: ID3D11BlendState = guid("cc86fabe-da55-401d-85e7-e3c9de2877e9"); {
        fn GetDesc1(desc: *mut D3D11_BLEND_DESC1);
    }
    ID3D11RasterizerState1: ID3D11RasterizerState = guid("1217d7a6-5039-418c-b042-9cbe256afd6e"); {
        fn GetDesc1(desc: *mut D3D11_RASTERIZER_DESC1);
    }
    ID3DDeviceContextState: ID3D11DeviceChild = guid("5c1e0d8a-7c23-48f9-8c59-a92958ceff11"); {
    }
    ID3D11DeviceContext1: ID3D11DeviceContext = guid("bb2c6faa-b5fb-4082-8e6b-388b8cfa90e1"); {
        fn CopySubresourceRegion1(dst_resource: *mut c_void, dst_subresource: u32, dst_x: u32, dst_y: u32, dst_z: u32, src_resource: *mut c_void, src_subresource: u32, src_box: *const D3D11_BOX, copy_flags: u32);
        fn UpdateSubresource1(dst_resource: *mut c_void, dst_subresource: u32, dst_box: *const D3D11_BOX, src_data: *const c_void, src_row_pitch: u32, src_depth_pitch: u32, copy_flags: u32);
        fn DiscardResource(resource: *mut c_void);
        fn DiscardView(resource_view: *mut c_void);
        fn VSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn HSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn DSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn GSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn PSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn CSSetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *const *mut c_void, first_constant: *const u32, num_constants: *const u32);
        fn VSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn HSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn DSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn GSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn PSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn CSGetConstantBuffers1(start_slot: u32, num_buffers: u32, constant_buffers: *mut *mut c_void, first_constant: *mut u32, num_constants: *mut u32);
        fn SwapDeviceContextState(state: *mut c_void, previous_state: *mut *mut c_void);
        fn ClearView(view: *mut c_void, color: *const f32, rect: *const RECT, num_rects: u32);
        fn DiscardView1(resource_view: *mut c_void, rects: *const RECT, num_rects: u32);
    }
    ID3D11Device1: ID3D11Device = guid("a04bfb29-08ef-43d6-a49c-a9bdbdcbe686"); {
        fn GetImmediateContext1(immediate_context: *mut *mut c_void);
        fn CreateDeferredContext1(context_flags: u32, deferred_context: *mut *mut c_void) -> i32;
        fn CreateBlendState1(blend_state_desc: *const D3D11_BLEND_DESC1, blend_state: *mut *mut c_void) -> i32;
        fn CreateRasterizerState1(rasterizer_desc: *const D3D11_RASTERIZER_DESC1, rasterizer_state: *mut *mut c_void) -> i32;
        fn CreateDeviceContextState(flags: u32, feature_levels: *const D3D_FEATURE_LEVEL, feature_levels_2: u32, sdk_version: u32, emulated_interface: *const Guid, chosen_feature_level: *mut D3D_FEATURE_LEVEL, context_state: *mut *mut c_void) -> i32;
        fn OpenSharedResource1(resource: usize, returned_interface: *const Guid, resource_2: *mut *mut c_void) -> i32;
        fn OpenSharedResourceByName(name: *const u16, desired_access: u32, returned_interface: *const Guid, resource: *mut *mut c_void) -> i32;
    }
    ID3DUserDefinedAnnotation: IUnknown = guid("b2daad8b-03d4-4dbf-95eb-32ab4b63d0ab"); {
        fn BeginEvent(name: *const u16) -> i32;
        fn EndEvent() -> i32;
        fn SetMarker(name: *const u16);
        fn GetStatus() -> BOOL;
    }
    ID3D11DeviceContext2: ID3D11DeviceContext1 = guid("420d5b32-b90c-4da4-bef0-359f6a24a83a"); {
        fn UpdateTileMappings(tiled_resource: *mut c_void, num_tiled_resource_regions: u32, tiled_resource_region_start_coordinates: *const D3D11_TILED_RESOURCE_COORDINATE, tiled_resource_region_sizes: *const D3D11_TILE_REGION_SIZE, tile_pool: *mut c_void, num_ranges: u32, range_flags: *const u32, tile_pool_start_offsets: *const u32, range_tile_counts: *const u32, flags: u32) -> i32;
        fn CopyTileMappings(dest_tiled_resource: *mut c_void, dest_region_start_coordinate: *const D3D11_TILED_RESOURCE_COORDINATE, source_tiled_resource: *mut c_void, source_region_start_coordinate: *const D3D11_TILED_RESOURCE_COORDINATE, tile_region_size: *const D3D11_TILE_REGION_SIZE, flags: u32) -> i32;
        fn CopyTiles(tiled_resource: *mut c_void, tile_region_start_coordinate: *const D3D11_TILED_RESOURCE_COORDINATE, tile_region_size: *const D3D11_TILE_REGION_SIZE, buffer: *mut c_void, buffer_start_offset_in_bytes: u64, flags: u32);
        fn UpdateTiles(dest_tiled_resource: *mut c_void, dest_tile_region_start_coordinate: *const D3D11_TILED_RESOURCE_COORDINATE, dest_tile_region_size: *const D3D11_TILE_REGION_SIZE, source_tile_data: *const c_void, flags: u32);
        fn ResizeTilePool(tile_pool: *mut c_void, new_size_in_bytes: u64) -> i32;
        fn TiledResourceBarrier(tiled_resource_or_view_access_before_barrier: *mut c_void, tiled_resource_or_view_access_after_barrier: *mut c_void);
        fn IsAnnotationEnabled() -> BOOL;
        fn SetMarkerInt(label: *const u16, data: i32);
        fn BeginEventInt(label: *const u16, data: i32);
        fn EndEvent();
    }
    ID3D11Device2: ID3D11Device1 = guid("9d06dffa-d1e5-4d07-83a8-1bb123f2f841"); {
        fn GetImmediateContext2(immediate_context: *mut *mut c_void);
        fn CreateDeferredContext2(context_flags: u32, deferred_context: *mut *mut c_void) -> i32;
        fn GetResourceTiling(tiled_resource: *mut c_void, num_tiles_for_entire_resource: *mut u32, packed_mip_desc: *mut D3D11_PACKED_MIP_DESC, standard_tile_shape_for_non_packed_mips: *mut D3D11_TILE_SHAPE, num_subresource_tilings: *mut u32, first_subresource_tiling_to_get: u32, subresource_tilings_for_non_packed_mips: *mut D3D11_SUBRESOURCE_TILING);
        fn CheckMultisampleQualityLevels1(format: DXGI_FORMAT, sample_count: u32, flags: u32, num_quality_levels: *mut u32) -> i32;
    }
    ID3D11Texture2D1: ID3D11Texture2D = guid("51218251-1e33-4617-9ccb-4d3a4367e7bb"); {
        fn GetDesc1(desc: *mut D3D11_TEXTURE2D_DESC1);
    }
    ID3D11Texture3D1: ID3D11Texture3D = guid("0c711683-2853-4846-9bb0-f3e60639e46a"); {
        fn GetDesc1(desc: *mut D3D11_TEXTURE3D_DESC1);
    }
    ID3D11RasterizerState2: ID3D11RasterizerState1 = guid("6fbd02fb-209f-46c4-b059-2ed15586a6ac"); {
        fn GetDesc2(desc: *mut D3D11_RASTERIZER_DESC2);
    }
    ID3D11ShaderResourceView1: ID3D11ShaderResourceView = guid("91308b87-9040-411d-8c67-c39253ce3802"); {
        fn GetDesc1(desc1: *mut D3D11_SHADER_RESOURCE_VIEW_DESC1);
    }
    ID3D11RenderTargetView1: ID3D11RenderTargetView = guid("ffbe2e23-f011-418a-ac56-5ceed7c5b94b"); {
        fn GetDesc1(desc1: *mut D3D11_RENDER_TARGET_VIEW_DESC1);
    }
    ID3D11UnorderedAccessView1: ID3D11UnorderedAccessView = guid("7b3b6153-a886-4544-ab37-6537c8500403"); {
        fn GetDesc1(desc1: *mut D3D11_UNORDERED_ACCESS_VIEW_DESC1);
    }
    ID3D11Query1: ID3D11Query = guid("631b4766-36dc-461d-8db6-c47e13e60916"); {
        fn GetDesc1(desc1: *mut D3D11_QUERY_DESC1);
    }
    ID3D11DeviceContext3: ID3D11DeviceContext2 = guid("b4e3c01d-e79e-4637-91b2-510e9f4c9b8f"); {
        fn Flush1(context_type: D3D11_CONTEXT_TYPE, event: usize);
        fn SetHardwareProtectionState(hw_protection_enable: BOOL);
        fn GetHardwareProtectionState(hw_protection_enable: *mut BOOL);
    }
    ID3D11Fence: ID3D11DeviceChild = guid("affde9d1-1df7-4bb7-8a34-0f46251dab80"); {
        fn CreateSharedHandle(attributes: *const c_void, access: u32, name: *const u16, handle: *mut usize) -> i32;
        fn GetCompletedValue() -> u64;
        fn SetEventOnCompletion(value: u64, event: usize) -> i32;
    }
    ID3D11DeviceContext4: ID3D11DeviceContext3 = guid("917600da-f58c-4c33-98d8-3e15b390fa24"); {
        fn Signal(fence: *mut c_void, value: u64) -> i32;
        fn Wait(fence: *mut c_void, value: u64) -> i32;
    }
    ID3D11Device3: ID3D11Device2 = guid("a05c8c37-d2c6-4732-b3a0-9ce0b0dc9ae6"); {
        fn CreateTexture2D1(desc1: *const D3D11_TEXTURE2D_DESC1, initial_data: *const D3D11_SUBRESOURCE_DATA, texture2d: *mut *mut c_void) -> i32;
        fn CreateTexture3D1(desc1: *const D3D11_TEXTURE3D_DESC1, initial_data: *const D3D11_SUBRESOURCE_DATA, texture3d: *mut *mut c_void) -> i32;
        fn CreateRasterizerState2(rasterizer_desc: *const D3D11_RASTERIZER_DESC2, rasterizer_state: *mut *mut c_void) -> i32;
        fn CreateShaderResourceView1(resource: *mut c_void, desc1: *const D3D11_SHADER_RESOURCE_VIEW_DESC1, sr_view1: *mut *mut c_void) -> i32;
        fn CreateUnorderedAccessView1(resource: *mut c_void, desc1: *const D3D11_UNORDERED_ACCESS_VIEW_DESC1, ua_view1: *mut *mut c_void) -> i32;
        fn CreateRenderTargetView1(resource: *mut c_void, desc1: *const D3D11_RENDER_TARGET_VIEW_DESC1, rt_view1: *mut *mut c_void) -> i32;
        fn CreateQuery1(query_desc1: *const D3D11_QUERY_DESC1, query1: *mut *mut c_void) -> i32;
        fn GetImmediateContext3(immediate_context: *mut *mut c_void);
        fn CreateDeferredContext3(context_flags: u32, deferred_context: *mut *mut c_void) -> i32;
        fn WriteToSubresource(dst_resource: *mut c_void, dst_subresource: u32, dst_box: *const D3D11_BOX, src_data: *const c_void, src_row_pitch: u32, src_depth_pitch: u32);
        fn ReadFromSubresource(dst_data: *mut c_void, dst_row_pitch: u32, dst_depth_pitch: u32, src_resource: *mut c_void, src_subresource: u32, src_box: *const D3D11_BOX);
    }
    ID3D11Device4: ID3D11Device3 = guid("8992ab71-02e6-4b8d-ba48-b056dcda42c4"); {
        fn RegisterDeviceRemovedEvent(event: usize, cookie: *mut u32) -> i32;
        fn UnregisterDeviceRemoved(cookie: u32);
    }
    ID3D11Device5: ID3D11Device4 = guid("8ffde202-a0e7-45df-9e01-e837801b5ea0"); {
        fn OpenSharedFence(fence: usize, returned_interface: *const Guid, fence_2: *mut *mut c_void) -> i32;
        fn CreateFence(initial_value: u64, flags: D3D11_FENCE_FLAG, returned_interface: *const Guid, fence: *mut *mut c_void) -> i32;
    }
    ID3D11Multithread: IUnknown = guid("9b7e4e00-342c-4106-a19f-4f2704f689f0"); {
        fn Enter();
        fn Leave();
        fn SetMultithreadProtected(mt_protect: BOOL) -> BOOL;
        fn GetMultithreadProtected() -> BOOL;
    }
    ID3D11ShaderReflectionType: Nothing = guid("6e6ffa6a-9bae-4613-a51e-91652d508c21"); {
        fn GetDesc(desc: *mut D3D11_SHADER_TYPE_DESC) -> i32;
        fn GetMemberTypeByIndex(index: u32) -> *mut c_void;
        fn GetMemberTypeByName(name: *const u8) -> *mut c_void;
        fn GetMemberTypeName(index: u32) -> *const u8;
        fn IsEqual(kind: *mut c_void) -> i32;
        fn GetSubType() -> *mut c_void;
        fn GetBaseClass() -> *mut c_void;
        fn GetNumInterfaces() -> u32;
        fn GetInterfaceByIndex(index: u32) -> *mut c_void;
        fn IsOfType(kind: *mut c_void) -> i32;
        fn ImplementsInterface(base: *mut c_void) -> i32;
    }
    ID3D11ShaderReflectionVariable: Nothing = guid("51f23923-f3e5-4bd1-91cb-606177d8db4c"); {
        fn GetDesc(desc: *mut D3D11_SHADER_VARIABLE_DESC) -> i32;
        fn GetType() -> *mut c_void;
        fn GetBuffer() -> *mut c_void;
        fn GetInterfaceSlot(array_index: u32) -> u32;
    }
    ID3D11ShaderReflectionConstantBuffer: Nothing = guid("eb62d63d-93dd-4318-8ae8-c6f83ad371b8"); {
        fn GetDesc(desc: *mut D3D11_SHADER_BUFFER_DESC) -> i32;
        fn GetVariableByIndex(index: u32) -> *mut c_void;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
    }
    ID3D11ShaderReflection: IUnknown = guid("8d536ca1-0cca-4956-a837-786963755584"); {
        fn GetDesc(desc: *mut D3D11_SHADER_DESC) -> i32;
        fn GetConstantBufferByIndex(index: u32) -> *mut c_void;
        fn GetConstantBufferByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDesc(resource_index: u32, desc: *mut D3D11_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetInputParameterDesc(parameter_index: u32, desc: *mut D3D11_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetOutputParameterDesc(parameter_index: u32, desc: *mut D3D11_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetPatchConstantParameterDesc(parameter_index: u32, desc: *mut D3D11_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDescByName(name: *const u8, desc: *mut D3D11_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetMovInstructionCount() -> u32;
        fn GetMovcInstructionCount() -> u32;
        fn GetConversionInstructionCount() -> u32;
        fn GetBitwiseInstructionCount() -> u32;
        fn GetGSInputPrimitive() -> D3D_PRIMITIVE;
        fn IsSampleFrequencyShader() -> BOOL;
        fn GetNumInterfaceSlots() -> u32;
        fn GetMinFeatureLevel(level: *mut D3D_FEATURE_LEVEL) -> i32;
        fn GetThreadGroupSize(size_x: *mut u32, size_y: *mut u32, size_z: *mut u32) -> u32;
        fn GetRequiresFlags() -> u64;
    }
}
