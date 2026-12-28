//! Pipelines, found again by what chooses them.

use crate::sync::Lock;
use crate::table::Table;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gpu::Device;
use opos_gputypes::shader::Shader;
use opos_gputypes::{ComputeDesc, Error, GraphicsDesc, Pipeline, StencilFace, Topology};

/// Everything that chooses a pipeline, equal bit for bit. Shaders are equal if
/// they are the same Arc, which [`Shaders`](crate::Shaders) sees to.
pub struct Pipelines {
    list: Lock<Table<Vec<u32>, Arc<Entry>>>,
}

/// One pipeline. Whoever makes it holds the lock, and the others who want it
/// wait there; those who want another do not.
struct Entry {
    /// They keep their addresses, which stand in the key.
    _shaders: Vec<Arc<Shader>>,
    made: Lock<Option<Result<Arc<dyn Pipeline>, Error>>>,
}

impl Default for Pipelines {
    fn default() -> Pipelines {
        // A pipeline nobody holds may be drawn with again in the next frame:
        // it goes if it was not even asked for between two looks.
        Pipelines { list: Lock::new(Table::new(|_, entry| Arc::strong_count(entry) == 1)) }
    }
}

impl Pipelines {
    pub fn get(&self, device: &Device, desc: &GraphicsDesc) -> Result<Arc<dyn Pipeline>, Error> {
        let (key, shaders) = graphics(desc);
        self.find(key, &shaders, || device.graphics(desc))
    }

    /// The same for a compute shader.
    pub fn compute(&self, device: &Device, shader: &Arc<Shader>) -> Result<Arc<dyn Pipeline>, Error> {
        let mut key = Vec::new();
        address(&mut key, Some(shader));
        self.find(key, &[shader], || device.compute(&ComputeDesc { shader: shader.clone() }))
    }

    fn find(&self, key: Vec<u32>, shaders: &[&Arc<Shader>], make: impl FnOnce() -> Result<Arc<dyn Pipeline>, Error>) -> Result<Arc<dyn Pipeline>, Error> {
        let new = || Arc::new(Entry { _shaders: shaders.iter().map(|&s| s.clone()).collect(), made: Lock::default() });
        let entry = self.list.lock().get_or(&key, new).clone();
        let mut made = entry.made.lock();
        if let Some(there) = &*made {
            return there.clone();
        }
        let result = make();
        // What is wrong stays wrong; what lacked memory may do next time.
        if matches!(result, Ok(_) | Err(Error::Invalid(_) | Error::Shader(_) | Error::Unsupported)) {
            *made = Some(result.clone());
        }
        result
    }
}

fn address(key: &mut Vec<u32>, shader: Option<&Arc<Shader>>) {
    let at = shader.map_or(0, |s| Arc::as_ptr(s) as usize as u64);
    key.extend([at as u32, (at >> 32) as u32]);
}

/// All of a description as words, and its shaders. Each list says how long it is.
fn graphics(d: &GraphicsDesc) -> (Vec<u32>, Vec<&Arc<Shader>>) {
    let GraphicsDesc { vertex, middle, pixel, elements, topology, strip_cut, raster, depth, depth_format, targets, alpha_to_coverage, samples, sample_mask } = d;
    let middle = middle.as_ref();
    let [point, patch] = middle.and_then(|m| m.hull.as_ref()).map_or([None, None], |[a, b]| [Some(a), Some(b)]);
    let shaders = [Some(vertex), point, patch, middle.and_then(|m| m.domain.as_ref()), middle.and_then(|m| m.geometry.as_ref()), pixel.as_ref()];
    let mut key = Vec::with_capacity(48 + elements.len() * 5 + targets.len() * 10);
    shaders.iter().for_each(|s| address(&mut key, *s));

    let topology = match topology {
        Topology::Points => 0,
        Topology::Lines => 1,
        Topology::LineStrip => 2,
        Topology::Triangles => 3,
        Topology::TriangleStrip => 4,
        Topology::TriangleFan => 5,
        Topology::LinesAdjacent => 6,
        Topology::LineStripAdjacent => 7,
        Topology::TrianglesAdjacent => 8,
        Topology::TriangleStripAdjacent => 9,
        Topology::Patches(points) => 256 | u32::from(*points),
    };
    let face = |f: &StencilFace| f.fail as u32 | (f.depth_fail as u32) << 8 | (f.pass as u32) << 16 | (f.test as u32) << 24;
    let or_none = |v: Option<u32>| v.map_or(0, |v| v + 1);
    key.extend([
        topology | u32::from(*strip_cut) << 9 | u32::from(raster.wire) << 10 | u32::from(raster.front_ccw) << 11 | u32::from(raster.clip_depth) << 12 | u32::from(*alpha_to_coverage) << 13 | (raster.cull as u32) << 14,
        raster.bias as u32,
        raster.bias_clamp.to_bits(),
        raster.bias_slope.to_bits(),
        or_none(depth.test.map(|t| t as u32)) | u32::from(depth.write) << 8 | u32::from(depth.stencil) << 9 | u32::from(depth.read_mask) << 16 | u32::from(depth.write_mask) << 24,
        face(&depth.front),
        face(&depth.back),
        *depth_format as u32,
        *samples,
        *sample_mask,
        elements.len() as u32,
        targets.len() as u32,
    ]);
    key.extend(elements.iter().flat_map(|e| [e.slot, e.format as u32, e.offset, e.instances, e.input]));
    for t in targets {
        key.push(t.format as u32 | or_none(t.logic.map(u32::from)) << 16 );
        key.push(t.mask.into());
        let b = t.blend.as_ref();
        key.push(b.map_or(0, |b| 1 << 31 | b.src as u32 | (b.dst as u32) << 5 | (b.src_alpha as u32) << 10 | (b.dst_alpha as u32) << 15 | (b.op as u32) << 20 | (b.op_alpha as u32) << 23));
    }
    // A `Middle` of nothing is another description than none, but the same pipeline.
    if let Some(out) = middle.and_then(|m| m.out.as_ref()) {
        key.extend(out.strides);
        key.push(or_none(out.drawn.map(u32::from)));
        for e in &out.entries {
            key.extend([or_none(e.from), u32::from(e.stream) | u32::from(e.first) << 8 | u32::from(e.count) << 16 | u32::from(e.buffer) << 24]);
        }
    }
    (key, shaders.into_iter().flatten().collect())
}

#[cfg(test)]
mod tests;
