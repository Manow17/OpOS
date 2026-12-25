//! Two stages of Direct3D 10 to 12, joined.

use opos_gputypes::shader::Shader;

/// For Direct3D 10 to 12. Drops outputs nobody reads, gives 0 for what is missing, packs the
/// rest into the rasterizer's 32 slots. `primitive`: the slot where a
/// geometry shader writes SV_PrimitiveID, which `to` then reads, flat.
/// (Not yet: both come back as they are.)
pub fn link(from: &Shader, to: &Shader, _primitive: Option<u32>) -> (Shader, Shader) {
    (from.clone(), to.clone())
}
