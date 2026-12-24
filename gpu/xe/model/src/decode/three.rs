//! The 3D pipeline: 3DPRIMITIVE and the state it draws with (2a:1 to
//! 2a:170, the bodies in 2d:1 to 2d:170).

use super::state::VERTEX_BUFFER_STATE;
use super::*;

const fn header(opcode: u32, sub: u32) -> u32 {
    0x7800_0000 | opcode << 24 | sub << 16
}
const fn three(name: &'static str, place: &'static str, opcode: u32, sub: u32, words: u16) -> Command {
    Command::new(name, place, 0xFFFF_0000, header(opcode, sub), Words::Fixed { bits: 8, words }).on(RENDER)
}
/// `least` words, or a multiple of `step` more.
const fn many(name: &'static str, place: &'static str, opcode: u32, sub: u32, least: u16, step: u16) -> Command {
    Command::new(name, place, 0xFFFF_0000, header(opcode, sub), Words::More { bits: 8, least, step }).on(RENDER)
}

const EXTENDED: &[Field] = &[bits(0, 31, 0, "Extended Parameter")];
const PATTERN_ROW: &[Field] = &[bits(0, 31, 0, "Pattern Row")];
const HASH_WORD: &[Field] = &[bits(0, 31, 0, "Table")];
const COMPONENT_ENABLES: &[Field] = &[bits(0, 3, 0, "Vertex Elements Enables")];
/// 2d, 13.
const CONSTANT_ALL_DATA: &[Field] = &[at(0, 63, 5, "Pointer To Constant Buffer"), bits(0, 4, 0, "Constant Buffer Read Length")];
/// 2d, 873.
const SF_OUTPUT_ATTRIBUTE_DETAIL: &[Field] = &[
    flag(0, 15, "Component Override W"), flag(0, 14, "Component Override Z"), flag(0, 13, "Component Override Y"),
    flag(0, 12, "Component Override X"), flag(0, 11, "Swizzle Control Mode"), bits(0, 10, 9, "Constant Source"), bits(0, 7, 6, "Swizzle Select"),
    bits(0, 4, 0, "Source Attribute"),
];
/// 2d, 981.
const SO_DECL_ENTRY: &[Field] = &[
    bits(0, 15, 0, "Stream 0 Decl"), bits(0, 31, 16, "Stream 1 Decl"), bits(1, 15, 0, "Stream 2 Decl"), bits(1, 31, 16, "Stream 3 Decl"),
];
/// 2d, 1144.
const VERTEX_ELEMENT_STATE: &[Field] = &[
    bits(0, 31, 26, "Vertex Buffer Index"), flag(0, 25, "Valid"), bits(0, 24, 16, "Source Element Format"), flag(0, 15, "Edge Flag Enable"),
    bits(0, 11, 0, "Source Element Offset"), bits(1, 30, 28, "Component 0 Control"), bits(1, 26, 24, "Component 1 Control"),
    bits(1, 22, 20, "Component 2 Control"), bits(1, 18, 16, "Component 3 Control"),
];
/// 2d, 2.
const BINDING_TABLE_POINTERS_BODY: &[Field] = &[
    at(0, 15, 5, "Pointer to Binding Table"),
];
/// 2d, 3.
const BLEND_STATE_POINTERS_BODY: &[Field] = &[
    at(0, 31, 6, "Blend State Pointer"), flag(0, 0, "Blend State Pointer Valid"),
];
/// 2d, 4.
const CC_STATE_POINTERS_BODY: &[Field] = &[
    at(0, 31, 6, "Color Calc State Pointer"), flag(0, 0, "Color Calc State Pointer Valid"),
];
/// 2d, 5.
const CLEAR_PARAMS_BODY: &[Field] = &[
    bits(0, 31, 0, "Depth Clear Value"), flag(1, 0, "Depth Clear Value Valid"),
];
/// 2d, 6.
const CLIP_BODY: &[Field] = &[
    flag(0, 20, "Force User Clip Distance Cull Test Enable Bitmask"), flag(0, 19, "Vertex Sub Pixel Precision Select"),
    flag(0, 18, "Early Cull Enable"), flag(0, 17, "Force User Clip Distance Clip Test Enable Bitmask"), flag(0, 16, "Force Clip Mode"),
    bits(0, 11, 10, "Clipper Statistics Enable").among(0x3), bits(0, 7, 0, "User Clip Distance Cull Test Enable Bitmask"),
    flag(1, 31, "Clip Enable"), flag(1, 30, "API Mode"), flag(1, 28, "Viewport XY Clip Test Enable"), flag(1, 26, "Guardband Clip Test Enable"),
    bits(1, 23, 16, "User Clip Distance Clip Test Enable Bitmask"), bits(1, 15, 13, "Clip Mode").among(0x19),
    flag(1, 9, "Perspective Divide Disable"), flag(1, 8, "Non-Perspective Barycentric Enable"),
    bits(1, 5, 4, "Triangle Strip/List Provoking Vertex Select").among(0x7), bits(1, 3, 2, "Line Strip/List Provoking Vertex Select").among(0x3),
    bits(1, 1, 0, "Triangle Fan Provoking Vertex Select").among(0x7), bits(2, 27, 17, "Minimum Point Width"), bits(2, 16, 6, "Maximum Point Width"),
    flag(2, 5, "Force Zero RTA Index Enable"), bits(2, 3, 0, "Maximum VP Index"),
];
/// 2d, 15.
const CONSTANT_BODY: &[Field] = &[
    bits(0, 31, 16, "Constant Buffer 1 Read Length"), bits(0, 15, 0, "Constant Buffer 0 Read Length"),
    bits(1, 31, 16, "Constant Buffer 3 Read Length"), bits(1, 15, 0, "Constant Buffer 2 Read Length"), at(2, 63, 5, "Pointer To Constant Buffer 0"),
    at(4, 63, 5, "Pointer To Constant Buffer 1"), at(6, 63, 5, "Pointer To Constant Buffer 2"), at(8, 63, 5, "Pointer To Constant Buffer 3"),
];
/// 2d, 18.
const CPS_POINTERS_BODY: &[Field] = &[
    at(0, 31, 5, "Coarse Pixel Shading State Array Pointer"),
];
/// 2d, 19.
const DEPTH_BOUNDS_BODY: &[Field] = &[
    flag(0, 0, "Depth Bounds Test Enable"), bits(1, 31, 0, "Depth Bounds Test Min Value"), bits(2, 31, 0, "Depth Bounds Test Max Value"),
];
/// 2d, 20.
const DS_BODY: &[Field] = &[
    at(0, 63, 6, "Kernel Start Pointer"), flag(2, 30, "Vector Mask Enable"), bits(2, 29, 27, "Sampler Count").among(0x1f),
    bits(2, 25, 18, "Binding Table Entry Count"), flag(2, 17, "Thread Dispatch Priority"), flag(2, 16, "Floating Point Mode"),
    flag(2, 14, "Accesses UAV"), flag(2, 13, "Illegal Opcode Exception Enable"), flag(2, 7, "Software Exception Enable"),
    at(3, 31, 10, "Scratch Space Base Pointer"), bits(3, 3, 0, "Per-Thread Scratch Space"),
    bits(5, 24, 20, "Dispatch GRF Start Register For URB Data"), bits(5, 17, 11, "Patch URB Entry Read Length"),
    bits(5, 9, 4, "Patch URB Entry Read Offset"), bits(6, 30, 21, "Maximum Number of Threads"), flag(6, 10, "Statistics Enable"),
    flag(6, 9, "PrimitiveID Not Required"), bits(6, 4, 3, "Dispatch Mode").among(0x7), flag(6, 2, "Compute W Coordinate Enable"),
    flag(6, 1, "Cache Disable"), flag(6, 0, "Function Enable"), bits(7, 26, 21, "Vertex URB Entry Output Read Offset"),
    bits(7, 20, 16, "Vertex URB Entry Output Length"), bits(7, 15, 8, "User Clip Distance Clip Test Enable Bitmask"),
    bits(7, 7, 0, "User Clip Distance Cull Test Enable Bitmask"), at(8, 63, 6, "DUAL_PATCH Kernel Start Pointer"),
];
/// 2d, 28.
const GS_BODY: &[Field] = &[
    at(0, 63, 6, "Kernel Start Pointer"), flag(2, 31, "Single Program Flow"), flag(2, 30, "Vector Mask Enable"),
    bits(2, 29, 27, "Sampler Count").among(0x1f), bits(2, 25, 18, "Binding Table Entry Count"), flag(2, 17, "Thread Dispatch Priority"),
    flag(2, 16, "Floating Point Mode"), flag(2, 13, "Illegal Opcode Exception Enable"), flag(2, 12, "Accesses UAV"),
    flag(2, 11, "Mask Stack Exception Enable"), flag(2, 7, "Software Exception Enable"), bits(2, 5, 0, "Expected Vertex Count"),
    at(3, 31, 10, "Scratch Space Base Pointer"), bits(3, 3, 0, "Per-Thread Scratch Space"),
    bits(5, 30, 29, "Dispatch GRF Start Register For URB Data [5:4]"), bits(5, 28, 23, "Output Vertex Size"), bits(5, 22, 17, "Output Topology"),
    bits(5, 16, 11, "Vertex URB Entry Read Length"), flag(5, 10, "Include Vertex Handles"), bits(5, 9, 4, "Vertex URB Entry Read Offset"),
    bits(5, 3, 0, "Dispatch GRF Start Register For URB Data"), bits(6, 23, 20, "Control Data Header Size"), bits(6, 19, 15, "Instance Control"),
    bits(6, 14, 13, "Default Stream Id"), bits(6, 12, 11, "Dispatch Mode"), flag(6, 10, "Statistics Enable"),
    bits(6, 9, 5, "Invocations Increment Value"), flag(6, 4, "Include Primitive ID"), flag(6, 3, "Hint"), flag(6, 2, "Reorder Mode"),
    flag(6, 1, "Discard Adjacency Enable"), flag(6, 0, "Enable"), flag(7, 31, "Control Data Format"), flag(7, 30, "Static Output"),
    bits(7, 26, 16, "Static Output Vertex Count"), bits(7, 8, 0, "Maximum Number of Threads"),
    bits(8, 26, 21, "Vertex URB Entry Output Read Offset"), bits(8, 20, 16, "Vertex URB Entry Output Length"),
    bits(8, 15, 8, "User Clip Distance Clip Test Enable Bitmask"), bits(8, 7, 0, "User Clip Distance Cull Test Enable Bitmask"),
];
/// 2d, 38.
const HIER_DEPTH_BUFFER_BODY: &[Field] = &[
    mocs(0, 31, 25, "Hierarchical Depth Buffer Object Control State"), bits(0, 23, 22, "Tiled Mode").among(0x7),
    flag(0, 20, "Write thru enable for Texture"), bits(0, 16, 0, "Surface Pitch"), at(1, 63, 0, "Surface Base Address"),
    bits(3, 14, 0, "Surface QPitch"),
];
/// 2d, 41.
const HS_BODY: &[Field] = &[
    bits(0, 29, 27, "Sampler Count").among(0x1f), bits(0, 25, 18, "Binding Table Entry Count"), flag(0, 17, "Thread Dispatch Priority"),
    flag(0, 16, "Floating Point Mode"), flag(0, 13, "Illegal Opcode Exception Enable"), flag(0, 12, "Software Exception Enable"),
    flag(1, 31, "Enable"), flag(1, 29, "Statistics Enable"), bits(1, 16, 8, "Maximum Number of Threads"), bits(1, 4, 0, "Instance Count"),
    at(2, 63, 6, "Kernel Start Pointer"), at(4, 31, 10, "Scratch Space Base Pointer"), bits(4, 3, 0, "Per-Thread Scratch Space"),
    flag(6, 28, "Dispatch GRF Start Register For URB Data [5]"), flag(6, 27, "Single Program Flow"), flag(6, 26, "Vector Mask Enable"),
    flag(6, 25, "Accesses UAV"), flag(6, 24, "Include Vertex Handles"), bits(6, 23, 19, "Dispatch GRF Start Register For URB Data"),
    bits(6, 18, 17, "Dispatch Mode").among(0x7), bits(6, 16, 11, "Vertex URB Entry Read Length"), bits(6, 9, 4, "Vertex URB Entry Read Offset"),
    bits(6, 3, 1, "Patch Count Threshold"), flag(6, 0, "Include Primitive ID"),
];
/// 2d, 48.
const INDEX_BUFFER_BODY: &[Field] = &[
    flag(0, 11, "L3 Bypass Disable"), bits(0, 9, 8, "Index Format").among(0x7), mocs(0, 6, 0, "Memory Object Control State"),
    at(1, 63, 0, "Buffer Starting Address"), bits(3, 31, 0, "Buffer Size"),
];
/// 2d, 50.
const MULTISAMPLE_BODY: &[Field] = &[
    flag(0, 5, "Pixel Position Offset Enable"), flag(0, 4, "Pixel Location"), bits(0, 3, 1, "Number of Multisamples").among(0x1f),
];
/// 2d, 52.
const PRIMITIVE_REPLICATION_BODY: &[Field] = &[
    bits(0, 31, 16, "Replica Mask"), bits(0, 3, 0, "Replication Count"), bits(1, 31, 28, "Viewport Offset[7]"),
    bits(1, 27, 24, "Viewport Offset[6]"), bits(1, 23, 20, "Viewport Offset[5]"), bits(1, 19, 16, "Viewport Offset[4]"),
    bits(1, 15, 12, "Viewport Offset[3]"), bits(1, 11, 8, "Viewport Offset[2]"), bits(1, 7, 4, "Viewport Offset[1]"),
    bits(1, 3, 0, "Viewport Offset[0]"), bits(2, 31, 28, "Viewport Offset[15]"), bits(2, 27, 24, "Viewport Offset[14]"),
    bits(2, 23, 20, "Viewport Offset[13]"), bits(2, 19, 16, "Viewport Offset[12]"), bits(2, 15, 12, "Viewport Offset[11]"),
    bits(2, 11, 8, "Viewport Offset[10]"), bits(2, 7, 4, "Viewport Offset[9]"), bits(2, 3, 0, "Viewport Offset[8]"),
    bits(3, 31, 28, "RTAI Offset[7]"), bits(3, 27, 24, "RTAI Offset[6]"), bits(3, 23, 20, "RTAI Offset[5]"), bits(3, 19, 16, "RTAI Offset[4]"),
    bits(3, 15, 12, "RTAI Offset[3]"), bits(3, 11, 8, "RTAI Offset[2]"), bits(3, 7, 4, "RTAI Offset[1]"), bits(3, 3, 0, "RTAI Offset[0]"),
    bits(4, 31, 28, "RTAI Offset[15]"), bits(4, 27, 24, "RTAI Offset[14]"), bits(4, 23, 20, "RTAI Offset[13]"), bits(4, 19, 16, "RTAI Offset[12]"),
    bits(4, 15, 12, "RTAI Offset[11]"), bits(4, 11, 8, "RTAI Offset[10]"), bits(4, 7, 4, "RTAI Offset[9]"), bits(4, 3, 0, "RTAI Offset[8]"),
];
/// 2d, 56.
const PS_BLEND_BODY: &[Field] = &[
    flag(0, 31, "Alpha To Coverage Enable"), flag(0, 30, "Has Writeable RT"), flag(0, 29, "Color Buffer Blend Enable"),
    bits(0, 28, 24, "Source Alpha Blend Factor"), bits(0, 23, 19, "Destination Alpha Blend Factor"), bits(0, 18, 14, "Source Blend Factor"),
    bits(0, 13, 9, "Destination Blend Factor"), flag(0, 8, "Alpha Test Enable"), flag(0, 7, "Independent Alpha Blend Enable"),
];
/// 2d, 68.
const PS_EXTRA_BODY: &[Field] = &[
    flag(0, 31, "Pixel Shader Valid"), flag(0, 30, "Pixel Shader Does not write to RT"), flag(0, 29, "oMask Present to Render Target"),
    flag(0, 28, "Pixel Shader Kills Pixel"), bits(0, 27, 26, "Pixel Shader Computed Depth Mode"), flag(0, 25, "Force Computed Depth Enable"),
    flag(0, 24, "Pixel Shader Uses Source Depth"), flag(0, 23, "Pixel Shader Uses Source W"),
    flag(0, 22, "Pixel Shader Requires Requested Coarse Pixel Shading Size"),
    flag(0, 21, "Pixel Shader Requires Source Depth and/or W Plane Coefficients"),
    flag(0, 20, "Pixel Shader Requires Perspective Bary Plane Coefficients"),
    flag(0, 19, "Pixel Shader Requires Non-Perspective Bary Plane Coefficients"), flag(0, 18, "Pixel Shader Requires Subpixel Sample Offsets"),
    loose(0, 16, 12), flag(0, 11, "PS has Evaluate Message"), flag(0, 8, "Attribute Enable"), flag(0, 7, "Pixel Shader Disables Alpha To Coverage"),
    flag(0, 6, "Pixel Shader Is Per Sample"), flag(0, 5, "Pixel Shader Computes Stencil"), flag(0, 4, "Pixel Shader Is Per Coarse Pixel"),
    flag(0, 3, "Pixel Shader Pulls Bary"), flag(0, 2, "Pixel Shader Has UAV"), bits(0, 1, 0, "Input Coverage Mask State"),
];
/// 2d, 58.
const PS_BODY: &[Field] = &[
    at(0, 63, 6, "Kernel Start Pointer 0"), flag(2, 31, "Single Program Flow"), flag(2, 30, "Vector Mask Enable"),
    bits(2, 29, 27, "Sampler Count").among(0x1f), flag(2, 26, "Single Precision Denormal Mode"), bits(2, 25, 18, "Binding Table Entry Count"),
    flag(2, 17, "Thread Dispatch Priority"), flag(2, 16, "Floating Point Mode"), bits(2, 15, 14, "Rounding Mode"),
    flag(2, 13, "Illegal Opcode Exception Enable"), flag(2, 11, "Mask Stack Exception Enable"), flag(2, 7, "Software Exception Enable"),
    at(3, 31, 10, "Scratch Space Base Pointer"), bits(3, 3, 0, "Per Thread Scratch Space"),
    bits(5, 31, 23, "Maximum Number of Fused Threads Per PSD"), flag(5, 21, "Pixel Scoreboard Disable"),
    bits(5, 19, 12, "Clear/Resolve BTI for Render Target"), flag(5, 11, "Push Constant Enable"), flag(5, 10, "3D Scoreboard Address Size select"),
    flag(5, 9, "Overlapping Subspans Enable"), flag(5, 8, "Render Target Fast Clear Enable"), bits(5, 7, 6, "Render Target Resolve Type"),
    flag(5, 5, "Dual-SIMD8 Dispatch Enabled"), bits(5, 4, 3, "Position XY Offset Select").among(0xd), flag(5, 2, "32 Pixel Dispatch Enable"),
    flag(5, 1, "16 Pixel Dispatch Enable"), flag(5, 0, "8 Pixel Dispatch Enable"),
    bits(6, 22, 16, "Dispatch GRF Start Register For Constant/Setup Data 0"),
    bits(6, 14, 8, "Dispatch GRF Start Register For Constant/Setup Data 1"), bits(6, 6, 0, "Dispatch GRF Start Register For Constant/Setup Data 2"),
    at(7, 63, 6, "Kernel Start Pointer 1"), at(9, 63, 6, "Kernel Start Pointer 2"),
];
/// 2d, 74.
const PTBR_MARKER_BODY: &[Field] = &[
    flag(0, 1, "End of Tile"), flag(0, 0, "Start of Tile"),
];
/// 2d, 75.
const PTBR_TILE_SELECT_BODY: &[Field] = &[
    flag(0, 31, "Free Render List Disable"), flag(0, 30, "Geometry Statistics Disable"), bits(0, 23, 16, "Render List Index"),
    bits(0, 9, 0, "Tile Rect Array Index"),
];
/// 2d, 77.
const RASTER_BODY: &[Field] = &[
    flag(0, 26, "Viewport Z Far Clip Test Enable"), flag(0, 24, "Conservative Rasterization Enable"), bits(0, 23, 22, "API Mode").among(0x7),
    flag(0, 21, "Front Winding"), bits(0, 20, 18, "Forced Sample Count").among(0x3f), bits(0, 17, 16, "Cull Mode"),
    flag(0, 14, "Force Multisampling"), flag(0, 13, "Smooth Point Enable"), flag(0, 12, "DX Multisample Rasterization Enable"),
    bits(0, 11, 10, "DX Multisample Rasterization Mode"), flag(0, 9, "Global Depth Offset Enable Solid"),
    flag(0, 8, "Global Depth Offset Enable Wireframe"), flag(0, 7, "Global Depth Offset Enable Point"),
    bits(0, 6, 5, "Front Face Fill Mode").among(0x7), bits(0, 4, 3, "Back Face Fill Mode").among(0x7), flag(0, 2, "Antialiasing Enable"),
    flag(0, 1, "Scissor Rectangle Enable"), flag(0, 0, "Viewport Z Near Clip Test Enable"), bits(1, 31, 0, "Global Depth Offset Constant"),
    bits(2, 31, 0, "Global Depth Offset Scale"), bits(3, 31, 0, "Global Depth Offset Clamp"),
];
/// 2d, 82.
const SAMPLE_MASK_BODY: &[Field] = &[
    bits(0, 15, 0, "Sample Mask"),
];
/// 2d, 83.
const SAMPLER_STATE_POINTERS_BODY: &[Field] = &[
    at(0, 31, 5, "Pointer to Sampler State"),
];
/// 2d, 84.
const SBE_BODY: &[Field] = &[
    flag(0, 29, "Force Vertex URB Entry Read Length"), flag(0, 28, "Force Vertex URB Entry Read Offset"),
    bits(0, 27, 22, "Number of SF Output Attributes"), flag(0, 21, "Attribute Swizzle Enable"),
    flag(0, 20, "Point Sprite Texture Coordinate Origin"), flag(0, 19, "Primitive ID Override Component W"),
    flag(0, 18, "Primitive ID Override Component Z"), flag(0, 17, "Primitive ID Override Component Y"),
    flag(0, 16, "Primitive ID Override Component X"), bits(0, 15, 11, "Vertex URB Entry Read Length"),
    bits(0, 10, 5, "Vertex URB Entry Read Offset"), bits(0, 4, 0, "Primitive ID Override Attribute Select"),
    bits(1, 31, 0, "Point Sprite Texture Coordinate Enable"), bits(2, 31, 0, "Constant Interpolation Enable"),
    bits(3, 31, 30, "Attribute 15 Active Component Format"), bits(3, 29, 28, "Attribute 14 Active Component Format"),
    bits(3, 27, 26, "Attribute 13 Active Component Format"), bits(3, 25, 24, "Attribute 12 Active Component Format"),
    bits(3, 23, 22, "Attribute 11 Active Component Format"), bits(3, 21, 20, "Attribute 10 Active Component Format"),
    bits(3, 19, 18, "Attribute 9 Active Component Format"), bits(3, 17, 16, "Attribute 8 Active Component Format"),
    bits(3, 15, 14, "Attribute 7 Active Component Format"), bits(3, 13, 12, "Attribute 6 Active Component Format"),
    bits(3, 11, 10, "Attribute 5 Active Component Format"), bits(3, 9, 8, "Attribute 4 Active Component Format"),
    bits(3, 7, 6, "Attribute 3 Active Component Format"), bits(3, 5, 4, "Attribute 2 Active Component Format"),
    bits(3, 3, 2, "Attribute 1 Active Component Format"), bits(3, 1, 0, "Attribute 0 Active Component Format"),
    bits(4, 31, 30, "Attribute 31 Active Component Format"), bits(4, 29, 28, "Attribute 30 Active Component Format"),
    bits(4, 27, 26, "Attribute 29 Active Component Format"), bits(4, 25, 24, "Attribute 28 Active Component Format"),
    bits(4, 23, 22, "Attribute 27 Active Component Format"), bits(4, 21, 20, "Attribute 26 Active Component Format"),
    bits(4, 19, 18, "Attribute 25 Active Component Format"), bits(4, 17, 16, "Attribute 24 Active Component Format"),
    bits(4, 15, 14, "Attribute 23 Active Component Format"), bits(4, 13, 12, "Attribute 22 Active Component Format"),
    bits(4, 11, 10, "Attribute 21 Active Component Format"), bits(4, 9, 8, "Attribute 20 Active Component Format"),
    bits(4, 7, 6, "Attribute 19 Active Component Format"), bits(4, 5, 4, "Attribute 18 Active Component Format"),
    bits(4, 3, 2, "Attribute 17 Active Component Format"), bits(4, 1, 0, "Attribute 16 Active Component Format"),
];
/// 2d, 91.
const SBE_SWIZ_BODY: &[Field] = &[
    bits(8, 31, 28, "Attribute 07 Wrap Shortest Enables"), bits(8, 27, 24, "Attribute 06 Wrap Shortest Enables"),
    bits(8, 23, 20, "Attribute 05 Wrap Shortest Enables"), bits(8, 19, 16, "Attribute 04 Wrap Shortest Enables"),
    bits(8, 15, 12, "Attribute 03 Wrap Shortest Enables"), bits(8, 11, 8, "Attribute 02 Wrap Shortest Enables"),
    bits(8, 7, 4, "Attribute 01 Wrap Shortest Enables"), bits(8, 3, 0, "Attribute 00 Wrap Shortest Enables"),
    bits(9, 31, 28, "Attribute 15 Wrap Shortest Enables"), bits(9, 27, 24, "Attribute 14 Wrap Shortest Enables"),
    bits(9, 23, 20, "Attribute 13 Wrap Shortest Enables"), bits(9, 19, 16, "Attribute 12 Wrap Shortest Enables"),
    bits(9, 15, 12, "Attribute 11 Wrap Shortest Enables"), bits(9, 11, 8, "Attribute 10 Wrap Shortest Enables"),
    bits(9, 7, 4, "Attribute 09 Wrap Shortest Enables"), bits(9, 3, 0, "Attribute 08 Wrap Shortest Enables"),
];
/// 2d, 93.
const SCISSOR_STATE_POINTERS_BODY: &[Field] = &[
    at(0, 31, 5, "Scissor Rect Pointer"),
];
/// 2d, 94.
const SF_BODY: &[Field] = &[
    bits(0, 29, 12, "Line Width"), flag(0, 11, "Legacy Global Depth Bias Enable"), flag(0, 10, "Statistics Enable"),
    flag(0, 1, "Viewport Transform Enable"), bits(1, 30, 29, "Deref Block Size"), loose(1, 28, 28), bits(1, 17, 16, "Line End Cap Antialiasing Region Width"), loose(1, 13, 13), loose(1, 11, 0),
    flag(2, 31, "Last Pixel Enable"), bits(2, 30, 29, "Triangle Strip/List Provoking Vertex Select").among(0x7),
    bits(2, 28, 27, "Line Strip/List Provoking Vertex Select").among(0x3), bits(2, 26, 25, "Triangle Fan Provoking Vertex Select").among(0x7),
    flag(2, 14, "AA Line Distance Mode"), flag(2, 13, "Smooth Point Enable"), flag(2, 12, "Vertex Sub Pixel Precision Select"),
    flag(2, 11, "Point Width Source"), bits(2, 10, 0, "Point Width"),
];
/// 2d, 99.
const SO_BUFFER_INDEX_BODY: &[Field] = &[
    flag(0, 31, "SO Buffer Enable"), mocs(0, 28, 22, "SO Buffer Object Control State"), flag(0, 21, "Stream Offset Write Enable"),
    flag(0, 20, "Stream Output Buffer Offset Address Enable"), at(1, 63, 2, "Surface Base Address"), bits(3, 29, 0, "Surface Size"),
    at(4, 63, 2, "Stream Output Buffer Offset Address"), bits(6, 31, 0, "Stream Offset"),
];
/// 2d, 101.
const STENCIL_BUFFER_BODY: &[Field] = &[
    bits(0, 31, 29, "Surface Type").among(0x8a), flag(0, 28, "Stencil Write Enable"), flag(0, 27, "Null Page Coherency Enable"),
    flag(0, 25, "Stencil Compression Enable"), flag(0, 24, "Control Surface Enable"), flag(0, 23, "Corner Texel Mode"),
    bits(0, 16, 0, "Surface Pitch"), at(1, 63, 0, "Surface Base Address"), bits(3, 30, 17, "Height"), bits(3, 14, 1, "Width"),
    bits(4, 30, 20, "Depth"), bits(4, 18, 8, "Minimum Array Element"), mocs(4, 6, 0, "Stencil Buffer Object Control State"),
    bits(5, 31, 30, "Tiled Mode").among(0x7), bits(5, 29, 26, "Mip Tail Start LOD"), bits(6, 31, 21, "Render Target View Extent"),
    bits(6, 19, 16, "Surf LOD"), bits(6, 14, 0, "Surface QPitch"),
];
/// 2d, 109.
const STREAMOUT_BODY: &[Field] = &[
    flag(0, 31, "SO Function Enable"), flag(0, 30, "API Rendering Disable"), bits(0, 28, 27, "Render Stream Select"), flag(0, 26, "Reorder Mode"),
    flag(0, 25, "SO Statistics Enable"), bits(0, 24, 23, "Force Rendering"), flag(1, 29, "Stream 3 Vertex Read Offset"),
    bits(1, 28, 24, "Stream 3 Vertex Read Length"), flag(1, 21, "Stream 2 Vertex Read Offset"), bits(1, 20, 16, "Stream 2 Vertex Read Length"),
    flag(1, 13, "Stream 1 Vertex Read Offset"), bits(1, 12, 8, "Stream 1 Vertex Read Length"), flag(1, 5, "Stream 0 Vertex Read Offset"),
    bits(1, 4, 0, "Stream 0 Vertex Read Length"), bits(2, 27, 16, "Buffer 1 Surface Pitch"), bits(2, 11, 0, "Buffer 0 Surface Pitch"),
    bits(3, 27, 16, "Buffer 3 Surface Pitch"), bits(3, 11, 0, "Buffer 2 Surface Pitch"),
];
/// 2d, 113.
const TE_BODY: &[Field] = &[
    bits(0, 23, 22, "Patch Header Layout").among(0xd), flag(0, 20, "Tessellation Factor Format"), flag(0, 19, "Tessellation Scale Factor Enable"),
    bits(0, 13, 12, "Partitioning"), bits(0, 9, 8, "Output Topology"), bits(0, 5, 4, "TE Domain").among(0x7), bits(0, 2, 1, "TE Mode"),
    flag(0, 0, "TE Enable"), bits(1, 31, 0, "Maximum Tessellation Factor Odd"), bits(2, 31, 0, "Maximum Tessellation Factor Not Odd"),
    bits(3, 31, 0, "Tessellation Scale Factor"),
];
/// 2d, 117.
const URB_ALLOC_DS_BODY: &[Field] = &[
    bits(0, 28, 21, "DS URB Starting Address SliceN"), bits(0, 17, 10, "DS URB Starting Address Slice0"),
    bits(0, 9, 0, "DS URB Entry Allocation Size"), bits(1, 31, 16, "DS Number of URB Entries SliceN"),
    bits(1, 15, 0, "DS Number of URB Entries Slice0"),
];
/// 2d, 119.
const URB_ALLOC_GS_BODY: &[Field] = &[
    bits(0, 28, 21, "GS URB Starting Address SliceN"), bits(0, 17, 10, "GS URB Starting Address Slice0"),
    bits(0, 9, 0, "GS URB Entry Allocation Size"), bits(1, 31, 16, "GS Number of URB Entries SliceN"),
    bits(1, 15, 0, "GS Number of URB Entries Slice0"),
];
/// 2d, 121.
const URB_ALLOC_HS_BODY: &[Field] = &[
    bits(0, 28, 21, "HS URB Starting Address SliceN"), bits(0, 17, 10, "HS URB Starting Address Slice0"),
    bits(0, 9, 0, "HS URB Entry Allocation Size"), bits(1, 31, 16, "HS Number of URB Entries SliceN"),
    bits(1, 15, 0, "HS Number of URB Entries Slice0"),
];
/// 2d, 123.
const URB_ALLOC_VS_BODY: &[Field] = &[
    bits(0, 28, 21, "VS URB Starting Address SliceN"), bits(0, 17, 10, "VS URB Starting Address Slice0"),
    bits(0, 9, 0, "VS URB Entry Allocation Size"), bits(1, 31, 16, "VS Number of URB Entries SliceN"),
    bits(1, 15, 0, "VS Number of URB Entries Slice0"),
];
/// 2d, 125.
const URB_DS_BODY: &[Field] = &[
    bits(0, 31, 25, "DS URB Starting Address"), bits(0, 24, 16, "DS URB Entry Allocation Size"), bits(0, 15, 0, "DS Number of URB Entries"),
];
/// 2d, 126.
const URB_GS_BODY: &[Field] = &[
    bits(0, 31, 25, "GS URB Starting Address"), bits(0, 24, 16, "GS URB Entry Allocation Size"), bits(0, 15, 0, "GS Number of URB Entries"),
];
/// 2d, 127.
const URB_HS_BODY: &[Field] = &[
    bits(0, 31, 25, "HS URB Starting Address"), bits(0, 24, 16, "HS URB Entry Allocation Size"), bits(0, 15, 0, "HS Number of URB Entries"),
];
/// 2d, 128.
const URB_VS_BODY: &[Field] = &[
    bits(0, 31, 25, "VS URB Starting Address"), bits(0, 24, 16, "VS URB Entry Allocation Size"), bits(0, 15, 0, "VS Number of URB Entries"),
];
/// 2d, 132.
const VF_INSTANCING_BODY: &[Field] = &[
    flag(0, 9, "Instance Stride Enable"), flag(0, 8, "Instancing Enable"), bits(0, 5, 0, "Vertex Element Index"),
    bits(1, 31, 0, "Instance Advancement State"),
];
/// 2d, 130.
const VF_BODY: &[Field] = &[
    bits(0, 31, 0, "Cut Index"),
];
/// 2d, 134.
const VF_SGVS_2_BODY: &[Field] = &[
    flag(0, 31, "XP1 Enable"), bits(0, 30, 29, "XP1 Component Number"), flag(0, 28, "XP1 Source Select"), bits(0, 21, 16, "XP1 Element Offset"),
    flag(0, 15, "XP0 Enable"), bits(0, 14, 13, "XP0 Component Number"), flag(0, 12, "XP0 Source Select"), bits(0, 5, 0, "XP0 Element Offset"),
    flag(1, 15, "XP2 Enable"), bits(1, 14, 13, "XP2 Component Number"), bits(1, 5, 0, "XP2 Element Offset"),
];
/// 2d, 137.
const VF_SGVS_BODY: &[Field] = &[
    flag(0, 31, "InstanceID Enable"), bits(0, 30, 29, "InstanceID Component Number"), bits(0, 21, 16, "InstanceID Element Offset"),
    flag(0, 15, "VertexID Enable"), bits(0, 14, 13, "VertexID Component Number"), bits(0, 5, 0, "VertexID Element Offset"),
];
/// 2d, 139.
const VF_TOPOLOGY_BODY: &[Field] = &[
    bits(0, 5, 0, "Primitive Topology Type"),
];
/// 2d, 140.
const VIEWPORT_STATE_POINTERS_CC_BODY: &[Field] = &[
    at(0, 31, 5, "CC Viewport Pointer"),
];
/// 2d, 141.
const VIEWPORT_STATE_POINTERS_SF_CLIP_BODY: &[Field] = &[
    at(0, 31, 6, "SF Clip Viewport Pointer"),
];
/// 2d, 142.
const VS_BODY: &[Field] = &[
    at(0, 63, 6, "Kernel Start Pointer"), flag(2, 30, "Vector Mask Enable"), bits(2, 29, 27, "Sampler Count").among(0x1f),
    bits(2, 25, 18, "Binding Table Entry Count"), flag(2, 17, "Thread Dispatch Priority"), flag(2, 16, "Floating Point Mode"),
    flag(2, 13, "Illegal Opcode Exception Enable"), flag(2, 12, "Accesses UAV"), flag(2, 7, "Software Exception Enable"),
    at(3, 31, 10, "Scratch Space Base Pointer"), bits(3, 3, 0, "Per-Thread Scratch Space"),
    bits(5, 24, 20, "Dispatch GRF Start Register For URB Data"), bits(5, 16, 11, "Vertex URB Entry Read Length"),
    bits(5, 9, 4, "Vertex URB Entry Read Offset"), bits(6, 31, 22, "Maximum Number of Threads"), flag(6, 10, "Statistics Enable"),
    flag(6, 9, "SIMD8 Single Instance Dispatch Enable"), flag(6, 2, "SIMD8 Dispatch Enable"), flag(6, 1, "Vertex Cache Disable"),
    flag(6, 0, "Function Enable"), bits(7, 26, 21, "Vertex URB Entry Output Read Offset"), bits(7, 20, 16, "Vertex URB Entry Output Length"),
    bits(7, 15, 8, "User Clip Distance Clip Test Enable Bitmask"), bits(7, 7, 0, "User Clip Distance Cull Test Enable Bitmask"),
];
/// 2d, 154.
const WM_CHROMAKEY_BODY: &[Field] = &[
    flag(0, 31, "ChromaKey Kill Enable"),
];
/// 2d, 155.
const WM_DEPTH_STENCIL_BODY: &[Field] = &[
    bits(0, 31, 29, "Stencil Fail Op"), bits(0, 28, 26, "Stencil Pass Depth Fail Op"), bits(0, 25, 23, "Stencil Pass Depth Pass Op"),
    bits(0, 22, 20, "Backface Stencil Test Function"), bits(0, 19, 17, "Backface Stencil Fail Op"),
    bits(0, 16, 14, "Backface Stencil Pass Depth Fail Op"), bits(0, 13, 11, "Backface Stencil Pass Depth Pass Op"),
    bits(0, 10, 8, "Stencil Test Function"), bits(0, 7, 5, "Depth Test Function"), flag(0, 4, "Double Sided Stencil Enable"),
    flag(0, 3, "Stencil Test Enable"), flag(0, 2, "Stencil Buffer Write Enable"), flag(0, 1, "Depth Test Enable"),
    flag(0, 0, "Depth Buffer Write Enable"), bits(1, 31, 24, "Stencil Test Mask"), bits(1, 23, 16, "Stencil Write Mask"),
    bits(1, 15, 8, "Backface Stencil Test Mask"), bits(1, 7, 0, "Backface Stencil Write Mask"), bits(2, 15, 8, "Stencil Reference Value"),
    bits(2, 7, 0, "Backface Stencil Reference Value"),
];
/// 2d, 158.
const WM_HZ_OP_BODY: &[Field] = &[
    flag(0, 31, "Stencil Buffer Clear Enable"), flag(0, 30, "Depth Buffer Clear Enable"), flag(0, 29, "Scissor Rectangle Enable"),
    flag(0, 28, "Depth Buffer Resolve Enable"), flag(0, 27, "Hierarchical Depth Buffer Resolve Enable"), flag(0, 26, "Pixel Position Offset Enable"),
    flag(0, 25, "Full Surface Depth and Stencil Clear"), flag(0, 24, "Stencil Buffer Resolve Enable"), bits(0, 23, 16, "Stencil Clear Value"),
    bits(0, 15, 13, "Number of Multisamples").among(0x1f), bits(1, 31, 16, "Clear Rectangle Y Min"), bits(1, 15, 0, "Clear Rectangle X Min"),
    bits(2, 31, 16, "Clear Rectangle Y Max"), bits(2, 15, 0, "Clear Rectangle X Max"), bits(3, 15, 0, "Sample Mask"),
];
/// 2d, 150.
const WM_BODY: &[Field] = &[
    flag(0, 31, "Statistics Enable"), flag(0, 26, "Legacy Diamond Line Rasterization"), bits(0, 22, 21, "Early Depth/Stencil Control").among(0x7),
    bits(0, 20, 19, "Force Thread Dispatch Enable").among(0x7), bits(0, 18, 17, "Position ZW Interpolation Mode").among(0xd),
    bits(0, 16, 11, "Barycentric Interpolation Mode"), bits(0, 9, 8, "Line End Cap Antialiasing Region Width"),
    bits(0, 7, 6, "Line Antialiasing Region Width"), flag(0, 4, "Polygon Stipple Enable"), flag(0, 3, "Line Stipple Enable"),
    flag(0, 2, "Point Rasterization Rule"), bits(0, 1, 0, "Force Kill Pixel Enable").among(0x7),
];

pub const COMMANDS: &[Command] = &[
    many("3DPRIMITIVE", "2a:1", 3, 0x00, 7, 3).head(&[
        loose(0, 15, 15), loose(1, 31, 10), flag(0, 12, "POSH Enable"), flag(0, 11, "Extended Parameters Present"), flag(0, 10, "Indirect Parameter Enable"),
        flag(0, 9, "UAV Coherency Required"), flag(0, 8, "Predicate Enable"), flag(1, 9, "End Offset Enable"), flag(1, 8, "Vertex Access Type"),
        bits(1, 5, 0, "Primitive Topology Type"), bits(2, 31, 0, "Vertex Count Per Instance"), bits(3, 31, 0, "Start Vertex Location"),
        bits(4, 31, 0, "Instance Count"), bits(5, 31, 0, "Start Instance Location"), bits(6, 31, 0, "Base Vertex Location"),
    ]).group(224, 32, 0, EXTENDED).check(rules::primitive),
    three("3DSTATE_3D_MODE", "2a:7", 1, 0x1E, 3).head(&[
        bits(1, 31, 16, "Mask Bits 1"), flag(1, 9, "Float Blend Optimization Disable"), flag(1, 6, "Slice Hashing Table Enable"),
        flag(1, 5, "Subslice Hashing Table Enable"), flag(1, 4, "3D Scoreboard Hashing Mode"), bits(1, 3, 2, "Subslice Hashing Mode"),
        bits(1, 1, 0, "Cross Slice Hashing Mode").among(0xb), bits(2, 31, 16, "Mask Bits 2"), mocs(2, 6, 0, "AMFS MOCS"),
    ]),
    three("3DSTATE_AA_LINE_PARAMETERS", "2a:10", 1, 0x0A, 3).head(&[
        bits(1, 31, 24, "AA Point Coverage Bias"), bits(1, 23, 16, "AA Coverage Bias"), bits(1, 15, 8, "AA Point Coverage Slope"),
        bits(1, 7, 0, "AA Coverage Slope"), bits(2, 31, 24, "AA Point Coverage EndCap Bias"), bits(2, 23, 16, "AA Coverage EndCap Bias"),
        bits(2, 15, 8, "AA Point Coverage EndCap Slope"), bits(2, 7, 0, "AA Coverage EndCap Slope"),
    ]),
    three("3DSTATE_BINDING_TABLE_POINTERS_DS", "2a:13", 0, 0x28, 2).body(BINDING_TABLE_POINTERS_BODY),
    three("3DSTATE_BINDING_TABLE_POINTERS_GS", "2a:14", 0, 0x29, 2).body(BINDING_TABLE_POINTERS_BODY),
    three("3DSTATE_BINDING_TABLE_POINTERS_HS", "2a:15", 0, 0x27, 2).body(BINDING_TABLE_POINTERS_BODY),
    three("3DSTATE_BINDING_TABLE_POINTERS_PS", "2a:16", 0, 0x2A, 2).head(&[flag(0, 15, "POSH-Enabled Render State Optimization Enable")]).body(BINDING_TABLE_POINTERS_BODY),
    three("3DSTATE_BINDING_TABLE_POINTERS_VS", "2a:17", 0, 0x26, 2).body(BINDING_TABLE_POINTERS_BODY),
    three("3DSTATE_BINDING_TABLE_POOL_ALLOC", "2a:18", 1, 0x19, 4).compute().head(&[
        at(1, 63, 12, "Binding Table Pool Base Address"), flag(1, 11, "Binding Table Pool Enable"), mocs(1, 6, 0, "Surface Object Control State"),
        bits(3, 31, 12, "Binding Table Pool Buffer Size"),
    ]).check(rules::pool_alloc),
    three("3DSTATE_BLEND_STATE_POINTERS", "2a:20", 0, 0x24, 2).body(BLEND_STATE_POINTERS_BODY),
    three("3DSTATE_CC_STATE_POINTERS", "2a:21", 0, 0x0E, 2).body(CC_STATE_POINTERS_BODY),
    three("3DSTATE_CHROMA_KEY", "2a:22", 1, 0x04, 4).compute().head(&[
        bits(1, 31, 30, "ChromaKey Table Index"), bits(2, 31, 0, "ChromaKey Low Value"), bits(3, 31, 0, "ChromaKey High Value"),
    ]),
    three("3DSTATE_CLEAR_PARAMS", "2a:24", 0, 0x04, 3).body(CLEAR_PARAMS_BODY),
    three("3DSTATE_CLIP", "2a:25", 0, 0x12, 4).body(CLIP_BODY).check(rules::clip),
    many("3DSTATE_CONSTANT_ALL", "2a:26", 0, 0x6D, 2, 2).head(&[
        flag(0, 15, "POSH-Enabled Render State Optimization Enable"), bits(0, 12, 8, "Shader Mask"), flag(1, 31, "Update Mode"),
        bits(1, 19, 16, "Pointer Buffer Mask"), mocs(1, 6, 0, "Constant Buffer Object Control State"),
    ]).group(64, 64, 0, CONSTANT_ALL_DATA).check(rules::constant_all),
    three("3DSTATE_CONSTANT_DS", "2a:29", 0, 0x1A, 11).head(&[mocs(0, 14, 8, "Constant Buffer Object Control State")]).body(CONSTANT_BODY).check(rules::constants),
    three("3DSTATE_CONSTANT_GS", "2a:31", 0, 0x16, 11).head(&[mocs(0, 14, 8, "Constant Buffer Object Control State")]).body(CONSTANT_BODY).check(rules::constants),
    three("3DSTATE_CONSTANT_HS", "2a:33", 0, 0x19, 11).head(&[mocs(0, 14, 8, "Constant Buffer Object Control State")]).body(CONSTANT_BODY).check(rules::constants),
    three("3DSTATE_CONSTANT_PS", "2a:35", 0, 0x17, 11).head(&[mocs(0, 14, 8, "Constant Buffer Object Control State")]).body(CONSTANT_BODY).check(rules::constants),
    three("3DSTATE_CONSTANT_VS", "2a:38", 0, 0x15, 11).head(&[mocs(0, 14, 8, "Constant Buffer Object Control State")]).body(CONSTANT_BODY).check(rules::constants),
    three("3DSTATE_CPS_POINTERS", "2a:40", 0, 0x22, 2).body(CPS_POINTERS_BODY),
    three("3DSTATE_DEPTH_BOUNDS", "2a:41", 0, 0x71, 4).head(&[
        flag(0, 15, "Depth Bounds Test Enable Modify Disable"), flag(0, 14, "Depth Bounds Test Value Modify Disable"),
    ]).body(DEPTH_BOUNDS_BODY),
    three("3DSTATE_DEPTH_BUFFER", "2a:42", 0, 0x05, 8).head(&[
        bits(1, 31, 29, "Surface Type").among(0x8a), flag(1, 28, "Depth Write Enable"), flag(1, 27, "Null Page Coherency Enable"),
        bits(1, 26, 24, "Surface Format").among(0x2a), flag(1, 23, "Corner Texel Mode"), flag(1, 22, "Hierarchical Depth Buffer Enable"),
        flag(1, 21, "Depth Buffer Compression Enable"), flag(1, 19, "Control Surface Enable"), bits(1, 17, 0, "Surface Pitch"),
        at(2, 63, 0, "Surface Base Address"), bits(4, 30, 17, "Height"), bits(4, 14, 1, "Width"), bits(5, 30, 20, "Depth"),
        bits(5, 18, 8, "Minimum Array Element"), mocs(5, 6, 0, "Depth Buffer Object Control State"), bits(6, 31, 30, "Tiled Mode").among(0x7),
        bits(6, 29, 26, "Mip Tail Start LOD"), bits(7, 31, 21, "Render Target View Extent"), bits(7, 19, 16, "Surf LOD"),
        bits(7, 14, 0, "Surface QPitch"),
    ]).check(rules::depth_buffer),
    three("3DSTATE_DRAWING_RECTANGLE", "2a:51", 1, 0x00, 4).head(&[
        bits(0, 15, 14, "Core Mode Select").among(0x7), bits(1, 31, 16, "Clipped Drawing Rectangle Y Min"),
        bits(1, 15, 0, "Clipped Drawing Rectangle X Min"), bits(2, 31, 16, "Clipped Drawing Rectangle Y Max"),
        bits(2, 15, 0, "Clipped Drawing Rectangle X Max"), bits(3, 31, 16, "Drawing Rectangle Origin Y"),
        bits(3, 15, 0, "Drawing Rectangle Origin X"),
    ]).check(rules::drawing_rectangle),
    three("3DSTATE_DS", "2a:54", 0, 0x1D, 11).body(DS_BODY).check(rules::ds),
    three("3DSTATE_GS", "2a:55", 0, 0x11, 10).body(GS_BODY).check(rules::gs),
    three("3DSTATE_HIER_DEPTH_BUFFER", "2a:56", 0, 0x07, 5).body(HIER_DEPTH_BUFFER_BODY).check(rules::hier_depth_buffer),
    three("3DSTATE_HS", "2a:57", 0, 0x1B, 9).body(HS_BODY).check(rules::hs),
    three("3DSTATE_INDEX_BUFFER", "2a:58", 0, 0x0A, 5).body(INDEX_BUFFER_BODY).check(rules::index_buffer),
    three("3DSTATE_LINE_STIPPLE", "2a:59", 1, 0x08, 3).head(&[
        flag(1, 31, "Modify Enable (Current Repeat Counter, Current Stipple Index)"), bits(1, 29, 21, "Current Repeat Counter"),
        bits(1, 19, 16, "Current Stipple Index"), bits(1, 15, 0, "Line Stipple Pattern"), bits(2, 31, 15, "Line Stipple Inverse Repeat Count"),
        bits(2, 8, 0, "Line Stipple Repeat Count"),
    ]),
    three("3DSTATE_MULTISAMPLE", "2a:61", 0, 0x0D, 2).body(MULTISAMPLE_BODY),
    three("3DSTATE_POLY_STIPPLE_OFFSET", "2a:62", 1, 0x06, 2).head(&[
        bits(1, 12, 8, "Polygon Stipple X Offset"), bits(1, 4, 0, "Polygon Stipple Y Offset"),
    ]),
    three("3DSTATE_POLY_STIPPLE_PATTERN", "2a:64", 1, 0x07, 33).group(32, 32, 0, PATTERN_ROW),
    three("3DSTATE_PRIMITIVE_REPLICATION", "2a:65", 0, 0x6C, 6).body(PRIMITIVE_REPLICATION_BODY),
    three("3DSTATE_PS_BLEND", "2a:66", 0, 0x4D, 2).body(PS_BLEND_BODY),
    three("3DSTATE_PS_EXTRA", "2a:67", 0, 0x4F, 2).head(&[flag(0, 15, "POSH-Enabled Render State Optimization Enable")]).body(PS_EXTRA_BODY).check(rules::ps_extra),
    three("3DSTATE_PS", "2a:68", 0, 0x20, 12).body(PS_BODY).check(rules::ps),
    three("3DSTATE_PTBR_FREE_LIST_BASE_ADDRESS", "2a:69", 1, 0x24, 3).head(&[
        at(1, 63, 12, "Free List Base Address"), mocs(1, 6, 0, "Free List Memory Object Control State"),
    ]),
    three("3DSTATE_PTBR_MARKER", "2a:71", 0, 0x6A, 2).body(PTBR_MARKER_BODY),
    three("3DSTATE_PTBR_PAGE_POOL_BASE_ADDRESS", "2a:72", 1, 0x21, 3).head(&[
        at(1, 63, 12, "Page Pool Base Address"), flag(1, 11, "Page Pool Restart Enable"), mocs(1, 6, 0, "Page Pool Memory Object Control State"),
    ]),
    three("3DSTATE_PTBR_RENDER_LIST_BASE_ADDRESS", "2a:74", 1, 0x23, 3).head(&[
        at(1, 63, 12, "Render List Base Address"), mocs(1, 6, 0, "Render List Memory Object Control State"),
    ]),
    three("3DSTATE_PTBR_TILE_PASS_INFO", "2a:76", 1, 0x22, 4).head(&[
        flag(1, 31, "End of Tile Pass"), flag(1, 30, "Start of Tile Pass"), flag(1, 29, "Tile Pass Flag Status"), bits(1, 9, 0, "Tile Count"),
        at(2, 31, 6, "Tile Rect Array Pointer"), at(3, 31, 6, "Render List Pointer"), flag(3, 0, "Initialize Render List"),
    ]),
    three("3DSTATE_PTBR_TILE_SELECT", "2a:80", 0, 0x6B, 2).body(PTBR_TILE_SELECT_BODY),
    three("3DSTATE_PUSH_CONSTANT_ALLOC_DS", "2a:81", 1, 0x14, 2).head(&[
        bits(1, 20, 16, "Constant Buffer Offset"), bits(1, 5, 0, "Constant Buffer Size"),
    ]).check(rules::push_alloc),
    three("3DSTATE_PUSH_CONSTANT_ALLOC_GS", "2a:83", 1, 0x15, 2).head(&[
        bits(1, 20, 16, "Constant Buffer Offset"), bits(1, 5, 0, "Constant Buffer Size"),
    ]).check(rules::push_alloc),
    three("3DSTATE_PUSH_CONSTANT_ALLOC_HS", "2a:85", 1, 0x13, 2).head(&[
        bits(1, 20, 16, "Constant Buffer Offset"), bits(1, 5, 0, "Constant Buffer Size"),
    ]).check(rules::push_alloc),
    three("3DSTATE_PUSH_CONSTANT_ALLOC_PS", "2a:87", 1, 0x16, 2).head(&[
        bits(1, 20, 16, "Constant Buffer Offset"), bits(1, 5, 0, "Constant Buffer Size"),
    ]).check(rules::push_alloc),
    three("3DSTATE_PUSH_CONSTANT_ALLOC_VS", "2a:89", 1, 0x12, 2).head(&[
        bits(1, 20, 16, "Constant Buffer Offset"), bits(1, 5, 0, "Constant Buffer Size"),
    ]).check(rules::push_alloc),
    three("3DSTATE_RASTER", "2a:91", 0, 0x50, 5).head(&[
        flag(0, 13, "Raster State Modify Disable"), flag(0, 12, "Front Winding Modify Disable"), flag(0, 11, "Cull Mode Modify Disable"),
        flag(0, 10, "Fill Mode Modify Disable"), flag(0, 9, "Viewport Z Clip Test Enable Modify Disable"),
        flag(0, 8, "Global Depth Offset Modify Disable"),
    ]).body(RASTER_BODY),
    three("3DSTATE_SAMPLE_MASK", "2a:93", 0, 0x18, 2).body(SAMPLE_MASK_BODY),
    three("3DSTATE_SAMPLE_PATTERN", "2a:94", 1, 0x1C, 9).head(&[
        bits(1, 31, 28, "16x Sample3 X Offset"), bits(1, 27, 24, "16x Sample3 Y Offset"), bits(1, 23, 20, "16x Sample2 X Offset"),
        bits(1, 19, 16, "16x Sample2 Y Offset"), bits(1, 15, 12, "16x Sample1 X Offset"), bits(1, 11, 8, "16x Sample1 Y Offset"),
        bits(1, 7, 4, "16x Sample0 X Offset"), bits(1, 3, 0, "16x Sample0 Y Offset"), bits(2, 31, 28, "16x Sample7 X Offset"),
        bits(2, 27, 24, "16x Sample7 Y Offset"), bits(2, 23, 20, "16x Sample6 X Offset"), bits(2, 19, 16, "16x Sample6 Y Offset"),
        bits(2, 15, 12, "16x Sample5 X Offset"), bits(2, 11, 8, "16x Sample5 Y Offset"), bits(2, 7, 4, "16x Sample4 X Offset"),
        bits(2, 3, 0, "16x Sample4 Y Offset"), bits(3, 31, 28, "16x Sample11 X Offset"), bits(3, 27, 24, "16x Sample11 Y Offset"),
        bits(3, 23, 20, "16x Sample10 X Offset"), bits(3, 19, 16, "16x Sample10 Y Offset"), bits(3, 15, 12, "16x Sample9 X Offset"),
        bits(3, 11, 8, "16x Sample9 Y Offset"), bits(3, 7, 4, "16x Sample8 X Offset"), bits(3, 3, 0, "16x Sample8 Y Offset"),
        bits(4, 31, 28, "16x Sample15 X Offset"), bits(4, 27, 24, "16x Sample15 Y Offset"), bits(4, 23, 20, "16x Sample14 X Offset"),
        bits(4, 19, 16, "16x Sample14 Y Offset"), bits(4, 15, 12, "16x Sample13 X Offset"), bits(4, 11, 8, "16x Sample13 Y Offset"),
        bits(4, 7, 4, "16x Sample12 X Offset"), bits(4, 3, 0, "16x Sample12 Y Offset"), bits(5, 31, 28, "8x Sample7 X Offset"),
        bits(5, 27, 24, "8x Sample7 Y Offset"), bits(5, 23, 20, "8x Sample6 X Offset"), bits(5, 19, 16, "8x Sample6 Y Offset"),
        bits(5, 15, 12, "8x Sample5 X Offset"), bits(5, 11, 8, "8x Sample5 Y Offset"), bits(5, 7, 4, "8x Sample4 X Offset"),
        bits(5, 3, 0, "8x Sample4 Y Offset"), bits(6, 31, 28, "8x Sample3 X Offset"), bits(6, 27, 24, "8x Sample3 Y Offset"),
        bits(6, 23, 20, "8x Sample2 X Offset"), bits(6, 19, 16, "8x Sample2 Y Offset"), bits(6, 15, 12, "8x Sample1 X Offset"),
        bits(6, 11, 8, "8x Sample1 Y Offset"), bits(6, 7, 4, "8x Sample0 X Offset"), bits(6, 3, 0, "8x Sample0 Y Offset"),
        bits(7, 31, 28, "4x Sample3 X Offset"), bits(7, 27, 24, "4x Sample3 Y Offset"), bits(7, 23, 20, "4x Sample2 X Offset"),
        bits(7, 19, 16, "4x Sample2 Y Offset"), bits(7, 15, 12, "4x Sample1 X Offset"), bits(7, 11, 8, "4x Sample1 Y Offset"),
        bits(7, 7, 4, "4x Sample0 X Offset"), bits(7, 3, 0, "4x Sample0 Y Offset"), bits(8, 23, 20, "1x Sample0 X Offset"),
        bits(8, 19, 16, "1x Sample0 Y Offset"), bits(8, 15, 12, "2x Sample1 X Offset"), bits(8, 11, 8, "2x Sample1 Y Offset"),
        bits(8, 7, 4, "2x Sample0 X Offset"), bits(8, 3, 0, "2x Sample0 Y Offset"),
    ]),
    three("3DSTATE_SAMPLER_STATE_POINTERS_DS", "2a:104", 0, 0x2D, 2).body(SAMPLER_STATE_POINTERS_BODY),
    three("3DSTATE_SAMPLER_STATE_POINTERS_GS", "2a:105", 0, 0x2E, 2).body(SAMPLER_STATE_POINTERS_BODY),
    three("3DSTATE_SAMPLER_STATE_POINTERS_HS", "2a:106", 0, 0x2C, 2).body(SAMPLER_STATE_POINTERS_BODY),
    three("3DSTATE_SAMPLER_STATE_POINTERS_PS", "2a:107", 0, 0x2F, 2).head(&[flag(0, 15, "POSH-Enabled Render State Optimization Enable")]).body(SAMPLER_STATE_POINTERS_BODY),
    three("3DSTATE_SAMPLER_STATE_POINTERS_VS", "2a:108", 0, 0x2B, 2).body(SAMPLER_STATE_POINTERS_BODY),
    three("3DSTATE_SBE", "2a:109", 0, 0x1F, 6).body(SBE_BODY).check(rules::sbe),
    three("3DSTATE_SBE_SWIZ", "2a:110", 0, 0x51, 11).body(SBE_SWIZ_BODY).group(32, 16, 16, SF_OUTPUT_ATTRIBUTE_DETAIL).check(rules::sbe_swiz),
    three("3DSTATE_SCISSOR_STATE_POINTERS", "2a:111", 0, 0x0F, 2).body(SCISSOR_STATE_POINTERS_BODY),
    three("3DSTATE_SF", "2a:112", 0, 0x13, 4).head(&[
        flag(0, 10, "SF State Modify Disable"), flag(0, 9, "Line Width Modify Disable"), flag(0, 8, "Point Width Modify Disable"),
    ]).body(SF_BODY).check(rules::sf),
    three("3DSTATE_SLICE_TABLE_STATE_POINTERS", "2a:114", 1, 0x20, 2).head(&[
        at(1, 31, 6, "Slice Hash Table State Pointer"), flag(1, 0, "Slice Hash State Pointer Valid"),
    ]),
    three("3DSTATE_SO_BUFFER_INDEX_0", "2a:115", 0, 0x60, 8).body(SO_BUFFER_INDEX_BODY),
    three("3DSTATE_SO_BUFFER_INDEX_1", "2a:116", 0, 0x61, 8).body(SO_BUFFER_INDEX_BODY),
    three("3DSTATE_SO_BUFFER_INDEX_2", "2a:117", 0, 0x62, 8).body(SO_BUFFER_INDEX_BODY),
    three("3DSTATE_SO_BUFFER_INDEX_3", "2a:118", 0, 0x63, 8).body(SO_BUFFER_INDEX_BODY),
    three("3DSTATE_SO_BUFFER", "2a:119", 1, 0x18, 8).head(&[
        flag(1, 31, "SO Buffer Enable"), bits(1, 30, 29, "SO Buffer Index"), mocs(1, 28, 22, "SO Buffer Object Control State"),
        flag(1, 21, "Stream Offset Write Enable"), flag(1, 20, "Stream Output Buffer Offset Address Enable"), at(2, 63, 2, "Surface Base Address"),
        bits(4, 29, 0, "Surface Size"), at(5, 63, 2, "Stream Output Buffer Offset Address"), bits(7, 31, 0, "Stream Offset"),
    ]),
    many("3DSTATE_SO_DECL_LIST", "2a:122", 1, 0x17, 3, 2).head(&[
        bits(1, 15, 12, "Stream to Buffer Selects [3]"), bits(1, 11, 8, "Stream to Buffer Selects [2]"),
        bits(1, 7, 4, "Stream to Buffer Selects [1]"), bits(1, 3, 0, "Stream to Buffer Selects [0]"), bits(2, 31, 24, "Num Entries [3]"),
        bits(2, 23, 16, "Num Entries [2]"), bits(2, 15, 8, "Num Entries [1]"), bits(2, 7, 0, "Num Entries [0]"),
    ]).group(96, 64, 0, SO_DECL_ENTRY).check(rules::so_decl_list),
    three("3DSTATE_STENCIL_BUFFER", "2a:125", 0, 0x06, 8).body(STENCIL_BUFFER_BODY).check(rules::stencil_buffer),
    three("3DSTATE_STREAMOUT", "2a:126", 0, 0x1E, 5).body(STREAMOUT_BODY).check(rules::streamout),
    three("3DSTATE_SUBSLICE_HASH_TABLE", "2a:127", 1, 0x1F, 14).head(&[
        bits(1, 31, 30, "TableMode").among(0x3), bits(1, 15, 0, "SliceHashCtrl"),
    ]).group(64, 32, 0, HASH_WORD),
    three("3DSTATE_TE", "2a:129", 0, 0x1C, 5).body(TE_BODY).check(rules::te),
    three("3DSTATE_URB_ALLOC_DS", "2a:130", 0, 0x5A, 3).body(URB_ALLOC_DS_BODY).check(rules::urb_ds),
    three("3DSTATE_URB_ALLOC_GS", "2a:132", 0, 0x5B, 3).body(URB_ALLOC_GS_BODY).check(rules::urb_gs),
    three("3DSTATE_URB_ALLOC_HS", "2a:134", 0, 0x59, 3).body(URB_ALLOC_HS_BODY).check(rules::urb_hs),
    three("3DSTATE_URB_ALLOC_VS", "2a:136", 0, 0x58, 3).body(URB_ALLOC_VS_BODY).check(rules::urb_vs),
    three("3DSTATE_URB_DS", "2a:138", 0, 0x32, 2).body(URB_DS_BODY).check(rules::urb_one_ds),
    three("3DSTATE_URB_GS", "2a:139", 0, 0x33, 2).body(URB_GS_BODY).check(rules::urb_one_gs),
    three("3DSTATE_URB_HS", "2a:140", 0, 0x31, 2).body(URB_HS_BODY).check(rules::urb_one_hs),
    three("3DSTATE_URB_VS", "2a:141", 0, 0x30, 2).body(URB_VS_BODY).check(rules::urb_one_vs),
    many("3DSTATE_VERTEX_BUFFERS", "2a:143", 0, 0x08, 5, 4).group(32, 128, 0, VERTEX_BUFFER_STATE).check(rules::vertex_buffers),
    many("3DSTATE_VERTEX_ELEMENTS", "2a:145", 0, 0x09, 3, 2).group(32, 64, 0, VERTEX_ELEMENT_STATE).check(rules::vertex_elements),
    three("3DSTATE_VF_COMPONENT_PACKING", "2a:147", 0, 0x55, 5).group(32, 4, 32, COMPONENT_ENABLES),
    three("3DSTATE_VF_INSTANCING", "2a:149", 0, 0x49, 3).body(VF_INSTANCING_BODY).check(rules::instancing),
    three("3DSTATE_VF", "2a:150", 0, 0x0C, 2).head(&[
        flag(0, 14, "Force Sequential Access Enable"), flag(0, 13, "InstanceID Offset Enable"), flag(0, 11, "VertexID Offset Enable"),
        flag(0, 10, "Sequential Draw Cut Index Enable"), flag(0, 9, "Component Packing Enable"), flag(0, 8, "Indexed Draw Cut Index Enable"),
    ]).body(VF_BODY),
    three("3DSTATE_VF_SGVS_2", "2a:153", 0, 0x56, 3).body(VF_SGVS_2_BODY),
    three("3DSTATE_VF_SGVS", "2a:155", 0, 0x4A, 2).body(VF_SGVS_BODY).check(rules::sgvs),
    Command::new("3DSTATE_VF_STATISTICS", "2a:157", 0xFFFF_0000, 0x680B_0000, Words::One).on(RENDER).head(&[flag(0, 0, "Statistics Enable")]),
    three("3DSTATE_VF_TOPOLOGY", "2a:158", 0, 0x4B, 2).body(VF_TOPOLOGY_BODY),
    three("3DSTATE_VIEWPORT_STATE_POINTERS_CC", "2a:159", 0, 0x23, 2).body(VIEWPORT_STATE_POINTERS_CC_BODY),
    three("3DSTATE_VIEWPORT_STATE_POINTERS_SF_CLIP", "2a:160", 0, 0x21, 2).body(VIEWPORT_STATE_POINTERS_SF_CLIP_BODY),
    three("3DSTATE_VS", "2a:161", 0, 0x10, 9).body(VS_BODY).check(rules::vs),
    three("3DSTATE_WM_CHROMAKEY", "2a:162", 0, 0x4C, 2).body(WM_CHROMAKEY_BODY),
    three("3DSTATE_WM_DEPTH_STENCIL", "2a:163", 0, 0x4E, 4).head(&[
        flag(0, 12, "Depth State Modify Disable"), flag(0, 11, "Stencil State Modify Disable"), flag(0, 10, "Stencil Write Mask Modify Disable"),
        flag(0, 9, "Stencil Test Mask Modify Disable"), flag(0, 8, "Stencil Reference Value Modify Disable"),
    ]).body(WM_DEPTH_STENCIL_BODY).check(rules::depth_stencil),
    three("3DSTATE_WM_HZ_OP", "2a:165", 0, 0x52, 5).body(WM_HZ_OP_BODY).check(rules::hz_op),
    three("3DSTATE_WM", "2a:167", 0, 0x14, 2).body(WM_BODY),
];
