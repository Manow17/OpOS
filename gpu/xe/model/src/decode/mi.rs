//! MI commands: memory, registers, waits (2a:955 to 2a:1120; the encodings
//! of MI_MATH in vol 8).

use super::*;

const fn mi(name: &'static str, place: &'static str, opcode: u32, words: Words) -> Command {
    Command::new(name, place, 0xFF80_0000, opcode << 23, words)
}
const fn fixed(words: u16) -> Words {
    Words::Fixed { bits: 8, words }
}

const REGISTER: &[Field] = &[at(0, 22, 2, "Register Offset"), bits(1, 31, 0, "Data DWord")];
const ALU: &[Field] = &[bits(0, 31, 0, "ALU INSTRUCTION")];
const ENTRY: &[Field] = &[bits(0, 63, 0, "Entry Data")];

pub const COMMANDS: &[Command] = &[
    mi("MI_NOOP", "2a:1025", 0x00, Words::One).head(&[
        flag(0, 22, "Identification Number Register Write Enable"), bits(0, 21, 0, "Identification Number"),
    ]),
    mi("MI_SET_PREDICATE", "2a:1049", 0x01, Words::One).on(RENDER | COMPUTE).head(&[bits(0, 3, 0, "Predicate Enable").among(0x801F)]),
    mi("MI_SET_PREDICATE", "2a:1049", 0x01, Words::One).on(COPY).head(&[bits(0, 3, 0, "Predicate Enable").among(0x8007)]),
    mi("MI_USER_INTERRUPT", "2a:1066", 0x02, Words::One),
    mi("MI_WAIT_FOR_EVENT", "2a:1070", 0x03, Words::One).on(RENDER | COPY).head(&[
        flag(0, 21, "Display Plane 1 C Vertical Blank Wait Enable"), flag(0, 20, "Display Plane 6 Flip Pending Wait Enable"),
        flag(0, 19, "Display Plane 12 Flip Pending Wait Enable"), flag(0, 18, "Display Plane 11 Flip Pending Wait Enable"),
        flag(0, 17, "Display Plane 10 Flip Pending Wait Enable"), flag(0, 16, "Display Plane 9 Flip Pending Wait Enable"),
        flag(0, 15, "Display Plane 3 Flip Pending Wait Enable"), flag(0, 14, "Display Plane 1 C Scan Line Wait Enable"),
        flag(0, 11, "Display Plane 1 B Vertical Blank Wait Enable"), flag(0, 10, "Display Plane 5 Flip Pending Wait Enable"),
        flag(0, 9, "Display Plane 2 Flip Pending Wait Enable"), flag(0, 8, "Display Plane 1 B Scan Line Wait Enable"),
        flag(0, 7, "Display Plane 8 Flip Pending Wait Enable"), flag(0, 6, "Display Plane 7 Flip Pending Wait Enable"),
        flag(0, 3, "Display Plane 1 A Vertical Blank Wait Enable"), flag(0, 2, "Display Plane 4 Flip Pending Wait Enable"),
        flag(0, 1, "Display Plane 1 Flip Pending Wait Enable"), flag(0, 0, "Display Plane 1 A Scan Line Wait Enable"),
    ]).check(rules::one_event),
    mi("MI_WAIT_FOR_EVENT_2", "2a:1074", 0x04, Words::One).on(RENDER | COPY).head(&[
        bits(0, 14, 12, "Display Pipe Scan Line Wait Enable"), bits(0, 10, 8, "Display Pipe Vertical Blank Wait Enable"),
        bits(0, 5, 0, "Display Plane Flip Pending Wait Enable"),
    ]).check(rules::one_event),
    mi("MI_ARB_CHECK", "2a:955", 0x05, Words::One).head(&[bits(0, 15, 8, "Mask Bits"), flag(0, 0, "Pre-Parser Disable")]),
    mi("MI_REPORT_HEAD", "2a:1031", 0x07, Words::One).on(RENDER | COPY),
    mi("MI_ARB_ON_OFF", "2a:957", 0x08, Words::One).head(&[flag(0, 1, "Arbitration Mode"), flag(0, 0, "Arbitration Enable")]),
    mi("MI_BATCH_BUFFER_END", "2a:965", 0x0A, Words::One).head(&[flag(0, 0, "End Context")]),
    mi("MI_SUSPEND_FLUSH", "2a:1059", 0x0B, Words::One).head(&[flag(0, 0, "Suspend Flush")]),
    mi("MI_PREDICATE", "2a:1029", 0x0C, Words::One).on(RENDER).head(&[
        bits(0, 7, 6, "Load Operation").among(0xD), bits(0, 4, 3, "Combine Operation"), bits(0, 1, 0, "Compare Operation"),
    ]),
    mi("MI_TOPOLOGY_FILTER", "2a:1063", 0x0D, Words::One).on(RENDER).head(&[bits(0, 5, 0, "Topology Filter Value")]),
    mi("MI_LOAD_SCAN_LINES_INCL", "2a:1017", 0x12, Words::Fixed { bits: 6, words: 2 }).on(RENDER | COPY).head(SCAN_LINES),
    mi("MI_LOAD_SCAN_LINES_EXCL", "2a:1013", 0x13, Words::Fixed { bits: 6, words: 2 }).on(RENDER | COPY).head(SCAN_LINES),
    mi("MI_DISPLAY_FLIP", "2a:986", 0x14, Words::More { bits: 8, least: 3, step: 1 }).on(RENDER | COPY).head(&[
        flag(0, 22, "Async Flip Indicator"), loose(0, 16, 14), bits(0, 13, 8, "Display Plane Select"), flag(1, 31, "Stereoscopic 3D Mode"),
        bits(1, 15, 6, "Display Buffer Pitch"), bits(1, 2, 0, "Tile Parameter").among(0x13), at(2, 31, 12, "Display Buffer Base Address"),
        loose(2, 6, 4), loose(2, 2, 2), bits(2, 1, 0, "Flip Type").among(0x7), at(3, 31, 12, "Left Eye Display Buffer Base Address"),
    ]).check(rules::display_flip),
    mi("MI_MATH", "2a:1021", 0x1A, Words::More { bits: 8, least: 2, step: 1 }).group(32, 32, 0, ALU).check(rules::math),
    mi("MI_SEMAPHORE_SIGNAL", "2a:1039", 0x1B, fixed(2)).head(&[flag(0, 21, "Post-Sync Operation")]).check(rules::semaphore_signal),
    mi("MI_SEMAPHORE_WAIT", "2a:1041", 0x1C, fixed(5)).head(&[
        flag(0, 22, "Memory Type"), loose(0, 17, 17), flag(0, 16, "Register Poll Mode"), flag(0, 15, "Wait Mode"),
        bits(0, 14, 12, "Compare Operation").among(0x3F), bits(1, 31, 0, "Semaphore Data Dword"), at(2, 63, 2, "Semaphore Address"),
        bits(4, 9, 5, "Wait Token Number"),
    ]).check(rules::semaphore_wait),
    mi("MI_FORCE_WAKEUP", "2a:999", 0x1D, fixed(2)).on(COPY).head(&[
        bits(1, 31, 16, "Mask Bits"), loose(1, 9, 8), flag(1, 4, "Force Media-Slice3 Awake"), flag(1, 3, "Force Media-Slice2 Awake"),
        flag(1, 2, "Force Media-Slice1 Awake"), flag(1, 1, "Force Render Awake"), flag(1, 0, "Force Media-Slice0 Awake"),
    ]),
    mi("MI_STORE_DATA_IMM", "2a:1051", 0x20, Words::More { bits: 10, least: 4, step: 1 }).head(&[
        flag(0, 22, "Use Global GTT"), flag(0, 21, "Store Qword"), loose(0, 11, 10), at(1, 63, 2, "Address"), flag(1, 0, "Core Mode Enable"),
    ]).group(96, 32, 0, &[bits(0, 31, 0, "Data DWord")]).check(rules::store_data_imm),
    mi("MI_STORE_DATA_INDEX", "2a:1054", 0x21, Words::More { bits: 8, least: 3, step: 1 }).head(&[
        flag(0, 21, "Use Per-Process Hardware Status Page"), at(1, 11, 2, "Offset"),
    ]).group(64, 32, 0, &[bits(0, 31, 0, "Data DWord")]).check(rules::store_data_index),
    mi("MI_LOAD_REGISTER_IMM", "2a:1002", 0x22, Words::More { bits: 8, least: 3, step: 2 }).head(&[
        flag(0, 19, "Add CS MMIO Start Offset"), flag(0, 17, "MMIO Remap Enable"), loose(0, 12, 12), bits(0, 11, 8, "Byte Write Disables"),
    ]).group(32, 64, 0, REGISTER).check(rules::load_register_imm),
    mi("MI_UPDATE_GTT", "2a:1064", 0x23, Words::More { bits: 10, least: 4, step: 2 }).head(&[at(1, 31, 12, "Entry Address")])
        .group(64, 64, 0, ENTRY).check(rules::update_gtt),
    mi("MI_STORE_REGISTER_MEM", "2a:1056", 0x24, fixed(4)).head(&[
        flag(0, 22, "Use Global GTT"), flag(0, 21, "Predicate Enable"), flag(0, 19, "Add CS MMIO Start Offset"), flag(0, 17, "MMIO Remap Enable"),
        at(1, 22, 2, "Register Address"), at(2, 63, 2, "Memory Address"),
    ]).check(rules::register_mem),
    mi("MI_FLUSH_DW", "2a:990", 0x26, Words::Fixed { bits: 6, words: 5 }).on(COPY).head(&[
        flag(0, 21, "Store Data Index"), flag(0, 18, "TLB Invalidate"), bits(0, 15, 14, "Post-Sync Operation").among(0xB),
        flag(0, 9, "Flush LLC"), flag(0, 8, "Notify Enable"), at(1, 47, 3, "Destination Address"), flag(1, 2, "Destination Address Type"),
        bits(3, 63, 0, "Immediate Data"),
    ]).check(rules::flush_dw),
    mi("MI_REPORT_PERF_COUNT", "2a:1035", 0x28, Words::Fixed { bits: 6, words: 4 }).compute().head(&[
        at(1, 63, 6, "Memory Address"), flag(1, 4, "Core Mode Enable"), flag(1, 0, "Use Global GTT"), bits(3, 31, 0, "Report ID"),
    ]),
    mi("MI_LOAD_REGISTER_MEM", "2a:1006", 0x29, fixed(4)).head(&[
        flag(0, 22, "Use Global GTT"), flag(0, 21, "Async Mode Enable"), flag(0, 19, "Add CS MMIO Start Offset"), flag(0, 17, "MMIO Remap Enable"),
        at(1, 22, 2, "Register Address"), at(2, 63, 2, "Memory Address"),
    ]).check(rules::register_mem),
    mi("MI_LOAD_REGISTER_REG", "2a:1009", 0x2A, fixed(3)).head(&[
        flag(0, 19, "Add CS MMIO Start Offset Destination"), flag(0, 18, "Add CS MMIO Start Offset Source"),
        flag(0, 17, "MMIO Remap Enable Destination"), flag(0, 16, "MMIO Remap Enable Source"), at(1, 22, 2, "Source Register Address"),
        at(2, 22, 2, "Destination Register Address"),
    ]).check(rules::load_register_reg),
    mi("MI_COPY_MEM_MEM", "2a:977", 0x2E, fixed(5)).head(&[
        flag(0, 22, "Use Global GTT Source"), flag(0, 21, "Use Global GTT Destination"), at(1, 63, 2, "Destination Memory Address"),
        at(3, 63, 2, "Source Memory Address"),
    ]),
    mi("MI_ATOMIC", "2a:960", 0x2F, Words::More { bits: 8, least: 3, step: 8 }).head(&[
        flag(0, 22, "Memory Type"), flag(0, 21, "Post-Sync Operation"), bits(0, 20, 19, "Data Size").among(0x7), flag(0, 18, "Inline Data"),
        flag(0, 17, "CS STALL"), flag(0, 16, "Return Data Control"), bits(0, 15, 8, "ATOMIC OPCODE"), at(1, 31, 2, "Memory Address"),
        bits(2, 15, 0, "Memory Address High"),
    ]).group(96, 64, 0, &[bits(0, 31, 0, "Operand1 Data Dword"), bits(1, 31, 0, "Operand2 Data Dword")]).check(rules::atomic),
    mi("MI_BATCH_BUFFER_START", "2a:966", 0x31, fixed(3)).head(&[
        flag(0, 22, "Second Level Batch Buffer"), flag(0, 21, "POSH Start"), flag(0, 20, "POSH Enable"), flag(0, 19, "Enable Command Cache"),
        flag(0, 15, "Predication Enable"), loose(0, 9, 9), flag(0, 8, "Address Space Indicator"), at(1, 63, 2, "Batch Buffer Start Address"),
    ]).check(rules::batch_start),
    mi("MI_CONDITIONAL_BATCH_BUFFER_END", "2a:973", 0x36, fixed(4)).head(&[
        flag(0, 22, "Use Global GTT"), flag(0, 21, "Compare Semaphore"), loose(0, 20, 20), flag(0, 19, "Compare Mask Mode"),
        flag(0, 18, "End Current Batch Buffer Level"), bits(0, 14, 12, "Compare Operation").among(0x3F), bits(1, 31, 0, "Compare Data Dword"),
        at(2, 63, 3, "Compare Address"),
    ]),
];

const SCAN_LINES: &[Field] = &[
    bits(0, 21, 19, "Display Pipe Select"), loose(0, 18, 17), bits(1, 31, 16, "Start Scan Line Number"), bits(1, 15, 0, "End Scan Line Number"),
];
