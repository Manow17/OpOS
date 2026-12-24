//! The structures in memory that commands point at (2d:199 to 2d:1150).

use super::*;

pub struct Structure {
    pub name: &'static str,
    place: &'static str,
    /// Words of one.
    pub words: usize,
    pub(super) fields: &'static [Field],
    check: Option<Check>,
}

const fn structure(name: &'static str, place: &'static str, words: usize, fields: &'static [Field], check: Option<Check>) -> Structure {
    Structure { name, place, words, fields, check }
}

impl Structure {
    /// Reads one at the start of `words`, which lie at `address`.
    pub fn read(&self, address: u64, words: &[u32]) -> Result<Packet, Breach> {
        let breach = |name, rule, value| Breach { name, place: self.place, rule, address, value };
        let words = words.get(..self.words).ok_or(breach(self.name, "the structure is cut short", words.len() as u64))?;
        let mut reader = Reader::new(words, self.fields.len());
        reader.read(0, self.fields).map_err(|(name, value)| breach(name, BAD_FIELD, value))?;
        if let Some(stray) = reader.stray() {
            return Err(breach(self.name, RESERVED, stray));
        }
        let fields = reader.out;
        if let Some(check) = self.check {
            let view = View {
                words,
                fields: &fields,
                engine: RENDER,
                #[cfg(test)]
                names: names(&[self.fields]),
            };
            check(&view).map_err(|rule| breach(self.name, rule, words[0] as u64))?;
        }
        Ok(Packet { name: self.name, address, words: words.to_vec(), fields })
    }
}

/// Every one, by name.
pub fn find(name: &str) -> Option<&'static Structure> {
    ALL.iter().copied().find(|s| s.name == name)
}

pub(super) const ALL: &[&Structure] = &[
    &SURFACE, &SAMPLER, &BORDER_COLOR, &BLEND, &BLEND_ENTRY, &COLOR_CALC, &CC_VIEWPORT, &SF_CLIP_VIEWPORT, &SCISSOR, &DESCRIPTOR, &VERTEX_BUFFER,
    &BINDING,
];

/// 2d:1141; the group of 3DSTATE_VERTEX_BUFFERS too.
pub(super) const VERTEX_BUFFER_STATE: &[Field] = &[
    bits(0, 31, 26, "Vertex Buffer Index"), flag(0, 25, "L3 Bypass Disable"), mocs(0, 22, 16, "Memory Object Control State"),
    flag(0, 14, "Address Modify Enable"), flag(0, 13, "Null Vertex Buffer"), bits(0, 11, 0, "Buffer Pitch"), at(1, 63, 0, "Buffer Starting Address"),
    bits(3, 31, 0, "Buffer Size"),
];
pub static VERTEX_BUFFER: Structure = structure("VERTEX_BUFFER_STATE", "2d:1141", 4, VERTEX_BUFFER_STATE, None);

pub static BINDING: Structure = structure("BINDING_TABLE_STATE", "2d:998", 1, &[at(0, 31, 6, "Surface State Pointer")], None);

pub static SURFACE: Structure = structure("RENDER_SURFACE_STATE", "2d:784", 16, &[
    bits(0, 31, 29, "Surface Type").among(0x9F), flag(0, 28, "Surface Array"), bits(0, 26, 18, "Surface Format"),
    bits(0, 17, 16, "Surface Vertical Alignment"), bits(0, 15, 14, "Surface Horizontal Alignment"), bits(0, 13, 12, "Tile Mode").among(0xD),
    flag(0, 11, "Vertical Line Stride"), flag(0, 10, "Vertical Line Stride Offset"), flag(0, 9, "Sampler L2 Out of Order Mode Disable"),
    flag(0, 8, "Render Cache Read Write Mode"), bits(0, 7, 6, "Media Boundary Pixel Mode").among(0xD), flag(0, 5, "Cube Face Enable - Negative X"),
    flag(0, 4, "Cube Face Enable - Positive X"), flag(0, 3, "Cube Face Enable - Negative Y"), flag(0, 2, "Cube Face Enable - Positive Y"),
    flag(0, 1, "Cube Face Enable - Negative Z"), flag(0, 0, "Cube Face Enable - Positive Z"), flag(1, 31, "Enable Unorm Path in Color Pipe"),
    mocs(1, 30, 24, "Memory Object Control State"), bits(1, 23, 19, "Base Mip Level"), flag(1, 18, "Corner Texel Mode"),
    flag(1, 17, "Double Fetch Disable"), flag(1, 15, "Sample Tap Discard Disable"), bits(1, 14, 0, "Surface QPitch"),
    flag(2, 31, "Depth/Stencil Resource"), bits(2, 29, 16, "Height"), bits(2, 13, 0, "Width"), bits(3, 31, 21, "Depth"),
    flag(3, 20, "Tile Address Mapping Mode"), flag(3, 19, "Standard Tiling Mode Extensions"), bits(3, 17, 0, "Surface Pitch"),
    flag(4, 31, "Decompress In L3"), bits(4, 30, 29, "Render Target And Sample Unorm Rotation"), bits(4, 28, 18, "Minimum Array Element"),
    bits(4, 17, 7, "Render Target View Extent"), flag(4, 6, "Multisampled Surface Storage Format"), bits(4, 5, 3, "Number of Multisamples").among(0x1F),
    bits(4, 2, 0, "Multisample Position Palette Index"), bits(5, 31, 25, "X Offset"), bits(5, 23, 21, "Y Offset"), flag(5, 20, "EWA Disable For Cube"),
    bits(5, 19, 18, "Tiled Resource Mode").among(0x7), flag(5, 14, "Coherency Type"), bits(5, 11, 8, "Mip Tail Start LOD"),
    bits(5, 7, 4, "Surface Min LOD"), bits(5, 3, 0, "MIP Count / LOD"), bits(6, 30, 16, "Auxiliary Surface QPitch"), flag(6, 15, "YUV Interpolation Enable"),
    bits(6, 11, 3, "Auxiliary Surface Pitch"), bits(6, 2, 0, "Auxiliary Surface Mode").among(0x37), flag(7, 30, "Memory Compression Enable"),
    bits(7, 27, 25, "Shader Channel Select Red").among(0xF3), bits(7, 24, 22, "Shader Channel Select Green").among(0xF3),
    bits(7, 21, 19, "Shader Channel Select Blue").among(0xF3), bits(7, 18, 16, "Shader Channel Select Alpha").among(0xF3),
    bits(7, 11, 0, "Resource Min LOD"), at(8, 63, 0, "Surface Base Address"), at(10, 63, 12, "Auxiliary Surface Base Address"),
    flag(10, 11, "Procedural Texture"), flag(10, 10, "Clear Value Address Enable"), bits(10, 9, 5, "Quilt Height"), bits(10, 4, 0, "Quilt Width"),
    at(12, 31, 6, "Clear Address Low"), bits(13, 15, 0, "Clear Address High"),
], Some(rules::surface));

pub static SAMPLER: Structure = structure("SAMPLER_STATE", "2d:850", 4, &[
    flag(0, 31, "Sampler Disable"), flag(0, 30, "CPS LOD Compensation Enable"), flag(0, 29, "Texture Border Color Mode"),
    bits(0, 28, 27, "LOD PreClamp Mode").among(0x5), flag(0, 26, "Low Quality Cube Corner Mode Enable"), bits(0, 21, 20, "Mip Mode Filter").among(0xB),
    bits(0, 19, 17, "Mag Mode Filter").among(0x7), bits(0, 16, 14, "Min Mode Filter").among(0x7), bits(0, 13, 1, "Texture LOD Bias"),
    flag(0, 0, "LOD algorithm"), bits(1, 31, 20, "Min LOD"), bits(1, 19, 8, "Max LOD"), flag(1, 7, "ChromaKey Enable"),
    bits(1, 6, 5, "ChromaKey Index"), flag(1, 4, "ChromaKey Mode"), bits(1, 3, 1, "Shadow Function"), flag(1, 0, "Cube Surface Control Mode"),
    bits(2, 31, 24, "Extended Indirect State Pointer"), at(2, 23, 6, "Indirect State Pointer"), flag(2, 5, "Force gather4 Behavior Enable"),
    flag(2, 3, "Return Filter Weight for Border Texels"), flag(2, 2, "Return Filter Weight for Null Texels"), flag(2, 1, "SRGB DECODE"),
    flag(2, 0, "LOD Clamp Magnification Mode"), flag(3, 26, "low quality filter"), flag(3, 24, "Allow low quality LOD calculation"),
    bits(3, 23, 22, "Reduction Type"), bits(3, 21, 19, "Maximum Anisotropy"), flag(3, 18, "U Address Mag Filter Rounding Enable"),
    flag(3, 17, "U Address Min Filter Rounding Enable"), flag(3, 16, "V Address Mag Filter Rounding Enable"),
    flag(3, 15, "V Address Min Filter Rounding Enable"), flag(3, 14, "R Address Mag Filter Rounding Enable"),
    flag(3, 13, "R Address Min Filter Rounding Enable"), bits(3, 12, 11, "MIP Linear Filter Quality"), flag(3, 10, "Non-normalized Coordinate Enable"),
    flag(3, 9, "Reduction Type Enable"), bits(3, 8, 6, "TCX Address Control Mode"), bits(3, 5, 3, "TCY Address Control Mode"),
    bits(3, 2, 0, "TCZ Address Control Mode"),
], Some(rules::sampler));

/// Of samplers whose colour is in floats or integers (2d:836).
pub static BORDER_COLOR: Structure = structure("SAMPLER_INDIRECT_STATE_BORDER_COLOR", "2d:836", 4, &[
    bits(0, 31, 0, "Border Color Red"), bits(1, 31, 0, "Border Color Green"), bits(2, 31, 0, "Border Color Blue"), bits(3, 31, 0, "Border Color Alpha"),
], None);

/// The one word before the eight [`BLEND_ENTRY`] (2d:203).
pub static BLEND: Structure = structure("BLEND_STATE", "2d:203", 1, &[
    flag(0, 31, "Alpha To Coverage Enable"), flag(0, 30, "Independent Alpha Blend Enable"), flag(0, 29, "Alpha To One Enable"),
    flag(0, 28, "Alpha To Coverage Dither Enable"), flag(0, 27, "Alpha Test Enable"), bits(0, 26, 24, "Alpha Test Function"),
    flag(0, 23, "Color Dither Enable"), bits(0, 22, 21, "X Dither Offset"), bits(0, 20, 19, "Y Dither Offset"),
], None);

pub static BLEND_ENTRY: Structure = structure("BLEND_STATE_ENTRY", "2d:199", 2, &[
    flag(1, 31, "Logic Op Enable"), bits(1, 30, 27, "Logic Op Function"), flag(1, 4, "Pre-Blend Source Only Clamp Enable"),
    bits(1, 3, 2, "Color Clamp Range").among(0x7), flag(1, 1, "Pre-Blend Color Clamp Enable"), flag(1, 0, "Post-Blend Color Clamp Enable"),
    flag(0, 31, "Color Buffer Blend Enable"), bits(0, 30, 26, "Source Blend Factor"), bits(0, 25, 21, "Destination Blend Factor"),
    bits(0, 20, 18, "Color Blend Function"), bits(0, 17, 13, "Source Alpha Blend Factor"), bits(0, 12, 8, "Destination Alpha Blend Factor"),
    bits(0, 7, 5, "Alpha Blend Function"), flag(0, 3, "Write Disable Alpha"), flag(0, 2, "Write Disable Red"), flag(0, 1, "Write Disable Green"),
    flag(0, 0, "Write Disable Blue"),
], Some(rules::blend_entry));

pub static COLOR_CALC: Structure = structure("COLOR_CALC_STATE", "2d:242", 6, &[
    flag(0, 15, "Round Disable Function Disable"), flag(0, 0, "Alpha Test Format"), bits(1, 31, 0, "Alpha Reference Value"),
    bits(2, 31, 0, "Blend Constant Color Red"), bits(3, 31, 0, "Blend Constant Color Green"), bits(4, 31, 0, "Blend Constant Color Blue"),
    bits(5, 31, 0, "Blend Constant Color Alpha"),
], None);

pub static CC_VIEWPORT: Structure = structure("CC_VIEWPORT", "2d:236", 2, &[
    bits(0, 31, 0, "Minimum Depth"), bits(1, 31, 0, "Maximum Depth"),
], None);

pub static SF_CLIP_VIEWPORT: Structure = structure("SF_CLIP_VIEWPORT", "2d:871", 16, &[
    bits(0, 31, 0, "Viewport Matrix Element m00"), bits(1, 31, 0, "Viewport Matrix Element m11"), bits(2, 31, 0, "Viewport Matrix Element m22"),
    bits(3, 31, 0, "Viewport Matrix Element m30"), bits(4, 31, 0, "Viewport Matrix Element m31"), bits(5, 31, 0, "Viewport Matrix Element m32"),
    bits(8, 31, 0, "X Min Clip Guardband"), bits(9, 31, 0, "X Max Clip Guardband"), bits(10, 31, 0, "Y Min Clip Guardband"),
    bits(11, 31, 0, "Y Max Clip Guardband"), bits(12, 31, 0, "X Min ViewPort"), bits(13, 31, 0, "X Max ViewPort"), bits(14, 31, 0, "Y Min ViewPort"),
    bits(15, 31, 0, "Y Max ViewPort"),
], None);

pub static SCISSOR: Structure = structure("SCISSOR_RECT", "2d:869", 2, &[
    bits(0, 31, 16, "Scissor Rectangle Y Min"), bits(0, 15, 0, "Scissor Rectangle X Min"), bits(1, 31, 16, "Scissor Rectangle Y Max"),
    bits(1, 15, 0, "Scissor Rectangle X Max"),
], None);

pub static DESCRIPTOR: Structure = structure("INTERFACE_DESCRIPTOR_DATA", "2d:647", 8, &[
    at(0, 31, 6, "Kernel Start Pointer"), bits(1, 15, 0, "Kernel Start Pointer High"), flag(2, 20, "Thread Preemption disable"),
    flag(2, 19, "Denorm Mode"), flag(2, 18, "Single Program Flow"), flag(2, 17, "Thread Priority"), flag(2, 16, "Floating Point Mode"),
    flag(2, 13, "Illegal Opcode Exception Enable"), flag(2, 11, "Mask Stack Exception Enable"), flag(2, 7, "Software Exception Enable"),
    at(3, 31, 5, "Sampler State Pointer"), bits(3, 4, 2, "Sampler Count").among(0x1F), at(4, 15, 5, "Binding Table Pointer"),
    bits(4, 4, 0, "Binding Table Entry Count"), bits(5, 31, 16, "Constant/Indirect URB Entry Read Length"),
    bits(5, 15, 0, "Constant URB Entry Read Offset"), bits(6, 23, 22, "Rounding Mode"), flag(6, 21, "Barrier Enable"),
    bits(6, 20, 16, "Shared Local Memory Size").among(0xFF), bits(6, 14, 13, "Over Dispatch Control"),
    bits(6, 9, 0, "Number of Threads in GPGPU Thread Group"), bits(7, 7, 0, "Cross-Thread Constant Data Read Length"),
], Some(rules::descriptor));
