//! Direct3D 12: its interfaces.

use crate::common::{D3D_FEATURE_LEVEL, D3D_PRIMITIVE, D3D_PRIMITIVE_TOPOLOGY, D3D_ROOT_SIGNATURE_VERSION};
use crate::dxgi::DXGI_FORMAT;
use crate::interface::{IUnknown, Nothing};
use crate::windows::{BOOL, LUID, RECT};
use crate::{Guid, guid};
use super::numbers::*;
use super::structures::*;

interfaces! {
    ID3D12Object: IUnknown = guid("c4fec28f-7966-4e95-9f94-f431cb56c3b8"); {
        fn GetPrivateData(guid: *const Guid, data_size: *mut u32, data: *mut c_void) -> i32;
        fn SetPrivateData(guid: *const Guid, data_size: u32, data: *const c_void) -> i32;
        fn SetPrivateDataInterface(guid: *const Guid, data: *const c_void) -> i32;
        fn SetName(name: *const u16) -> i32;
    }
    ID3D12DeviceChild: ID3D12Object = guid("905db94b-a00c-4140-9df5-2b64ca9ea357"); {
        fn GetDevice(riid: *const Guid, device: *mut *mut c_void) -> i32;
    }
    ID3D12RootSignature: ID3D12DeviceChild = guid("c54a6b66-72df-4ee8-8be5-a946a1429214"); {
    }
    ID3D12RootSignatureDeserializer: IUnknown = guid("34ab647b-3cc8-46ac-841b-c0965645c046"); {
        fn GetRootSignatureDesc() -> *const D3D12_ROOT_SIGNATURE_DESC;
    }
    ID3D12VersionedRootSignatureDeserializer: IUnknown = guid("7f91ce67-090c-4bb7-b78e-ed8ff2e31da0"); {
        fn GetRootSignatureDescAtVersion(convert_to_version: D3D_ROOT_SIGNATURE_VERSION, desc: *mut *const D3D12_VERSIONED_ROOT_SIGNATURE_DESC) -> i32;
        fn GetUnconvertedRootSignatureDesc() -> *const D3D12_VERSIONED_ROOT_SIGNATURE_DESC;
    }
    ID3D12Pageable: ID3D12DeviceChild = guid("63ee58fb-1268-4835-86da-f008ce62f0d6"); {
    }
    ID3D12Heap: ID3D12Pageable = guid("6b3b2502-6e51-45b3-90ee-9884265e8df3"); {
        fn GetDesc() => D3D12_HEAP_DESC;
    }
    ID3D12Resource: ID3D12Pageable = guid("696442be-a72e-4059-bc79-5b5c98040fad"); {
        fn Map(subresource: u32, read_range: *const D3D12_RANGE, data: *mut *mut c_void) -> i32;
        fn Unmap(subresource: u32, written_range: *const D3D12_RANGE);
        fn GetDesc() => D3D12_RESOURCE_DESC;
        fn GetGPUVirtualAddress() -> u64;
        fn WriteToSubresource(dst_subresource: u32, dst_box: *const D3D12_BOX, src_data: *const c_void, src_row_pitch: u32, src_depth_pitch: u32) -> i32;
        fn ReadFromSubresource(dst_data: *mut c_void, dst_row_pitch: u32, dst_depth_pitch: u32, src_subresource: u32, src_box: *const D3D12_BOX) -> i32;
        fn GetHeapProperties(heap_properties: *mut D3D12_HEAP_PROPERTIES, heap_flags: *mut D3D12_HEAP_FLAGS) -> i32;
    }
    ID3D12CommandAllocator: ID3D12Pageable = guid("6102dee4-af59-4b09-b999-b44d73f09b24"); {
        fn Reset() -> i32;
    }
    ID3D12Fence: ID3D12Pageable = guid("0a753dcf-c4d8-4b91-adf6-be5a60d95a76"); {
        fn GetCompletedValue() -> u64;
        fn SetEventOnCompletion(value: u64, event: usize) -> i32;
        fn Signal(value: u64) -> i32;
    }
    ID3D12Fence1: ID3D12Fence = guid("433685fe-e22b-4ca0-a8db-b5b4f4dd0e4a"); {
        fn GetCreationFlags() -> D3D12_FENCE_FLAGS;
    }
    ID3D12PipelineState: ID3D12Pageable = guid("765a30f3-f624-4c6f-a828-ace948622445"); {
        fn GetCachedBlob(blob: *mut *mut c_void) -> i32;
    }
    ID3D12DescriptorHeap: ID3D12Pageable = guid("8efb471d-616c-4f49-90f7-127bb763fa51"); {
        fn GetDesc() => D3D12_DESCRIPTOR_HEAP_DESC;
        fn GetCPUDescriptorHandleForHeapStart() => D3D12_CPU_DESCRIPTOR_HANDLE;
        fn GetGPUDescriptorHandleForHeapStart() => D3D12_GPU_DESCRIPTOR_HANDLE;
    }
    ID3D12QueryHeap: ID3D12Pageable = guid("0d9658ae-ed45-469e-a61d-970ec583cab4"); {
    }
    ID3D12CommandSignature: ID3D12Pageable = guid("c36a797c-ec80-4f0a-8985-a7b2475082d1"); {
    }
    ID3D12CommandList: ID3D12DeviceChild = guid("7116d91c-e7e4-47ce-b8c6-ec8168f437e5"); {
        fn GetType() -> D3D12_COMMAND_LIST_TYPE;
    }
    ID3D12GraphicsCommandList: ID3D12CommandList = guid("5b160d0f-ac1b-4185-8ba8-b3ae42a5a455"); {
        fn Close() -> i32;
        fn Reset(allocator: *mut c_void, initial_state: *mut c_void) -> i32;
        fn ClearState(pipeline_state: *mut c_void);
        fn DrawInstanced(vertex_count_per_instance: u32, instance_count: u32, start_vertex_location: u32, start_instance_location: u32);
        fn DrawIndexedInstanced(index_count_per_instance: u32, instance_count: u32, start_index_location: u32, base_vertex_location: i32, start_instance_location: u32);
        fn Dispatch(thread_group_count_x: u32, thread_group_count_y: u32, thread_group_count_z: u32);
        fn CopyBufferRegion(dst_buffer: *mut c_void, dst_offset: u64, src_buffer: *mut c_void, src_offset: u64, num_bytes: u64);
        fn CopyTextureRegion(dst: *const D3D12_TEXTURE_COPY_LOCATION, dst_x: u32, dst_y: u32, dst_z: u32, src: *const D3D12_TEXTURE_COPY_LOCATION, src_box: *const D3D12_BOX);
        fn CopyResource(dst_resource: *mut c_void, src_resource: *mut c_void);
        fn CopyTiles(tiled_resource: *mut c_void, tile_region_start_coordinate: *const D3D12_TILED_RESOURCE_COORDINATE, tile_region_size: *const D3D12_TILE_REGION_SIZE, buffer: *mut c_void, buffer_start_offset_in_bytes: u64, flags: D3D12_TILE_COPY_FLAGS);
        fn ResolveSubresource(dst_resource: *mut c_void, dst_subresource: u32, src_resource: *mut c_void, src_subresource: u32, format: DXGI_FORMAT);
        fn IASetPrimitiveTopology(primitive_topology: D3D_PRIMITIVE_TOPOLOGY);
        fn RSSetViewports(num_viewports: u32, viewports: *const D3D12_VIEWPORT);
        fn RSSetScissorRects(num_rects: u32, rects: *const RECT);
        fn OMSetBlendFactor(blend_factor: *const f32);
        fn OMSetStencilRef(stencil_ref: u32);
        fn SetPipelineState(pipeline_state: *mut c_void);
        fn ResourceBarrier(num_barriers: u32, barriers: *const D3D12_RESOURCE_BARRIER);
        fn ExecuteBundle(command_list: *mut c_void);
        fn SetDescriptorHeaps(num_descriptor_heaps: u32, descriptor_heaps: *const *mut c_void);
        fn SetComputeRootSignature(root_signature: *mut c_void);
        fn SetGraphicsRootSignature(root_signature: *mut c_void);
        fn SetComputeRootDescriptorTable(root_parameter_index: u32, base_descriptor: D3D12_GPU_DESCRIPTOR_HANDLE);
        fn SetGraphicsRootDescriptorTable(root_parameter_index: u32, base_descriptor: D3D12_GPU_DESCRIPTOR_HANDLE);
        fn SetComputeRoot32BitConstant(root_parameter_index: u32, src_data: u32, dest_offset_in_32_bit_values: u32);
        fn SetGraphicsRoot32BitConstant(root_parameter_index: u32, src_data: u32, dest_offset_in_32_bit_values: u32);
        fn SetComputeRoot32BitConstants(root_parameter_index: u32, num_32_bit_values_to_set: u32, src_data: *const c_void, dest_offset_in_32_bit_values: u32);
        fn SetGraphicsRoot32BitConstants(root_parameter_index: u32, num_32_bit_values_to_set: u32, src_data: *const c_void, dest_offset_in_32_bit_values: u32);
        fn SetComputeRootConstantBufferView(root_parameter_index: u32, buffer_location: u64);
        fn SetGraphicsRootConstantBufferView(root_parameter_index: u32, buffer_location: u64);
        fn SetComputeRootShaderResourceView(root_parameter_index: u32, buffer_location: u64);
        fn SetGraphicsRootShaderResourceView(root_parameter_index: u32, buffer_location: u64);
        fn SetComputeRootUnorderedAccessView(root_parameter_index: u32, buffer_location: u64);
        fn SetGraphicsRootUnorderedAccessView(root_parameter_index: u32, buffer_location: u64);
        fn IASetIndexBuffer(view: *const D3D12_INDEX_BUFFER_VIEW);
        fn IASetVertexBuffers(start_slot: u32, num_views: u32, views: *const D3D12_VERTEX_BUFFER_VIEW);
        fn SOSetTargets(start_slot: u32, num_views: u32, views: *const D3D12_STREAM_OUTPUT_BUFFER_VIEW);
        fn OMSetRenderTargets(num_render_target_descriptors: u32, render_target_descriptors: *const D3D12_CPU_DESCRIPTOR_HANDLE, rts_single_handle_to_descriptor_range: BOOL, depth_stencil_descriptor: *const D3D12_CPU_DESCRIPTOR_HANDLE);
        fn ClearDepthStencilView(depth_stencil_view: D3D12_CPU_DESCRIPTOR_HANDLE, clear_flags: D3D12_CLEAR_FLAGS, depth: f32, stencil: u8, num_rects: u32, rects: *const RECT);
        fn ClearRenderTargetView(render_target_view: D3D12_CPU_DESCRIPTOR_HANDLE, color_rgba: *const f32, num_rects: u32, rects: *const RECT);
        fn ClearUnorderedAccessViewUint(view_gpu_handle_in_current_heap: D3D12_GPU_DESCRIPTOR_HANDLE, view_cpu_handle: D3D12_CPU_DESCRIPTOR_HANDLE, resource: *mut c_void, values: *const u32, num_rects: u32, rects: *const RECT);
        fn ClearUnorderedAccessViewFloat(view_gpu_handle_in_current_heap: D3D12_GPU_DESCRIPTOR_HANDLE, view_cpu_handle: D3D12_CPU_DESCRIPTOR_HANDLE, resource: *mut c_void, values: *const f32, num_rects: u32, rects: *const RECT);
        fn DiscardResource(resource: *mut c_void, region: *const D3D12_DISCARD_REGION);
        fn BeginQuery(query_heap: *mut c_void, kind: D3D12_QUERY_TYPE, index: u32);
        fn EndQuery(query_heap: *mut c_void, kind: D3D12_QUERY_TYPE, index: u32);
        fn ResolveQueryData(query_heap: *mut c_void, kind: D3D12_QUERY_TYPE, start_index: u32, num_queries: u32, destination_buffer: *mut c_void, aligned_destination_buffer_offset: u64);
        fn SetPredication(buffer: *mut c_void, aligned_buffer_offset: u64, operation: D3D12_PREDICATION_OP);
        fn SetMarker(metadata: u32, data: *const c_void, size: u32);
        fn BeginEvent(metadata: u32, data: *const c_void, size: u32);
        fn EndEvent();
        fn ExecuteIndirect(command_signature: *mut c_void, max_command_count: u32, argument_buffer: *mut c_void, argument_buffer_offset: u64, count_buffer: *mut c_void, count_buffer_offset: u64);
    }
    ID3D12GraphicsCommandList1: ID3D12GraphicsCommandList = guid("553103fb-1fe7-4557-bb38-946d7d0e7ca7"); {
        fn AtomicCopyBufferUINT(dst_buffer: *mut c_void, dst_offset: u64, src_buffer: *mut c_void, src_offset: u64, dependencies: u32, dependent_resources: *const *mut c_void, dependent_subresource_ranges: *const D3D12_SUBRESOURCE_RANGE_UINT64);
        fn AtomicCopyBufferUINT64(dst_buffer: *mut c_void, dst_offset: u64, src_buffer: *mut c_void, src_offset: u64, dependencies: u32, dependent_resources: *const *mut c_void, dependent_subresource_ranges: *const D3D12_SUBRESOURCE_RANGE_UINT64);
        fn OMSetDepthBounds(min: f32, max: f32);
        fn SetSamplePositions(num_samples_per_pixel: u32, num_pixels: u32, sample_positions: *mut D3D12_SAMPLE_POSITION);
        fn ResolveSubresourceRegion(dst_resource: *mut c_void, dst_subresource: u32, dst_x: u32, dst_y: u32, src_resource: *mut c_void, src_subresource: u32, src_rect: *mut RECT, format: DXGI_FORMAT, resolve_mode: D3D12_RESOLVE_MODE);
        fn SetViewInstanceMask(mask: u32);
    }
    ID3D12GraphicsCommandList2: ID3D12GraphicsCommandList1 = guid("38c3e585-ff17-412c-9150-4fc6f9d72a28"); {
        fn WriteBufferImmediate(count: u32, params: *const D3D12_WRITEBUFFERIMMEDIATE_PARAMETER, modes: *const D3D12_WRITEBUFFERIMMEDIATE_MODE);
    }
    ID3D12CommandQueue: ID3D12Pageable = guid("0ec870a6-5d7e-4c22-8cfc-5baae07616ed"); {
        fn UpdateTileMappings(resource: *mut c_void, num_resource_regions: u32, resource_region_start_coordinates: *const D3D12_TILED_RESOURCE_COORDINATE, resource_region_sizes: *const D3D12_TILE_REGION_SIZE, heap: *mut c_void, num_ranges: u32, range_flags: *const D3D12_TILE_RANGE_FLAGS, heap_range_start_offsets: *const u32, range_tile_counts: *const u32, flags: D3D12_TILE_MAPPING_FLAGS);
        fn CopyTileMappings(dst_resource: *mut c_void, dst_region_start_coordinate: *const D3D12_TILED_RESOURCE_COORDINATE, src_resource: *mut c_void, src_region_start_coordinate: *const D3D12_TILED_RESOURCE_COORDINATE, region_size: *const D3D12_TILE_REGION_SIZE, flags: D3D12_TILE_MAPPING_FLAGS);
        fn ExecuteCommandLists(num_command_lists: u32, command_lists: *const *mut c_void);
        fn SetMarker(metadata: u32, data: *const c_void, size: u32);
        fn BeginEvent(metadata: u32, data: *const c_void, size: u32);
        fn EndEvent();
        fn Signal(fence: *mut c_void, value: u64) -> i32;
        fn Wait(fence: *mut c_void, value: u64) -> i32;
        fn GetTimestampFrequency(frequency: *mut u64) -> i32;
        fn GetClockCalibration(gpu_timestamp: *mut u64, cpu_timestamp: *mut u64) -> i32;
        fn GetDesc() => D3D12_COMMAND_QUEUE_DESC;
    }
    ID3D12Device: ID3D12Object = guid("189819f1-1db6-4b57-be54-1821339b85f7"); {
        fn GetNodeCount() -> u32;
        fn CreateCommandQueue(desc: *const D3D12_COMMAND_QUEUE_DESC, riid: *const Guid, command_queue: *mut *mut c_void) -> i32;
        fn CreateCommandAllocator(kind: D3D12_COMMAND_LIST_TYPE, riid: *const Guid, command_allocator: *mut *mut c_void) -> i32;
        fn CreateGraphicsPipelineState(desc: *const D3D12_GRAPHICS_PIPELINE_STATE_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
        fn CreateComputePipelineState(desc: *const D3D12_COMPUTE_PIPELINE_STATE_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
        fn CreateCommandList(node_mask: u32, kind: D3D12_COMMAND_LIST_TYPE, command_allocator: *mut c_void, initial_state: *mut c_void, riid: *const Guid, command_list: *mut *mut c_void) -> i32;
        fn CheckFeatureSupport(feature: D3D12_FEATURE, feature_support_data: *mut c_void, feature_support_data_size: u32) -> i32;
        fn CreateDescriptorHeap(descriptor_heap_desc: *const D3D12_DESCRIPTOR_HEAP_DESC, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn GetDescriptorHandleIncrementSize(descriptor_heap_type: D3D12_DESCRIPTOR_HEAP_TYPE) -> u32;
        fn CreateRootSignature(node_mask: u32, blob_with_root_signature: *const c_void, blob_length_in_bytes: usize, riid: *const Guid, root_signature: *mut *mut c_void) -> i32;
        fn CreateConstantBufferView(desc: *const D3D12_CONSTANT_BUFFER_VIEW_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CreateShaderResourceView(resource: *mut c_void, desc: *const D3D12_SHADER_RESOURCE_VIEW_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CreateUnorderedAccessView(resource: *mut c_void, counter_resource: *mut c_void, desc: *const D3D12_UNORDERED_ACCESS_VIEW_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CreateRenderTargetView(resource: *mut c_void, desc: *const D3D12_RENDER_TARGET_VIEW_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CreateDepthStencilView(resource: *mut c_void, desc: *const D3D12_DEPTH_STENCIL_VIEW_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CreateSampler(desc: *const D3D12_SAMPLER_DESC, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn CopyDescriptors(num_dest_descriptor_ranges: u32, dest_descriptor_range_starts: *const D3D12_CPU_DESCRIPTOR_HANDLE, dest_descriptor_range_sizes: *const u32, num_src_descriptor_ranges: u32, src_descriptor_range_starts: *const D3D12_CPU_DESCRIPTOR_HANDLE, src_descriptor_range_sizes: *const u32, descriptor_heaps_type: D3D12_DESCRIPTOR_HEAP_TYPE);
        fn CopyDescriptorsSimple(num_descriptors: u32, dest_descriptor_range_start: D3D12_CPU_DESCRIPTOR_HANDLE, src_descriptor_range_start: D3D12_CPU_DESCRIPTOR_HANDLE, descriptor_heaps_type: D3D12_DESCRIPTOR_HEAP_TYPE);
        fn GetResourceAllocationInfo(visible_mask: u32, num_resource_descs: u32, resource_descs: *const D3D12_RESOURCE_DESC) => D3D12_RESOURCE_ALLOCATION_INFO;
        fn GetCustomHeapProperties(node_mask: u32, heap_type: D3D12_HEAP_TYPE) => D3D12_HEAP_PROPERTIES;
        fn CreateCommittedResource(heap_properties: *const D3D12_HEAP_PROPERTIES, heap_flags: D3D12_HEAP_FLAGS, desc: *const D3D12_RESOURCE_DESC, initial_resource_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, riid_resource: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateHeap(desc: *const D3D12_HEAP_DESC, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn CreatePlacedResource(heap: *mut c_void, heap_offset: u64, desc: *const D3D12_RESOURCE_DESC, initial_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, riid: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateReservedResource(desc: *const D3D12_RESOURCE_DESC, initial_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, riid: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateSharedHandle(object: *mut c_void, attributes: *const c_void, access: u32, name: *const u16, handle: *mut usize) -> i32;
        fn OpenSharedHandle(nt_handle: usize, riid: *const Guid, obj: *mut *mut c_void) -> i32;
        fn OpenSharedHandleByName(name: *const u16, access: u32, nt_handle: *mut usize) -> i32;
        fn MakeResident(num_objects: u32, objects: *const *mut c_void) -> i32;
        fn Evict(num_objects: u32, objects: *const *mut c_void) -> i32;
        fn CreateFence(initial_value: u64, flags: D3D12_FENCE_FLAGS, riid: *const Guid, fence: *mut *mut c_void) -> i32;
        fn GetDeviceRemovedReason() -> i32;
        fn GetCopyableFootprints(resource_desc: *const D3D12_RESOURCE_DESC, first_subresource: u32, num_subresources: u32, base_offset: u64, layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, num_rows: *mut u32, row_size_in_bytes: *mut u64, total_bytes: *mut u64);
        fn CreateQueryHeap(desc: *const D3D12_QUERY_HEAP_DESC, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn SetStablePowerState(enable: BOOL) -> i32;
        fn CreateCommandSignature(desc: *const D3D12_COMMAND_SIGNATURE_DESC, root_signature: *mut c_void, riid: *const Guid, command_signature: *mut *mut c_void) -> i32;
        fn GetResourceTiling(tiled_resource: *mut c_void, num_tiles_for_entire_resource: *mut u32, packed_mip_desc: *mut D3D12_PACKED_MIP_INFO, standard_tile_shape_for_non_packed_mips: *mut D3D12_TILE_SHAPE, num_subresource_tilings: *mut u32, first_subresource_tiling_to_get: u32, subresource_tilings_for_non_packed_mips: *mut D3D12_SUBRESOURCE_TILING);
        fn GetAdapterLuid() => LUID;
    }
    ID3D12PipelineLibrary: ID3D12DeviceChild = guid("c64226a8-9201-46af-b4cc-53fb9ff7414f"); {
        fn StorePipeline(name: *const u16, pipeline: *mut c_void) -> i32;
        fn LoadGraphicsPipeline(name: *const u16, desc: *const D3D12_GRAPHICS_PIPELINE_STATE_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
        fn LoadComputePipeline(name: *const u16, desc: *const D3D12_COMPUTE_PIPELINE_STATE_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
        fn GetSerializedSize() -> usize;
        fn Serialize(data: *mut c_void, data_size_in_bytes: usize) -> i32;
    }
    ID3D12PipelineLibrary1: ID3D12PipelineLibrary = guid("80eabf42-2568-4e5e-bd82-c37f86961dc3"); {
        fn LoadPipeline(name: *const u16, desc: *const D3D12_PIPELINE_STATE_STREAM_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
    }
    ID3D12Device1: ID3D12Device = guid("77acce80-638e-4e65-8895-c1f23386863e"); {
        fn CreatePipelineLibrary(library_blob: *const c_void, blob_length: usize, riid: *const Guid, pipeline_library: *mut *mut c_void) -> i32;
        fn SetEventOnMultipleFenceCompletion(fences: *const *mut c_void, fence_values: *const u64, num_fences: u32, flags: D3D12_MULTIPLE_FENCE_WAIT_FLAGS, event: usize) -> i32;
        fn SetResidencyPriority(num_objects: u32, objects: *const *mut c_void, priorities: *const D3D12_RESIDENCY_PRIORITY) -> i32;
    }
    ID3D12Device2: ID3D12Device1 = guid("30baa41e-b15b-475c-a0bb-1af5c5b64328"); {
        fn CreatePipelineState(desc: *const D3D12_PIPELINE_STATE_STREAM_DESC, riid: *const Guid, pipeline_state: *mut *mut c_void) -> i32;
    }
    ID3D12Device3: ID3D12Device2 = guid("81dadc15-2bad-4392-93c5-101345c4aa98"); {
        fn OpenExistingHeapFromAddress(address: *const c_void, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn OpenExistingHeapFromFileMapping(file_mapping: usize, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn EnqueueMakeResident(flags: D3D12_RESIDENCY_FLAGS, num_objects: u32, objects: *const *mut c_void, fence_to_signal: *mut c_void, fence_value_to_signal: u64) -> i32;
    }
    ID3D12ProtectedSession: ID3D12DeviceChild = guid("a1533d18-0ac1-4084-85b9-89a96116806b"); {
        fn GetStatusFence(riid: *const Guid, fence: *mut *mut c_void) -> i32;
        fn GetSessionStatus() -> D3D12_PROTECTED_SESSION_STATUS;
    }
    ID3D12ProtectedResourceSession: ID3D12ProtectedSession = guid("6cd696f4-f289-40cc-8091-5a6c0a099c3d"); {
        fn GetDesc() => D3D12_PROTECTED_RESOURCE_SESSION_DESC;
    }
    ID3D12Device4: ID3D12Device3 = guid("e865df17-a9ee-46f9-a463-3098315aa2e5"); {
        fn CreateCommandList1(node_mask: u32, kind: D3D12_COMMAND_LIST_TYPE, flags: D3D12_COMMAND_LIST_FLAGS, riid: *const Guid, command_list: *mut *mut c_void) -> i32;
        fn CreateProtectedResourceSession(desc: *const D3D12_PROTECTED_RESOURCE_SESSION_DESC, riid: *const Guid, session: *mut *mut c_void) -> i32;
        fn CreateCommittedResource1(heap_properties: *const D3D12_HEAP_PROPERTIES, heap_flags: D3D12_HEAP_FLAGS, desc: *const D3D12_RESOURCE_DESC, initial_resource_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, protected_session: *mut c_void, riid_resource: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateHeap1(desc: *const D3D12_HEAP_DESC, protected_session: *mut c_void, riid: *const Guid, heap: *mut *mut c_void) -> i32;
        fn CreateReservedResource1(desc: *const D3D12_RESOURCE_DESC, initial_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, protected_session: *mut c_void, riid: *const Guid, resource: *mut *mut c_void) -> i32;
        fn GetResourceAllocationInfo1(visible_mask: u32, num_resource_descs: u32, resource_descs: *const D3D12_RESOURCE_DESC, resource_allocation_info1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) => D3D12_RESOURCE_ALLOCATION_INFO;
    }
    ID3D12Device5: ID3D12Device4 = guid("8b4f173b-2fea-4b80-8f58-4307191ab95d"); {
        fn CreateLifetimeTracker(owner: *mut c_void, riid: *const Guid, tracker: *mut *mut c_void) -> i32;
        fn RemoveDevice();
        fn EnumerateMetaCommands(num_meta_commands: *mut u32, descs: *mut c_void) -> i32;
        fn EnumerateMetaCommandParameters(command_id: *const Guid, stage: u32, total_structure_size_in_bytes: *mut u32, parameter_count: *mut u32, parameter_descs: *mut c_void) -> i32;
        fn CreateMetaCommand(command_id: *const Guid, node_mask: u32, creation_parameters_data: *const c_void, creation_parameters_data_size_in_bytes: usize, riid: *const Guid, meta_command: *mut *mut c_void) -> i32;
        fn CreateStateObject(desc: *const c_void, riid: *const Guid, state_object: *mut *mut c_void) -> i32;
        fn GetRaytracingAccelerationStructurePrebuildInfo(desc: *const c_void, info: *mut c_void);
        fn CheckDriverMatchingIdentifier(serialized_data_type: u32, identifier_to_check: *const c_void) -> D3D12_DRIVER_MATCHING_IDENTIFIER_STATUS;
    }
    ID3D12Device6: ID3D12Device5 = guid("c70b221b-40e4-4a17-89af-025a0727a6dc"); {
        fn SetBackgroundProcessingMode(mode: D3D12_BACKGROUND_PROCESSING_MODE, measurements_action: D3D12_MEASUREMENTS_ACTION, event_to_signal_upon_completion: usize, further_measurements_desired: *mut BOOL) -> i32;
    }
    ID3D12ProtectedResourceSession1: ID3D12ProtectedResourceSession = guid("d6f12dd6-76fb-406e-8961-4296eefc0409"); {
        fn GetDesc1() => D3D12_PROTECTED_RESOURCE_SESSION_DESC1;
    }
    ID3D12Device7: ID3D12Device6 = guid("5c014b53-68a1-4b9b-8bd1-dd6046b9358b"); {
        fn AddToStateObject(addition: *const c_void, state_object_to_grow_from: *mut c_void, riid: *const Guid, new_state_object: *mut *mut c_void) -> i32;
        fn CreateProtectedResourceSession1(desc: *const D3D12_PROTECTED_RESOURCE_SESSION_DESC1, riid: *const Guid, session: *mut *mut c_void) -> i32;
    }
    ID3D12Device8: ID3D12Device7 = guid("9218e6bb-f944-4f7e-a75c-b1b2c7b701f3"); {
        fn GetResourceAllocationInfo2(visible_mask: u32, num_resource_descs: u32, resource_descs: *const D3D12_RESOURCE_DESC1, resource_allocation_info1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) => D3D12_RESOURCE_ALLOCATION_INFO;
        fn CreateCommittedResource2(heap_properties: *const D3D12_HEAP_PROPERTIES, heap_flags: D3D12_HEAP_FLAGS, desc: *const D3D12_RESOURCE_DESC1, initial_resource_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, protected_session: *mut c_void, riid_resource: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreatePlacedResource1(heap: *mut c_void, heap_offset: u64, desc: *const D3D12_RESOURCE_DESC1, initial_state: D3D12_RESOURCE_STATES, optimized_clear_value: *const D3D12_CLEAR_VALUE, riid: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateSamplerFeedbackUnorderedAccessView(targeted_resource: *mut c_void, feedback_resource: *mut c_void, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
        fn GetCopyableFootprints1(resource_desc: *const D3D12_RESOURCE_DESC1, first_subresource: u32, num_subresources: u32, base_offset: u64, layouts: *mut D3D12_PLACED_SUBRESOURCE_FOOTPRINT, num_rows: *mut u32, row_size_in_bytes: *mut u64, total_bytes: *mut u64);
    }
    ID3D12Resource1: ID3D12Resource = guid("9d5e227a-4430-4161-88b3-3eca6bb16e19"); {
        fn GetProtectedResourceSession(riid: *const Guid, protected_session: *mut *mut c_void) -> i32;
    }
    ID3D12Resource2: ID3D12Resource1 = guid("be36ec3b-ea85-4aeb-a45a-e9d76404a495"); {
        fn GetDesc1() => D3D12_RESOURCE_DESC1;
    }
    ID3D12Heap1: ID3D12Heap = guid("572f7389-2168-49e3-9693-d6df5871bf6d"); {
        fn GetProtectedResourceSession(riid: *const Guid, protected_session: *mut *mut c_void) -> i32;
    }
    ID3D12GraphicsCommandList3: ID3D12GraphicsCommandList2 = guid("6fda83a7-b84c-4e38-9ac8-c7bd22016b3d"); {
        fn SetProtectedResourceSession(protected_resource_session: *mut c_void);
    }
    ID3D12GraphicsCommandList4: ID3D12GraphicsCommandList3 = guid("8754318e-d3a9-4541-98cf-645b50dc4874"); {
        fn BeginRenderPass(num_render_targets: u32, render_targets: *const D3D12_RENDER_PASS_RENDER_TARGET_DESC, depth_stencil: *const D3D12_RENDER_PASS_DEPTH_STENCIL_DESC, flags: D3D12_RENDER_PASS_FLAGS);
        fn EndRenderPass();
        fn InitializeMetaCommand(meta_command: *mut c_void, initialization_parameters_data: *const c_void, initialization_parameters_data_size_in_bytes: usize);
        fn ExecuteMetaCommand(meta_command: *mut c_void, execution_parameters_data: *const c_void, execution_parameters_data_size_in_bytes: usize);
        fn BuildRaytracingAccelerationStructure(desc: *const c_void, num_postbuild_info_descs: u32, postbuild_info_descs: *const c_void);
        fn EmitRaytracingAccelerationStructurePostbuildInfo(desc: *const c_void, num_source_acceleration_structures: u32, source_acceleration_structure_data: *const u64);
        fn CopyRaytracingAccelerationStructure(dest_acceleration_structure_data: u64, source_acceleration_structure_data: u64, mode: u32);
        fn SetPipelineState1(state_object: *mut c_void);
        fn DispatchRays(desc: *const c_void);
    }
    ID3D12ShaderCacheSession: ID3D12DeviceChild = guid("28e2495d-0f64-4ae4-a6ec-129255dc49a8"); {
        fn FindValue(key: *const c_void, key_size: u32, value: *mut c_void, value_size: *mut u32) -> i32;
        fn StoreValue(key: *const c_void, key_size: u32, value: *const c_void, value_size: u32) -> i32;
        fn SetDeleteOnDestroy();
        fn GetDesc() => D3D12_SHADER_CACHE_SESSION_DESC;
    }
    ID3D12Device9: ID3D12Device8 = guid("4c80e962-f032-4f60-bc9e-ebc2cfa1d83c"); {
        fn CreateShaderCacheSession(desc: *const D3D12_SHADER_CACHE_SESSION_DESC, riid: *const Guid, session: *mut *mut c_void) -> i32;
        fn ShaderCacheControl(kinds: D3D12_SHADER_CACHE_KIND_FLAGS, control: D3D12_SHADER_CACHE_CONTROL_FLAGS) -> i32;
        fn CreateCommandQueue1(desc: *const D3D12_COMMAND_QUEUE_DESC, creator_id: *const Guid, riid: *const Guid, command_queue: *mut *mut c_void) -> i32;
    }
    ID3D12Device10: ID3D12Device9 = guid("517f8718-aa66-49f9-b02b-a7ab89c06031"); {
        fn CreateCommittedResource3(heap_properties: *const D3D12_HEAP_PROPERTIES, heap_flags: D3D12_HEAP_FLAGS, desc: *const D3D12_RESOURCE_DESC1, initial_layout: D3D12_BARRIER_LAYOUT, optimized_clear_value: *const D3D12_CLEAR_VALUE, protected_session: *mut c_void, num_castable_formats: u32, castable_formats: *const DXGI_FORMAT, riid_resource: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreatePlacedResource2(heap: *mut c_void, heap_offset: u64, desc: *const D3D12_RESOURCE_DESC1, initial_layout: D3D12_BARRIER_LAYOUT, optimized_clear_value: *const D3D12_CLEAR_VALUE, num_castable_formats: u32, castable_formats: *const DXGI_FORMAT, riid: *const Guid, resource: *mut *mut c_void) -> i32;
        fn CreateReservedResource2(desc: *const D3D12_RESOURCE_DESC, initial_layout: D3D12_BARRIER_LAYOUT, optimized_clear_value: *const D3D12_CLEAR_VALUE, protected_session: *mut c_void, num_castable_formats: u32, castable_formats: *const DXGI_FORMAT, riid: *const Guid, resource: *mut *mut c_void) -> i32;
    }
    ID3D12Device11: ID3D12Device10 = guid("5405c344-d457-444e-b4dd-2366e45aee39"); {
        fn CreateSampler2(desc: *const D3D12_SAMPLER_DESC2, dest_descriptor: D3D12_CPU_DESCRIPTOR_HANDLE);
    }
    ID3D12Device12: ID3D12Device11 = guid("5af5c532-4c91-4cd0-b541-15a405395fc5"); {
        fn GetResourceAllocationInfo3(visible_mask: u32, num_resource_descs: u32, resource_descs: *const D3D12_RESOURCE_DESC1, num_castable_formats: *const u32, castable_formats: *const *const DXGI_FORMAT, resource_allocation_info1: *mut D3D12_RESOURCE_ALLOCATION_INFO1) => D3D12_RESOURCE_ALLOCATION_INFO;
    }
    ID3D12Device13: ID3D12Device12 = guid("14eecffc-4df8-40f7-a118-5c816f45695e"); {
        fn OpenExistingHeapFromAddress1(address: *const c_void, size: usize, riid: *const Guid, heap: *mut *mut c_void) -> i32;
    }
    ID3D12Device14: ID3D12Device13 = guid("5f6e592d-d895-44c2-8e4a-88ad4926d323"); {
        fn CreateRootSignatureFromSubobjectInLibrary(node_mask: u32, library_blob: *const c_void, blob_length_in_bytes: usize, subobject_name: *const u16, riid: *const Guid, root_signature: *mut *mut c_void) -> i32;
    }
    ID3D12SDKConfiguration: IUnknown = guid("e9eb5314-33aa-42b2-a718-d77f58b1f1c7"); {
        fn SetSDKVersion(sdk_version: u32, sdk_path: *const u8) -> i32;
    }
    ID3D12SDKConfiguration1: ID3D12SDKConfiguration = guid("8aaf9303-ad25-48b9-9a57-d9c37e009d9f"); {
        fn CreateDeviceFactory(sdk_version: u32, sdk_path: *const u8, riid: *const Guid, factory: *mut *mut c_void) -> i32;
        fn FreeUnusedSDKs();
    }
    ID3D12DeviceFactory: IUnknown = guid("61f307d3-d34e-4e7c-8374-3ba4de23cccb"); {
        fn InitializeFromGlobalState() -> i32;
        fn ApplyToGlobalState() -> i32;
        fn SetFlags(flags: u32) -> i32;
        fn GetFlags() -> u32;
        fn GetConfigurationInterface(clsid: *const Guid, iid: *const Guid, ppv: *mut *mut c_void) -> i32;
        fn EnableExperimentalFeatures(num_features: u32, ii_ds: *const Guid, configuration_structs: *mut c_void, configuration_struct_sizes: *mut u32) -> i32;
        fn CreateDevice(adapter: *mut c_void, feature_level: D3D_FEATURE_LEVEL, riid: *const Guid, device: *mut *mut c_void) -> i32;
    }
    ID3D12GraphicsCommandList5: ID3D12GraphicsCommandList4 = guid("55050859-4024-474c-87f5-6472eaee44ea"); {
        fn RSSetShadingRate(base_shading_rate: D3D12_SHADING_RATE, combiners: *const D3D12_SHADING_RATE_COMBINER);
        fn RSSetShadingRateImage(shading_rate_image: *mut c_void);
    }
    ID3D12GraphicsCommandList6: ID3D12GraphicsCommandList5 = guid("c3827890-e548-4cfa-96cf-5689a9370f80"); {
        fn DispatchMesh(thread_group_count_x: u32, thread_group_count_y: u32, thread_group_count_z: u32);
    }
    ID3D12GraphicsCommandList7: ID3D12GraphicsCommandList6 = guid("dd171223-8b61-4769-90e3-160ccde4e2c1"); {
        fn Barrier(num_barrier_groups: u32, barrier_groups: *const D3D12_BARRIER_GROUP);
    }
    ID3D12GraphicsCommandList8: ID3D12GraphicsCommandList7 = guid("ee936ef9-599d-4d28-938e-23c4ad05ce51"); {
        fn OMSetFrontAndBackStencilRef(front_stencil_ref: u32, back_stencil_ref: u32);
    }
    ID3D12GraphicsCommandList9: ID3D12GraphicsCommandList8 = guid("34ed2808-ffe6-4c2b-b11a-cabd2b0c59e1"); {
        fn RSSetDepthBias(depth_bias: f32, depth_bias_clamp: f32, slope_scaled_depth_bias: f32);
        fn IASetIndexBufferStripCutValue(ib_strip_cut_value: D3D12_INDEX_BUFFER_STRIP_CUT_VALUE);
    }
    ID3D12GraphicsCommandList10: ID3D12GraphicsCommandList9 = guid("7013c015-d161-4b63-a08c-238552dd8acc"); {
        fn SetProgram(desc: *const c_void);
        fn DispatchGraph(desc: *const c_void);
    }
    ID3D12ShaderReflectionType: Nothing = guid("e913c351-783d-48ca-a1d1-4f306284ad56"); {
        fn GetDesc(desc: *mut D3D12_SHADER_TYPE_DESC) -> i32;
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
    ID3D12ShaderReflectionVariable: Nothing = guid("8337a8a6-a216-444a-b2f4-314733a73aea"); {
        fn GetDesc(desc: *mut D3D12_SHADER_VARIABLE_DESC) -> i32;
        fn GetType() -> *mut c_void;
        fn GetBuffer() -> *mut c_void;
        fn GetInterfaceSlot(array_index: u32) -> u32;
    }
    ID3D12ShaderReflectionConstantBuffer: Nothing = guid("c59598b4-48b3-4869-b9b1-b1618b14a8b7"); {
        fn GetDesc(desc: *mut D3D12_SHADER_BUFFER_DESC) -> i32;
        fn GetVariableByIndex(index: u32) -> *mut c_void;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
    }
    ID3D12ShaderReflection: IUnknown = guid("5a58797d-a72c-478d-8ba2-efc6b0efe88e"); {
        fn GetDesc(desc: *mut D3D12_SHADER_DESC) -> i32;
        fn GetConstantBufferByIndex(index: u32) -> *mut c_void;
        fn GetConstantBufferByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDesc(resource_index: u32, desc: *mut D3D12_SHADER_INPUT_BIND_DESC) -> i32;
        fn GetInputParameterDesc(parameter_index: u32, desc: *mut D3D12_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetOutputParameterDesc(parameter_index: u32, desc: *mut D3D12_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetPatchConstantParameterDesc(parameter_index: u32, desc: *mut D3D12_SIGNATURE_PARAMETER_DESC) -> i32;
        fn GetVariableByName(name: *const u8) -> *mut c_void;
        fn GetResourceBindingDescByName(name: *const u8, desc: *mut D3D12_SHADER_INPUT_BIND_DESC) -> i32;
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
