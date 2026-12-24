//! The commands of the media and compute pipeline, and those that set what
//! all pipelines share (2a:463 to 2a:700, 2a:1120 to 2a:1270).

use super::*;

const fn pipe(name: &'static str, place: &'static str, opcode: u32, words: Words) -> Command {
    Command::new(name, place, 0xFFFF_0000, opcode << 16, words).compute()
}
const fn fixed(words: u16) -> Words {
    Words::Fixed { bits: 8, words }
}
const fn media(words: u16) -> Words {
    Words::Fixed { bits: 16, words }
}

pub const COMMANDS: &[Command] = &[
    pipe("STATE_BASE_ADDRESS", "2a:1256", 0x6101, fixed(22)).head(&[
        at(1, 63, 12, "General State Base Address"), mocs(1, 10, 4, "General State Memory Object Control State"),
        flag(1, 0, "General State Base Address Modify Enable"), mocs(3, 22, 16, "Stateless Data Port Access Memory Object Control State"),
        at(4, 63, 12, "Surface State Base Address"), mocs(4, 10, 4, "Surface State Memory Object Control State"),
        flag(4, 0, "Surface State Base Address Modify Enable"), at(6, 63, 12, "Dynamic State Base Address"),
        mocs(6, 10, 4, "Dynamic State Memory Object Control State"), flag(6, 0, "Dynamic State Base Address Modify Enable"),
        at(8, 63, 12, "Indirect Object Base Address"), mocs(8, 10, 4, "Indirect Object Memory Object Control State"),
        flag(8, 0, "Indirect Object Base Address Modify Enable"), at(10, 63, 12, "Instruction Base Address"),
        mocs(10, 10, 4, "Instruction Memory Object Control State"), flag(10, 0, "Instruction Base Address Modify Enable"),
        bits(12, 31, 12, "General State Buffer Size"), flag(12, 0, "General State Buffer Size Modify Enable"),
        bits(13, 31, 12, "Dynamic State Buffer Size"), flag(13, 0, "Dynamic State Buffer Size Modify Enable"),
        bits(14, 31, 12, "Indirect Object Buffer Size"), flag(14, 0, "Indirect Object Buffer Size Modify Enable"),
        bits(15, 31, 12, "Instruction Buffer Size"), flag(15, 0, "Instruction Buffer size Modify Enable"),
        at(16, 63, 12, "Bindless Surface State Base Address"), mocs(16, 10, 4, "Bindless Surface State Memory Object Control State"),
        flag(16, 0, "Bindless Surface State Base Address Modify Enable"), bits(18, 31, 12, "Bindless Surface State Size"),
        at(19, 63, 12, "Bindless Sampler State Base Address"), mocs(19, 10, 4, "Bindless Sampler State Memory Object Control State"),
        flag(19, 0, "Bindless Sampler State Base Address Modify Enable"), bits(21, 31, 12, "Bindless Sampler State Buffer Size"),
    ]).check(rules::base_address),
    pipe("STATE_SIP", "2a:1269", 0x6102, fixed(3)).head(&[at(1, 63, 4, "System Instruction Pointer")]),
    pipe("STATE_COMPUTE_MODE", "2a:1266", 0x6105, fixed(2)).head(&[
        bits(1, 31, 16, "Mask"), loose(1, 14, 14), flag(1, 13, "Disable L1 Invalidate for non-L1-cacheable Writes"),
        flag(1, 10, "Binding Table Alignment"), bits(1, 4, 3, "Force Non-Coherent"),
    ]),
    pipe("GPGPU_CSR_BASE_ADDRESS", "2a:463", 0x6104, fixed(3)).head(&[at(1, 63, 12, "GPGPU CSR Base Address")]),
    pipe("PIPELINE_SELECT", "2a:1131", 0x6904, Words::One).head(&[
        bits(0, 15, 8, "Mask Bits"), flag(0, 6, "Media Sampler Power Clock Gate Disable"), flag(0, 4, "Media Sampler DOP Clock Gate Enable"),
        flag(0, 3, "Render Sampler Power Gate Enable"), flag(0, 2, "Render Slice common Power Gate Enable"),
        bits(0, 1, 0, "Pipeline Selection").among(0x7),
    ]).check(rules::pipeline_select),
    pipe("PIPE_CONTROL", "2a:1120", 0x7A00, fixed(6)).head(&[
        flag(0, 9, "HDC Pipeline Flush"), flag(1, 30, "L3 Fabric Flush"), flag(1, 29, "Command Cache Invalidate Enable"),
        flag(1, 28, "Tile Cache Flush Enable"), loose(1, 27, 27), flag(1, 26, "Flush LLC"), flag(1, 25, "AMFS Flush Enable"),
        flag(1, 24, "Destination Address Type"), flag(1, 23, "LRI Post Sync Operation"), loose(1, 22, 22), flag(1, 21, "Store Data Index"),
        flag(1, 20, "Command Streamer Stall Enable"), flag(1, 19, "Global Snapshot Count Reset"), flag(1, 18, "TLB Invalidate"),
        flag(1, 17, "PSD Sync Enable"), flag(1, 16, "Generic Media State Clear"), bits(1, 15, 14, "Post Sync Operation"),
        flag(1, 13, "Depth Stall Enable"), flag(1, 12, "Render Target Cache Flush Enable"), flag(1, 11, "Instruction Cache Invalidate Enable"),
        flag(1, 10, "Texture Cache Invalidation Enable"), flag(1, 9, "Indirect State Pointers Disable"), flag(1, 8, "Notify Enable"),
        flag(1, 7, "Pipe Control Flush Enable"), loose(1, 6, 6), flag(1, 5, "DC Flush Enable"), flag(1, 4, "VF Cache Invalidation Enable"),
        flag(1, 3, "Constant Cache Invalidation Enable"), flag(1, 2, "State Cache Invalidation Enable"), flag(1, 1, "Stall At Pixel Scoreboard"),
        flag(1, 0, "Depth Cache Flush Enable"), at(2, 31, 2, "Address"), bits(3, 31, 0, "Address High"), bits(4, 63, 0, "Immediate Data"),
    ]).check(rules::pipe_control),
    pipe("MEDIA_VFE_STATE", "2a:695", 0x7000, media(9)).head(&[
        at(1, 31, 10, "Scratch Space Base Pointer"), bits(1, 7, 4, "Stack Size").among(0xFFF), bits(1, 3, 0, "Per Thread Scratch Space").among(0xFFF),
        bits(2, 15, 0, "Scratch Space Base Pointer High"), bits(3, 31, 16, "Maximum Number of Threads"), bits(3, 15, 8, "Number of URB Entries"),
        flag(3, 6, "Fused EU Dispatch"), flag(3, 2, "Dispatch Load Balance"), loose(3, 1, 0), loose(4, 31, 8),
        bits(4, 7, 0, "Maximum Number of Dual-Subslices"), bits(5, 31, 16, "URB Entry Allocation Size"), bits(5, 15, 0, "CURBE Allocation Size"),
        // Of a scoreboard this chip does not have: zero (2a:699).
    ]).check(rules::vfe),
    pipe("MEDIA_CURBE_LOAD", "2a:675", 0x7001, media(4)).head(&[
        bits(2, 16, 0, "CURBE Total Data Length"), bits(3, 31, 0, "CURBE Data Start Address"),
    ]).check(rules::curbe),
    pipe("MEDIA_INTERFACE_DESCRIPTOR_LOAD", "2a:677", 0x7002, media(4)).head(&[
        bits(2, 16, 0, "Interface Descriptor Total Length"), bits(3, 31, 0, "Interface Descriptor Data Start Address"),
    ]).check(rules::descriptors),
    pipe("MEDIA_STATE_FLUSH", "2a:693", 0x7004, media(2)).head(&[
        flag(1, 7, "Flush to GO"), bits(1, 5, 0, "Interface Descriptor Offset"),
    ]),
    pipe("GPGPU_WALKER", "2a:465", 0x7105, fixed(15)).head(&[
        flag(0, 10, "Indirect Parameter Enable"), flag(0, 8, "Predicate Enable"), loose(1, 31, 8), bits(1, 5, 0, "Interface Descriptor Offset"),
        bits(2, 16, 0, "Indirect Data Length"), at(3, 31, 6, "Indirect Data Start Address"), bits(4, 31, 30, "SIMD Size").among(0x7),
        bits(4, 21, 16, "Thread Depth Counter Maximum"), bits(4, 13, 8, "Thread Height Counter Maximum"),
        bits(4, 5, 0, "Thread Width Counter Maximum"), bits(5, 31, 0, "Thread Group ID Starting X"), bits(7, 31, 0, "Thread Group ID X Dimension"),
        bits(8, 31, 0, "Thread Group ID Starting Y"), bits(10, 31, 0, "Thread Group ID Y Dimension"),
        bits(11, 31, 0, "Thread Group ID Starting/Resume Z"), bits(12, 31, 0, "Thread Group ID Z Dimension"),
        bits(13, 31, 0, "Right Execution Mask"), bits(14, 31, 0, "Bottom Execution Mask"),
    ]).check(rules::walker),
];
