//! The GPU renderer: `opos-render-gpu` draws into memory made for the
//! screen, and the kernel shows that memory (`OpPresentMemory`). On an
//! adapter that is a real GPU it is the one used; the registry's `Renderer`
//! under `HKLM\SOFTWARE\OpOS\Gpu` ("cpu" or "gpu") says otherwise, and the
//! command line's option goes before that.

use crate::display::Display;
use crate::render::{Drawn, Lost, Renderer, When};
use crate::{say, sys};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use opos_gfx::{Region, Scene};
use opos_gpu::{Device, Error};
use opos_winabi::gpu::{Adapter, FencePoint, KIND_SOFTWARE, KIND_XE};
use opos_winabi::gui::PresentMemory;

/// DXGI's B8G8R8X8: a picture's alpha is not the screen's.
const BGRX: u32 = 88;

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegGetValueA(key: usize, path: *const u8, name: *const u8, flags: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32;
}

struct Gpu {
    renderer: opos_render_gpu::Renderer,
    /// Frames until the device counts as lost, for tests.
    left: Option<u32>,
}

/// The GPU's renderer: where the adapter is a real one, or on any if `wish`,
/// or else the registry, is "gpu". "gpu:40" is one whose device is lost at
/// its 40th frame. None: there is none, or it does not start.
pub fn open(_display: &Display, wish: Option<&str>) -> Option<Box<dyn Renderer>> {
    let set = registry();
    let wish = wish.or(set.as_deref()).unwrap_or("");
    let (name, left) = wish.split_once(':').map_or((wish, None), |(name, n)| (name, n.parse().ok()));
    if name == "cpu" {
        return None;
    }
    let wanted = |a: &Adapter| a.kind == KIND_XE || (name == "gpu" && a.kind == KIND_SOFTWARE);
    opos_gpu::adapters().iter().filter(|a| wanted(a)).find_map(|a| match start(a.id) {
        Ok(renderer) => {
            say!("opcomp: the GPU renderer draws, on {}", renderer.device().info().name);
            Some(Box::new(Gpu { renderer, left }) as Box<dyn Renderer>)
        }
        Err(e) => {
            say!("opcomp: the GPU renderer does not start on adapter {}: {e:?}", a.id);
            None
        }
    })
}

fn start(adapter: u32) -> Result<opos_render_gpu::Renderer, Error> {
    opos_render_gpu::Renderer::new(Device::open(adapter)?)
}

/// The registry's `Renderer`, if it is there.
fn registry() -> Option<String> {
    const LOCAL_MACHINE: usize = 0x8000_0002;
    const STRING: u32 = 2; // RRF_RT_REG_SZ
    let (mut text, mut size) = ([0_u8; 16], 16);
    // SAFETY: terminated names, and a buffer of `size` bytes.
    let status = unsafe { RegGetValueA(LOCAL_MACHINE, c"SOFTWARE\\OpOS\\Gpu".as_ptr().cast(), c"Renderer".as_ptr().cast(), STRING, core::ptr::null_mut(), text.as_mut_ptr(), &mut size) };
    let text = core::str::from_utf8(text.split(|&c| c == 0).next()?).ok()?;
    (status == 0).then(|| text.into())
}

/// `damage` as a present names it: how many rectangles, and which. Too many
/// to name are 0, which means everything.
fn rectangles(damage: &Region) -> (u32, [[i32; 4]; 16]) {
    let (from, mut rects) = (damage.rects(), [[0; 4]; 16]);
    if from.len() > rects.len() {
        return (0, rects);
    }
    for (to, r) in rects.iter_mut().zip(from) {
        *to = [r.x0, r.y0, r.x1, r.y1];
    }
    (from.len() as u32, rects)
}

impl Renderer for Gpu {
    fn name(&self) -> &'static str {
        "gpu"
    }

    fn frame(&mut self, scene: &mut Scene, display: &mut Display, when: When) -> Result<Drawn, Lost> {
        let start = sys::now();
        let drawn = self.renderer.frame(scene).map_err(|e| {
            say!("opcomp: the GPU renderer cannot go on: {e:?}");
            Lost
        })?;
        // Drawn, but never to be seen: as when the loss shows at the end.
        if let Some(left) = &mut self.left {
            *left = left.saturating_sub(1);
            if *left == 0 {
                return Err(Lost);
            }
        }
        let ready = sys::now();
        let Some(drawn) = drawn else { return Ok(Drawn { region: Region::new(), compose: ready - start, present: 0 }) };
        let (count, rects) = rectangles(&drawn.damage);
        let frame = match when {
            When::Tick => display.frame,
            When::Now => display.current_frame(),
        };
        let status = display.present_memory(&PresentMemory {
            memory: drawn.picture.memory.handle,
            offset: drawn.picture.offset,
            stride: drawn.picture.layout.mips[0].row,
            format: BGRX,
            // The renderer waits until its device is done.
            ready: FencePoint { fence: 0, value: 0 },
            gone: FencePoint { fence: drawn.gone.0.handle(), value: drawn.gone.1 },
            frame,
            count,
            reserved: 0,
            rects,
        });
        if status < 0 {
            say!("opcomp: the screen does not take the GPU's picture: {:#010x}", status as u32);
            return Err(Lost);
        }
        Ok(Drawn { region: drawn.damage, compose: ready - start, present: sys::now() - ready })
    }

    /// A frame is over before it is shown: nothing is read after it.
    fn released(&mut self, _chain: u32) -> u64 {
        u64::MAX
    }

    fn picture(&mut self, _display: &Display, out: &mut Vec<u32>) {
        self.renderer.picture(out);
    }
}
