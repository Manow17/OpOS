//! What one field of a command asks of another. The page is the command's
//! own, or its body's, unless a rule says otherwise.

use super::{View, COMPUTE};

type Rule = Result<(), &'static str>;

fn need(kept: bool, rule: &'static str) -> Rule {
    if kept { Ok(()) } else { Err(rule) }
}

// MI commands.

pub fn one_event(v: &View) -> Rule {
    need((v.words[0] & 0x7F_FFFF).count_ones() <= 1, "a wait names one event at a time")
}

pub fn display_flip(v: &View) -> Rule {
    let long = v.words.len() == 4;
    need(v.words.len() <= 4 && long == v.on("Stereoscopic 3D Mode"), "a flip has a second address with stereo only")
}

pub fn math(v: &View) -> Rule {
    for op in v.words[1..].iter() {
        let (opcode, a, b) = (op >> 20, op >> 10 & 0x3FF, op & 0x3FF);
        let general = |r| r < 16;
        let source = |r| r == 0x20 || r == 0x21;
        let known = match opcode {
            0 | 0x100..=0x104 => a == 0 && b == 0,
            0x080 | 0x480 => source(a) && (general(b) || b == 0x31),
            0x081 | 0x481 => source(a) && b == 0,
            0x180 | 0x580 => general(a) && (0x31..=0x33).contains(&b),
            _ => return Err("the ALU has no such opcode"),
        };
        need(known, "the ALU's opcode does not take these operands")?;
    }
    Ok(())
}

pub fn semaphore_signal(v: &View) -> Rule {
    need(v.engine != COMPUTE || !v.on("Post-Sync Operation"), "the compute engine has no post-sync signal")
}

pub fn semaphore_wait(v: &View) -> Rule {
    need(!v.on("Register Poll Mode") || v.on("Wait Mode"), "a register is waited for by polling only")
}

pub fn store_data_imm(v: &View) -> Rule {
    let data = v.words.len() - 3;
    if v.on("Store Qword") {
        need(data.is_multiple_of(2), "a store of quadwords has a whole number of them")?;
        need(v.get("Address") & 7 == 0, "a store of quadwords is aligned to 8 bytes")?;
    }
    need(v.words.len() <= 0x400, "the length is at most 3FEh")
}

pub fn store_data_index(v: &View) -> Rule {
    need(v.words.len() <= 4, "one or two words are stored")?;
    need(v.words.len() == 3 || v.get("Offset") & 7 == 0, "a quadword is stored at an even word")
}

pub fn load_register_imm(v: &View) -> Rule {
    need(!(v.on("Add CS MMIO Start Offset") && v.on("MMIO Remap Enable")), "an offset from the engine's base is not remapped")
}

pub fn register_mem(v: &View) -> Rule {
    load_register_imm(v)
}

pub fn load_register_reg(v: &View) -> Rule {
    let both = |a, b| v.on(a) && v.on(b);
    need(
        !both("Add CS MMIO Start Offset Destination", "MMIO Remap Enable Destination")
            && !both("Add CS MMIO Start Offset Source", "MMIO Remap Enable Source"),
        "an offset from the engine's base is not remapped",
    )
}

pub fn update_gtt(v: &View) -> Rule {
    need(v.all("Entry Data").all(|e| e >> 46 == 0), "a global entry's bits 63:46 are zero (6:16)")
}

pub fn flush_dw(v: &View) -> Rule {
    let writes = v.on("Post-Sync Operation");
    need(!v.on("TLB Invalidate") || writes, "the address caches are dropped only with a post-sync write")?;
    need(!writes || v.get("Destination Address") & 0x20 == 0, "no quadword is written where address bit 5 is set")?;
    need(!v.on("Store Data Index") || writes, "an index is of a post-sync write")
}

pub fn atomic(v: &View) -> Rule {
    need(v.words.len() == 11, "an atomic operation has eleven words, also without Inline Data (14:4)")?;
    need(v.on("Inline Data") || v.words[3..].iter().all(|&w| w == 0), "the operands are in the command with Inline Data only")?;
    let wide = match v.get("ATOMIC OPCODE") {
        0x01..=0x0E | 0x8A | 0x8B | 0x8E => 0,
        0x21..=0x2E | 0x9A | 0x9B | 0x9E => 1,
        0x87 | 0x88 => 0,
        0x4E => 2,
        _ => return Err("there is no such atomic operation"),
    };
    need(v.get("Data Size") == wide, "the data's size is that of the operation")?;
    need(v.get("Memory Address") & ((4 << wide) - 1) == 0, "an atomic operation's address is aligned to its size")?;
    need(v.engine != COMPUTE || !v.on("Post-Sync Operation"), "the compute engine has no post-sync atomic")
}

pub fn batch_start(v: &View) -> Rule {
    need(!v.on("Enable Command Cache") || v.on("Address Space Indicator"), "the command cache is not for global batches")
}

// What all pipelines share.

pub fn base_address(v: &View) -> Rule {
    for (base, size) in [
        ("General State Base Address", "General State Buffer Size"),
        ("Dynamic State Base Address", "Dynamic State Buffer Size"),
        ("Indirect Object Base Address", "Indirect Object Buffer Size"),
        ("Instruction Base Address", "Instruction Buffer Size"),
    ] {
        let end = (v.get(base) & ((1 << 48) - 1)) + (v.get(size) << 12);
        need(end < 1 << 48, "a base and its size stay below 2^48")?;
    }
    Ok(())
}

pub fn pipeline_select(v: &View) -> Rule {
    let mask = v.get("Mask Bits");
    need(matches!(mask & 3, 0 | 3), "mask bits 8 and 9 are set together")?;
    need(v.engine != COMPUTE || mask & 3 == 0 || v.on("Pipeline Selection"), "the compute engine has no 3D pipeline")
}

pub fn pipe_control(v: &View) -> Rule {
    let (stall, sync) = (v.on("Command Streamer Stall Enable"), v.get("Post Sync Operation"));
    need(!v.on("Global Snapshot Count Reset"), "the counters are never reset by this command")?;
    need(!v.on("LRI Post Sync Operation") || sync == 0, "a register write excludes a post-sync operation")?;
    need(!v.on("Flush LLC") || sync == 1, "Flush LLC goes with Write Immediate Data")?;
    need(v.words[1] != 0 || v.words[0] & 1 << 9 != 0, "a command without an argument is none (9:45)")?;
    need(!v.on("LRI Post Sync Operation") || v.get("Address") >> 23 == 0, "a register's offset has 23 bits")?;
    need(!v.on("TLB Invalidate") || stall, "the address caches are dropped with a stall (9:46)")?;
    need(!v.on("Generic Media State Clear") || stall, "the media state is cleared with a stall (9:45)")?;
    need(!v.on("Indirect State Pointers Disable") || stall, "the pointers are taken back with a stall (9:45)")?;
    need(!v.on("Depth Cache Flush Enable") || v.on("Depth Stall Enable"), "depth is flushed with its stall, else the engine hangs (14:4)")?;
    if sync == 2 {
        need(v.on("Depth Stall Enable"), "a depth count needs the depth stall (2a:1127)")?;
        need(!v.on("Depth Cache Flush Enable") && !v.on("Stall At Pixel Scoreboard"), "a depth count goes without these (2a:1129)")?;
    }
    need(!v.on("Tile Cache Flush Enable") || stall, "a flush of the tile cache stalls")?;
    need(!v.on("Store Data Index") || sync != 0, "an index is of a post-sync write")?;
    need(
        !matches!(sync, 1..=3) || v.get("Address") & 7 == 0,
        "a post-sync write is of a quadword",
    )?;
    if v.on("PSD Sync Enable") {
        let clash = ["Depth Stall Enable", "Command Streamer Stall Enable", "Render Target Cache Flush Enable", "Stall At Pixel Scoreboard"];
        need(!clash.iter().any(|n| v.on(n)), "PSD Sync excludes the stalls and the target's flush")?;
    }
    if v.engine == COMPUTE {
        need(stall, "the compute engine always stalls (2a:1120)")?;
        need(sync != 2, "the compute engine has no depth count (2a:1120)")?;
        let graphics = [
            "Render Target Cache Flush Enable", "Depth Cache Flush Enable", "Tile Cache Flush Enable", "Depth Stall Enable",
            "Stall At Pixel Scoreboard", "PSD Sync Enable", "AMFS Flush Enable", "VF Cache Invalidation Enable",
        ];
        need(!graphics.iter().any(|n| v.on(n)), "the compute engine has none of the 3D pipeline's flushes (2a:1120)")?;
    }
    Ok(())
}

// Compute.

pub fn vfe(v: &View) -> Rule {
    let entries = v.get("Number of URB Entries");
    need((1..=128).contains(&entries), "there are 1 to 128 URB entries")?;
    need(v.get("Stack Size") <= v.get("Per Thread Scratch Space"), "the stack lies in the scratch space")?;
    need(v.get("Maximum Number of Threads") >= 63, "at least 64 threads are allowed")?;
    let total = 64 + v.get("CURBE Allocation Size") + entries * v.get("URB Entry Allocation Size").next_multiple_of(2);
    need(total <= 1024, "descriptors, constants and entries take at most 32 KB (2a:698)")
}

pub fn curbe(v: &View) -> Rule {
    need(v.get("CURBE Total Data Length") & 63 == 0, "the length is a multiple of 64")?;
    need(v.on("CURBE Total Data Length"), "something is loaded")?;
    need(v.get("CURBE Data Start Address") & 63 == 0, "the constants are aligned to 64 bytes")
}

pub fn descriptors(v: &View) -> Rule {
    let length = v.get("Interface Descriptor Total Length");
    need(length != 0 && length.is_multiple_of(32) && length <= 64 * 32, "1 to 64 descriptors of 32 bytes are loaded")?;
    need(v.get("Interface Descriptor Data Start Address") & 63 == 0, "the descriptors are aligned to 64 bytes")
}

pub fn walker(v: &View) -> Rule {
    need(v.get("Indirect Data Length") & 31 == 0, "the indirect data's length is a multiple of 32")?;
    let from = |start, end| v.get(start) <= v.get(end);
    need(
        v.on("Indirect Parameter Enable")
            || from("Thread Group ID Starting X", "Thread Group ID X Dimension")
                && from("Thread Group ID Starting Y", "Thread Group ID Y Dimension")
                && from("Thread Group ID Starting/Resume Z", "Thread Group ID Z Dimension"),
        "the first group lies before the end",
    )
}

// The 3D pipeline.

pub fn primitive(v: &View) -> Rule {
    let extended = v.on("Extended Parameters Present");
    need(v.words.len() == if extended { 10 } else { 7 }, "three more words come with extended parameters only")?;
    if v.on("End Offset Enable") {
        need(!v.on("Indirect Parameter Enable"), "End Offset and Indirect Parameter exclude each other")?;
        need(!v.on("Vertex Access Type"), "End Offset goes with sequential access")?;
        let zero = ["Start Vertex Location", "Start Instance Location", "Base Vertex Location"];
        need(!zero.iter().any(|n| v.on(n)), "End Offset leaves the locations zero")?;
    }
    Ok(())
}

/// Reads of a stage's inputs, if it is on.
fn inputs(v: &View, length: &str, handles: bool) -> Rule {
    need(v.on(length) || handles, "a stage reads its vertices, or gets their handles")
}
fn outputs(v: &View) -> Rule {
    need((1..=22).contains(&v.get("Vertex URB Entry Output Length")), "1 to 22 pairs of outputs are read")
}

pub fn vs(v: &View) -> Rule {
    if !v.on("Function Enable") {
        return need(!v.on("Accesses UAV"), "a stage that is off writes no surface");
    }
    need(v.on("SIMD8 Dispatch Enable"), "vertex shaders run 8 lanes wide")?;
    inputs(v, "Vertex URB Entry Read Length", false)?;
    outputs(v)
}

pub fn hs(v: &View) -> Rule {
    if !v.on("Enable") {
        return need(!v.on("Accesses UAV"), "a stage that is off writes no surface");
    }
    let threads = v.get("Maximum Number of Threads") + 1;
    need(threads <= 336, "at most 336 hull threads run")?;
    need(threads >= 2 * (v.get("Instance Count") + 1), "there are at least two threads for each instance")?;
    inputs(v, "Vertex URB Entry Read Length", v.on("Include Vertex Handles"))
}

pub fn te(v: &View) -> Rule {
    if !v.on("TE Enable") {
        return Ok(());
    }
    let (domain, topology) = (v.get("TE Domain"), v.get("Output Topology"));
    need(topology != 1 || domain == 2, "lines come out of ISOLINE only")?;
    need(topology < 2 || domain != 2, "triangles come out of QUAD and TRI only")?;
    need(!v.on("Tessellation Scale Factor Enable") || v.on("Tessellation Factor Format"), "scaled factors are FLOAT16")?;
    let within = |name, low, high| (low..=high).contains(&v.get(name));
    need(within("Maximum Tessellation Factor Odd", 0x3F80_0000, 0x427C_0000), "the greatest odd factor is 1 to 63")?;
    need(within("Maximum Tessellation Factor Not Odd", 0x4000_0000, 0x4280_0000), "the greatest even factor is 2 to 64")
}

pub fn ds(v: &View) -> Rule {
    if !v.on("Function Enable") {
        return need(!v.on("Accesses UAV"), "a stage that is off writes no surface");
    }
    need(v.on("Dispatch Mode"), "domain shaders run 8 lanes wide")?;
    outputs(v)
}

pub fn gs(v: &View) -> Rule {
    if !v.on("Enable") {
        return need(!v.on("Accesses UAV"), "a stage that is off writes no surface");
    }
    need(v.get("Control Data Header Size") <= 8, "the header has at most 8 units")?;
    need(v.get("Dispatch Mode") == 3, "geometry shaders run 8 lanes wide")?;
    inputs(v, "Vertex URB Entry Read Length", v.on("Include Vertex Handles"))?;
    outputs(v)
}

pub fn ps(v: &View) -> Rule {
    let [wide, middle, narrow] = ["32 Pixel Dispatch Enable", "16 Pixel Dispatch Enable", "8 Pixel Dispatch Enable"].map(|n| v.on(n));
    need(!wide || middle || narrow, "32 pixels at once go with 16 or 8 only")?;
    need(!wide || !v.on("Pixel Scoreboard Disable"), "32 pixels at once need the scoreboard")?;
    need(!v.on("Pixel Scoreboard Disable") || v.on("Overlapping Subspans Enable"), "without the scoreboard subspans may overlap")?;
    if v.on("Render Target Fast Clear Enable") || v.on("Render Target Resolve Type") {
        need(!narrow, "clears and resolves do not run 8 pixels wide")?;
        need(!v.on("Clear/Resolve BTI for Render Target"), "the target cleared is the first of the table")?;
    }
    need(v.get("Position XY Offset Select") != 1, "the position's offset has a reserved value")
}

pub fn ps_extra(v: &View) -> Rule {
    let coarse = v.on("Pixel Shader Is Per Coarse Pixel");
    need(!(coarse && v.on("Pixel Shader Is Per Sample")), "a shader is not both per sample and per coarse pixel")?;
    need(!coarse || !v.on("Pixel Shader Computed Depth Mode") && !v.on("Pixel Shader Computes Stencil"), "a coarse shader writes no depth")
}

pub fn sbe(v: &View) -> Rule {
    need(v.get("Number of SF Output Attributes") <= 32, "there are at most 32 attributes")?;
    if v.on("Force Vertex URB Entry Read Length") {
        need((1..=16).contains(&v.get("Vertex URB Entry Read Length")), "1 to 16 pairs of attributes are read")?;
    }
    Ok(())
}

pub fn sbe_swiz(v: &View) -> Rule {
    need(v.all("Swizzle Control Mode").skip(1).all(|m| m == 0), "only the first attribute has a Swizzle Control Mode (2d:873)")
}

pub fn sf(v: &View) -> Rule {
    need(v.get("Point Width") != 0 || v.on("Point Width Source") || v.on("Point Width Modify Disable"), "a point is at least 0.125 wide")
}

pub fn clip(v: &View) -> Rule {
    need(!v.on("Perspective Divide Disable") || v.get("Clip Mode") == 4, "without the divide everything is accepted")
}

pub fn vertex_buffers(v: &View) -> Rule {
    let mut seen = 0u64;
    for index in v.all("Vertex Buffer Index") {
        need(index <= 32, "there are 33 vertex buffers")?;
        need(seen >> index & 1 == 0, "a buffer is defined once in a command")?;
        seen |= 1 << index;
    }
    for (size, null) in v.all("Buffer Size").zip(v.all("Null Vertex Buffer")) {
        need(size != 0 || null != 0, "a buffer of no bytes is a null buffer")?;
    }
    Ok(())
}

pub fn vertex_elements(v: &View) -> Rule {
    need(v.words.len() <= 1 + 34 * 2, "there are at most 34 elements")?;
    need(v.get("Valid") != 0, "the first element is valid")?;
    let valid = v.all("Valid").filter(|&x| x != 0).count();
    need(v.all("Valid").take(valid).all(|x| x != 0), "no element after one that is not valid is")?;
    let edges = v.all("Edge Flag Enable").enumerate().filter(|e| e.1 != 0);
    for (i, _) in edges {
        need(i + 1 == valid, "the edge flag is the last valid element")?;
    }
    need(v.all("Source Element Offset").all(|o| o <= 2047), "an element's offset is at most 2047")
}

pub fn instancing(v: &View) -> Rule {
    need(!(v.on("Instance Stride Enable") && v.on("Instancing Enable")), "a stride excludes instancing")?;
    need(v.get("Vertex Element Index") < 34, "there are 34 elements")
}

pub fn sgvs(v: &View) -> Rule {
    need(
        !(v.on("InstanceID Enable") && v.on("VertexID Enable"))
            || v.get("InstanceID Element Offset") != v.get("VertexID Element Offset")
            || v.get("InstanceID Component Number") != v.get("VertexID Component Number"),
        "the two numbers have places of their own",
    )
}

/// The table of memory kinds is the driver's own; what this model knows of
/// it is the contract of `opos_gputypes::mocs`. Bit 0 aside, the index is
/// checked with the field.
pub fn index_buffer(v: &View) -> Rule {
    let step = v.get("Index Format");
    need(step < 3, "an index has 8, 16 or 32 bits")?;
    need(v.get("Buffer Starting Address") & ((1 << step) - 1) == 0, "the first index is aligned to its size")
}

pub fn constants(v: &View) -> Rule {
    let mut sum = 0;
    for i in 0..4 {
        let length = v.words[1 + i / 2] >> (i % 2 * 16) & 0xFFFF;
        let pointer = &v.words[3 + 2 * i..][..2];
        need(length != 0 || pointer == [0, 0], "a buffer of no length has a pointer of zero (2d:15)")?;
        sum += length;
    }
    need(sum <= 64, "at most 64 registers of constants are read (2d:15)")
}

pub fn constant_all(v: &View) -> Rule {
    let count = v.get("Pointer Buffer Mask").count_ones() as usize;
    need(v.words.len() == 2 + 2 * count, "there is a pointer for each buffer of the mask")?;
    need(v.all("Constant Buffer Read Length").sum::<u64>() <= 64, "at most 64 registers of constants are read")
}

pub fn push_alloc(v: &View) -> Rule {
    let (from, size) = (v.get("Constant Buffer Offset"), v.get("Constant Buffer Size"));
    need(from + size <= 32, "the constants' share lies in 32 KB")?;
    need((from | size) & 1 == 0, "the constants' share comes in steps of 2 KB")
}

fn urb(v: &View, stage: [&str; 3], least: u64, most: u64) -> Rule {
    let [start, size, count] = stage.map(|n| v.get(n));
    need(start <= 127 && size <= 511, "a start is at most 127, a size at most 512 units")?;
    need(count <= most, "a stage has more entries than the chip allows")?;
    need(count == 0 || count >= least, "a stage that is on has fewer entries than the chip needs")?;
    need(size >= 9 || count.is_multiple_of(8), "small entries come in eights")
}
/// The same rules of a chip of one slice (2d:125 to 129).
pub fn urb_one_vs(v: &View) -> Rule {
    need(v.on("VS Number of URB Entries"), "the vertex stage always has entries")?;
    urb(v, ["VS URB Starting Address", "VS URB Entry Allocation Size", "VS Number of URB Entries"], 64, 3576)
}
pub fn urb_one_hs(v: &View) -> Rule {
    urb(v, ["HS URB Starting Address", "HS URB Entry Allocation Size", "HS Number of URB Entries"], 0, 1548)
}
pub fn urb_one_ds(v: &View) -> Rule {
    urb(v, ["DS URB Starting Address", "DS URB Entry Allocation Size", "DS Number of URB Entries"], 0, 3576)
}
pub fn urb_one_gs(v: &View) -> Rule {
    urb(v, ["GS URB Starting Address", "GS URB Entry Allocation Size", "GS Number of URB Entries"], 0, 1548)
}
pub fn urb_vs(v: &View) -> Rule {
    need(v.on("VS Number of URB Entries Slice0"), "the vertex stage always has entries")?;
    urb(v, ["VS URB Starting Address Slice0", "VS URB Entry Allocation Size", "VS Number of URB Entries Slice0"], 64, 3576)
}
pub fn urb_hs(v: &View) -> Rule {
    urb(v, ["HS URB Starting Address Slice0", "HS URB Entry Allocation Size", "HS Number of URB Entries Slice0"], 0, 1548)
}
pub fn urb_ds(v: &View) -> Rule {
    urb(v, ["DS URB Starting Address Slice0", "DS URB Entry Allocation Size", "DS Number of URB Entries Slice0"], 0, 3576)
}
pub fn urb_gs(v: &View) -> Rule {
    urb(v, ["GS URB Starting Address Slice0", "GS URB Entry Allocation Size", "GS Number of URB Entries Slice0"], 0, 1548)
}

/// A surface of depth or stencil, which is always tiled by Y.
fn depth_surface(v: &View) -> Rule {
    let kind = v.get("Surface Type");
    if kind == 7 {
        return Ok(());
    }
    need((v.get("Surface Pitch") + 1).is_multiple_of(128), "the pitch is a multiple of a tile's 128 bytes")?;
    need(v.get("Surface Base Address") & 0xFFF == 0, "a tiled surface begins on a page")?;
    need(kind != 3 || v.get("Width") == v.get("Height"), "a cube's faces are square")?;
    need(kind != 3 || v.get("Depth") == 0, "a cube has a depth of zero here")?;
    need(v.get("Render Target View Extent") == v.get("Depth"), "the view's extent is the depth")?;
    need(v.get("Surf LOD") <= 14, "there are 15 levels")
}

pub fn depth_buffer(v: &View) -> Rule {
    depth_surface(v)?;
    let hierarchy = v.on("Hierarchical Depth Buffer Enable");
    need(!hierarchy || v.get("Surface Type") != 7, "no hierarchy without a depth buffer")?;
    need(!v.on("Control Surface Enable") || v.on("Depth Buffer Compression Enable"), "a control surface means compression")
}
pub fn stencil_buffer(v: &View) -> Rule {
    depth_surface(v)?;
    need(!v.on("Control Surface Enable") || v.on("Stencil Compression Enable"), "a control surface means compression")
}
pub fn hier_depth_buffer(v: &View) -> Rule {
    if v.on("Surface Base Address") {
        need((v.get("Surface Pitch") + 1).is_multiple_of(128), "the pitch is a multiple of a tile's 128 bytes")?;
        need(v.get("Surface Base Address") & 0xFFF == 0, "a tiled surface begins on a page")?;
    }
    Ok(())
}

pub fn depth_stencil(v: &View) -> Rule {
    need(!v.on("Stencil Buffer Write Enable") || v.on("Stencil Test Enable"), "stencil is written with its test on only")
}

pub fn hz_op(v: &View) -> Rule {
    let [clear, resolve, hierarchy, stencil] =
        ["Depth Buffer Clear Enable", "Depth Buffer Resolve Enable", "Hierarchical Depth Buffer Resolve Enable", "Stencil Buffer Clear Enable"].map(|n| v.on(n));
    need(u8::from(clear) + u8::from(resolve) + u8::from(hierarchy) <= 1, "depth is cleared, or resolved, or its hierarchy is")?;
    need(!stencil || !resolve && !hierarchy, "stencil is not cleared in a resolve of depth")?;
    need(!hierarchy || !v.on("Stencil Buffer Resolve Enable"), "stencil is not resolved with the hierarchy")
}

/// Clips to what a corner of 14 bits can say; the origin's sign bit repeats.
pub fn drawing_rectangle(v: &View) -> Rule {
    let whole = ["Clipped Drawing Rectangle Y Min", "Clipped Drawing Rectangle X Min", "Clipped Drawing Rectangle Y Max", "Clipped Drawing Rectangle X Max"];
    need(whole.iter().all(|n| v.get(n) <= 16383), "the rectangle lies in 16384 pixels")?;
    let origin = |n| (-16384..=16383).contains(&(v.get(n) as u16 as i16));
    need(origin("Drawing Rectangle Origin Y") && origin("Drawing Rectangle Origin X"), "the origin lies in 16384 pixels")
}

pub fn pool_alloc(v: &View) -> Rule {
    need(!v.on("Binding Table Pool Enable") || v.on("Binding Table Pool Buffer Size"), "a pool that is on has a size")
}

pub fn so_decl_list(v: &View) -> Rule {
    let rows = (v.words.len() - 3) / 2;
    need(rows <= 128, "there are at most 128 outputs")?;
    for (i, (select, entries)) in [
        ("Stream to Buffer Selects [0]", "Num Entries [0]"), ("Stream to Buffer Selects [1]", "Num Entries [1]"),
        ("Stream to Buffer Selects [2]", "Num Entries [2]"), ("Stream to Buffer Selects [3]", "Num Entries [3]"),
    ].into_iter().enumerate() {
        let (select, count) = (v.get(select), v.get(entries) as usize);
        need(count <= rows, "a stream has no more outputs than the list")?;
        need(count != 0 || select == 0, "a stream without outputs writes no buffer")?;
        let list = ["Stream 0 Decl", "Stream 1 Decl", "Stream 2 Decl", "Stream 3 Decl"][i];
        // An output's buffer in bits 13:12, its components in 3:0 (2d:979).
        need(v.all(list).all(|d| d & 0xC400 == 0), "an output has reserved bits set")?;
        let used = v.all(list).take(count).filter(|d| d & 0xF != 0).fold(0, |m, d| m | 1 << (d >> 12 & 3));
        need(used & !select == 0, "a stream names the buffers it writes")?;
    }
    Ok(())
}

pub fn streamout(v: &View) -> Rule {
    let pitches = ["Buffer 0 Surface Pitch", "Buffer 1 Surface Pitch", "Buffer 2 Surface Pitch", "Buffer 3 Surface Pitch"];
    need(pitches.iter().all(|n| v.get(n) <= 2048 && v.get(n) & 3 == 0), "a pitch is a multiple of 4, at most 2048")
}

// The copy engine.

/// Bytes a pixel for the block copies' Color Depth.
fn pixel(v: &View) -> u64 {
    [1, 2, 4, 8, 12, 16, 1, 1][v.get("Color Depth") as usize]
}

/// One side of a block copy or a fast fill.
fn side(v: &View, tiling: &str, [pitch, x, y, base]: [&str; 4]) -> Rule {
    let (pitch, base) = (v.get(pitch) + 1, v.get(base));
    if v.on(tiling) {
        need(pixel(v) != 12, "96 bits a pixel are linear only")?;
        // In words of four bytes; a Y tile is 128 bytes wide.
        need(pitch.is_multiple_of(32), "a tiled pitch is a multiple of the tile's width")?;
        need(base & 63 == 0, "a tiled surface is aligned to 64 bytes")
    } else {
        need(pitch.is_multiple_of(pixel(v)), "a linear pitch is a multiple of the pixel")?;
        need(!v.on(x) && !v.on(y), "a linear surface has no offsets")
    }
}
const TO: [&str; 4] = ["Destination Pitch", "Destination X offset", "Destination Y offset", "Destination Base Address"];

pub fn block_copy(v: &View) -> Rule {
    side(v, "Destination Tiling", TO)?;
    side(v, "Source Tiling", ["Source Pitch", "Source X offset", "Source Y offset", "Source Base Address"])
}
pub fn fast_color(v: &View) -> Rule {
    side(v, "Destination Tiling", TO)
}

pub fn fast_copy(v: &View) -> Rule {
    let aligned = |n| v.get(n) & 63 == 0;
    need(aligned("Destination Base Address") && aligned("Source Base Address"), "both surfaces are aligned to 64 bytes")?;
    let wide = v.get("Color Depth") >= 4;
    need(!wide || v.get("Source Tiling Method") == 3 || v.get("Destination Tiling Method") == 3, "64 and 128 bits a pixel are for 64 KB tiles")?;
    let step = [16, 8, 1, 4, 2, 1, 1, 1][v.get("Color Depth") as usize];
    need(v.get("Destination X1 Coordinate (Left)").is_multiple_of(step), "the copy begins on 16 bytes")?;
    need(v.get("Source X1 Coordinate (Left)").is_multiple_of(step), "the copy begins on 16 bytes")
}

pub fn color(v: &View) -> Rule {
    need(v.get("Destination Base Address") & 63 == 0, "the surface is aligned to 64 bytes")
}
pub fn source_copy(v: &View) -> Rule {
    let aligned = |tiled, base| v.get(base) & if v.on(tiled) { 0xFFF } else { 63 } == 0;
    need(aligned("Dest Tiling Enable", "Destination Base Address"), "the surface is aligned to 64 bytes, tiled to a page")?;
    need(aligned("Src Tiling Enable", "Source Base Address"), "the surface is aligned to 64 bytes, tiled to a page")
}

// Structures in memory.

pub fn surface(v: &View) -> Rule {
    const CUBE: u64 = 3;
    const BUFFER: u64 = 4;
    let (kind, tile, format) = (v.get("Surface Type"), v.get("Tile Mode"), v.get("Surface Format"));
    if kind == 7 {
        return Ok(());
    }
    let (depth, extent) = (v.get("Depth"), v.get("Render Target View Extent"));
    let many = v.on("Number of Multisamples");
    let faces = v.words[0] & 0x3F;
    if kind == BUFFER {
        need(tile == 0 && !many && !v.on("Surface Array"), "a buffer is linear, with one sample and no array")?;
        // RAW: a number of bytes in fours, one byte a step.
        need(format != 0x1FF || v.get("Surface Pitch") == 0 && v.get("Width") & 3 == 3, "a raw buffer has whole words and a pitch of 1")?;
        return need(!v.on("Auxiliary Surface Mode"), "a buffer has no auxiliary surface");
    }
    need(v.on("Surface Vertical Alignment") || kind == 0, "the vertical alignment has a reserved value")?;
    need(v.on("Surface Horizontal Alignment"), "the horizontal alignment has a reserved value")?;
    need(v.on("Surface Array") || kind == 2 || depth == 0, "a surface that is no array has a depth of zero")?;
    need(!v.on("Surface Array") || kind != 2, "a volume is no array")?;
    need(kind != 0 || tile == 0, "a line of texels is linear")?;
    need(kind > 1 || extent == depth, "the view's extent is the depth")?;
    need(kind != CUBE || faces == 0x3F, "a cube has all its faces")?;
    need(kind != CUBE || v.get("Width") == v.get("Height"), "a cube's faces are square")?;
    need(kind != CUBE || depth <= 340, "at most 341 cubes make an array")?;
    let shifted = v.on("X Offset") || v.on("Y Offset");
    if tile == 0 {
        need(!shifted, "a linear surface has no offsets")?;
    } else {
        let width = if tile == 2 { 512 } else { 128 };
        need((v.get("Surface Pitch") + 1).is_multiple_of(width), "a tiled pitch is a multiple of the tile's width")?;
        need(v.get("Surface Base Address") & 0xFFF == 0, "a tiled surface begins on a page")?;
    }
    if many {
        need(kind == 1 && tile == 3, "several samples are for 2D surfaces tiled by Y")?;
        need(!v.on("MIP Count / LOD") && !v.on("Surface Min LOD"), "several samples have one level")?;
    }
    need(!shifted || !many && !v.on("Surface Array") && !v.on("MIP Count / LOD") && kind == 1, "offsets are for plain 2D surfaces")?;
    if v.on("Auxiliary Surface Mode") {
        need(!shifted, "offsets exclude an auxiliary surface")?;
        need(v.get("Surface Horizontal Alignment") == 3, "an auxiliary surface goes with an alignment of 16")?;
        need(v.on("Auxiliary Surface Base Address") || v.get("Auxiliary Surface Mode") == 5, "the auxiliary surface has an address")?;
    }
    Ok(())
}

pub fn sampler(v: &View) -> Rule {
    let (min, mag) = (v.get("Min Mode Filter"), v.get("Mag Mode Filter"));
    let modes = ["TCX Address Control Mode", "TCY Address Control Mode", "TCZ Address Control Mode"].map(|n| v.get(n));
    need(v.get("Min LOD") <= 14 << 8 && v.get("Max LOD") <= 14 << 8, "levels are 0 to 14")?;
    need(v.get("Min LOD") <= v.get("Max LOD"), "the least level is not above the greatest")?;
    if min == mag {
        for word in [18, 16, 14] {
            need(v.words[3] >> word & 1 == v.words[3] >> (word - 1) & 1, "equal filters round alike")?;
        }
    }
    need(modes.iter().all(|&m| m == 3) || modes.iter().all(|&m| m != 3), "the three axes are of a cube, or none is")?;
    if v.on("Non-normalized Coordinate Enable") {
        need(min < 2 && mag < 2 && !v.on("Mip Mode Filter"), "coordinates in texels go with plain filters")?;
        need(!v.on("Min LOD") && !v.on("Max LOD") && !v.on("Texture LOD Bias"), "coordinates in texels have one level")?;
        need(modes.iter().all(|m| matches!(m, 2 | 4 | 6)), "coordinates in texels are clamped")?;
    }
    need(!v.on("ChromaKey Enable") || !v.on("Mip Mode Filter"), "keying by colour has one level")
}

pub fn blend_entry(v: &View) -> Rule {
    need(!(v.on("Logic Op Enable") && v.on("Color Buffer Blend Enable")), "a logic operation excludes blending")?;
    let (before, after) = (v.on("Pre-Blend Color Clamp Enable"), v.on("Post-Blend Color Clamp Enable"));
    need(before == after, "both clamps are on, or neither")?;
    need(!(before && v.on("Pre-Blend Source Only Clamp Enable")), "the source's own clamp excludes the other")
}

pub fn descriptor(v: &View) -> Rule {
    let (offset, length) = (v.get("Constant URB Entry Read Offset"), v.get("Constant/Indirect URB Entry Read Length"));
    need(offset + length <= 1984, "constants are read below 1984 registers")?;
    need(v.on("Number of Threads in GPGPU Thread Group"), "a group has a thread")
}
