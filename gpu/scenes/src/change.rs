//! A device that draws a scene a little wrong: without one of its commands,
//! or with one draw a pixel to the right. A comparison that does not notice
//! is worth nothing.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::shader::Shader;
use opos_gputypes::{
    BackQueue, Backend, Code, Codes, Command, ComputeDesc, Error, Format, GraphicsDesc, Info, Layout, Memory, Pipeline, Purpose, Ready, SAMPLER_BYTES, SamplerDesc, TextureDesc, VIEW_BYTES, ViewDesc, Viewport,
};

/// How a marker begins after which one command may leave no trace.
pub const UNSEEN: &str = "unseen: ";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Change {
    /// The command with this number does not happen.
    Without(usize),
    /// This draw's viewports are one pixel further to the right.
    Shifted(usize),
}

impl core::fmt::Display for Change {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Change::Without(n) => write!(f, "without-{n}"),
            Change::Shifted(n) => write!(f, "shifted-{n}"),
        }
    }
}

fn draws(c: &Command) -> bool {
    use opos_gputypes::IndirectArg::Dispatch;
    match c {
        Command::Draw { .. } | Command::DrawIndexed { .. } => true,
        Command::Indirect { layout, .. } => layout.last() != Some(&Dispatch),
        _ => false,
    }
}

/// Whether it leaves something behind, a picture or data.
fn works(c: &Command) -> bool {
    use Command::*;
    draws(c) || matches!(c, Dispatch { .. } | Indirect { .. } | ClearColor { .. } | ClearDepth { .. } | FillBuffer { .. } | CopyBuffer { .. } | CopyTexture { .. } | Upload { .. } | Resolve { .. })
}

/// What a person calls it.
pub fn name(c: &Command) -> &'static str {
    use Command::*;
    match c {
        Draw { .. } | DrawIndexed { .. } => "draw",
        Dispatch { .. } => "dispatch",
        Indirect { .. } => "indirect",
        ClearColor { .. } | ClearDepth { .. } => "clear",
        FillBuffer { .. } => "fill",
        CopyBuffer { .. } | CopyTexture { .. } => "copy",
        Upload { .. } => "upload",
        Resolve { .. } => "resolve",
        _ => "",
    }
}

/// Every change of a scene's list that must be noticed, with the name of
/// the command: all that work, but those a scene marked as unseen.
pub fn changes(commands: &[Command]) -> Vec<(Change, &'static str)> {
    let mut all = Vec::new();
    for (n, c) in commands.iter().enumerate().filter(|(_, c)| works(c)) {
        if n > 0 && matches!(&commands[n - 1], Command::Marker(m) if m.starts_with(UNSEEN)) {
            continue;
        }
        all.push((Change::Without(n), name(c)));
        if draws(c) {
            all.push((Change::Shifted(n), name(c)));
        }
    }
    all
}

/// The list with the change in it.
pub fn changed(commands: &[Command], change: Change) -> Vec<Command> {
    let mut out = Vec::with_capacity(commands.len() + 2);
    let mut ports: &[Viewport] = &[];
    for (n, c) in commands.iter().enumerate() {
        if let Command::Viewports(v) = c {
            ports = v;
        }
        if change == Change::Without(n) {
            continue;
        }
        if change == Change::Shifted(n) {
            out.push(Command::Viewports(ports.iter().map(|v| Viewport { x: v.x + 1.0, ..*v }).collect()));
            out.push(c.clone());
            out.push(Command::Viewports(ports.to_vec()));
            continue;
        }
        out.push(c.clone());
    }
    out
}

/// `back` with a change in the first list it translates: [`run`](crate::run)
/// makes the scene's first.
pub fn over(back: Arc<dyn Backend>, change: Change) -> Arc<dyn Backend> {
    Arc::new(Wrong { back, change, over: AtomicBool::new(false) })
}

struct Wrong {
    back: Arc<dyn Backend>,
    change: Change,
    over: AtomicBool,
}

impl Backend for Wrong {
    fn info(&self) -> &Info {
        self.back.info()
    }
    fn format(&self, format: Format) -> u32 {
        self.back.format(format)
    }
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        self.back.layout(desc)
    }
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        self.back.bind(memory, purpose, write)
    }
    fn unbind(&self, memory: &Memory) {
        self.back.unbind(memory);
    }
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        self.back.view(desc, out)
    }
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        self.back.sampler(desc, out)
    }
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        self.back.code(shader)
    }
    fn graphics(&self, desc: &GraphicsDesc, codes: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        self.back.graphics(desc, codes)
    }
    fn compute(&self, desc: &ComputeDesc, code: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        self.back.compute(desc, code)
    }
    fn translate(&self, queue: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        if self.over.swap(true, Ordering::Relaxed) {
            return self.back.translate(queue, commands);
        }
        self.back.translate(queue, &changed(commands, self.change))
    }
    fn queue(&self, kind: u32) -> Result<Box<dyn BackQueue>, Error> {
        self.back.queue(kind)
    }
}

/// The name of a scene's file when it is drawn with a change.
pub fn file(scene: &str, change: Change) -> String {
    alloc::format!("{scene}.{change}")
}
