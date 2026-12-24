//! The commands and states this back end writes: where the fields it uses lie,
//! by the names of Intel's Tiger Lake manual (volumes 2a and 2d). The test
//! `packets` holds them against the examples piece 19 took from there.

use crate::words::{Field, Form};

macro_rules! forms {
    (@field $w:literal $b:literal $n:literal address) => { Field { word: $w, bit: $b, width: $n, address: true } };
    (@field $w:literal $b:literal $n:literal) => { Field { word: $w, bit: $b, width: $n, address: false } };
    ($list:ident: $($module:ident $name:literal $head:literal $words:literal { $($field:ident $manual:literal $w:literal $b:literal $n:literal $($address:ident)?,)* })*) => {
        $(pub mod $module {
            use super::*;
            pub const FORM: Form = Form { name: $name, head: $head, words: $words, fields: &[$(($manual, $field)),*] };
            $(pub const $field: Field = forms!(@field $w $b $n $($address)?);)*
        })*
        pub const $list: &[&Form] = &[$(&$module::FORM),*];
    };
}

forms! { COMMANDS:
    mi_noop "MI_NOOP" 0x00000000 1 {
    }
    mi_arb_check "MI_ARB_CHECK" 0x02800000 1 {
        PRE_PARSER_DISABLE "Pre-Parser Disable" 0 0 1,
        MASK_BITS "Mask Bits" 0 8 8,
    }
    mi_batch_buffer_start "MI_BATCH_BUFFER_START" 0x18800001 3 {
        ADDRESS_SPACE_INDICATOR "Address Space Indicator" 0 8 1,
        PREDICATION_ENABLE "Predication Enable" 0 15 1,
        SECOND_LEVEL_BATCH_BUFFER "Second Level Batch Buffer" 0 22 1,
        BATCH_BUFFER_START_ADDRESS "Batch Buffer Start Address" 1 2 62 address,
    }
    mi_batch_buffer_end "MI_BATCH_BUFFER_END" 0x05000000 1 {
    }
    mi_store_data_imm "MI_STORE_DATA_IMM" 0x10000003 5 {
        STORE_QWORD "Store Qword" 0 21 1,
        ADDRESS "Address" 1 2 62 address,
        DATA_DWORD_0 "Data DWord 0" 3 0 32,
        DATA_DWORD_1 "Data DWord 1" 4 0 32,
    }
    mi_load_register_imm "MI_LOAD_REGISTER_IMM" 0x11000001 3 {
        REGISTER_OFFSET "Register Offset" 1 2 21 address,
        DATA_DWORD "Data DWord" 2 0 32,
    }
    mi_load_register_mem "MI_LOAD_REGISTER_MEM" 0x14800002 4 {
        REGISTER_ADDRESS "Register Address" 1 2 21 address,
        MEMORY_ADDRESS "Memory Address" 2 2 62 address,
    }
    mi_load_register_reg "MI_LOAD_REGISTER_REG" 0x15000001 3 {
        SOURCE_REGISTER_ADDRESS "Source Register Address" 1 2 21 address,
        DESTINATION_REGISTER_ADDRESS "Destination Register Address" 2 2 21 address,
    }
    mi_store_register_mem "MI_STORE_REGISTER_MEM" 0x12000002 4 {
        PREDICATE_ENABLE "Predicate Enable" 0 21 1,
        REGISTER_ADDRESS "Register Address" 1 2 21 address,
        MEMORY_ADDRESS "Memory Address" 2 2 62 address,
    }
    mi_copy_mem_mem "MI_COPY_MEM_MEM" 0x17000003 5 {
        DESTINATION_MEMORY_ADDRESS "Destination Memory Address" 1 0 64,
        SOURCE_MEMORY_ADDRESS "Source Memory Address" 3 0 64,
    }
    mi_predicate "MI_PREDICATE" 0x06000000 1 {
        COMPARE_OPERATION "Compare Operation" 0 0 2,
        COMBINE_OPERATION "Combine Operation" 0 3 2,
        LOAD_OPERATION "Load Operation" 0 6 2,
    }
    mi_set_predicate "MI_SET_PREDICATE" 0x00800000 1 {
        PREDICATE_ENABLE "Predicate Enable" 0 0 4,
    }
    mi_flush_dw "MI_FLUSH_DW" 0x13000003 5 {
        POST_SYNC_OPERATION "Post-Sync Operation" 0 14 2,
        DESTINATION_ADDRESS "Destination Address" 1 3 61 address,
        IMMEDIATE_DATA "Immediate Data" 3 0 64,
    }
    pipe_control "PIPE_CONTROL" 0x7a000004 6 {
        HDC_PIPELINE_FLUSH "HDC Pipeline Flush" 0 9 1,
        DEPTH_CACHE_FLUSH_ENABLE "Depth Cache Flush Enable" 1 0 1,
        STALL_AT_PIXEL_SCOREBOARD "Stall At Pixel Scoreboard" 1 1 1,
        STATE_CACHE_INVALIDATION_ENABLE "State Cache Invalidation Enable" 1 2 1,
        CONSTANT_CACHE_INVALIDATION_ENABLE "Constant Cache Invalidation Enable" 1 3 1,
        VF_CACHE_INVALIDATION_ENABLE "VF Cache Invalidation Enable" 1 4 1,
        DC_FLUSH_ENABLE "DC Flush Enable" 1 5 1,
        PIPE_CONTROL_FLUSH_ENABLE "Pipe Control Flush Enable" 1 7 1,
        TEXTURE_CACHE_INVALIDATION_ENABLE "Texture Cache Invalidation Enable" 1 10 1,
        INSTRUCTION_CACHE_INVALIDATE_ENABLE "Instruction Cache Invalidate Enable" 1 11 1,
        RENDER_TARGET_CACHE_FLUSH_ENABLE "Render Target Cache Flush Enable" 1 12 1,
        DEPTH_STALL_ENABLE "Depth Stall Enable" 1 13 1,
        POST_SYNC_OPERATION "Post Sync Operation" 1 14 2,
        GENERIC_MEDIA_STATE_CLEAR "Generic Media State Clear" 1 16 1,
        COMMAND_STREAMER_STALL_ENABLE "Command Streamer Stall Enable" 1 20 1,
        TILE_CACHE_FLUSH_ENABLE "Tile Cache Flush Enable" 1 28 1,
        COMMAND_CACHE_INVALIDATE_ENABLE "Command Cache Invalidate Enable" 1 29 1,
        ADDRESS "Address" 2 2 62 address,
        IMMEDIATE_DATA "Immediate Data" 4 0 64,
    }
    pipeline_select "PIPELINE_SELECT" 0x69040000 1 {
        PIPELINE_SELECTION "Pipeline Selection" 0 0 2,
        MEDIA_SAMPLER_DOP_CLOCK_GATE_ENABLE "Media Sampler DOP Clock Gate Enable" 0 4 1,
        MASK_BITS "Mask Bits" 0 8 8,
    }
    state_base_address "STATE_BASE_ADDRESS" 0x61010014 22 {
        GENERAL_STATE_BASE_ADDRESS_MODIFY_ENABLE "General State Base Address Modify Enable" 1 0 1,
        GENERAL_STATE_MEMORY_OBJECT_CONTROL_STATE "General State Memory Object Control State" 1 4 7,
        GENERAL_STATE_BASE_ADDRESS "General State Base Address" 1 12 52 address,
        STATELESS_DATA_PORT_ACCESS_MEMORY_OBJECT_CONTROL_STATE "Stateless Data Port Access Memory Object Control State" 3 16 7,
        SURFACE_STATE_BASE_ADDRESS_MODIFY_ENABLE "Surface State Base Address Modify Enable" 4 0 1,
        SURFACE_STATE_MEMORY_OBJECT_CONTROL_STATE "Surface State Memory Object Control State" 4 4 7,
        SURFACE_STATE_BASE_ADDRESS "Surface State Base Address" 4 12 52 address,
        DYNAMIC_STATE_BASE_ADDRESS_MODIFY_ENABLE "Dynamic State Base Address Modify Enable" 6 0 1,
        DYNAMIC_STATE_MEMORY_OBJECT_CONTROL_STATE "Dynamic State Memory Object Control State" 6 4 7,
        DYNAMIC_STATE_BASE_ADDRESS "Dynamic State Base Address" 6 12 52 address,
        INDIRECT_OBJECT_BASE_ADDRESS_MODIFY_ENABLE "Indirect Object Base Address Modify Enable" 8 0 1,
        INDIRECT_OBJECT_MEMORY_OBJECT_CONTROL_STATE "Indirect Object Memory Object Control State" 8 4 7,
        INDIRECT_OBJECT_BASE_ADDRESS "Indirect Object Base Address" 8 12 52 address,
        INSTRUCTION_BASE_ADDRESS_MODIFY_ENABLE "Instruction Base Address Modify Enable" 10 0 1,
        INSTRUCTION_MEMORY_OBJECT_CONTROL_STATE "Instruction Memory Object Control State" 10 4 7,
        INSTRUCTION_BASE_ADDRESS "Instruction Base Address" 10 12 52 address,
        GENERAL_STATE_BUFFER_SIZE_MODIFY_ENABLE "General State Buffer Size Modify Enable" 12 0 1,
        GENERAL_STATE_BUFFER_SIZE "General State Buffer Size" 12 12 20,
        DYNAMIC_STATE_BUFFER_SIZE_MODIFY_ENABLE "Dynamic State Buffer Size Modify Enable" 13 0 1,
        DYNAMIC_STATE_BUFFER_SIZE "Dynamic State Buffer Size" 13 12 20,
        INDIRECT_OBJECT_BUFFER_SIZE_MODIFY_ENABLE "Indirect Object Buffer Size Modify Enable" 14 0 1,
        INDIRECT_OBJECT_BUFFER_SIZE "Indirect Object Buffer Size" 14 12 20,
        INSTRUCTION_BUFFER_SIZE_MODIFY_ENABLE "Instruction Buffer size Modify Enable" 15 0 1,
        INSTRUCTION_BUFFER_SIZE "Instruction Buffer Size" 15 12 20,
        BINDLESS_SURFACE_STATE_BASE_ADDRESS_MODIFY_ENABLE "Bindless Surface State Base Address Modify Enable" 16 0 1,
        BINDLESS_SURFACE_STATE_MEMORY_OBJECT_CONTROL_STATE "Bindless Surface State Memory Object Control State" 16 4 7,
        BINDLESS_SURFACE_STATE_BASE_ADDRESS "Bindless Surface State Base Address" 16 12 52 address,
        BINDLESS_SURFACE_STATE_SIZE "Bindless Surface State Size" 18 12 20,
        BINDLESS_SAMPLER_STATE_BASE_ADDRESS_MODIFY_ENABLE "Bindless Sampler State Base Address Modify Enable" 19 0 1,
        BINDLESS_SAMPLER_STATE_MEMORY_OBJECT_CONTROL_STATE "Bindless Sampler State Memory Object Control State" 19 4 7,
        BINDLESS_SAMPLER_STATE_BASE_ADDRESS "Bindless Sampler State Base Address" 19 12 52 address,
        BINDLESS_SAMPLER_STATE_BUFFER_SIZE "Bindless Sampler State Buffer Size" 21 12 20,
    }
    state_compute_mode "STATE_COMPUTE_MODE" 0x61050000 2 {
        FORCE_NON_COHERENT "Force Non-Coherent" 1 3 2,
        BINDING_TABLE_ALIGNMENT "Binding Table Alignment" 1 10 1,
        MASK "Mask" 1 16 16,
    }
    binding_table_pool_alloc "3DSTATE_BINDING_TABLE_POOL_ALLOC" 0x79190002 4 {
        SURFACE_OBJECT_CONTROL_STATE "Surface Object Control State" 1 0 7,
        BINDING_TABLE_POOL_ENABLE "Binding Table Pool Enable" 1 11 1,
        BINDING_TABLE_POOL_BASE_ADDRESS "Binding Table Pool Base Address" 1 12 52 address,
        BINDING_TABLE_POOL_BUFFER_SIZE "Binding Table Pool Buffer Size" 3 12 20,
    }
    primitive "3DPRIMITIVE" 0x7b000005 7 {
        PREDICATE_ENABLE "Predicate Enable" 0 8 1,
        INDIRECT_PARAMETER_ENABLE "Indirect Parameter Enable" 0 10 1,
        PRIMITIVE_TOPOLOGY_TYPE "Primitive Topology Type" 1 0 6,
        VERTEX_ACCESS_TYPE "Vertex Access Type" 1 8 1,
        VERTEX_COUNT_PER_INSTANCE "Vertex Count Per Instance" 2 0 32,
        START_VERTEX_LOCATION "Start Vertex Location" 3 0 32,
        INSTANCE_COUNT "Instance Count" 4 0 32,
        START_INSTANCE_LOCATION "Start Instance Location" 5 0 32,
        BASE_VERTEX_LOCATION "Base Vertex Location" 6 0 32,
    }
    binding_table_pointers_vs "3DSTATE_BINDING_TABLE_POINTERS_VS" 0x78260000 2 {
        POINTER_TO_BINDING_TABLE "Pointer to Binding Table" 1 5 11 address,
    }
    binding_table_pointers_ps "3DSTATE_BINDING_TABLE_POINTERS_PS" 0x782a0000 2 {
        POINTER_TO_BINDING_TABLE "Pointer to Binding Table" 1 5 11 address,
    }
    blend_state_pointers "3DSTATE_BLEND_STATE_POINTERS" 0x78240000 2 {
        BLEND_STATE_POINTER_VALID "Blend State Pointer Valid" 1 0 1,
        BLEND_STATE_POINTER "Blend State Pointer" 1 6 26 address,
    }
    cc_state_pointers "3DSTATE_CC_STATE_POINTERS" 0x780e0000 2 {
        COLOR_CALC_STATE_POINTER_VALID "Color Calc State Pointer Valid" 1 0 1,
        COLOR_CALC_STATE_POINTER "Color Calc State Pointer" 1 6 26 address,
    }
    clear_params "3DSTATE_CLEAR_PARAMS" 0x78040001 3 {
        DEPTH_CLEAR_VALUE "Depth Clear Value" 1 0 32,
        DEPTH_CLEAR_VALUE_VALID "Depth Clear Value Valid" 2 0 1,
    }
    clip "3DSTATE_CLIP" 0x78120002 4 {
        USER_CLIP_DISTANCE_CULL_TEST_ENABLE_BITMASK "User Clip Distance Cull Test Enable Bitmask" 1 0 8,
        CLIPPER_STATISTICS_ENABLE "Clipper Statistics Enable" 1 10 2,
        EARLY_CULL_ENABLE "Early Cull Enable" 1 18 1,
        TRIANGLE_FAN_PROVOKING_VERTEX_SELECT "Triangle Fan Provoking Vertex Select" 2 0 2,
        LINE_STRIP_LIST_PROVOKING_VERTEX_SELECT "Line Strip/List Provoking Vertex Select" 2 2 2,
        TRIANGLE_STRIP_LIST_PROVOKING_VERTEX_SELECT "Triangle Strip/List Provoking Vertex Select" 2 4 2,
        NON_PERSPECTIVE_BARYCENTRIC_ENABLE "Non-Perspective Barycentric Enable" 2 8 1,
        CLIP_MODE "Clip Mode" 2 13 3,
        USER_CLIP_DISTANCE_CLIP_TEST_ENABLE_BITMASK "User Clip Distance Clip Test Enable Bitmask" 2 16 8,
        GUARDBAND_CLIP_TEST_ENABLE "Guardband Clip Test Enable" 2 26 1,
        VIEWPORT_XY_CLIP_TEST_ENABLE "Viewport XY Clip Test Enable" 2 28 1,
        CLIP_ENABLE "Clip Enable" 2 31 1,
        MAXIMUM_VP_INDEX "Maximum VP Index" 3 0 4,
        FORCE_ZERO_RTA_INDEX_ENABLE "Force Zero RTA Index Enable" 3 5 1,
        MAXIMUM_POINT_WIDTH "Maximum Point Width" 3 6 11,
        MINIMUM_POINT_WIDTH "Minimum Point Width" 3 17 11,
    }
    constant_vs "3DSTATE_CONSTANT_VS" 0x78150009 11 {
        CONSTANT_BUFFER_OBJECT_CONTROL_STATE "Constant Buffer Object Control State" 0 8 7,
        CONSTANT_BUFFER_3_READ_LENGTH "Constant Buffer 3 Read Length" 2 16 16,
        POINTER_TO_CONSTANT_BUFFER_3 "Pointer To Constant Buffer 3" 9 5 59 address,
    }
    constant_ps "3DSTATE_CONSTANT_PS" 0x78170009 11 {
        CONSTANT_BUFFER_OBJECT_CONTROL_STATE "Constant Buffer Object Control State" 0 8 7,
        CONSTANT_BUFFER_3_READ_LENGTH "Constant Buffer 3 Read Length" 2 16 16,
        POINTER_TO_CONSTANT_BUFFER_3 "Pointer To Constant Buffer 3" 9 5 59 address,
    }
    depth_buffer "3DSTATE_DEPTH_BUFFER" 0x78050006 8 {
        SURFACE_PITCH "Surface Pitch" 1 0 18,
        SURFACE_FORMAT "Surface Format" 1 24 3,
        DEPTH_WRITE_ENABLE "Depth Write Enable" 1 28 1,
        SURFACE_TYPE "Surface Type" 1 29 3,
        SURFACE_BASE_ADDRESS "Surface Base Address" 2 0 64,
        WIDTH "Width" 4 1 14,
        HEIGHT "Height" 4 17 14,
        DEPTH_BUFFER_OBJECT_CONTROL_STATE "Depth Buffer Object Control State" 5 0 7,
        MINIMUM_ARRAY_ELEMENT "Minimum Array Element" 5 8 11,
        DEPTH "Depth" 5 20 11,
        TILED_MODE "Tiled Mode" 6 30 2,
        SURFACE_QPITCH "Surface QPitch" 7 0 15,
        SURF_LOD "Surf LOD" 7 16 4,
        RENDER_TARGET_VIEW_EXTENT "Render Target View Extent" 7 21 11,
    }
    drawing_rectangle "3DSTATE_DRAWING_RECTANGLE" 0x79000002 4 {
        CLIPPED_DRAWING_RECTANGLE_X_MAX "Clipped Drawing Rectangle X Max" 2 0 16,
        CLIPPED_DRAWING_RECTANGLE_Y_MAX "Clipped Drawing Rectangle Y Max" 2 16 16,
    }
    hier_depth_buffer "3DSTATE_HIER_DEPTH_BUFFER" 0x78070003 5 {
        HIERARCHICAL_DEPTH_BUFFER_OBJECT_CONTROL_STATE "Hierarchical Depth Buffer Object Control State" 1 25 7,
    }
    index_buffer "3DSTATE_INDEX_BUFFER" 0x780a0003 5 {
        MEMORY_OBJECT_CONTROL_STATE "Memory Object Control State" 1 0 7,
        INDEX_FORMAT "Index Format" 1 8 2,
        L3_BYPASS_DISABLE "L3 Bypass Disable" 1 11 1,
        BUFFER_STARTING_ADDRESS "Buffer Starting Address" 2 0 64,
        BUFFER_SIZE "Buffer Size" 4 0 32,
    }
    multisample "3DSTATE_MULTISAMPLE" 0x780d0000 2 {
        NUMBER_OF_MULTISAMPLES "Number of Multisamples" 1 1 3,
        PIXEL_LOCATION "Pixel Location" 1 4 1,
    }
    ps "3DSTATE_PS" 0x7820000a 12 {
        KERNEL_START_POINTER_0 "Kernel Start Pointer 0" 1 6 58 address,
        FLOATING_POINT_MODE "Floating Point Mode" 3 16 1,
        BINDING_TABLE_ENTRY_COUNT "Binding Table Entry Count" 3 18 8,
        SINGLE_PRECISION_DENORMAL_MODE "Single Precision Denormal Mode" 3 26 1,
        VECTOR_MASK_ENABLE "Vector Mask Enable" 3 30 1,
        PER_THREAD_SCRATCH_SPACE "Per Thread Scratch Space" 4 0 4,
        SCRATCH_SPACE_BASE_POINTER "Scratch Space Base Pointer" 4 10 22 address,
        EIGHT_PIXEL_DISPATCH_ENABLE "8 Pixel Dispatch Enable" 6 0 1,
        SIXTEEN_PIXEL_DISPATCH_ENABLE "16 Pixel Dispatch Enable" 6 1 1,
        THIRTYTWO_PIXEL_DISPATCH_ENABLE "32 Pixel Dispatch Enable" 6 2 1,
        POSITION_XY_OFFSET_SELECT "Position XY Offset Select" 6 3 2,
        PUSH_CONSTANT_ENABLE "Push Constant Enable" 6 11 1,
        MAXIMUM_NUMBER_OF_FUSED_THREADS_PER_PSD "Maximum Number of Fused Threads Per PSD" 6 23 9,
        DISPATCH_GRF_START_REGISTER_FOR_CONSTANT_SETUP_DATA_2 "Dispatch GRF Start Register For Constant/Setup Data 2" 7 0 7,
        DISPATCH_GRF_START_REGISTER_FOR_CONSTANT_SETUP_DATA_1 "Dispatch GRF Start Register For Constant/Setup Data 1" 7 8 7,
        DISPATCH_GRF_START_REGISTER_FOR_CONSTANT_SETUP_DATA_0 "Dispatch GRF Start Register For Constant/Setup Data 0" 7 16 7,
        KERNEL_START_POINTER_1 "Kernel Start Pointer 1" 8 6 58 address,
        KERNEL_START_POINTER_2 "Kernel Start Pointer 2" 10 6 58 address,
    }
    ps_blend "3DSTATE_PS_BLEND" 0x784d0000 2 {
        INDEPENDENT_ALPHA_BLEND_ENABLE "Independent Alpha Blend Enable" 1 7 1,
        ALPHA_TEST_ENABLE "Alpha Test Enable" 1 8 1,
        DESTINATION_BLEND_FACTOR "Destination Blend Factor" 1 9 5,
        SOURCE_BLEND_FACTOR "Source Blend Factor" 1 14 5,
        DESTINATION_ALPHA_BLEND_FACTOR "Destination Alpha Blend Factor" 1 19 5,
        SOURCE_ALPHA_BLEND_FACTOR "Source Alpha Blend Factor" 1 24 5,
        COLOR_BUFFER_BLEND_ENABLE "Color Buffer Blend Enable" 1 29 1,
        HAS_WRITEABLE_RT "Has Writeable RT" 1 30 1,
        ALPHA_TO_COVERAGE_ENABLE "Alpha To Coverage Enable" 1 31 1,
    }
    ps_extra "3DSTATE_PS_EXTRA" 0x784f0000 2 {
        INPUT_COVERAGE_MASK_STATE "Input Coverage Mask State" 1 0 2,
        PIXEL_SHADER_HAS_UAV "Pixel Shader Has UAV" 1 2 1,
        PIXEL_SHADER_IS_PER_SAMPLE "Pixel Shader Is Per Sample" 1 6 1,
        ATTRIBUTE_ENABLE "Attribute Enable" 1 8 1,
        PIXEL_SHADER_USES_SOURCE_W "Pixel Shader Uses Source W" 1 23 1,
        PIXEL_SHADER_USES_SOURCE_DEPTH "Pixel Shader Uses Source Depth" 1 24 1,
        PIXEL_SHADER_COMPUTED_DEPTH_MODE "Pixel Shader Computed Depth Mode" 1 26 2,
        PIXEL_SHADER_KILLS_PIXEL "Pixel Shader Kills Pixel" 1 28 1,
        OMASK_PRESENT_TO_RENDER_TARGET "oMask Present to Render Target" 1 29 1,
        PIXEL_SHADER_DOES_NOT_WRITE_TO_RT "Pixel Shader Does not write to RT" 1 30 1,
        PIXEL_SHADER_VALID "Pixel Shader Valid" 1 31 1,
    }
    push_constant_alloc_vs "3DSTATE_PUSH_CONSTANT_ALLOC_VS" 0x79120000 2 {
        CONSTANT_BUFFER_SIZE "Constant Buffer Size" 1 0 6,
        CONSTANT_BUFFER_OFFSET "Constant Buffer Offset" 1 16 5,
    }
    push_constant_alloc_hs "3DSTATE_PUSH_CONSTANT_ALLOC_HS" 0x79130000 2 {
        CONSTANT_BUFFER_SIZE "Constant Buffer Size" 1 0 6,
        CONSTANT_BUFFER_OFFSET "Constant Buffer Offset" 1 16 5,
    }
    push_constant_alloc_ds "3DSTATE_PUSH_CONSTANT_ALLOC_DS" 0x79140000 2 {
        CONSTANT_BUFFER_SIZE "Constant Buffer Size" 1 0 6,
        CONSTANT_BUFFER_OFFSET "Constant Buffer Offset" 1 16 5,
    }
    push_constant_alloc_gs "3DSTATE_PUSH_CONSTANT_ALLOC_GS" 0x79150000 2 {
        CONSTANT_BUFFER_SIZE "Constant Buffer Size" 1 0 6,
        CONSTANT_BUFFER_OFFSET "Constant Buffer Offset" 1 16 5,
    }
    push_constant_alloc_ps "3DSTATE_PUSH_CONSTANT_ALLOC_PS" 0x79160000 2 {
        CONSTANT_BUFFER_SIZE "Constant Buffer Size" 1 0 6,
        CONSTANT_BUFFER_OFFSET "Constant Buffer Offset" 1 16 5,
    }
    raster "3DSTATE_RASTER" 0x78500003 5 {
        VIEWPORT_Z_NEAR_CLIP_TEST_ENABLE "Viewport Z Near Clip Test Enable" 1 0 1,
        SCISSOR_RECTANGLE_ENABLE "Scissor Rectangle Enable" 1 1 1,
        ANTIALIASING_ENABLE "Antialiasing Enable" 1 2 1,
        BACK_FACE_FILL_MODE "Back Face Fill Mode" 1 3 2,
        FRONT_FACE_FILL_MODE "Front Face Fill Mode" 1 5 2,
        GLOBAL_DEPTH_OFFSET_ENABLE_POINT "Global Depth Offset Enable Point" 1 7 1,
        GLOBAL_DEPTH_OFFSET_ENABLE_WIREFRAME "Global Depth Offset Enable Wireframe" 1 8 1,
        GLOBAL_DEPTH_OFFSET_ENABLE_SOLID "Global Depth Offset Enable Solid" 1 9 1,
        DX_MULTISAMPLE_RASTERIZATION_MODE "DX Multisample Rasterization Mode" 1 10 2,
        DX_MULTISAMPLE_RASTERIZATION_ENABLE "DX Multisample Rasterization Enable" 1 12 1,
        CULL_MODE "Cull Mode" 1 16 2,
        FORCED_SAMPLE_COUNT "Forced Sample Count" 1 18 3,
        FRONT_WINDING "Front Winding" 1 21 1,
        API_MODE "API Mode" 1 22 2,
        VIEWPORT_Z_FAR_CLIP_TEST_ENABLE "Viewport Z Far Clip Test Enable" 1 26 1,
        GLOBAL_DEPTH_OFFSET_CONSTANT "Global Depth Offset Constant" 2 0 32,
        GLOBAL_DEPTH_OFFSET_SCALE "Global Depth Offset Scale" 3 0 32,
        GLOBAL_DEPTH_OFFSET_CLAMP "Global Depth Offset Clamp" 4 0 32,
    }
    sample_mask "3DSTATE_SAMPLE_MASK" 0x78180000 2 {
        SAMPLE_MASK "Sample Mask" 1 0 16,
    }
    sample_pattern "3DSTATE_SAMPLE_PATTERN" 0x791c0007 9 {
        S8_4_Y "8x Sample4 Y Offset" 5 0 4,
        S8_4_X "8x Sample4 X Offset" 5 4 4,
        S8_5_Y "8x Sample5 Y Offset" 5 8 4,
        S8_5_X "8x Sample5 X Offset" 5 12 4,
        S8_6_Y "8x Sample6 Y Offset" 5 16 4,
        S8_6_X "8x Sample6 X Offset" 5 20 4,
        S8_7_Y "8x Sample7 Y Offset" 5 24 4,
        S8_7_X "8x Sample7 X Offset" 5 28 4,
        S8_0_Y "8x Sample0 Y Offset" 6 0 4,
        S8_0_X "8x Sample0 X Offset" 6 4 4,
        S8_1_Y "8x Sample1 Y Offset" 6 8 4,
        S8_1_X "8x Sample1 X Offset" 6 12 4,
        S8_2_Y "8x Sample2 Y Offset" 6 16 4,
        S8_2_X "8x Sample2 X Offset" 6 20 4,
        S8_3_Y "8x Sample3 Y Offset" 6 24 4,
        S8_3_X "8x Sample3 X Offset" 6 28 4,
        S4_0_Y "4x Sample0 Y Offset" 7 0 4,
        S4_0_X "4x Sample0 X Offset" 7 4 4,
        S4_1_Y "4x Sample1 Y Offset" 7 8 4,
        S4_1_X "4x Sample1 X Offset" 7 12 4,
        S4_2_Y "4x Sample2 Y Offset" 7 16 4,
        S4_2_X "4x Sample2 X Offset" 7 20 4,
        S4_3_Y "4x Sample3 Y Offset" 7 24 4,
        S4_3_X "4x Sample3 X Offset" 7 28 4,
        S2_0_Y "2x Sample0 Y Offset" 8 0 4,
        S2_0_X "2x Sample0 X Offset" 8 4 4,
        S2_1_Y "2x Sample1 Y Offset" 8 8 4,
        S2_1_X "2x Sample1 X Offset" 8 12 4,
        S1_0_Y "1x Sample0 Y Offset" 8 16 4,
        S1_0_X "1x Sample0 X Offset" 8 20 4,
    }
    sbe "3DSTATE_SBE" 0x781f0004 6 {
        PRIMITIVE_ID_OVERRIDE_ATTRIBUTE_SELECT "Primitive ID Override Attribute Select" 1 0 5,
        VERTEX_URB_ENTRY_READ_OFFSET "Vertex URB Entry Read Offset" 1 5 6,
        VERTEX_URB_ENTRY_READ_LENGTH "Vertex URB Entry Read Length" 1 11 5,
        PRIMITIVE_ID_OVERRIDE_COMPONENT_X "Primitive ID Override Component X" 1 16 1,
        PRIMITIVE_ID_OVERRIDE_COMPONENT_Y "Primitive ID Override Component Y" 1 17 1,
        PRIMITIVE_ID_OVERRIDE_COMPONENT_Z "Primitive ID Override Component Z" 1 18 1,
        PRIMITIVE_ID_OVERRIDE_COMPONENT_W "Primitive ID Override Component W" 1 19 1,
        ATTRIBUTE_SWIZZLE_ENABLE "Attribute Swizzle Enable" 1 21 1,
        NUMBER_OF_SF_OUTPUT_ATTRIBUTES "Number of SF Output Attributes" 1 22 6,
        FORCE_VERTEX_URB_ENTRY_READ_OFFSET "Force Vertex URB Entry Read Offset" 1 28 1,
        FORCE_VERTEX_URB_ENTRY_READ_LENGTH "Force Vertex URB Entry Read Length" 1 29 1,
        CONSTANT_INTERPOLATION_ENABLE "Constant Interpolation Enable" 3 0 32,
    }
    scissor_state_pointers "3DSTATE_SCISSOR_STATE_POINTERS" 0x780f0000 2 {
        SCISSOR_RECT_POINTER "Scissor Rect Pointer" 1 5 27 address,
    }
    sf "3DSTATE_SF" 0x78130002 4 {
        VIEWPORT_TRANSFORM_ENABLE "Viewport Transform Enable" 1 1 1,
        STATISTICS_ENABLE "Statistics Enable" 1 10 1,
        LINE_WIDTH "Line Width" 1 12 18,
        DEREF_BLOCK_SIZE "Deref Block Size" 2 29 2,
        POINT_WIDTH "Point Width" 3 0 11,
        POINT_WIDTH_SOURCE "Point Width Source" 3 11 1,
        VERTEX_SUB_PIXEL_PRECISION_SELECT "Vertex Sub Pixel Precision Select" 3 12 1,
        AA_LINE_DISTANCE_MODE "AA Line Distance Mode" 3 14 1,
        TRIANGLE_FAN_PROVOKING_VERTEX_SELECT "Triangle Fan Provoking Vertex Select" 3 25 2,
        LINE_STRIP_LIST_PROVOKING_VERTEX_SELECT "Line Strip/List Provoking Vertex Select" 3 27 2,
        TRIANGLE_STRIP_LIST_PROVOKING_VERTEX_SELECT "Triangle Strip/List Provoking Vertex Select" 3 29 2,
        LAST_PIXEL_ENABLE "Last Pixel Enable" 3 31 1,
    }
    stencil_buffer "3DSTATE_STENCIL_BUFFER" 0x78060006 8 {
        SURFACE_PITCH "Surface Pitch" 1 0 17,
        STENCIL_WRITE_ENABLE "Stencil Write Enable" 1 28 1,
        SURFACE_TYPE "Surface Type" 1 29 3,
        SURFACE_BASE_ADDRESS "Surface Base Address" 2 0 64,
        WIDTH "Width" 4 1 14,
        HEIGHT "Height" 4 17 14,
        STENCIL_BUFFER_OBJECT_CONTROL_STATE "Stencil Buffer Object Control State" 5 0 7,
        MINIMUM_ARRAY_ELEMENT "Minimum Array Element" 5 8 11,
        DEPTH "Depth" 5 20 11,
        TILED_MODE "Tiled Mode" 6 30 2,
        SURFACE_QPITCH "Surface QPitch" 7 0 15,
        SURF_LOD "Surf LOD" 7 16 4,
        RENDER_TARGET_VIEW_EXTENT "Render Target View Extent" 7 21 11,
    }
    urb_vs "3DSTATE_URB_VS" 0x78300000 2 {
        VS_NUMBER_OF_URB_ENTRIES "VS Number of URB Entries" 1 0 16,
        VS_URB_ENTRY_ALLOCATION_SIZE "VS URB Entry Allocation Size" 1 16 9,
        VS_URB_STARTING_ADDRESS "VS URB Starting Address" 1 25 7,
    }
    urb_hs "3DSTATE_URB_HS" 0x78310000 2 {
        HS_NUMBER_OF_URB_ENTRIES "HS Number of URB Entries" 1 0 16,
        HS_URB_ENTRY_ALLOCATION_SIZE "HS URB Entry Allocation Size" 1 16 9,
        HS_URB_STARTING_ADDRESS "HS URB Starting Address" 1 25 7,
    }
    urb_ds "3DSTATE_URB_DS" 0x78320000 2 {
        DS_NUMBER_OF_URB_ENTRIES "DS Number of URB Entries" 1 0 16,
        DS_URB_ENTRY_ALLOCATION_SIZE "DS URB Entry Allocation Size" 1 16 9,
        DS_URB_STARTING_ADDRESS "DS URB Starting Address" 1 25 7,
    }
    urb_gs "3DSTATE_URB_GS" 0x78330000 2 {
        GS_NUMBER_OF_URB_ENTRIES "GS Number of URB Entries" 1 0 16,
        GS_URB_ENTRY_ALLOCATION_SIZE "GS URB Entry Allocation Size" 1 16 9,
        GS_URB_STARTING_ADDRESS "GS URB Starting Address" 1 25 7,
    }
    // With one buffer, and with one element; more of them follow in a row.
    vertex_buffers "3DSTATE_VERTEX_BUFFERS" 0x78080003 5 {
    }
    vertex_elements "3DSTATE_VERTEX_ELEMENTS" 0x78090001 3 {
    }
    vf "3DSTATE_VF" 0x780c0000 2 {
        INDEXED_DRAW_CUT_INDEX_ENABLE "Indexed Draw Cut Index Enable" 0 8 1,
        COMPONENT_PACKING_ENABLE "Component Packing Enable" 0 9 1,
        VERTEXID_OFFSET_ENABLE "VertexID Offset Enable" 0 11 1,
        INSTANCEID_OFFSET_ENABLE "InstanceID Offset Enable" 0 13 1,
        CUT_INDEX "Cut Index" 1 0 32,
    }
    vf_instancing "3DSTATE_VF_INSTANCING" 0x78490001 3 {
        VERTEX_ELEMENT_INDEX "Vertex Element Index" 1 0 6,
        INSTANCING_ENABLE "Instancing Enable" 1 8 1,
        INSTANCE_STRIDE_ENABLE "Instance Stride Enable" 1 9 1,
        INSTANCE_ADVANCEMENT_STATE "Instance Advancement State" 2 0 32,
    }
    vf_sgvs "3DSTATE_VF_SGVS" 0x784a0000 2 {
        VERTEXID_ELEMENT_OFFSET "VertexID Element Offset" 1 0 6,
        VERTEXID_COMPONENT_NUMBER "VertexID Component Number" 1 13 2,
        VERTEXID_ENABLE "VertexID Enable" 1 15 1,
        INSTANCEID_ELEMENT_OFFSET "InstanceID Element Offset" 1 16 6,
        INSTANCEID_COMPONENT_NUMBER "InstanceID Component Number" 1 29 2,
        INSTANCEID_ENABLE "InstanceID Enable" 1 31 1,
    }
    vf_sgvs_2 "3DSTATE_VF_SGVS_2" 0x78560001 3 {
        XP0_ELEMENT_OFFSET "XP0 Element Offset" 1 0 6,
        XP0_SOURCE_SELECT "XP0 Source Select" 1 12 1,
        XP0_COMPONENT_NUMBER "XP0 Component Number" 1 13 2,
        XP0_ENABLE "XP0 Enable" 1 15 1,
        XP1_ELEMENT_OFFSET "XP1 Element Offset" 1 16 6,
        XP1_SOURCE_SELECT "XP1 Source Select" 1 28 1,
        XP1_COMPONENT_NUMBER "XP1 Component Number" 1 29 2,
        XP1_ENABLE "XP1 Enable" 1 31 1,
        XP2_ELEMENT_OFFSET "XP2 Element Offset" 2 0 6,
        XP2_COMPONENT_NUMBER "XP2 Component Number" 2 13 2,
        XP2_ENABLE "XP2 Enable" 2 15 1,
    }
    vf_statistics "3DSTATE_VF_STATISTICS" 0x680b0000 1 {
        STATISTICS_ENABLE "Statistics Enable" 0 0 1,
    }
    vf_topology "3DSTATE_VF_TOPOLOGY" 0x784b0000 2 {
        PRIMITIVE_TOPOLOGY_TYPE "Primitive Topology Type" 1 0 6,
    }
    viewport_state_pointers_cc "3DSTATE_VIEWPORT_STATE_POINTERS_CC" 0x78230000 2 {
        CC_VIEWPORT_POINTER "CC Viewport Pointer" 1 5 27 address,
    }
    viewport_state_pointers_sf_clip "3DSTATE_VIEWPORT_STATE_POINTERS_SF_CLIP" 0x78210000 2 {
        SF_CLIP_VIEWPORT_POINTER "SF Clip Viewport Pointer" 1 6 26 address,
    }
    vs "3DSTATE_VS" 0x78100007 9 {
        KERNEL_START_POINTER "Kernel Start Pointer" 1 6 58 address,
        FLOATING_POINT_MODE "Floating Point Mode" 3 16 1,
        BINDING_TABLE_ENTRY_COUNT "Binding Table Entry Count" 3 18 8,
        VECTOR_MASK_ENABLE "Vector Mask Enable" 3 30 1,
        PER_THREAD_SCRATCH_SPACE "Per-Thread Scratch Space" 4 0 4,
        SCRATCH_SPACE_BASE_POINTER "Scratch Space Base Pointer" 4 10 22 address,
        VERTEX_URB_ENTRY_READ_OFFSET "Vertex URB Entry Read Offset" 6 4 6,
        VERTEX_URB_ENTRY_READ_LENGTH "Vertex URB Entry Read Length" 6 11 6,
        DISPATCH_GRF_START_REGISTER_FOR_URB_DATA "Dispatch GRF Start Register For URB Data" 6 20 5,
        FUNCTION_ENABLE "Function Enable" 7 0 1,
        SIMD8_DISPATCH_ENABLE "SIMD8 Dispatch Enable" 7 2 1,
        STATISTICS_ENABLE "Statistics Enable" 7 10 1,
        MAXIMUM_NUMBER_OF_THREADS "Maximum Number of Threads" 7 22 10,
        USER_CLIP_DISTANCE_CULL_TEST_ENABLE_BITMASK "User Clip Distance Cull Test Enable Bitmask" 8 0 8,
        USER_CLIP_DISTANCE_CLIP_TEST_ENABLE_BITMASK "User Clip Distance Clip Test Enable Bitmask" 8 8 8,
        VERTEX_URB_ENTRY_OUTPUT_LENGTH "Vertex URB Entry Output Length" 8 16 5,
        VERTEX_URB_ENTRY_OUTPUT_READ_OFFSET "Vertex URB Entry Output Read Offset" 8 21 6,
    }
    wm "3DSTATE_WM" 0x78140000 2 {
        POINT_RASTERIZATION_RULE "Point Rasterization Rule" 1 2 1,
        LINE_ANTIALIASING_REGION_WIDTH "Line Antialiasing Region Width" 1 6 2,
        LINE_END_CAP_ANTIALIASING_REGION_WIDTH "Line End Cap Antialiasing Region Width" 1 8 2,
        BARYCENTRIC_INTERPOLATION_MODE "Barycentric Interpolation Mode" 1 11 6,
        POSITION_ZW_INTERPOLATION_MODE "Position ZW Interpolation Mode" 1 17 2,
        EARLY_DEPTH_STENCIL_CONTROL "Early Depth/Stencil Control" 1 21 2,
        STATISTICS_ENABLE "Statistics Enable" 1 31 1,
    }
    wm_depth_stencil "3DSTATE_WM_DEPTH_STENCIL" 0x784e0002 4 {
        DEPTH_BUFFER_WRITE_ENABLE "Depth Buffer Write Enable" 1 0 1,
        DEPTH_TEST_ENABLE "Depth Test Enable" 1 1 1,
        STENCIL_BUFFER_WRITE_ENABLE "Stencil Buffer Write Enable" 1 2 1,
        STENCIL_TEST_ENABLE "Stencil Test Enable" 1 3 1,
        DOUBLE_SIDED_STENCIL_ENABLE "Double Sided Stencil Enable" 1 4 1,
        DEPTH_TEST_FUNCTION "Depth Test Function" 1 5 3,
        STENCIL_TEST_FUNCTION "Stencil Test Function" 1 8 3,
        BACKFACE_STENCIL_PASS_DEPTH_PASS_OP "Backface Stencil Pass Depth Pass Op" 1 11 3,
        BACKFACE_STENCIL_PASS_DEPTH_FAIL_OP "Backface Stencil Pass Depth Fail Op" 1 14 3,
        BACKFACE_STENCIL_FAIL_OP "Backface Stencil Fail Op" 1 17 3,
        BACKFACE_STENCIL_TEST_FUNCTION "Backface Stencil Test Function" 1 20 3,
        STENCIL_PASS_DEPTH_PASS_OP "Stencil Pass Depth Pass Op" 1 23 3,
        STENCIL_PASS_DEPTH_FAIL_OP "Stencil Pass Depth Fail Op" 1 26 3,
        STENCIL_FAIL_OP "Stencil Fail Op" 1 29 3,
        BACKFACE_STENCIL_WRITE_MASK "Backface Stencil Write Mask" 2 0 8,
        BACKFACE_STENCIL_TEST_MASK "Backface Stencil Test Mask" 2 8 8,
        STENCIL_WRITE_MASK "Stencil Write Mask" 2 16 8,
        STENCIL_TEST_MASK "Stencil Test Mask" 2 24 8,
        BACKFACE_STENCIL_REFERENCE_VALUE "Backface Stencil Reference Value" 3 0 8,
        STENCIL_REFERENCE_VALUE "Stencil Reference Value" 3 8 8,
    }
    // Sent with nothing in them: what they switch on stays off.
    constant_hs "3DSTATE_CONSTANT_HS" 0x78190009 11 {
    }
    constant_ds "3DSTATE_CONSTANT_DS" 0x781a0009 11 {
    }
    constant_gs "3DSTATE_CONSTANT_GS" 0x78160009 11 {
    }
    binding_table_pointers_hs "3DSTATE_BINDING_TABLE_POINTERS_HS" 0x78270000 2 {
    }
    binding_table_pointers_ds "3DSTATE_BINDING_TABLE_POINTERS_DS" 0x78280000 2 {
    }
    binding_table_pointers_gs "3DSTATE_BINDING_TABLE_POINTERS_GS" 0x78290000 2 {
    }
    sampler_state_pointers_vs "3DSTATE_SAMPLER_STATE_POINTERS_VS" 0x782b0000 2 {
    }
    sampler_state_pointers_ps "3DSTATE_SAMPLER_STATE_POINTERS_PS" 0x782f0000 2 {
    }
    hs "3DSTATE_HS" 0x781b0007 9 {
    }
    te "3DSTATE_TE" 0x781c0003 5 {
    }
    ds "3DSTATE_DS" 0x781d0009 11 {
    }
    gs "3DSTATE_GS" 0x78110008 10 {
    }
    streamout "3DSTATE_STREAMOUT" 0x781e0003 5 {
    }
    primitive_replication "3DSTATE_PRIMITIVE_REPLICATION" 0x786c0004 6 {
    }
    sbe_swiz "3DSTATE_SBE_SWIZ" 0x78510009 11 {
    }
    wm_chromakey "3DSTATE_WM_CHROMAKEY" 0x784c0000 2 {
    }
    wm_hz_op "3DSTATE_WM_HZ_OP" 0x78520003 5 {
    }
    depth_bounds "3DSTATE_DEPTH_BOUNDS" 0x78710002 4 {
    }
    vf_component_packing "3DSTATE_VF_COMPONENT_PACKING" 0x78550003 5 {
    }
    media_vfe_state "MEDIA_VFE_STATE" 0x70000007 9 {
        PER_THREAD_SCRATCH_SPACE "Per Thread Scratch Space" 1 0 4,
        SCRATCH_SPACE_BASE_POINTER "Scratch Space Base Pointer" 1 10 22 address,
        FUSED_EU_DISPATCH "Fused EU Dispatch" 3 6 1,
        NUMBER_OF_URB_ENTRIES "Number of URB Entries" 3 8 8,
        MAXIMUM_NUMBER_OF_THREADS "Maximum Number of Threads" 3 16 16,
        CURBE_ALLOCATION_SIZE "CURBE Allocation Size" 5 0 16,
        URB_ENTRY_ALLOCATION_SIZE "URB Entry Allocation Size" 5 16 16,
    }
    media_curbe_load "MEDIA_CURBE_LOAD" 0x70010002 4 {
        CURBE_TOTAL_DATA_LENGTH "CURBE Total Data Length" 2 0 17,
        CURBE_DATA_START_ADDRESS "CURBE Data Start Address" 3 0 32,
    }
    media_interface_descriptor_load "MEDIA_INTERFACE_DESCRIPTOR_LOAD" 0x70020002 4 {
        INTERFACE_DESCRIPTOR_TOTAL_LENGTH "Interface Descriptor Total Length" 2 0 17,
        INTERFACE_DESCRIPTOR_DATA_START_ADDRESS "Interface Descriptor Data Start Address" 3 0 32,
    }
    media_state_flush "MEDIA_STATE_FLUSH" 0x70040000 2 {
        INTERFACE_DESCRIPTOR_OFFSET "Interface Descriptor Offset" 1 0 6,
    }
    gpgpu_walker "GPGPU_WALKER" 0x7105000d 15 {
        PREDICATE_ENABLE "Predicate Enable" 0 8 1,
        INDIRECT_PARAMETER_ENABLE "Indirect Parameter Enable" 0 10 1,
        INTERFACE_DESCRIPTOR_OFFSET "Interface Descriptor Offset" 1 0 6,
        THREAD_WIDTH_COUNTER_MAXIMUM "Thread Width Counter Maximum" 4 0 6,
        SIMD_SIZE "SIMD Size" 4 30 2,
        THREAD_GROUP_ID_X_DIMENSION "Thread Group ID X Dimension" 7 0 32,
        THREAD_GROUP_ID_Y_DIMENSION "Thread Group ID Y Dimension" 10 0 32,
        THREAD_GROUP_ID_Z_DIMENSION "Thread Group ID Z Dimension" 12 0 32,
        RIGHT_EXECUTION_MASK "Right Execution Mask" 13 0 32,
        BOTTOM_EXECUTION_MASK "Bottom Execution Mask" 14 0 32,
    }
    xy_block_copy_blt "XY_BLOCK_COPY_BLT" 0x5040000a 12 {
        COLOR_DEPTH "Color Depth" 0 19 3,
        DESTINATION_PITCH "Destination Pitch" 1 0 18,
        DESTINATION_MOCS_VALUE "Destination MOCS value" 1 21 7,
        DESTINATION_TILING "Destination Tiling" 1 30 2,
        DESTINATION_X1_COORDINATE "Destination X1 Coordinate (Left)" 2 0 16,
        DESTINATION_Y1_COORDINATE "Destination Y1 Coordinate (Top)" 2 16 16,
        DESTINATION_X2_COORDINATE "Destination X2 Coordinate (Right)" 3 0 16,
        DESTINATION_Y2_COORDINATE "Destination Y2 Coordinate (Bottom)" 3 16 16,
        DESTINATION_BASE_ADDRESS "Destination Base Address" 4 0 64,
        SOURCE_X1_COORDINATE "Source X1 Coordinate (Left)" 7 0 16,
        SOURCE_Y1_COORDINATE "Source Y1 Coordinate (Top)" 7 16 16,
        SOURCE_PITCH "Source Pitch" 8 0 18,
        SOURCE_MOCS "Source MOCS" 8 21 7,
        SOURCE_TILING "Source Tiling" 8 30 2,
        SOURCE_BASE_ADDRESS "Source Base Address" 9 0 64,
    }
    xy_fast_color_blt "XY_FAST_COLOR_BLT" 0x51000009 11 {
        COLOR_DEPTH "Color Depth" 0 19 3,
        DESTINATION_PITCH "Destination Pitch" 1 0 18,
        DESTINATION_MOCS_VALUE "Destination MOCS value" 1 21 7,
        DESTINATION_TILING "Destination Tiling" 1 30 2,
        DESTINATION_X1_COORDINATE "Destination X1 Coordinate (Left)" 2 0 16,
        DESTINATION_Y1_COORDINATE "Destination Y1 Coordinate (Top)" 2 16 16,
        DESTINATION_X2_COORDINATE "Destination X2 Coordinate (Right)" 3 0 16,
        DESTINATION_Y2_COORDINATE "Destination Y2 Coordinate (Bottom)" 3 16 16,
        DESTINATION_BASE_ADDRESS "Destination Base Address" 4 0 64,
    }
}

forms! { STATES:
    render_surface_state "RENDER_SURFACE_STATE" 0x00000000 16 {
        CUBE_FACE_ENABLE_PLUS_Z "Cube Face Enable - Positive Z" 0 0 1,
        CUBE_FACE_ENABLE_MINUS_Z "Cube Face Enable - Negative Z" 0 1 1,
        CUBE_FACE_ENABLE_PLUS_Y "Cube Face Enable - Positive Y" 0 2 1,
        CUBE_FACE_ENABLE_MINUS_Y "Cube Face Enable - Negative Y" 0 3 1,
        CUBE_FACE_ENABLE_PLUS_X "Cube Face Enable - Positive X" 0 4 1,
        CUBE_FACE_ENABLE_MINUS_X "Cube Face Enable - Negative X" 0 5 1,
        SAMPLER_L2_OUT_OF_ORDER_MODE_DISABLE "Sampler L2 Out of Order Mode Disable" 0 9 1,
        TILE_MODE "Tile Mode" 0 12 2,
        SURFACE_HORIZONTAL_ALIGNMENT "Surface Horizontal Alignment" 0 14 2,
        SURFACE_VERTICAL_ALIGNMENT "Surface Vertical Alignment" 0 16 2,
        SURFACE_FORMAT "Surface Format" 0 18 9,
        SURFACE_ARRAY "Surface Array" 0 28 1,
        SURFACE_TYPE "Surface Type" 0 29 3,
        SURFACE_QPITCH "Surface QPitch" 1 0 15,
        MEMORY_OBJECT_CONTROL_STATE "Memory Object Control State" 1 24 7,
        ENABLE_UNORM_PATH_IN_COLOR_PIPE "Enable Unorm Path in Color Pipe" 1 31 1,
        WIDTH "Width" 2 0 14,
        HEIGHT "Height" 2 16 14,
        DEPTH_STENCIL_RESOURCE "Depth/Stencil Resource" 2 31 1,
        SURFACE_PITCH "Surface Pitch" 3 0 18,
        DEPTH "Depth" 3 21 11,
        NUMBER_OF_MULTISAMPLES "Number of Multisamples" 4 3 3,
        MULTISAMPLED_SURFACE_STORAGE_FORMAT "Multisampled Surface Storage Format" 4 6 1,
        RENDER_TARGET_VIEW_EXTENT "Render Target View Extent" 4 7 11,
        MINIMUM_ARRAY_ELEMENT "Minimum Array Element" 4 18 11,
        MIP_COUNT_LOD "MIP Count / LOD" 5 0 4,
        SURFACE_MIN_LOD "Surface Min LOD" 5 4 4,
        COHERENCY_TYPE "Coherency Type" 5 14 1,
        AUXILIARY_SURFACE_MODE "Auxiliary Surface Mode" 6 0 3,
        RESOURCE_MIN_LOD "Resource Min LOD" 7 0 12,
        SHADER_CHANNEL_SELECT_ALPHA "Shader Channel Select Alpha" 7 16 3,
        SHADER_CHANNEL_SELECT_BLUE "Shader Channel Select Blue" 7 19 3,
        SHADER_CHANNEL_SELECT_GREEN "Shader Channel Select Green" 7 22 3,
        SHADER_CHANNEL_SELECT_RED "Shader Channel Select Red" 7 25 3,
        SURFACE_BASE_ADDRESS "Surface Base Address" 8 0 64,
    }
    sampler_state "SAMPLER_STATE" 0x00000000 4 {
        LOD_ALGORITHM "LOD algorithm" 0 0 1,
        TEXTURE_LOD_BIAS "Texture LOD Bias" 0 1 13,
        MIN_MODE_FILTER "Min Mode Filter" 0 14 3,
        MAG_MODE_FILTER "Mag Mode Filter" 0 17 3,
        MIP_MODE_FILTER "Mip Mode Filter" 0 20 2,
        LOD_PRECLAMP_MODE "LOD PreClamp Mode" 0 27 2,
        TEXTURE_BORDER_COLOR_MODE "Texture Border Color Mode" 0 29 1,
        CUBE_SURFACE_CONTROL_MODE "Cube Surface Control Mode" 1 0 1,
        SHADOW_FUNCTION "Shadow Function" 1 1 3,
        MAX_LOD "Max LOD" 1 8 12,
        MIN_LOD "Min LOD" 1 20 12,
        INDIRECT_STATE_POINTER "Indirect State Pointer" 2 6 18 address,
        TCZ_ADDRESS_CONTROL_MODE "TCZ Address Control Mode" 3 0 3,
        TCY_ADDRESS_CONTROL_MODE "TCY Address Control Mode" 3 3 3,
        TCX_ADDRESS_CONTROL_MODE "TCX Address Control Mode" 3 6 3,
        R_ADDRESS_MIN_FILTER_ROUNDING_ENABLE "R Address Min Filter Rounding Enable" 3 13 1,
        R_ADDRESS_MAG_FILTER_ROUNDING_ENABLE "R Address Mag Filter Rounding Enable" 3 14 1,
        V_ADDRESS_MIN_FILTER_ROUNDING_ENABLE "V Address Min Filter Rounding Enable" 3 15 1,
        V_ADDRESS_MAG_FILTER_ROUNDING_ENABLE "V Address Mag Filter Rounding Enable" 3 16 1,
        U_ADDRESS_MIN_FILTER_ROUNDING_ENABLE "U Address Min Filter Rounding Enable" 3 17 1,
        U_ADDRESS_MAG_FILTER_ROUNDING_ENABLE "U Address Mag Filter Rounding Enable" 3 18 1,
        MAXIMUM_ANISOTROPY "Maximum Anisotropy" 3 19 3,
    }
    blend_state "BLEND_STATE" 0x00000000 1 {
        ALPHA_TO_COVERAGE_DITHER_ENABLE "Alpha To Coverage Dither Enable" 0 28 1,
        INDEPENDENT_ALPHA_BLEND_ENABLE "Independent Alpha Blend Enable" 0 30 1,
        ALPHA_TO_COVERAGE_ENABLE "Alpha To Coverage Enable" 0 31 1,
    }
    blend_state_entry "BLEND_STATE_ENTRY" 0x00000000 2 {
        WRITE_DISABLE_BLUE "Write Disable Blue" 0 0 1,
        WRITE_DISABLE_GREEN "Write Disable Green" 0 1 1,
        WRITE_DISABLE_RED "Write Disable Red" 0 2 1,
        WRITE_DISABLE_ALPHA "Write Disable Alpha" 0 3 1,
        ALPHA_BLEND_FUNCTION "Alpha Blend Function" 0 5 3,
        DESTINATION_ALPHA_BLEND_FACTOR "Destination Alpha Blend Factor" 0 8 5,
        SOURCE_ALPHA_BLEND_FACTOR "Source Alpha Blend Factor" 0 13 5,
        COLOR_BLEND_FUNCTION "Color Blend Function" 0 18 3,
        DESTINATION_BLEND_FACTOR "Destination Blend Factor" 0 21 5,
        SOURCE_BLEND_FACTOR "Source Blend Factor" 0 26 5,
        COLOR_BUFFER_BLEND_ENABLE "Color Buffer Blend Enable" 0 31 1,
        POST_BLEND_COLOR_CLAMP_ENABLE "Post-Blend Color Clamp Enable" 1 0 1,
        PRE_BLEND_COLOR_CLAMP_ENABLE "Pre-Blend Color Clamp Enable" 1 1 1,
        COLOR_CLAMP_RANGE "Color Clamp Range" 1 2 2,
        LOGIC_OP_FUNCTION "Logic Op Function" 1 27 4,
        LOGIC_OP_ENABLE "Logic Op Enable" 1 31 1,
    }
    color_calc_state "COLOR_CALC_STATE" 0x00000000 6 {
        ROUND_DISABLE_FUNCTION_DISABLE "Round Disable Function Disable" 0 15 1,
        BLEND_CONSTANT_COLOR_RED "Blend Constant Color Red" 2 0 32,
        BLEND_CONSTANT_COLOR_GREEN "Blend Constant Color Green" 3 0 32,
        BLEND_CONSTANT_COLOR_BLUE "Blend Constant Color Blue" 4 0 32,
        BLEND_CONSTANT_COLOR_ALPHA "Blend Constant Color Alpha" 5 0 32,
    }
    cc_viewport "CC_VIEWPORT" 0x00000000 2 {
        MINIMUM_DEPTH "Minimum Depth" 0 0 32,
        MAXIMUM_DEPTH "Maximum Depth" 1 0 32,
    }
    sf_clip_viewport "SF_CLIP_VIEWPORT" 0x00000000 16 {
        VIEWPORT_MATRIX_ELEMENT_M00 "Viewport Matrix Element m00" 0 0 32,
        VIEWPORT_MATRIX_ELEMENT_M11 "Viewport Matrix Element m11" 1 0 32,
        VIEWPORT_MATRIX_ELEMENT_M22 "Viewport Matrix Element m22" 2 0 32,
        VIEWPORT_MATRIX_ELEMENT_M30 "Viewport Matrix Element m30" 3 0 32,
        VIEWPORT_MATRIX_ELEMENT_M31 "Viewport Matrix Element m31" 4 0 32,
        VIEWPORT_MATRIX_ELEMENT_M32 "Viewport Matrix Element m32" 5 0 32,
        X_MIN_CLIP_GUARDBAND "X Min Clip Guardband" 8 0 32,
        X_MAX_CLIP_GUARDBAND "X Max Clip Guardband" 9 0 32,
        Y_MIN_CLIP_GUARDBAND "Y Min Clip Guardband" 10 0 32,
        Y_MAX_CLIP_GUARDBAND "Y Max Clip Guardband" 11 0 32,
        X_MIN_VIEWPORT "X Min ViewPort" 12 0 32,
        X_MAX_VIEWPORT "X Max ViewPort" 13 0 32,
        Y_MIN_VIEWPORT "Y Min ViewPort" 14 0 32,
        Y_MAX_VIEWPORT "Y Max ViewPort" 15 0 32,
    }
    scissor_rect "SCISSOR_RECT" 0x00000000 2 {
        SCISSOR_RECTANGLE_X_MIN "Scissor Rectangle X Min" 0 0 16,
        SCISSOR_RECTANGLE_Y_MIN "Scissor Rectangle Y Min" 0 16 16,
        SCISSOR_RECTANGLE_X_MAX "Scissor Rectangle X Max" 1 0 16,
        SCISSOR_RECTANGLE_Y_MAX "Scissor Rectangle Y Max" 1 16 16,
    }
    interface_descriptor_data "INTERFACE_DESCRIPTOR_DATA" 0x00000000 8 {
        KERNEL_START_POINTER "Kernel Start Pointer" 0 6 26 address,
        KERNEL_START_POINTER_HIGH "Kernel Start Pointer High" 1 0 16,
        FLOATING_POINT_MODE "Floating Point Mode" 2 16 1,
        DENORM_MODE "Denorm Mode" 2 19 1,
        BINDING_TABLE_ENTRY_COUNT "Binding Table Entry Count" 4 0 5,
        BINDING_TABLE_POINTER "Binding Table Pointer" 4 5 11 address,
        CONSTANT_URB_ENTRY_READ_OFFSET "Constant URB Entry Read Offset" 5 0 16,
        CONSTANT_INDIRECT_URB_ENTRY_READ_LENGTH "Constant/Indirect URB Entry Read Length" 5 16 16,
        NUMBER_OF_THREADS_IN_GPGPU_THREAD_GROUP "Number of Threads in GPGPU Thread Group" 6 0 10,
        SHARED_LOCAL_MEMORY_SIZE "Shared Local Memory Size" 6 16 5,
        BARRIER_ENABLE "Barrier Enable" 6 21 1,
        ROUNDING_MODE "Rounding Mode" 6 22 2,
        CROSS_THREAD_CONSTANT_DATA_READ_LENGTH "Cross-Thread Constant Data Read Length" 7 0 8,
    }
    vertex_buffer_state "VERTEX_BUFFER_STATE" 0x00000000 4 {
        BUFFER_PITCH "Buffer Pitch" 0 0 12,
        NULL_VERTEX_BUFFER "Null Vertex Buffer" 0 13 1,
        ADDRESS_MODIFY_ENABLE "Address Modify Enable" 0 14 1,
        MEMORY_OBJECT_CONTROL_STATE "Memory Object Control State" 0 16 7,
        L3_BYPASS_DISABLE "L3 Bypass Disable" 0 25 1,
        VERTEX_BUFFER_INDEX "Vertex Buffer Index" 0 26 6,
        BUFFER_STARTING_ADDRESS "Buffer Starting Address" 1 0 64,
        BUFFER_SIZE "Buffer Size" 3 0 32,
    }
    vertex_element_state "VERTEX_ELEMENT_STATE" 0x00000000 2 {
        SOURCE_ELEMENT_OFFSET "Source Element Offset" 0 0 12,
        SOURCE_ELEMENT_FORMAT "Source Element Format" 0 16 9,
        VALID "Valid" 0 25 1,
        VERTEX_BUFFER_INDEX "Vertex Buffer Index" 0 26 6,
        COMPONENT_3_CONTROL "Component 3 Control" 1 16 3,
        COMPONENT_2_CONTROL "Component 2 Control" 1 20 3,
        COMPONENT_1_CONTROL "Component 1 Control" 1 24 3,
        COMPONENT_0_CONTROL "Component 0 Control" 1 28 3,
    }
}
