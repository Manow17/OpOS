//! Barriers for contexts that have none.

use opos_gpu::List;
use opos_gputypes::{Buffer, Texture, Use};

/// Writes the barriers of a context that has none (Direct3D 9 to 11).
/// (Until piece 12 it writes none, and the layer refuses such a list.)
#[derive(Default)]
pub struct Tracker {
    _list: (),
}

impl Tracker {
    pub fn texture(&mut self, _list: &mut List, _texture: &Texture, _mips: [u32; 2], _layers: [u32; 2], _to: Use) {}

    pub fn buffer(&mut self, _list: &mut List, _buffer: &Buffer, _to: Use) {}

    /// Between two uses as storage; a program may ask for none.
    pub fn storage(&mut self, _list: &mut List) {}

    pub fn submitted(&mut self) {}
}
