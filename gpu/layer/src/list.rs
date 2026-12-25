//! Recording commands.

use crate::device::{Hold, Inner};
use crate::check::{Checker, Holds};
use crate::base::Core;
use crate::pipeline::Made;
use alloc::sync::{Arc, Weak};
use alloc::vec;
use alloc::vec::Vec;
use opos_gputypes::backend::Ready;
use opos_gputypes::{Attachment, Command, Error, IndirectArg, Part, Pipeline, Texture, Viewport};

/// What a list is held to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Checks {
    /// Every rule: the first mistake comes out of `finish`.
    Full,
    /// Only what keeps reads and writes inside memory. A command that breaks
    /// that is left out, the rest is drawn; barriers are never refused.
    /// (Piece 9: until then `finish` says `Unsupported`.)
    Safe,
}

/// Records commands; the first mistake comes out of [`List::finish`], where
/// they are checked and translated, on the thread that calls it.
///
/// A list begins with nothing set: no pipeline, heaps, targets, vertices or
/// indices, and zeros in the root. What an indirect command's layout sets
/// (root words, vertices, indices) is unset again after it.
pub struct List {
    core: Arc<Core>,
    /// Whose finished work may give back memory; the list does not keep it.
    device: Weak<Inner>,
    queue: u32,
    hold: Hold,
    commands: Vec<Command>,
    /// The layer's pipelines, one for each `Command::Pipeline`, which
    /// carries the back end's own.
    made: Vec<Arc<dyn Pipeline>>,
    mistake: Option<Error>,
}

impl List {
    pub(crate) fn new(device: &Arc<Inner>, queue: u32, hold: Hold, checks: Checks) -> List {
        List { core: device.core.clone(), device: Arc::downgrade(device), queue, hold, commands: Vec::new(), made: Vec::new(), mistake: (checks == Checks::Safe).then_some(Error::Unsupported) }
    }

    pub fn push(&mut self, command: Command) {
        if self.mistake.is_some() {
            return;
        }
        match command {
            Command::Pipeline(pipeline) => match pipeline.any().downcast_ref::<Made>() {
                Some(made) => {
                    self.commands.push(Command::Pipeline(made.back.clone()));
                    self.made.push(pipeline);
                }
                None => self.mistake = Some(Error::Invalid("a pipeline that no device made")),
            },
            Command::Indirect { ref layout, .. } => {
                let layout = layout.clone();
                self.commands.push(command);
                layout.iter().for_each(|arg| self.unset(arg));
            }
            command => self.commands.push(command),
        }
    }

    /// Undoes what an indirect command set, so that no back end has to say
    /// what is left of it.
    fn unset(&mut self, arg: &IndirectArg) {
        self.commands.push(match *arg {
            IndirectArg::Root { compute, first, count } => Command::Root { compute, first, count, words: [0; 16] },
            IndirectArg::Vertices { slot } => Command::Vertices { slot: slot.into(), address: 0, size: 0, stride: 0 },
            IndirectArg::Indices => Command::Indices { address: 0, size: 0, wide: false },
            IndirectArg::Draw | IndirectArg::DrawIndexed | IndirectArg::Dispatch => return,
        });
    }

    /// Sets root words of the graphics or the compute pipelines.
    pub fn root(&mut self, compute: bool, first: u32, words: &[u32]) {
        if first as usize + words.len() > opos_gputypes::ROOT_WORDS {
            self.mistake.get_or_insert(Error::Invalid("words outside the root"));
            return;
        }
        for (i, some) in words.chunks(16).enumerate() {
            let mut all = [0; 16];
            all[..some.len()].copy_from_slice(some);
            self.push(Command::Root { compute, first: (first as usize + i * 16) as u8, count: some.len() as u8, words: all });
        }
    }

    /// Sets the two root words a shader takes as an address.
    pub fn root_address(&mut self, compute: bool, first: u32, address: u64) {
        self.root(compute, first, &[address as u32, (address >> 32) as u32]);
    }

    /// Sets the targets, each a texture's first mip and layer, and the
    /// viewport and the scissor to their size.
    pub fn targets(&mut self, color: &[&Texture], depth: Option<&Texture>) {
        let whole = |t: &Texture| Attachment { part: Part { texture: t.clone(), mip: 0, layer: 0, plane: 0 }, format: t.desc.format, layers: 1 };
        self.push(Command::Targets { color: color.iter().map(|t| Some(whole(t))).collect(), depth: depth.map(whole) });
        if let Some(t) = color.first().copied().or(depth) {
            let (width, height) = (t.desc.width, t.desc.height);
            self.push(Command::Viewports(vec![Viewport { x: 0.0, y: 0.0, width: width as f32, height: height as f32, near: 0.0, far: 1.0 }]));
            self.push(Command::Scissors(vec![[0, 0, width as i32, height as i32]]));
        }
    }

    /// Checks the list and has the back end translate it.
    pub fn finish(self) -> Result<Finished, Error> {
        if let Some(mistake) = self.mistake {
            return Err(mistake);
        }
        self.core.well()?;
        let mut checker = Checker::new(&self.core, self.queue);
        let mut made = self.made.iter();
        for command in &self.commands {
            let pipeline = if matches!(command, Command::Pipeline(_)) { made.next() } else { None };
            checker.step(command, pipeline)?;
        }
        let holds = checker.finish()?;
        let translate = || self.core.heed(self.core.back.translate(self.queue, &self.commands));
        let ready = match self.device.upgrade() {
            Some(device) => device.make(translate),
            None => translate(),
        }?;
        let holds = match self.hold {
            Hold::Everything => holds,
            Hold::Nothing => Holds::default(),
        };
        Ok(Finished { ready, holds: Arc::new(holds), queue: self.queue, core: self.core })
    }
}

/// A list that can be submitted, as often as one likes, to queues of its
/// kind.
#[derive(Clone)]
pub struct Finished {
    pub(crate) ready: Arc<dyn Ready>,
    pub(crate) holds: Arc<Holds>,
    pub(crate) queue: u32,
    pub(crate) core: Arc<Core>,
}
