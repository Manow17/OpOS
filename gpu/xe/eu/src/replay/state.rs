//! What a batch's state packets left behind. A packet's words are kept as they
//! came and read when something is drawn: a batch relies on no other's state,
//! so one that is missing then is an error.

use crate::state::surface::bits;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use opos_gputypes::Error;

/// A state packet by its opcode and its second one, and what to say when a
/// draw misses it.
pub type Name = (u32, &'static str);

macro_rules! names {
    ($($name:ident $number:literal $text:literal)*) => {
        $(pub const $name: Name = ($number, concat!("a draw without a right ", $text));)*
    };
}

names! {
    DEPTH_BUFFER 0x05 "3DSTATE_DEPTH_BUFFER"
    STENCIL_BUFFER 0x06 "3DSTATE_STENCIL_BUFFER"
    INDEX_BUFFER 0x0a "3DSTATE_INDEX_BUFFER"
    VF_STATISTICS 0x0b "3DSTATE_VF_STATISTICS"
    VF 0x0c "3DSTATE_VF"
    MULTISAMPLE 0x0d "3DSTATE_MULTISAMPLE"
    CC_STATE 0x0e "3DSTATE_CC_STATE_POINTERS"
    SCISSORS 0x0f "3DSTATE_SCISSOR_STATE_POINTERS"
    VS 0x10 "3DSTATE_VS"
    GS 0x11 "3DSTATE_GS"
    CLIP 0x12 "3DSTATE_CLIP"
    SF 0x13 "3DSTATE_SF"
    WM 0x14 "3DSTATE_WM"
    SAMPLE_MASK 0x18 "3DSTATE_SAMPLE_MASK"
    HS 0x1b "3DSTATE_HS"
    TE 0x1c "3DSTATE_TE"
    DS 0x1d "3DSTATE_DS"
    STREAMOUT 0x1e "3DSTATE_STREAMOUT"
    SBE 0x1f "3DSTATE_SBE"
    PS 0x20 "3DSTATE_PS"
    VIEWPORTS 0x21 "3DSTATE_VIEWPORT_STATE_POINTERS_SF_CLIP"
    DEPTHS 0x23 "3DSTATE_VIEWPORT_STATE_POINTERS_CC"
    BLEND 0x24 "3DSTATE_BLEND_STATE_POINTERS"
    TABLE_VS 0x26 "3DSTATE_BINDING_TABLE_POINTERS_VS"
    TABLE_PS 0x2a "3DSTATE_BINDING_TABLE_POINTERS_PS"
    SAMPLERS_VS 0x2b "3DSTATE_SAMPLER_STATE_POINTERS_VS"
    SAMPLERS_PS 0x2f "3DSTATE_SAMPLER_STATE_POINTERS_PS"
    URB_VS 0x30 "3DSTATE_URB_VS"
    VF_SGVS 0x4a "3DSTATE_VF_SGVS"
    VF_TOPOLOGY 0x4b "3DSTATE_VF_TOPOLOGY"
    WM_CHROMAKEY 0x4c "3DSTATE_WM_CHROMAKEY"
    PS_BLEND 0x4d "3DSTATE_PS_BLEND"
    WM_DEPTH_STENCIL 0x4e "3DSTATE_WM_DEPTH_STENCIL"
    PS_EXTRA 0x4f "3DSTATE_PS_EXTRA"
    RASTER 0x50 "3DSTATE_RASTER"
    SBE_SWIZ 0x51 "3DSTATE_SBE_SWIZ"
    PACKING 0x55 "3DSTATE_VF_COMPONENT_PACKING"
    VF_SGVS_2 0x56 "3DSTATE_VF_SGVS_2"
    URB_ALLOC_VS 0x58 "3DSTATE_URB_ALLOC_VS"
    REPLICATION 0x6c "3DSTATE_PRIMITIVE_REPLICATION"
    DEPTH_BOUNDS 0x71 "3DSTATE_DEPTH_BOUNDS"
    DRAWING_RECTANGLE 0x100 "3DSTATE_DRAWING_RECTANGLE"
    SAMPLE_PATTERN 0x11c "3DSTATE_SAMPLE_PATTERN"
}

const VERTEX_BUFFERS: u32 = 0x08;
const VERTEX_ELEMENTS: u32 = 0x09;
const VF_INSTANCING: u32 = 0x49;
const CONSTANT_ALL: u32 = 0x6d;
const CONSTANT_BUFFERS: [u32; 5] = [0x15, 0x19, 0x1a, 0x16, 0x17];
const WM_HZ_OP: u32 = 0x52;
const TABLE_POOL: u32 = 0x119;

/// Elements a vertex may have.
pub const ELEMENTS: usize = 34;

/// Stages that have constants, by their bits in 3DSTATE_CONSTANT_ALL.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Vertex = 0,
    Pixel = 4,
}

/// Memory put into a thread's registers: where, and how many of them.
pub type Constants = [(u64, u32); 4];

/// Two words as an address; the hardware takes 48 bits of it.
pub fn address(low: u32, high: u32) -> u64 {
    u64::from(low) | u64::from(high) << 32
}

#[derive(Default)]
pub struct State {
    packets: BTreeMap<u32, Vec<u32>>,
    /// VERTEX_BUFFER_STATE by its number.
    pub buffers: BTreeMap<u32, [u32; 4]>,
    pub elements: Vec<[u32; 2]>,
    /// The two words of each element's 3DSTATE_VF_INSTANCING.
    pub instancing: BTreeMap<u32, [u32; 2]>,
    constants: [Option<Constants>; 5],
    /// Where the binding tables' pool lies, where there is one.
    pub pool: Option<u64>,
}

impl State {
    /// Keeps a packet of the 3D pipeline's state, `kind` being its opcodes.
    pub fn keep(&mut self, kind: u32, words: &[u32]) -> Result<(), Error> {
        let short = Error::Invalid("a state packet of a wrong length");
        match kind {
            VERTEX_BUFFERS => {
                let (all, []) = words[1..].as_chunks::<4>() else { return Err(short) };
                self.buffers.extend(all.iter().map(|b| (b[0] >> 26, *b)));
            }
            VERTEX_ELEMENTS => {
                let (all, []) = words[1..].as_chunks::<2>() else { return Err(short) };
                if all.len() > ELEMENTS {
                    return Err(short);
                }
                self.elements = all.to_vec();
            }
            VF_INSTANCING => {
                let [_, which, rate] = *words else { return Err(short) };
                self.instancing.insert(bits(which, 5, 0), [which, rate]);
            }
            CONSTANT_ALL => self.all_constants(words).ok_or(short)?,
            WM_HZ_OP if words[1..].iter().any(|w| *w != 0) => return Err(Error::Unsupported),
            TABLE_POOL => {
                let [_, low, high, _] = *words else { return Err(short) };
                self.pool = (bits(low, 11, 11) == 1).then_some(address(low & !0xfff, high));
            }
            _ => match CONSTANT_BUFFERS.iter().position(|c| *c == kind) {
                Some(stage) => {
                    let [_, a, b, ref places @ ..] = *words else { return Err(short) };
                    let (places, []) = places.as_chunks::<2>() else { return Err(short) };
                    let lengths = [bits(a, 15, 0), a >> 16, bits(b, 15, 0), b >> 16];
                    let mut all = Constants::default();
                    for (n, to) in all.iter_mut().enumerate() {
                        let [low, high] = *places.get(n).ok_or(short)?;
                        *to = (address(low & !31, high), lengths[n]);
                    }
                    self.constants[stage] = Some(all);
                }
                None => {
                    self.packets.insert(kind, words.to_vec());
                }
            },
        }
        Ok(())
    }

    /// 3DSTATE_CONSTANT_ALL: the same buffers for several stages.
    fn all_constants(&mut self, words: &[u32]) -> Option<()> {
        let [head, which, ref places @ ..] = *words else { return None };
        let (places, []) = places.as_chunks::<2>() else { return None };
        let mut places = places.iter();
        let mut all = Constants::default();
        for n in (0..4).filter(|n| bits(which, 19, 16) >> n & 1 == 1) {
            let [low, high] = *places.next()?;
            all[n] = (address(low & !31, high), bits(low, 4, 0));
        }
        for stage in (0..5).filter(|s| bits(head, 12, 8) >> s & 1 == 1) {
            let to = self.constants[stage].get_or_insert_default();
            for n in 0..4 {
                // Buffers not named stay as they were, if the packet says so.
                if bits(which, 19, 16) >> n & 1 == 1 || bits(which, 31, 31) == 0 {
                    to[n] = all[n];
                }
            }
        }
        places.next().is_none().then_some(())
    }

    /// A packet's words, its first one included.
    pub fn get<const N: usize>(&self, name: Name) -> Result<[u32; N], Error> {
        let words = self.packets.get(&name.0).and_then(|words| words.as_slice().try_into().ok());
        words.ok_or(Error::Invalid(name.1))
    }

    /// The word of a packet that has one.
    pub fn word(&self, name: Name) -> Result<u32, Error> {
        self.get::<2>(name).map(|w| w[1])
    }

    /// Whether a packet came, and says anything but zeros.
    pub fn says(&self, name: Name) -> bool {
        self.packets.get(&name.0).is_some_and(|words| words[1..].iter().any(|w| *w != 0))
    }

    pub fn constants(&self, stage: Stage) -> Result<Constants, Error> {
        self.constants[stage as usize].ok_or(Error::Invalid("a draw without its stage's 3DSTATE_CONSTANT"))
    }

    /// A stage's binding table, from the start of all tables.
    pub fn table(&self, name: Name) -> Result<u64, Error> {
        // With a pool the pointer's bits 15 to 5 stand for bits 16 to 6.
        Ok(u64::from(self.word(name)? & 0xffe0) << u32::from(self.pool.is_some()))
    }
}
