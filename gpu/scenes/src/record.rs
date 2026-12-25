//! A device that draws nothing and remembers what it was given, and the
//! text `windows/warp.cpp` draws it from.
//!
//! A line of the text is a word and what belongs to it, all apart by
//! spaces; numbers are whole ones in tens, floats are their bits, "-" is
//! none. Memory comes first with what the program wrote there, then
//! textures, heaps and pipelines, then the commands in order. The reader in
//! `warp.cpp` stands in the same order as [`Text::command`].

use crate::Case;
use crate::change::{Change, changed};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::fmt::Write;
use opos_gpu::{Device, host, null};
use opos_gputypes::shader::Shader;
use opos_gputypes::*;
use std::sync::Mutex;

/// A pipeline as it was described.
pub enum Made {
    Graphics(GraphicsDesc),
    Compute(ComputeDesc),
}

impl Pipeline for Made {
    fn any(&self) -> &dyn Any {
        self
    }
}

pub fn made(p: &Arc<dyn Pipeline>) -> &Made {
    p.any().downcast_ref().expect("a pipeline of the recorder's")
}

struct Commands(Vec<Command>);

impl Ready for Commands {
    fn any(&self) -> &dyn Any {
        self
    }
}

#[derive(Default)]
struct Seen {
    /// Memory for data by its address, with its size and where it is mapped.
    memory: BTreeMap<u64, (u64, usize)>,
    /// A heap has their numbers, from 1 on.
    views: Vec<ViewDesc>,
    samplers: Vec<SamplerDesc>,
    run: Option<Recording>,
}

/// What a scene gave its device.
pub struct Recording {
    /// The scene's own, and those that read its picture.
    pub commands: Vec<Command>,
    tail: Vec<Command>,
    memory: Vec<(u64, Vec<u8>)>,
    /// The heaps by their address: what stands in each slot.
    pub views: BTreeMap<u64, Vec<(usize, ViewDesc)>>,
    pub samplers: BTreeMap<u64, Vec<(usize, SamplerDesc)>>,
}

struct Recorder {
    null: Arc<dyn Backend>,
    system: Arc<dyn System>,
    seen: Arc<Mutex<Seen>>,
}

struct Queue {
    system: Arc<dyn System>,
    seen: Arc<Mutex<Seen>>,
}

/// Runs a scene over a recorder.
pub fn record(case: &Case) -> Result<Recording, Error> {
    let (system, seen) = (host::system(), Arc::new(Mutex::new(Seen::default())));
    let back = Recorder { null: null::open(system.clone()), system: system.clone(), seen: seen.clone() };
    crate::run(&Device::over(system, Arc::new(back)), case)?;
    let mut seen = seen.lock().unwrap();
    seen.views.clear();
    Ok(seen.run.take().expect("a scene is submitted"))
}

impl Backend for Recorder {
    fn info(&self) -> &Info {
        self.null.info()
    }
    fn format(&self, format: Format) -> u32 {
        self.null.format(format)
    }
    fn layout(&self, desc: &TextureDesc) -> Result<Layout, Error> {
        self.null.layout(desc)
    }
    fn bind(&self, memory: &Memory, purpose: Purpose, write: bool) -> Result<u64, Error> {
        let address = self.null.bind(memory, purpose, write)?;
        if purpose == Purpose::Data {
            self.seen.lock().unwrap().memory.insert(address, (memory.size, memory.cpu as usize));
        }
        Ok(address)
    }
    fn unbind(&self, memory: &Memory) {
        // A recording that goes takes its memory with it, under the lock.
        if let Ok(mut seen) = self.seen.try_lock() {
            seen.memory.remove(&memory.address);
        }
    }
    fn view(&self, desc: &ViewDesc, out: &mut [u8; VIEW_BYTES]) -> Result<(), Error> {
        let views = &mut self.seen.lock().unwrap().views;
        views.push(desc.clone());
        out[..4].copy_from_slice(&(views.len() as u32).to_le_bytes());
        Ok(())
    }
    fn sampler(&self, desc: &SamplerDesc, out: &mut [u8; SAMPLER_BYTES]) -> Result<(), Error> {
        let samplers = &mut self.seen.lock().unwrap().samplers;
        samplers.push(*desc);
        out[..4].copy_from_slice(&(samplers.len() as u32).to_le_bytes());
        Ok(())
    }
    fn code(&self, shader: &Arc<Shader>) -> Result<Arc<dyn Code>, Error> {
        self.null.code(shader)
    }
    fn graphics(&self, desc: &GraphicsDesc, _: &Codes) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Made::Graphics(desc.clone())))
    }
    fn compute(&self, desc: &ComputeDesc, _: &Arc<dyn Code>) -> Result<Arc<dyn Pipeline>, Error> {
        Ok(Arc::new(Made::Compute(desc.clone())))
    }
    fn translate(&self, _: u32, commands: &[Command]) -> Result<Arc<dyn Ready>, Error> {
        Ok(Arc::new(Commands(commands.to_vec())))
    }
    fn queue(&self, _: u32) -> Result<Box<dyn BackQueue>, Error> {
        Ok(Box::new(Queue { system: self.system.clone(), seen: self.seen.clone() }))
    }
}

/// The slots of a heap that name something.
fn slots<T: Clone>(address: u64, bytes: usize, count: usize, all: &[T]) -> Vec<(usize, T)> {
    // SAFETY: a heap's address is where it is mapped (`null`), and `kit.rs`
    // makes them no smaller than `count`.
    let number = |n: usize| unsafe { *((address as usize + n * bytes) as *const u32) } as usize;
    (0..count).filter(|&n| number(n) != 0).map(|n| (n, all[number(n) - 1].clone())).collect()
}

impl BackQueue for Queue {
    fn submit(&self, lists: &[Arc<dyn Ready>], _: &[Point], signal: &[Point]) -> Result<(), Error> {
        let mut seen = self.seen.lock().unwrap();
        let mut lists = lists.iter().map(|l| l.any().downcast_ref::<Commands>().unwrap().0.clone());
        let commands = lists.next().unwrap_or_default();
        let (mut views, mut samplers) = (BTreeMap::new(), BTreeMap::new());
        for c in &commands {
            if let Command::Heaps { views: v, samplers: s } = c {
                // Their memory is whole pages.
                views.insert(*v, slots(*v, VIEW_BYTES, 512, &seen.views));
                samplers.insert(*s, slots(*s, SAMPLER_BYTES, 128, &seen.samplers));
            }
        }
        // SAFETY: mapped while it is bound, and nothing runs that writes it.
        let memory = seen.memory.iter().map(|(&a, &(size, at))| (a, unsafe { core::slice::from_raw_parts(at as *const u8, size as usize) }.to_vec())).collect();
        seen.run = Some(Recording { commands, tail: lists.flatten().collect(), memory, views, samplers });
        drop(seen);
        signal.iter().try_for_each(|&p| self.system.signal(p))
    }
}

/// The names of the scenes' shaders.
pub struct Shaders(Vec<(&'static str, Shader)>);

impl Default for Shaders {
    fn default() -> Shaders {
        Shaders(opos_scene_shaders::all())
    }
}

impl Shaders {
    pub fn name(&self, s: &Shader) -> &'static str {
        self.0.iter().find(|(_, t)| t == s).expect("a shader of opos-scene-shaders").0
    }
}

impl Recording {
    /// The text for `warp.cpp`, with a change in it if one is wanted.
    pub fn text(&self, shaders: &Shaders, change: Option<Change>) -> String {
        let commands = change.map_or_else(|| self.commands.clone(), |c| changed(&self.commands, c));
        let mut t = Text { body: String::new(), textures: Vec::new(), pipelines: Vec::new(), memory: self.memory.iter().map(|m| (m.0, m.1.len() as u64)).collect() };
        for (heap, slots) in &self.views {
            slots.iter().for_each(|(n, v)| t.view(*heap, *n, v));
        }
        for (heap, slots) in &self.samplers {
            slots.iter().for_each(|(n, s)| t.sampler(*heap, *n, s));
        }
        commands.iter().chain(&self.tail).for_each(|c| t.command(shaders, c));
        // Memory behind a texture is the texture's.
        let mut out = String::new();
        for (address, bytes) in self.memory.iter().filter(|m| !t.textures.iter().any(|t| t.0.0 == m.0)) {
            let used = bytes.len() - bytes.iter().rev().take_while(|b| **b == 0).count();
            write!(out, "memory {address} {} {used} ", bytes.len()).unwrap();
            bytes[..used].iter().for_each(|b| write!(out, "{b:02x}").unwrap());
            out.push_str(if used == 0 { "-\n" } else { "\n" });
        }
        for ((memory, offset), d) in &t.textures {
            let TextureDesc { dimension, format, width, height, depth, layers, mips, samples, usage } = d;
            writeln!(out, "texture {memory} {offset} {} {} {width} {height} {depth} {layers} {mips} {samples} {usage}", *dimension as u32, *format as u32).unwrap();
        }
        out.push_str(&t.body);
        out.push_str("end\n");
        out
    }
}

struct Text {
    body: String,
    textures: Vec<((u64, u64), TextureDesc)>,
    pipelines: Vec<Arc<dyn Pipeline>>,
    memory: BTreeMap<u64, u64>,
}

macro_rules! line {
    ($t:expr, $($word:tt)*) => { writeln!($t.body, $($word)*).unwrap() };
}

/// The driver's number of a kind of query.
fn number(kind: QueryKind) -> u32 {
    match kind {
        QueryKind::Samples => 0,
        QueryKind::AnySample => 1,
        QueryKind::Time => 2,
        QueryKind::Statistics => 3,
        QueryKind::Output(stream) => 4 + u32::from(stream),
    }
}

/// The driver's number of a topology.
fn shape(topology: Topology) -> u32 {
    use Topology::*;
    [Points, Lines, LineStrip, Triangles, TriangleStrip, TriangleFan].iter().position(|&t| t == topology).expect("a topology the driver knows") as u32
}

fn list<T>(all: &[T], one: impl Fn(&T) -> String) -> String {
    all.iter().fold(format!("{}", all.len()), |s, x| s + " " + &one(x))
}

impl Text {
    fn texture(&mut self, t: &Texture) -> usize {
        let key = (t.memory.address, t.offset);
        self.textures.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
            self.textures.push((key, t.desc));
            self.textures.len() - 1
        })
    }

    fn part(&mut self, p: &Part) -> String {
        format!("{} {} {} {}", self.texture(&p.texture), p.mip, p.layer, p.plane)
    }

    fn attachment(&mut self, a: Option<&Attachment>) -> String {
        a.map_or("-".into(), |a| format!("{} {} {}", self.part(&a.part), a.format as u32, a.layers))
    }

    /// The memory, where in it, and how much.
    fn buffer(&self, b: &Buffer) -> String {
        format!("{} {} {}", b.memory.address, b.offset, b.size)
    }

    fn address(&self, address: u64) -> String {
        match self.memory.range(..=address).next_back() {
            Some((start, size)) if address != 0 && address - start < *size => format!("{start} {}", address - start),
            _ => "- 0".into(),
        }
    }

    fn view(&mut self, heap: u64, slot: usize, v: &ViewDesc) {
        match v {
            ViewDesc::Null(d) => line!(self, "view {heap} {slot} null {}", *d as u32),
            ViewDesc::Buffer { buffer, stride, format, write, counter } => {
                let counter = counter.as_ref().map_or("-".into(), |c| self.buffer(c));
                line!(self, "view {heap} {slot} buffer {} {stride} {} {} {counter}", self.buffer(buffer), *format as u32, u8::from(*write));
            }
            ViewDesc::Texture { texture, format, dimension, mip, mips, layer, layers, plane: _, swizzle: [r, g, b, a], write } => {
                let t = self.texture(texture);
                line!(self, "view {heap} {slot} texture {t} {} {} {mip} {mips} {layer} {layers} {r} {g} {b} {a} {}", *format as u32, *dimension as u32, u8::from(*write));
            }
        }
    }

    fn sampler(&mut self, heap: u64, slot: usize, s: &SamplerDesc) {
        let [u, v, w] = s.wrap.map(|w| w as u32);
        let compare = s.compare.map_or("-".into(), |c| format!("{}", c as u32));
        let border = s.border.map(|b| format!("{}", b.to_bits())).join(" ");
        let (min, mag, mip) = (s.min as u32, s.mag as u32, s.mip as u32);
        line!(self, "sampler {heap} {slot} {min} {mag} {mip} {} {u} {v} {w} {} {} {} {compare} {border}", s.anisotropy, s.bias.to_bits(), s.min_lod.to_bits(), s.max_lod.to_bits());
    }

    fn pipeline(&mut self, shaders: &Shaders, p: &Arc<dyn Pipeline>) -> usize {
        if let Some(n) = self.pipelines.iter().position(|q| Arc::ptr_eq(q, p)) {
            return n;
        }
        self.pipelines.push(p.clone());
        let n = self.pipelines.len() - 1;
        let d = match made(p) {
            Made::Compute(d) => {
                line!(self, "pipeline {n} compute {}", shaders.name(&d.shader));
                return n;
            }
            Made::Graphics(d) => d,
        };
        let pixel = d.pixel.as_ref().map_or("-", |p| shaders.name(p));
        let elements = list(&d.elements, |e| format!("{} {} {} {} {}", e.slot, e.format as u32, e.offset, e.instances, e.input));
        let targets = list(&d.targets, |t| {
            let blend = t.blend.map_or("-".into(), |b| format!("{} {} {} {} {} {}", b.src as u32, b.dst as u32, b.op as u32, b.src_alpha as u32, b.dst_alpha as u32, b.op_alpha as u32));
            format!("{} {} {} {blend}", t.format as u32, t.mask, t.logic.map_or("-".into(), |l| format!("{l}")))
        });
        let face = |f: StencilFace| format!("{} {} {} {}", f.fail as u32, f.depth_fail as u32, f.pass as u32, f.test as u32);
        let (r, z) = (d.raster, d.depth);
        line!(self, "pipeline {n} graphics {} {pixel} {} {} {} {}", shaders.name(&d.vertex), shape(d.topology), u8::from(d.strip_cut), d.samples, d.sample_mask);
        line!(self, "{elements}");
        line!(self, "{targets}");
        line!(self, "{} {} {} {} {} {} {}", u8::from(r.wire), r.cull as u32, u8::from(r.front_ccw), r.bias, r.bias_clamp.to_bits(), r.bias_slope.to_bits(), u8::from(r.clip_depth));
        let test = z.test.map_or("-".into(), |t| format!("{}", t as u32));
        line!(self, "{test} {} {} {} {} {} {}", u8::from(z.write), u8::from(z.stencil), z.read_mask, z.write_mask, face(z.front), face(z.back));
        n
    }

    fn command(&mut self, shaders: &Shaders, c: &Command) {
        let rects = |r: &[[i32; 4]]| list(r, |[a, b, c, d]| format!("{a} {b} {c} {d}"));
        let area = |a: &Area| format!("{} {} {} {} {} {}", a.x0, a.y0, a.z0, a.x1, a.y1, a.z1);
        match c {
            Command::Pipeline(p) => {
                let n = self.pipeline(shaders, p);
                line!(self, "set {n}");
            }
            Command::Heaps { views, samplers } => line!(self, "heaps {views} {samplers}"),
            Command::Root { compute, first, count, words } => line!(self, "root {} {first} {}", u8::from(*compute), list(&words[..usize::from(*count)], |w| format!("{w}"))),
            Command::Vertices { slot, address, size: _, stride } => line!(self, "vertices {slot} {} {stride}", self.address(*address)),
            Command::Indices { address, size: _, wide } => line!(self, "indices {} {}", self.address(*address), u8::from(*wide)),
            Command::Viewports(all) => {
                let all = list(all, |v| [v.x, v.y, v.width, v.height, v.near, v.far].map(|f| format!("{}", f.to_bits())).join(" "));
                line!(self, "viewports {all}");
            }
            Command::Scissors(all) => line!(self, "scissors {}", rects(all)),
            Command::BlendConstant(v) => line!(self, "constant {}", v.map(|f| format!("{}", f.to_bits())).join(" ")),
            Command::StencilRef(v) => line!(self, "reference {v}"),
            Command::Targets { color, depth } => {
                let all: Vec<String> = color.iter().map(|a| self.attachment(a.as_ref())).collect();
                let depth = self.attachment(depth.as_ref());
                line!(self, "targets {} {depth}", list(&all, String::clone));
            }
            Command::ClearColor { target, color, areas } => {
                let target = self.attachment(Some(target));
                line!(self, "clear {target} {} {}", color.map(|f| format!("{}", f.to_bits())).join(" "), rects(areas));
            }
            Command::ClearDepth { target, depth, stencil, areas } => {
                let target = self.attachment(Some(target));
                let (depth, stencil) = (depth.map_or("-".into(), |d| format!("{}", d.to_bits())), stencil.map_or("-".into(), |s| format!("{s}")));
                line!(self, "cleardepth {target} {depth} {stencil} {}", rects(areas));
            }
            Command::Draw { vertices, instances, first, first_instance } => line!(self, "draw {vertices} {instances} {first} {first_instance}"),
            Command::DrawIndexed { indices, instances, first, base, first_instance } => line!(self, "drawindexed {indices} {instances} {first} {base} {first_instance}"),
            Command::Dispatch { groups: [x, y, z] } => line!(self, "dispatch {x} {y} {z}"),
            Command::Indirect { layout, args, stride, most, counter } => {
                let layout = list(layout, |a| match a {
                    IndirectArg::Draw => "draw".into(),
                    IndirectArg::DrawIndexed => "drawindexed".into(),
                    IndirectArg::Dispatch => "dispatch".into(),
                    IndirectArg::Root { compute, first, count } => format!("root {} {first} {count}", u8::from(*compute)),
                    IndirectArg::Vertices { slot } => format!("vertices {slot}"),
                    IndirectArg::Indices => "indices".into(),
                });
                let counter = counter.as_ref().map_or("-".into(), |c| self.buffer(c));
                line!(self, "indirect {layout} {} {stride} {most} {counter}", self.buffer(args));
            }
            Command::FillBuffer { to, value } => line!(self, "fill {} {value}", self.buffer(to)),
            Command::CopyBuffer { from, to } => line!(self, "copybuffer {} {}", self.buffer(from), self.buffer(to)),
            Command::CopyTexture { from, area: a, to, at: [x, y, z] } => {
                let (from, to) = (self.part(from), self.part(to));
                line!(self, "copytexture {from} {} {to} {x} {y} {z}", area(a));
            }
            Command::Upload { from, row, slice, to, area: a } => {
                let to = self.part(to);
                line!(self, "upload {} {row} {slice} {to} {}", self.buffer(from), area(a));
            }
            Command::Download { from, area: a, to, row, slice } => {
                let from = self.part(from);
                line!(self, "download {from} {} {} {row} {slice}", area(a), self.buffer(to));
            }
            Command::Resolve { from, to, format } => {
                let (from, to) = (self.part(from), self.part(to));
                line!(self, "resolve {from} {to} {}", *format as u32);
            }
            Command::QueryBegin { kind, to } => line!(self, "begin {} {}", number(*kind), self.buffer(to)),
            Command::QueryEnd { kind, to } => line!(self, "finish {} {}", number(*kind), self.buffer(to)),
            Command::Predicate { from, equal_zero } => {
                let from = from.as_ref().map_or("-".into(), |b| self.buffer(b));
                line!(self, "predicate {from} {}", u8::from(*equal_zero));
            }
            // A driver of Direct3D 11 finds these out by itself.
            Command::Barrier { .. } | Command::Marker(_) => {}
            // Piece 10 writes the scenes that use these.
            Command::Topology(_) | Command::Outputs(_) | Command::DrawFilled { .. } | Command::ClearStorage { .. } | Command::ResolveArea { .. } => unimplemented!("a scene with a command that has no form here"),
        }
    }
}
