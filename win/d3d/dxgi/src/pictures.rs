//! The pictures of a swap chain: whose they are, which is drawn into, and
//! their way to the screen.
//!
//! * A flip chain's buffers are the kernel chain's pictures, while that takes
//!   so many: what the program draws goes to the screen as it is.
//! * The older kinds, and flips of more buffers, have textures of their own,
//!   which are copied (or resolved) into the kernel chain's next picture.
//!
//! Which buffer has which picture after a Present is measured: all kinds but
//! DISCARD go round. Direct3D 12 gets an object for each; before it, object
//! `i` is the `i`-th from the one to draw into, and its picture changes.

use crate::latency::Pace;
use crate::{BackBuffer, ChainDesc, Draws, Model, Presents, code, sys};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_com::S_OK;
use opos_d3d_abi::dxgi::*;
use opos_gpu::{Chain, List, Shown};
use opos_gputypes::{Area, Command, Dimension, Error, Format, Part, Texture, TextureDesc, Use, usage};
use opos_winabi::gpu::MAX_BUFFERS;

/// Of a chain that is copied into: on the screen, on its way, being written.
const COPIED: u32 = 3;

impl Model {
    pub(crate) fn flips(self) -> bool {
        matches!(self, Model::FlipSequential | Model::FlipDiscard)
    }

    /// Only the buffer to draw into can be seen (but by Direct3D 12).
    fn hides(self) -> bool {
        matches!(self, Model::Discard | Model::FlipDiscard)
    }
}

pub struct Pictures {
    draws: Arc<dyn Draws>,
    pace: Pace,
    window: usize,
    desc: ChainDesc,
    made: Made,
    /// Presents since it was made, sizes and all.
    count: u32,
}

/// What a change of size makes anew.
struct Made {
    chain: Chain,
    /// The chain's picture that is presented next.
    picture: u32,
    /// The program's textures, where they are not the chain's.
    own: Vec<Texture>,
    /// By buffer; none: not asked for yet.
    objects: Vec<Option<Box<dyn BackBuffer>>>,
    /// Direct3D 12: an object keeps its picture.
    fixed: bool,
    /// The texture that is drawn into.
    first: usize,
    presents: u64,
}

impl Made {
    fn new(draws: &dyn Draws, window: usize, desc: &ChainDesc) -> Result<Made, i32> {
        let direct = desc.model.flips() && desc.buffers <= MAX_BUFFERS as u32;
        let device = &draws.gpu().device;
        let shown = if direct { desc.buffers } else { COPIED };
        let mut chain = device.chain(window, desc.width, desc.height, on_screen(desc.format), shown).map_err(code)?;
        let picture = chain.next().map_err(code)?;
        let own = if direct { Vec::new() } else { textures(draws, desc).map_err(code)? };
        let all: Vec<Texture> = if direct { (0..shown).map(|i| chain.texture(i).clone()).collect() } else { own.clone() };
        let mut objects: Vec<_> = draws.buffers(&all, desc)?.into_iter().map(Some).collect();
        let fixed = objects.len() > 1;
        objects.resize_with(desc.buffers as usize, || None);
        Ok(Made { chain, picture, own, objects, fixed, first: 0, presents: 0 })
    }

    fn texture(&self, buffer: usize) -> &Texture {
        let at = if self.fixed { buffer } else { (self.first + buffer) % self.textures() };
        self.own.get(at).unwrap_or_else(|| self.chain.texture(at as u32))
    }

    fn textures(&self) -> usize {
        if self.own.is_empty() { self.objects.len() } else { self.own.len() }
    }

    /// The next buffer is the one to draw into.
    fn turn(&mut self, flips: bool) {
        self.first = (self.first + 1) % self.textures();
        for (i, object) in self.objects.iter().enumerate().filter(|_| !self.fixed) {
            let Some(object) = object else { continue };
            if flips {
                object.unbind();
            }
            object.show(self.texture(i));
        }
    }

    /// The last commands of a frame: its picture is ready for the screen.
    fn record(&self, list: &mut List, desc: &ChainDesc) {
        let turn = |texture: &Texture, before, after| Command::Barrier { buffer: None, texture: Some(texture.clone()), before, after };
        let part = |texture: &Texture| Part { texture: texture.clone(), mip: 0, layer: 0, plane: 0 };
        let to = self.chain.texture(self.picture);
        let Some(from) = self.own.get(self.first) else {
            return list.push(turn(to, Use::Common, Use::Screen));
        };
        list.push(turn(from, Use::Common, Use::CopyFrom));
        list.push(turn(to, Use::Common, Use::CopyTo));
        let area = Area { x0: 0, y0: 0, z0: 0, x1: desc.width, y1: desc.height, z1: 1 };
        list.push(match desc.samples {
            1 => Command::CopyTexture { from: part(from), area, to: part(to), at: [0; 3] },
            _ => Command::Resolve { from: part(from), to: part(to), format: desc.format },
        });
        list.push(turn(to, Use::CopyTo, Use::Screen));
        list.push(turn(from, Use::CopyFrom, Use::Common));
    }
}

/// The screen takes what sRGB's formats hold as it is.
fn on_screen(format: Format) -> Format {
    match format {
        Format::Rgba8Srgb => Format::Rgba8Unorm,
        Format::Bgra8Srgb => Format::Bgra8Unorm,
        other => other,
    }
}

/// Buffers that are copied from; DISCARD's are one, whatever a program asks.
fn textures(draws: &dyn Draws, desc: &ChainDesc) -> Result<Vec<Texture>, Error> {
    let gpu = draws.gpu();
    let shaders = usage::SAMPLED | if desc.samples == 1 { usage::STORAGE } else { 0 };
    let usage = gpu.formats().uses(desc.format as u32) & (usage::TARGET | shaders);
    let one = TextureDesc { dimension: Dimension::D2, format: desc.format, width: desc.width, height: desc.height, depth: 1, layers: 1, mips: 1, samples: desc.samples, usage };
    let count = if desc.model == Model::Discard { 1 } else { desc.buffers };
    (0..count).map(|_| gpu.device.texture(&one)).collect()
}

impl Pictures {
    pub fn new(draws: Arc<dyn Draws>, pace: Pace, window: usize, desc: &ChainDesc) -> Result<Pictures, i32> {
        let made = Made::new(&*draws, window, desc)?;
        Ok(Pictures { draws, pace, window, desc: *desc, made, count: 0 })
    }

    pub fn pace(&self) -> &Pace {
        &self.pace
    }

    /// GetLastPresentCount's.
    pub fn count(&self) -> u32 {
        self.count
    }

    /// Whether there was a present since its size was set.
    pub fn presented(&self) -> bool {
        self.made.presents != 0
    }

    /// The buffer to draw into, as programs count.
    pub fn index(&self) -> u32 {
        if self.made.fixed { self.made.first as u32 } else { 0 }
    }

    /// From now on another queue of the device's shows them.
    pub fn draw_with(&mut self, draws: Arc<dyn Draws>) {
        self.draws = draws;
    }

    /// GetFrameStatistics', of the picture on the screen; none yet: `None`.
    pub fn statistics(&self) -> Option<DXGI_FRAME_STATISTICS> {
        let now = self.shown().ok().filter(|now| now.serial != 0)?;
        let before = self.count.wrapping_sub(self.made.presents as u32);
        let frame = now.frame as u32;
        Some(DXGI_FRAME_STATISTICS { PresentCount: before.wrapping_add(now.serial as u32), PresentRefreshCount: frame, SyncRefreshCount: frame, SyncQPCTime: now.time as i64, SyncGPUTime: 0 })
    }

    pub fn removed(&self) -> i32 {
        self.draws.removed()
    }

    /// The program's object of a buffer.
    pub fn buffer(&mut self, at: u32) -> Result<&dyn BackBuffer, i32> {
        let seen = self.made.fixed || at == 0 || !self.desc.model.hides();
        let texture = (at < self.desc.buffers && seen).then(|| self.made.texture(at as usize).clone()).ok_or(DXGI_ERROR_INVALID_CALL)?;
        let object = &mut self.made.objects[at as usize];
        if object.is_none() {
            *object = self.draws.buffers(&[texture], &self.desc)?.pop();
        }
        object.as_deref().ok_or(DXGI_ERROR_INVALID_CALL)
    }

    /// Whether the program has a buffer, or a view of one.
    pub fn held(&self) -> bool {
        self.made.objects.iter().flatten().any(|object| !object.free())
    }

    fn unbind(&self) {
        self.made.objects.iter().flatten().for_each(|object| object.unbind());
    }

    /// Waits while more pictures are on their way than there may be; the
    /// older kinds wait for each. `Err`: it would have to and may not.
    fn wait(&self, interval: u32, patient: bool) -> Result<(), i32> {
        let flips = self.desc.model.flips();
        let chain = &self.made.chain;
        // What we hear of is a picture's leaving the screen, when the one
        // after it comes: so of two on their way one is on the screen. And a
        // buffer has to be left to draw into.
        let left = if self.made.own.is_empty() { self.desc.buffers - 1 } else { u32::MAX };
        let most = if flips { self.pace.most().min(left).max(2) } else { 2 };
        let target = (self.made.presents + 1).saturating_sub(most.into());
        let late = interval != 0 && chain.released().value() < target;
        if flips && !patient && (late || chain.room() == 0) {
            return Err(DXGI_ERROR_WAS_STILL_DRAWING);
        }
        if late {
            chain.released().wait(target, -1).map_err(code)?;
        }
        Ok(())
    }

    /// Gives the kernel the picture; `turns`: the next buffer follows.
    fn show(&mut self, interval: u32, damage: &[[i32; 4]], turns: bool) -> Result<(), i32> {
        let (made, desc) = (&mut self.made, &self.desc);
        let (fence, value) = self.draws.finish(&mut |list| made.record(list, desc))?;
        if let Err(why) = made.chain.present_part(made.picture, (&fence, value), interval, damage) {
            if sys::IsWindow(self.window) == 0 {
                // Presents to a window that is gone succeed.
                if let Some(waitable) = self.pace.waitable() {
                    waitable.skipped();
                }
                return Ok(());
            }
            if made.own.is_empty() || matches!(why, Error::Lost) {
                return Err(code(why));
            }
            // Another chain took the window; this one takes it back.
            let device = &self.draws.gpu().device;
            let mut chain = device.chain(self.window, desc.width, desc.height, on_screen(desc.format), COPIED).map_err(code)?;
            made.picture = chain.next().map_err(code)?;
            made.chain = chain;
            made.presents = 0;
            let (fence, value) = self.draws.finish(&mut |list| made.record(list, desc))?;
            made.chain.present_part(made.picture, (&fence, value), interval, &[]).map_err(code)?;
        }
        made.presents += 1;
        if let Some(waitable) = self.pace.waitable() {
            waitable.presented(made.presents, (fence, value), made.chain.released());
        }
        made.picture = made.chain.next().map_err(code)?;
        if turns {
            made.turn(desc.model.flips());
        }
        Ok(())
    }
}

impl Presents for Pictures {
    fn present(&mut self, interval: u32, flags: u32, damage: &[[i32; 4]]) -> i32 {
        let flips = self.desc.model.flips();
        let again = flags & DXGI_PRESENT_DO_NOT_SEQUENCE != 0;
        let removed = self.removed();
        if removed != S_OK {
            return removed;
        }
        if flags & DXGI_PRESENT_TEST != 0 {
            return S_OK;
        }
        if again && flips {
            if !self.presented() {
                return DXGI_ERROR_INVALID_CALL;
            }
            // What was presented last is there already.
            self.unbind();
            if let Some(waitable) = self.pace.waitable() {
                waitable.skipped();
            }
            self.count += 1;
            return S_OK;
        }
        let shown = self.wait(interval, flags & DXGI_PRESENT_DO_NOT_WAIT == 0).and_then(|()| self.show(interval, damage, !again));
        match shown {
            Ok(()) => {
                self.count += 1;
                S_OK
            }
            Err(why) => why,
        }
    }

    fn resize(&mut self, desc: &ChainDesc) -> i32 {
        // The old pictures stay until the first new one.
        let made = match Made::new(&*self.draws, self.window, desc) {
            Ok(made) => made,
            Err(why) => return why,
        };
        if let Some(waitable) = self.pace.waitable() {
            waitable.over();
        }
        self.unbind();
        (self.made, self.desc) = (made, *desc);
        S_OK
    }

    fn shown(&self) -> Result<Shown, i32> {
        self.made.chain.shown().map_err(code)
    }
}

#[cfg(test)]
mod tests;
