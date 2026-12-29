//! Clears of views, and mips made of the first one.

use super::recorder::Recorder;
use super::state::State;
use crate::resource::{Resource, Texture};
use crate::view::{AccessView, DepthView, Look, RenderView, ShaderView};
use alloc::vec::Vec;
use opos_d3d_abi::Held;
use opos_d3d_abi::d3d11::*;
use opos_gputypes::{ClearValue, Command, Use};

/// Left, top, right, bottom; none: all of it.
pub type Areas = Vec<[i32; 4]>;

/// The picture that a view of a texture shows.
fn texture(resource: &Resource) -> Option<&Held<Texture>> {
    if let Resource::Texture(t) = resource { Some(t) } else { None }
}

impl Recorder {
    pub fn clear_target(&mut self, state: &State, view: &RenderView, color: [f32; 4], areas: &Areas) {
        let Some(target) = view.look.attachment(&view.resource) else { return self.clear_view(state, &view.resource, &view.look, ClearValue::Float(color), areas) };
        let (Some(picture), parts) = (texture(&view.resource).and_then(|t| t.now().picture), view.look.parts()) else { return };
        self.predicated(state);
        self.interrupt();
        self.picture(&picture, parts.mips, parts.layers, Use::Target);
        self.push(Command::ClearColor { target, color, areas: areas.clone() });
    }

    pub fn clear_storage(&mut self, state: &State, view: &AccessView, value: ClearValue, areas: &Areas) {
        self.clear_view(state, &view.resource, &view.look, value, areas);
    }

    /// Storage, and buffers as targets, which are none of the layer's.
    fn clear_view(&mut self, state: &State, resource: &Resource, look: &Look, value: ClearValue, areas: &Areas) {
        self.predicated(state);
        let (_, shown) = look.desc(resource, true, None);
        let (_, list, tracker) = self.copies();
        tracker.storage(list);
        self.look(resource, look, Use::Storage);
        let (blit, list, _) = self.blits();
        _ = blit.clear(list, &shown, value, areas);
    }

    /// `depth`, `stencil`: none stays as it is.
    pub fn clear_depth(&mut self, state: &State, view: &DepthView, depth: Option<f32>, stencil: Option<u8>, areas: &Areas) {
        let Some(target) = view.look.attachment(&view.resource) else { return };
        let (Some(t), parts) = (texture(&view.resource), view.look.parts()) else { return };
        let stencil = stencil.filter(|_| t.shape.planes == 2);
        // A number that is none is taken for 0.
        let depth = depth.map(|d| if d.is_nan() { 0.0 } else { d.clamp(0.0, 1.0) });
        let Some(picture) = t.now().picture.filter(|_| depth.is_some() || stencil.is_some()) else { return };
        self.predicated(state);
        self.interrupt();
        self.picture(&picture, parts.mips, parts.layers, Use::DepthWrite);
        self.push(Command::ClearDepth { target, depth, stencil, areas: areas.clone() });
    }

    pub fn make_mips(&mut self, state: &State, view: &ShaderView) {
        let (Some(t), Look::Texture { format, mip, mips, layer, layers, .. }) = (texture(&view.resource), view.look) else { return };
        let Some(picture) = t.now().picture.filter(|_| t.desc.misc & D3D11_RESOURCE_MISC_GENERATE_MIPS != 0) else { return };
        self.predicated(state);
        self.uses(&picture.hold);
        let (blit, list, tracker) = self.blits();
        _ = blit.mips(list, tracker, &picture.texture, format, [mip, mips - 1], [layer, layers]);
    }
}
