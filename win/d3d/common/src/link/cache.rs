//! Stages that were joined before. A runtime asks at every draw whose shaders
//! changed; it gets the same Arcs, so that the pipeline is found again too.

use super::{Read, drawn, link, read};
use crate::sync::Lock;
use crate::table::Table;
use crate::{Ready, Shaders};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::hash::{Hash, Hasher};
use opos_gpu::Device;
use opos_gputypes::StreamOut;
use opos_gputypes::shader::{Shader, Stage};

/// The last stage before the rasterizer, the pixel shader, and what is
/// recorded: as they go into a pipeline.
#[derive(Clone)]
pub struct Joined {
    pub from: Arc<Shader>,
    pub to: Option<Arc<Shader>>,
    pub out: Option<StreamOut>,
}

/// The same thing in memory, which it keeps.
struct Same<T>(Arc<T>);

impl<T> Clone for Same<T> {
    fn clone(&self) -> Same<T> {
        Same(self.0.clone())
    }
}

impl<T> PartialEq for Same<T> {
    fn eq(&self, other: &Same<T>) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> Eq for Same<T> {}

impl<T> Hash for Same<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        Arc::as_ptr(&self.0).hash(h);
    }
}

type Pixel = (Arc<[Read]>, Arc<Shader>);
/// What a last stage depends on: not on the pixel shader, but on what it reads.
type Last = (Same<Shader>, Arc<[Read]>, Option<u32>, Option<StreamOut>);
type Found<K, V> = Lock<Table<K, V>>;

/// Everything here may go when it was not asked for in a while.
pub struct Links {
    pixels: Found<(Same<Shader>, bool), Pixel>,
    lasts: Found<Last, (Arc<Shader>, Option<StreamOut>)>,
    others: Found<[Same<Shader>; 2], Arc<Shader>>,
    nine: Found<[Same<Ready>; 2], Arc<Shader>>,
}

impl Default for Links {
    fn default() -> Links {
        Links {
            pixels: Lock::new(Table::new(|_, _| true)),
            lasts: Lock::new(Table::new(|_, _| true)),
            others: Lock::new(Table::new(|_, _| true)),
            nine: Lock::new(Table::new(|_, _| true)),
        }
    }
}

/// What is there, else what `make` makes, without the lock: two threads may
/// make the same, and both get the first.
fn found<K: Hash + Eq + Clone, V: Clone>(table: &Found<K, V>, key: &K, make: impl FnOnce() -> V) -> V {
    if let Some(there) = table.lock().get(key) {
        return there.clone();
    }
    let new = make();
    table.lock().get_or(key, || new).clone()
}

/// Less is left to do once outputs are gone. Then on to the compiler, if the
/// back end can already; what it says, the pipeline says again.
fn finished(device: &Device, mut s: Shader) -> Arc<Shader> {
    opos_shader_passes::optimize(&mut s);
    let s = Arc::new(s);
    _ = device.prepare(&s);
    s
}

impl Shaders {
    /// [`link`](crate::link) for a pipeline's shaders: the same for the same
    /// two, optimized again.
    pub fn link(&self, from: &Arc<Shader>, to: &Arc<Shader>, primitive: Option<u32>) -> (Arc<Shader>, Arc<Shader>) {
        if to.stage == Stage::Pixel {
            let joined = self.link_out(from, Some(to), primitive, None);
            return (joined.from, joined.to.unwrap_or_else(|| to.clone()));
        }
        let key = [Same(from.clone()), Same(to.clone())];
        let new = found(&self.links.others, &key, || finished(&self.device, link(from, to, None).0));
        (new, to.clone())
    }

    /// [`link_out`](crate::link_out) the same way.
    pub fn link_out(&self, from: &Arc<Shader>, to: Option<&Arc<Shader>>, primitive: Option<u32>, out: Option<&StreamOut>) -> Joined {
        let pixel = to.map(|to| {
            found(&self.links.pixels, &(Same(to.clone()), primitive.is_some()), || {
                let (reads, new) = read(to, primitive.is_some());
                (reads.into(), finished(&self.device, new))
            })
        });
        let (reads, to) = match pixel {
            Some((reads, to)) => (reads, Some(to)),
            None => (Vec::new().into(), None),
        };
        let (from, out) = found(&self.links.lasts, &(Same(from.clone()), reads.clone(), primitive, out.cloned()), || {
            let mut out = out.cloned();
            let new = drawn(from, &reads, primitive, out.as_mut());
            (finished(&self.device, new), out)
        });
        Joined { from, to, out }
    }

    /// Direct3D 9's vertex shader for a pixel shader, joined by meaning. None:
    /// one of them is not Direct3D 9's.
    pub fn link_nine(&self, vertex: &Arc<Ready>, pixel: &Arc<Ready>) -> Option<Arc<Shader>> {
        let (from, to) = (vertex.nine.as_ref()?, pixel.nine.as_ref()?);
        if (vertex.shader.stage, pixel.shader.stage) != (Stage::Vertex, Stage::Pixel) {
            return None;
        }
        let key = [Same(vertex.clone()), Same(pixel.clone())];
        Some(found(&self.links.nine, &key, || finished(&self.device, opos_sm3::join(from, to))))
    }
}
