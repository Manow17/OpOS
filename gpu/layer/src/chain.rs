//! A window's pictures, drawn into in turn and presented.

use crate::base::Core;
use crate::fence::Fence;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::{Error, Texture};
use opos_winabi::gpu as abi;

/// What became of a picture.
#[derive(Clone, Copy, Default)]
struct Turn {
    /// Of its last present; 0: never.
    serial: u64,
    /// `next` gave it out and it was not presented yet.
    taken: bool,
}

pub struct Chain {
    core: Arc<Core>,
    id: u32,
    textures: Vec<Texture>,
    turns: Vec<Turn>,
    /// Of the last present.
    serial: u64,
    /// Reaches the serial of each present that has left the screen.
    released: Fence,
}

impl Chain {
    /// `textures`: linear ones of one size, each in memory for the screen.
    pub(crate) fn new(core: &Arc<Core>, window: usize, textures: Vec<Texture>) -> Result<Chain, Error> {
        let Some(place) = textures.first().and_then(|t| t.layout.mips.first()) else { return Err(Error::Unsupported) };
        let desc = &textures[0].desc;
        let released = Fence::new(core, core.heed(core.system.fence(0))?);
        let mut new = abi::NewChain {
            window: window as u64,
            width: desc.width,
            height: desc.height,
            stride: place.row,
            format: desc.format as u32,
            buffers: textures.len() as u32,
            reserved: 0,
            memory: [0; abi::MAX_BUFFERS],
            offset: [0; abi::MAX_BUFFERS],
            released: released.handle(),
        };
        for (i, t) in textures.iter().enumerate() {
            new.memory[i] = t.memory.handle;
            new.offset[i] = t.offset + place.offset;
        }
        let id = core.heed(core.system.chain(&new))?;
        Ok(Chain { core: core.clone(), id, turns: alloc::vec![Turn::default(); textures.len()], textures, serial: 0, released })
    }

    /// # Panics
    /// Where the chain has fewer pictures.
    pub fn texture(&self, buffer: u32) -> &Texture {
        &self.textures[buffer as usize]
    }

    /// Waits for a picture the screen is done with. It is the caller's to
    /// draw into until it is presented.
    pub fn next(&mut self) -> Result<u32, Error> {
        self.core.well()?;
        let free = self.turns.iter_mut().enumerate().filter(|(_, t)| !t.taken).min_by_key(|(_, t)| t.serial);
        // The picture presented last only leaves the screen for another.
        let Some((buffer, turn)) = free.filter(|(_, t)| t.serial == 0 || t.serial != self.serial) else {
            return Err(Error::Invalid("every picture but the one on the screen is taken"));
        };
        self.released.wait(turn.serial, -1)?;
        self.core.well()?;
        turn.taken = true;
        Ok(buffer as u32)
    }

    /// Shows a picture that `next` gave, once `ready` is reached, for at
    /// least `interval` frames (0: until a newer one is ready). The picture
    /// must be in `Use::Screen` by then. Waits while four presents wait.
    pub fn present(&mut self, buffer: u32, ready: (&Fence, u64), interval: u32) -> Result<(), Error> {
        self.core.well()?;
        let Some(turn) = self.turns.get_mut(buffer as usize).filter(|t| t.taken) else {
            return Err(Error::Invalid("a present of a picture `next` did not give"));
        };
        let serial = self.serial + 1;
        let ready = abi::FencePoint { fence: ready.0.handle(), value: ready.1 };
        let present = abi::Present { chain: self.id, buffer, interval, flags: 0, serial, ready, count: 0, reserved: 0, damage: [[0; 4]; abi::MAX_RECTS] };
        self.core.heed(self.core.system.present(&present))?;
        self.serial = serial;
        *turn = Turn { serial, taken: false };
        Ok(())
    }
}
