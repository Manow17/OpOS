//! Colours on their way to the screen. DXGI's format 89 and gamma ramps are
//! drawn into the chain's picture with a table, as the last thing.

use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_d3d_abi::dxgi::{DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM, DXGI_RGB};
use opos_d3d_common::{Blit, Drawn, Gpu, Seen, Table, Tracker};
use opos_gpu::{Fence, List};
use opos_gputypes::{Error, Format, Part, Texture, Use};

pub const POINTS: usize = 1025;
/// What 0 to 1 become, in equal steps.
pub type Ramp = [DXGI_RGB; POINTS];

pub struct Colors {
    blit: Blit,
    /// Format 89: ten bits from -0.75 to 1.25.
    wide: bool,
    ramp: Option<Arc<Ramp>>,
    table: Option<Table>,
}

impl Colors {
    pub fn new(gpu: &Arc<Gpu>, number: u32) -> Colors {
        Colors { blit: Blit::new(gpu), wide: number == DXGI_FORMAT_R10G10B10_XR_BIAS_A2_UNORM, ramp: None, table: None }
    }

    /// Whether a picture cannot go to the screen as it is.
    pub fn change(&self) -> bool {
        self.wide || self.ramp.is_some()
    }

    /// Whether it is another one than before.
    pub fn set(&mut self, ramp: Option<Arc<Ramp>>) -> bool {
        let same = match (&self.ramp, &ramp) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            (self.ramp, self.table) = (ramp, None);
        }
        !same
    }

    /// `from` as `format`, which is not sRGB's: ramps are for what a screen
    /// is told. Both are in `Use::Common` before, `to` is the screen's after.
    pub fn draw(&mut self, gpu: &Gpu, list: &mut List, (from, format): (&Texture, Format), to: &Texture) -> Result<(), Error> {
        let table = match &self.table {
            Some(table) => table.clone(),
            None => self.table.insert(entries(gpu, self.wide, self.ramp.as_deref())?).clone(),
        };
        let part = |texture: &Texture| Part { texture: texture.clone(), mip: 0, layer: 0, plane: 0 };
        let area = [0, 0, from.desc.width, from.desc.height];
        let mut tracker = Tracker::default();
        let seen = Seen { part: part(from), area, format, swizzle: [0, 1, 2, 3], table: Some(table) };
        self.blit.stretch(list, &mut tracker, &seen, &Drawn { part: part(to), area, format: to.desc.format }, false)?;
        tracker.texture(list, from, [0, 1], [0, 1], Use::Common);
        tracker.texture(list, to, [0, 1], [0, 1], Use::Screen);
        Ok(())
    }

    /// What was drawn is there when `fence` has `value`.
    pub fn submitted(&mut self, fence: &Fence, value: u64) {
        self.blit.close(value);
        self.blit.reached(fence.value());
    }

    /// Another queue counts by another fence. (Its lists hold what they use.)
    pub fn forget(&mut self, gpu: &Arc<Gpu>) {
        self.blit = Blit::new(gpu);
    }
}

/// The table on the GPU: 1024 entries for ten bits, or the ramp's own.
fn entries(gpu: &Gpu, wide: bool, ramp: Option<&Ramp>) -> Result<Table, Error> {
    let all: Vec<[f32; 4]> = if wide { (0..1024).map(|n| ramped(ramp, (n as f32 - 384.0) / 510.0)).collect() } else { (0..POINTS).map(|n| ramped(ramp, n as f32 / (POINTS - 1) as f32)).collect() };
    let colors = gpu.device.buffer(size_of_val(&*all) as u64)?;
    // SAFETY: new mapped memory of that size.
    unsafe { colors.memory.cpu.add(colors.offset as usize).cast::<[f32; 4]>().copy_from_nonoverlapping(all.as_ptr(), all.len()) };
    Ok(Table { colors, count: all.len() as u32, palette: false })
}

fn ramped(ramp: Option<&Ramp>, value: f32) -> [f32; 4] {
    let value = value.clamp(0.0, 1.0);
    let Some(ramp) = ramp else { return [value; 4] };
    let at = value * (POINTS - 1) as f32;
    let (low, part) = (at as usize, at - at as usize as f32);
    let (a, b) = (&ramp[low], &ramp[(low + 1).min(POINTS - 1)]);
    let between = |a: f32, b: f32| a + (b - a) * part;
    [between(a.Red, b.Red), between(a.Green, b.Green), between(a.Blue, b.Blue), 1.0]
}
