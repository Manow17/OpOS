//! Runs a translated shader as the judge ran it on WARP.

use super::patches;
use super::record::{Case, Chunks};
use super::world::{DATA, World, waits};
use opos_dxbc::{Program, parse};
use opos_gputypes::front::{Class, Facts, Front, Kind, Places, Semantic, needs};
use opos_gputypes::shader::{Shader, Stage, SysValue};
use opos_shader::check::SLOTS;
use opos_shader::run::{Call, Help, LANES, Lanes, interpret};
use std::cell::RefCell;
use std::sync::{Arc, Barrier};

/// Why the interpreter cannot run a shader yet.
pub const WAITS: &str = "waits: 108";
/// The number of values a call's `system` has.
const SYSTEM: usize = 32;
/// Targets are as wide and high.
pub const SIDE: usize = 8;

thread_local! {
    /// What the threads of the group that runs here wait at.
    static MEET: RefCell<Option<Arc<Barrier>>> = const { RefCell::new(None) };
}

unsafe extern "C" fn meet(_: *const Call) {
    let barrier = MEET.with_borrow(Clone::clone);
    barrier.expect("a group's barrier").wait();
}

/// Pointers that the threads of a group share.
#[derive(Clone, Copy)]
pub struct Shared(*const u32, *const u8, *const u8, *mut u8);
// SAFETY: the interpreter reaches memory that others write by atomics only.
unsafe impl Send for Shared {}

pub struct Turn {
    live: u32,
    pub inputs: Vec<Lanes>,
    pub outputs: Vec<Lanes>,
    system: Vec<Lanes>,
    /// Lane by lane; empty: as much as the shader asks for, of zeros.
    pub scratch: Vec<u32>,
    killed: u32,
}

impl Turn {
    pub fn new(live: u32) -> Turn {
        Turn { live, inputs: vec![[0; LANES]; 4 * SLOTS], outputs: vec![[0; LANES]; 4 * SLOTS], system: vec![[0; LANES]; SYSTEM], scratch: Vec::new(), killed: 0 }
    }

    pub fn system(&mut self, v: SysValue, lane: usize, x: u32) {
        self.system[v as usize][lane] = x;
    }

    pub fn run(&mut self, shader: &Arc<Shader>, at: Shared) {
        let help = Help { barrier: meet, ..Help { ..copy(&opos_texture::HELP) } };
        self.scratch.resize(shader.scratch as usize / 4 * LANES + 1, 0);
        let mut call = Call {
            live: self.live,
            helpers: 0,
            killed: 0,
            reserved: 0,
            inputs: self.inputs.as_ptr(),
            outputs: self.outputs.as_mut_ptr(),
            system: self.system.as_ptr(),
            root: at.0,
            views: at.1,
            samplers: at.2,
            shared: at.3,
            scratch: self.scratch.as_mut_ptr().cast(),
            ..Call::new(&help)
        };
        // SAFETY: everything above is as large as the form allows, and the
        // world outlives the call.
        unsafe { interpret(shader).run(&mut call) };
        self.killed = call.killed;
    }
}

fn copy(h: &Help) -> Help {
    Help { sample: h.sample, fetch: h.fetch, write: h.write, atomic: h.atomic, size: h.size, barrier: h.barrier, ..opos_shader::run::REFUSED }
}

pub fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[4 * at..][..4].try_into().unwrap())
}

/// One way to bind the same things and to round `mad`.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    pub tables: bool,
    pub data: bool,
    pub fused: bool,
}

pub fn translate(p: &Program, w: &World, way: Way) -> Result<Front, String> {
    // Only tables have arrays.
    let arrays = p.facts().resources.iter().any(|r| r.class == Class::Constants && r.count > 1);
    let bindings = w.bindings(way.tables || arrays);
    let places = Places { bindings: &bindings, zero: None, data: way.data.then_some(DATA), fused: way.fused };
    p.translate(&places).map_err(|e| format!("{e:?}"))
}

/// What the shader does with the world: the chunks the judge would write.
/// Err: it is refused, or the interpreter cannot run it.
pub fn run(case: &Case, start: &Chunks, way: Way) -> Result<Chunks, String> {
    let program = parse(&case.code).map_err(|e| format!("{e:?}"))?;
    let facts = program.facts();
    let mut world = World::new(start, stride(facts));
    let front = translate(&program, &world, way)?;
    world.data(&front.data);
    play(front, facts, world, case, start)
}

/// What the shader declares u0 as, if it is a structured buffer.
pub fn stride(facts: &Facts) -> Option<u32> {
    facts.resources.iter().find_map(|r| match r.kind {
        Kind::Structured { stride } if r.class == Class::Access && r.first == 0 => Some(stride),
        _ => None,
    })
}

/// Runs a shader that is bound to the world.
pub fn play(front: Front, facts: &Facts, mut world: World, case: &Case, start: &Chunks) -> Result<Chunks, String> {
    let mut out = Chunks::new();
    let at = Shared(world.root.as_ptr(), world.views.as_ptr().cast(), world.samplers.as_ptr().cast(), std::ptr::null_mut());
    match facts.stage {
        Stage::Vertex => patches::vertex(front, facts, start, at, &mut out),
        Stage::Geometry => patches::geometry(front, facts, start, at, &mut out),
        Stage::Hull => patches::hull(front, facts, &case.chunks, start, at, &mut out),
        Stage::Domain => patches::domain(front, facts, &case.chunks, at, &mut out),
        stage => {
            let shader = Arc::new(front.shader);
            opos_shader::plain(&shader).map_err(|_| WAITS.to_string())?;
            if stage == Stage::Compute {
                groups(&shader, at);
            } else {
                pixels(&shader, facts, start, case.samples as usize, at, &mut out);
            }
        }
    }
    for n in 0..8 {
        out.insert(('u', n), world.storage(n));
        if start.contains_key(&('c', n)) {
            out.insert(('c', n), world.counter(n));
        }
    }
    Ok(out)
}

fn groups(shader: &Arc<Shader>, mut at: Shared) {
    let [x, y, z] = shader.group;
    let threads = (x * y * z) as usize;
    for group in 0..2 {
        let mut shared = vec![0u32; shader.shared as usize / 4 + 1];
        at.3 = shared.as_mut_ptr().cast();
        let turn = |first: usize| {
            let count = (threads - first).min(LANES);
            let mut t = Turn::new((1 << count) - 1);
            for lane in 0..count {
                let n = (first + lane) as u32;
                t.system(SysValue::GroupX, lane, group);
                t.system(SysValue::LocalX, lane, n % x);
                t.system(SysValue::LocalY, lane, n / x % y);
                t.system(SysValue::LocalZ, lane, n / x / y);
            }
            t
        };
        let turns = threads.div_ceil(LANES);
        if !waits(shader) {
            (0..turns).for_each(|k| turn(k * LANES).run(shader, at));
            continue;
        }
        let barrier = Arc::new(Barrier::new(turns));
        std::thread::scope(|s| {
            for k in 0..turns {
                let (barrier, turn) = (barrier.clone(), &turn);
                s.spawn(move || {
                    let at = at; // all of it, not its parts
                    MEET.set(Some(barrier));
                    turn(k * LANES).run(shader, at);
                });
            }
        });
    }
}

/// Puts four words into the slots a shader's input has for its register.
fn feed(t: &mut Turn, facts: &Facts, register: u32, lane: usize, value: [u32; 4]) {
    for s in facts.inputs.iter().filter(|s| s.register == register && s.slot != u32::MAX) {
        for (k, c) in (0..4).filter(|c| s.mask >> c & 1 != 0).enumerate() {
            t.inputs[s.slot as usize * 4 + usize::from(s.at) + k][lane] = value[c];
        }
    }
}

fn pixels(shader: &Arc<Shader>, facts: &Facts, world: &Chunks, samples: usize, at: Shared, out: &mut Chunks) {
    let per_sample = facts.needs & needs::SAMPLE_RATE != 0;
    let texel = |c: &[u8], at: usize| -> [u32; 4] { core::array::from_fn(|k| word(c, 4 * at + k)) };
    // Which of the samples a run for one of them stands for: all, says WARP.
    let covered = (1 << samples) - 1;
    let input = |register: u8, pixel: usize, sample: usize| match (samples, register) {
        (1, _) => texel(&world[&('i', register)], pixel),
        (_, 4) if !per_sample => texel(&world[&('i', 22)], pixel),
        _ => texel(&world[&('i', 16 + register)], pixel * samples + sample),
    };
    let targets: Vec<&Semantic> = facts.outputs.iter().filter(|s| s.register != u32::MAX).collect();
    for t in &targets {
        out.insert(('o', t.register as u8), vec![0; 16 * SIDE * SIDE * samples]);
    }
    let with_depth = facts.outputs.iter().any(|s| s.slot == 8);
    let with_mask = facts.outputs.iter().any(|s| s.slot == 9);
    let mut depth: Vec<u8> = 0.5f32.to_le_bytes().repeat(SIDE * SIDE * samples);
    for quads in 0..SIDE * SIDE / LANES {
        let (left, top) = (quads % 2 * 4, quads / 2 * 2);
        for sample in 0..if per_sample { samples } else { 1 } {
            let mut t = Turn::new(255);
            let place = |lane: usize| (top + lane / 2 % 2) * SIDE + left + lane / 4 * 2 + lane % 2;
            for lane in 0..LANES {
                let position = input(0, place(lane), sample);
                for (v, x) in [SysValue::PositionX, SysValue::PositionY, SysValue::PositionZ, SysValue::PositionW].into_iter().zip(position) {
                    t.system(v, lane, x);
                }
                t.system(SysValue::FrontFace, lane, u32::MAX);
                t.system(SysValue::SampleIndex, lane, sample as u32);
                t.system(SysValue::Coverage, lane, covered);
                (1..6).for_each(|r| feed(&mut t, facts, r.into(), lane, input(r, place(lane), sample)));
            }
            t.run(shader, at);
            for lane in (0..LANES).filter(|l| t.killed >> l & 1 == 0) {
                let mask = if with_mask { t.outputs[4 * 9][lane] } else { u32::MAX };
                for s in (0..samples).filter(|&s| mask >> s & 1 != 0 && (!per_sample || s == sample)) {
                    let to = place(lane) * samples + s;
                    for o in &targets {
                        let all = out.get_mut(&('o', o.register as u8)).unwrap();
                        (0..4).for_each(|c| all[16 * to + 4 * c..][..4].copy_from_slice(&t.outputs[o.slot as usize * 4 + c][lane].to_le_bytes()));
                    }
                    if with_depth {
                        // Cut to the viewport's range, after the shader.
                        depth[4 * to..][..4].copy_from_slice(&f32::from_bits(t.outputs[4 * 8][lane]).clamp(0.0, 1.0).to_le_bytes());
                    }
                }
            }
        }
    }
    if with_depth {
        out.insert(('d', 0), depth);
    }
}
