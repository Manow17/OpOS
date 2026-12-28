//! Copies the layer has no command for: between blocks and numbers, of parts
//! of depth, and onto the same picture or bytes. They go through a buffer.

use super::{Blit, extent, layers, need, same, there};
use crate::{Shape, Tracker, shape};
use opos_gpu::List;
use opos_gputypes::*;

/// A part's texels or blocks: bytes of each, and texels a side.
fn unit(p: &Part) -> Result<[u32; 2], Error> {
    let Shape { block, .. } = shape(p.texture.desc.format as u32).ok_or(Error::Unsupported)?;
    let bytes = match (p.texture.desc.format, p.plane) {
        (_, 1) => 1,
        // The plane of depth alone.
        (Format::D32FloatS8, _) => 4,
        (format, _) => shape(format as u32).ok_or(Error::Unsupported)?.bytes,
    };
    Ok([bytes, block])
}

impl Blit {
    /// `area` of one part (its z are a volume's slices, else 0 and 1) to `at`
    /// of another, bits unchanged. Texels must be as large as those they
    /// become, or as a block: then `at` counts the target's texels and each block
    /// becomes one of them, or the other way round. Samples are copied whole.
    pub fn copy(&mut self, list: &mut List, tracker: &mut Tracker, from: &Part, area: Area, to: &Part, at: [u32; 3]) -> Result<(), Error> {
        let flat = |p: &Part| p.texture.desc.dimension != Dimension::D3;
        // A volume's part is all its slices.
        for p in [from, to] {
            there(&Part { layer: if flat(p) { p.layer } else { 0 }, ..p.clone() })?;
        }
        let ([bytes, block], [to_bytes, to_block]) = (unit(from)?, unit(to)?);
        need(bytes == to_bytes, "texels of another size")?;
        let size = |p: &Part| {
            let [width, height, slices] = extent(&p.texture, p.mip);
            [width, height, if flat(p) { 1 } else { slices }]
        };
        let (from_size, to_size) = (size(from), size(to));
        let first = [area.x0, area.y0, area.z0];
        let last = [area.x1, area.y1, area.z1];
        let mut units = [0; 3];
        let mut end = [0; 3];
        for i in 0..3 {
            let (block, to_block) = if i < 2 { (block, to_block) } else { (1, 1) };
            need(first[i] < last[i] && last[i] <= from_size[i], "an area outside the picture")?;
            need(first[i].is_multiple_of(block) && (last[i].is_multiple_of(block) || last[i] == from_size[i]) && at[i].is_multiple_of(to_block), "an area of parts of blocks")?;
            units[i] = (last[i] - first[i]).div_ceil(block);
            // The last block of a small mip is only partly there.
            let whole = units[i].checked_mul(to_block).and_then(|n| n.checked_add(at[i])).ok_or(Error::Invalid("an area outside the picture"))?;
            need(whole < to_size[i].saturating_add(to_block), "an area outside the picture")?;
            end[i] = whole.min(to_size[i]);
        }

        let family = |p: &Part| shape(p.texture.desc.format as u32).map(|s| s.family);
        let whole = first == [0; 3] && last == from_size && at == [0; 3] && end == to_size;
        let depth = [from, to].iter().any(|p| matches!(p.texture.desc.format, Format::D16Unorm | Format::D32Float | Format::D24UnormS8 | Format::D32FloatS8));
        let samples = [from, to].map(|p| p.texture.desc.samples);
        let direct = family(from) == family(to) && from.plane == to.plane && samples[0] == samples[1] && !same(from, to) && (whole || !depth && samples[0] == 1);
        if direct {
            tracker.texture(list, &from.texture, [from.mip, 1], layers(from), Use::CopyFrom);
            tracker.texture(list, &to.texture, [to.mip, 1], layers(to), Use::CopyTo);
            list.push(Command::CopyTexture { from: from.clone(), area, to: to.clone(), at });
            return Ok(());
        }
        need(samples == [1, 1], "samples are copied whole, to as many")?;
        let row = units[0].checked_mul(bytes).ok_or(Error::NoMemory)?;
        let slice = row.checked_mul(units[1]).ok_or(Error::NoMemory)?;
        let buffer = self.between(u64::from(slice) * u64::from(units[2]))?;
        tracker.texture(list, &from.texture, [from.mip, 1], layers(from), Use::CopyFrom);
        tracker.buffer(list, &buffer, Use::CopyTo);
        list.push(Command::Download { from: from.clone(), area, to: buffer.clone(), row, slice });
        tracker.buffer(list, &buffer, Use::CopyFrom);
        tracker.texture(list, &to.texture, [to.mip, 1], layers(to), Use::CopyTo);
        let area = Area { x0: at[0], y0: at[1], z0: at[2], x1: end[0], y1: end[1], z1: end[2] };
        list.push(Command::Upload { from: buffer, row, slice, to: to.clone(), area });
        Ok(())
    }

    /// Bytes of a buffer to others, also of the same one where they overlap: as
    /// memmove, which is what Direct3D 11 does.
    pub fn move_bytes(&mut self, list: &mut List, tracker: &mut Tracker, from: &Buffer, to: &Buffer) -> Result<(), Error> {
        need(from.size == to.size, "a copy between buffers of two sizes")?;
        let inside = |b: &Buffer| b.offset.checked_add(b.size).is_some_and(|end| end <= b.memory.size);
        need(inside(from) && inside(to), "bytes outside their memory")?;
        if from.size == 0 {
            return Ok(());
        }
        let overlap = alloc::sync::Arc::ptr_eq(&from.memory, &to.memory) && from.offset < to.offset + to.size && to.offset < from.offset + from.size;
        let mut copy = |from: &Buffer, to: &Buffer| {
            tracker.buffer(list, from, Use::CopyFrom);
            tracker.buffer(list, to, Use::CopyTo);
            list.push(Command::CopyBuffer { from: from.clone(), to: to.clone() });
        };
        if !overlap {
            copy(from, to);
            return Ok(());
        }
        let mut between = self.between(from.size)?;
        between.size = from.size;
        copy(from, &between);
        copy(&between, to);
        Ok(())
    }
}
