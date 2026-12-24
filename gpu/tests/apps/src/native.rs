//! The scenes on the build host's software GPU: for the tests, and for the
//! step `gpu`, which holds OpOS's screen against these pictures.
//!
//! What fails here panics.

use crate::{Scene, kit};
use opos_gpu::{Device, Hold, Queue, Texture, usage};
use opos_winabi::gpu::QUEUE_GRAPHICS;
use std::vec::Vec;

/// A device with a queue, and the pictures drawn on it.
pub struct Rig {
    pub device: Device,
    queue: Queue,
}

/// A picture as red, green, blue.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
}

impl Picture {
    pub fn at(&self, x: u32, y: u32) -> [u8; 3] {
        self.pixels[(y * self.width + x) as usize]
    }

    /// Left in the folder OPOS_PICTURES names, to be looked at.
    pub fn keep(&self, name: &str) {
        let Some(folder) = std::env::var_os("OPOS_PICTURES") else { return };
        let mut ppm = std::format!("P6 {} {} 255\n", self.width, self.height).into_bytes();
        ppm.extend_from_slice(self.pixels.as_flattened());
        std::fs::write(std::path::Path::new(&folder).join(name), ppm).unwrap();
    }
}

impl Default for Rig {
    fn default() -> Rig {
        let device = Device::open(opos_gpu::adapters().pop().unwrap().id).unwrap();
        Rig { queue: device.queue(QUEUE_GRAPHICS).unwrap(), device }
    }
}

impl Rig {
    pub fn target(&self, width: u32, height: u32) -> Texture {
        self.device.texture(&kit::flat(kit::SCREEN, width, height, usage::TARGET | usage::SCREEN)).unwrap()
    }

    /// Draws picture `n` and waits for it.
    pub fn draw(&self, scene: &mut dyn Scene, target: &Texture, n: u64) -> Picture {
        let mut list = self.device.list(QUEUE_GRAPHICS, Hold::Everything);
        scene.draw(&mut list, target, n).unwrap();
        self.queue.submit(&[&list.finish().unwrap()], &[], &[]).unwrap();
        self.queue.idle().unwrap();
        let (width, height, place) = (target.desc.width, target.desc.height, &target.layout.mips[0]);
        let row = |y: u32| {
            // SAFETY: a row of a linear picture that no list writes now.
            unsafe { std::slice::from_raw_parts(target.memory.cpu.add((target.offset + place.offset) as usize + (y * place.row) as usize), 4 * width as usize) }
        };
        let pixels = (0..height).flat_map(|y| row(y).chunks_exact(4).map(|p| [p[2], p[1], p[0]])).collect();
        Picture { width, height, pixels }
    }
}

/// Picture `n` of the program called `name`, on a device made for it.
pub fn picture(name: &str, n: u64, width: u32, height: u32) -> Picture {
    let rig = Rig::default();
    rig.draw(&mut *crate::scene(name, &rig.device).unwrap(), &rig.target(width, height), n)
}
