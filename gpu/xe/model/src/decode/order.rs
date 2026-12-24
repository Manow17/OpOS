//! What the manual asks of commands one after another.

use crate::{Breach, Packet};

const THREE: u64 = 0;
const GPGPU: u64 = 2;

/// What a stalling PIPE_CONTROL has flushed since the last work.
const FLUSHES: [&str; 4] =
    ["Render Target Cache Flush Enable", "Depth Cache Flush Enable", "HDC Pipeline Flush", "Generic Media State Clear"];
const TARGET: u8 = 1;
const DEPTH: u8 = 2;
const DATA: u8 = 4;
const MEDIA: u8 = 8;
const STALL: u8 = 16;

/// These are followed by a stalling PIPE_CONTROL before the next draw.
const UNSETTLED: [&str; 9] = [
    "3DSTATE_AA_LINE_PARAMETERS", "3DSTATE_LINE_STIPPLE", "3DSTATE_POLY_STIPPLE_OFFSET", "3DSTATE_PUSH_CONSTANT_ALLOC_DS",
    "3DSTATE_PUSH_CONSTANT_ALLOC_GS", "3DSTATE_PUSH_CONSTANT_ALLOC_HS", "3DSTATE_PUSH_CONSTANT_ALLOC_PS", "3DSTATE_SO_BUFFER",
    "3DSTATE_SO_DECL_LIST",
];
/// What points into the state, and is sent again once its base has changed.
const POINTERS: [&str; 14] = [
    "3DSTATE_CC_STATE_POINTERS", "3DSTATE_BLEND_STATE_POINTERS", "3DSTATE_VIEWPORT_STATE_POINTERS_CC", "3DSTATE_VIEWPORT_STATE_POINTERS_SF_CLIP",
    "3DSTATE_BINDING_TABLE_POINTERS_VS", "3DSTATE_BINDING_TABLE_POINTERS_HS", "3DSTATE_BINDING_TABLE_POINTERS_DS", "3DSTATE_BINDING_TABLE_POINTERS_GS",
    "3DSTATE_BINDING_TABLE_POINTERS_PS", "3DSTATE_SAMPLER_STATE_POINTERS_VS", "3DSTATE_SAMPLER_STATE_POINTERS_HS", "3DSTATE_SAMPLER_STATE_POINTERS_DS",
    "3DSTATE_SAMPLER_STATE_POINTERS_GS", "3DSTATE_SAMPLER_STATE_POINTERS_PS",
];
/// The first of them, which every draw reads.
const ALWAYS: u16 = 0xF;
/// The stages' shares of the URB: starting address, size, entries.
const SHARES: [(&str, [&str; 3]); 4] = [
    ("3DSTATE_URB_VS", ["VS URB Starting Address", "VS URB Entry Allocation Size", "VS Number of URB Entries"]),
    ("3DSTATE_URB_HS", ["HS URB Starting Address", "HS URB Entry Allocation Size", "HS Number of URB Entries"]),
    ("3DSTATE_URB_DS", ["DS URB Starting Address", "DS URB Entry Allocation Size", "DS Number of URB Entries"]),
    ("3DSTATE_URB_GS", ["GS URB Starting Address", "GS URB Entry Allocation Size", "GS Number of URB Entries"]),
];
/// All that may stand where commands are skipped (2a:1049).
const PREDICATED: [&str; 17] = [
    "3DSTATE_URB_VS", "3DSTATE_URB_HS", "3DSTATE_URB_DS", "3DSTATE_URB_GS", "3DSTATE_PUSH_CONSTANT_ALLOC_VS", "3DSTATE_PUSH_CONSTANT_ALLOC_HS",
    "3DSTATE_PUSH_CONSTANT_ALLOC_DS", "3DSTATE_PUSH_CONSTANT_ALLOC_GS", "3DSTATE_PUSH_CONSTANT_ALLOC_PS", "MI_LOAD_REGISTER_IMM", "MEDIA_VFE_STATE",
    "MEDIA_OBJECT", "MEDIA_OBJECT_WALKER", "MEDIA_INTERFACE_DESCRIPTOR_LOAD", "3DSTATE_WM_HZ_OP", "MI_STORE_DATA_IMM", "MI_SET_PREDICATE",
];

fn field(p: &Packet, name: &str) -> u64 {
    p.fields.iter().find(|f| f.0 == name).map_or(0, |f| f.1)
}

/// Follows the commands of one context.
#[derive(Clone, PartialEq)]
pub struct Order {
    compute: bool,
    pipeline: u64,
    flushed: u8,
    unsettled: Option<&'static str>,
    /// Hull shader, tessellator, domain shader.
    tessellation: [bool; 3],
    predicate: bool,
    /// The last command was a PIPE_CONTROL with nothing but Depth Stall.
    depth_stall: bool,
    /// Where the last vertex elements were set, or not yet in this context.
    elements: bool,
    /// By `POINTERS`: from before the last new base addresses.
    stale: u16,
    /// Constants have a share of the URB, its first 32 KB.
    constants: bool,
    /// By `SHARES`: from where to where in the URB, in units of 64 bytes.
    shares: [(u64, u64); 4],
}

impl Order {
    /// `engine`: one bit, as [`super::command`] takes it.
    pub fn new(engine: u8) -> Order {
        let compute = engine == super::COMPUTE;
        Order {
            compute,
            pipeline: if compute { GPGPU } else { THREE },
            // Taking a context in flushes all there was.
            flushed: !0,
            unsettled: None,
            tessellation: [false; 3],
            predicate: false,
            depth_stall: false,
            elements: false,
            stale: 0,
            constants: false,
            shares: [(0, 0); 4],
        }
    }

    pub fn next(&mut self, p: &Packet) -> Result<(), Breach> {
        let need = |kept: bool, place, rule| {
            if kept { Ok(()) } else { Err(Breach { name: p.name, place, rule, address: p.address, value: p.words[0] as u64 }) }
        };
        need(!self.predicate || PREDICATED.contains(&p.name), "2a:1049", "this command may not be skipped by a predicate")?;
        let flushed = |bits| self.flushed & bits == bits;
        let depth_stall = core::mem::take(&mut self.depth_stall);
        match p.name {
            "PIPE_CONTROL" => {
                // Colours stay in their cache with the depth stall (9:44).
                let target = field(p, "Render Target Cache Flush Enable") != 0 && field(p, "Depth Stall Enable") == 0;
                let tile = field(p, "Tile Cache Flush Enable") != 0;
                need(!tile || target || flushed(TARGET), "2a:1123", "colours are flushed before the tile cache is, or with it")?;
                need(!tile || field(p, "Depth Cache Flush Enable") != 0 || flushed(DEPTH), "2a:1123", "depth is flushed before the tile cache is, or with it")?;
                need(field(p, "State Cache Invalidation Enable") == 0 || flushed(STALL), "14:24", "a stalling PIPE_CONTROL comes before the state's cache is dropped")?;
                let stalls = field(p, "Command Streamer Stall Enable") != 0;
                need(self.pipeline != GPGPU || stalls || field(p, "Texture Cache Invalidation Enable") == 0, "9:47", "computing drops the textures' cache with a stall")?;
                need(field(p, "Post Sync Operation") != 2 || depth_stall, "2a:1126", "a depth count follows a command with only Depth Stall")?;
                self.depth_stall = p.words[1] == 1 << 13;
                if stalls {
                    self.flushed |= STALL;
                    self.unsettled = None;
                    for (i, name) in FLUSHES.iter().enumerate().filter(|f| f.0 != 0 || target) {
                        self.flushed |= u8::from(field(p, name) != 0) << i;
                    }
                }
            }
            "PIPELINE_SELECT" if field(p, "Mask Bits") & 3 != 0 => {
                let to = field(p, "Pipeline Selection");
                match (self.pipeline == THREE, to == THREE) {
                    (true, false) => {
                        need(flushed(STALL | TARGET | DEPTH | DATA), "2a:1131", "the target's, depth and data caches are flushed before the 3D pipeline is left")?;
                    }
                    (false, true) => {
                        need(flushed(STALL | DATA | MEDIA), "2a:1131", "data is flushed and the media state cleared before the 3D pipeline is chosen")?;
                    }
                    _ => {}
                }
                self.pipeline = to;
            }
            "STATE_BASE_ADDRESS" => {
                if self.pipeline != THREE {
                    need(self.compute || flushed(STALL | TARGET), "2a:1256", "a stall and a flush of the target's cache come before new base addresses")?;
                    need(flushed(DATA), "2a:1256", "the data pipeline is flushed before new base addresses")?;
                }
                self.stale = !0;
            }
            name if name.starts_with("MEDIA_") && self.pipeline == THREE => need(false, "2a:1131", "the 3D pipeline does not know this state")?,
            // The pool is of both.
            name if name.starts_with("3DSTATE_") && self.pipeline != THREE && name != "3DSTATE_BINDING_TABLE_POOL_ALLOC" => {
                need(false, "2a:1131", "only the 3D pipeline knows this state")?;
            }
            "MEDIA_VFE_STATE" => need(flushed(STALL), "2a:695", "a stalling PIPE_CONTROL comes before MEDIA_VFE_STATE")?,
            "GPGPU_WALKER" => {
                need(self.pipeline == GPGPU, "2a:1131", "a walker needs the GPGPU pipeline")?;
                self.flushed = 0;
            }
            "3DPRIMITIVE" => {
                need(self.pipeline == THREE, "2a:1131", "a draw needs the 3D pipeline")?;
                need(self.elements, "2a:145", "a vertex element is defined before a draw")?;
                let [a, b, c] = self.tessellation;
                need(a == b && b == c, "2d:42", "the three stages of tessellation are on or off together")?;
                need(self.unsettled.is_none(), "2a:119", "a stalling PIPE_CONTROL follows the state set before this draw")?;
                need(self.stale & ALWAYS == 0, "2a:1256", "pointers are sent again after new base addresses")?;
                let stages = self.shares.iter().enumerate().filter(|(_, s)| s.0 != s.1);
                let apart = stages.clone().all(|(i, a)| stages.clone().all(|(j, b)| i == j || a.1 <= b.0 || b.1 <= a.0));
                need(apart, "2d:125", "each stage has a share of the URB for itself")?;
                need(!self.constants || stages.clone().all(|(_, s)| s.0 >= 512), "2d:125", "the URB's first 32 KB are the constants'")?;
                self.flushed = 0;
            }
            "3DSTATE_VERTEX_ELEMENTS" => self.elements = true,
            "3DSTATE_HS" => self.tessellation[0] = field(p, "Enable") != 0,
            "3DSTATE_TE" => self.tessellation[1] = field(p, "TE Enable") != 0,
            "3DSTATE_DS" => self.tessellation[2] = field(p, "Function Enable") != 0,
            "MI_SET_PREDICATE" => self.predicate = field(p, "Predicate Enable") != 0,
            _ => {}
        }
        if UNSETTLED.contains(&p.name) {
            self.unsettled = Some(p.name);
        }
        if p.name.starts_with("3DSTATE_PUSH_CONSTANT_ALLOC_") {
            self.constants |= field(p, "Constant Buffer Size") != 0;
        }
        if let Some(i) = POINTERS.iter().position(|&n| n == p.name) {
            self.stale &= !(1 << i);
        }
        if let Some(i) = SHARES.iter().position(|s| s.0 == p.name) {
            let [start, size, count] = SHARES[i].1.map(|n| field(p, n));
            self.shares[i] = (start * 128, start * 128 + (size + 1) * count);
        }
        Ok(())
    }

    /// At the end of a first level batch.
    pub fn end(&mut self, p: &Packet) -> Result<(), Breach> {
        if core::mem::take(&mut self.predicate) {
            let rule = "a predicate is taken back in the batch that set it";
            return Err(Breach { name: "MI_SET_PREDICATE", place: "2a:1049", rule, address: p.address, value: 0 });
        }
        Ok(())
    }
}
