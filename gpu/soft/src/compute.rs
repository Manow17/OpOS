//! Compute: groups of threads, eight at a time, on the crew.
//!
//! A group runs on one thread of the crew. Without a barrier its bundles run
//! one after another. With one, each has a stack of its own: at a barrier the
//! next bundle goes on, and when all have reached it the first one does.

use crate::fiber::{prepare, switch};
use crate::pipeline::{Root, program};
use crate::sys::{Lock, Stacks};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::backend::Crew;
use opos_gputypes::{ComputeDesc, Error, Pipeline};
use opos_shader::run::{Call, Help, LANES, Lanes, Program};
use opos_shader::{Op, Shader, SysValue};
use opos_texture::HELP;

const SYSTEM_VALUES: usize = SysValue::LaneAlive as usize + 1;
/// Bytes of a bundle's stack, and for each block a shader nests.
const STACK: usize = 64 << 10;
const STACK_A_BLOCK: usize = 4 << 10;

/// A compute pipeline.
pub struct Compute {
    shader: Arc<Shader>,
    program: Arc<dyn Program>,
    barrier: bool,
    /// Benches nobody works at.
    benches: Lock<Vec<Box<Bench>>>,
}

impl Pipeline for Compute {
    fn any(&self) -> &dyn Any {
        self
    }
}

/// How deep the blocks of a shader nest.
fn depth(shader: &Shader, block: usize) -> usize {
    1 + shader.blocks[block].iter().flat_map(|i| opos_shader::blocks(&i.op)).map(|b| depth(shader, b.0 as usize)).max().unwrap_or(0)
}

impl Compute {
    pub fn new(desc: &ComputeDesc) -> Result<Compute, Error> {
        let program = program(&desc.shader)?;
        Ok(Compute::over(&desc.shader, program))
    }

    /// Runs `program`, which stands for `shader`.
    fn over(shader: &Arc<Shader>, program: Arc<dyn Program>) -> Compute {
        let barrier = shader.blocks.iter().flatten().any(|i| matches!(i.op, Op::Barrier { group: true, .. }));
        Compute { shader: shader.clone(), program, barrier, benches: Lock::default() }
    }

    /// Threads of a group.
    pub fn threads(&self) -> u64 {
        self.shader.group.iter().map(|&n| u64::from(n)).product()
    }

    /// Runs the groups, but none begins once `stop` is set.
    ///
    /// # Safety
    /// What the root names is there, as long as the shader needs it.
    pub unsafe fn dispatch(&self, groups: [u32; 3], root: &Root, crew: &dyn Crew, stop: &AtomicBool) -> Result<(), Error> {
        let [x, y, z] = groups.map(u64::from);
        let all = x * y * z;
        if all == 0 {
            return Ok(());
        }
        let jobs = all.min(crew.threads() as u64 * 8);
        let failed = AtomicBool::new(false);
        crew.run(jobs as usize, &|job| {
            let Ok(mut bench) = self.bench() else { return failed.store(true, Ordering::Relaxed) };
            // Below 2^48 groups, so the products fit.
            for group in job as u64 * all / jobs..(job as u64 + 1) * all / jobs {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let id = [group % x, group / x % y, group / x / y].map(|n| n as u32);
                // SAFETY: the caller's promise.
                unsafe { bench.group(id, root) };
            }
            self.benches.lock().push(bench);
        });
        if failed.into_inner() { Err(Error::NoMemory) } else { Ok(()) }
    }

    fn bench(&self) -> Result<Box<Bench>, Error> {
        if let Some(bench) = self.benches.lock().pop() {
            return Ok(bench);
        }
        Bench::new(self)
    }
}

/// Eight threads of a group.
#[repr(C)]
struct Bundle {
    /// First, so that the barrier finds the bundle behind `Call::help`.
    help: Help,
    system: [Lanes; SYSTEM_VALUES],
    call: Call,
    program: *const dyn Program,
    /// Where its stack rests, and the thread's own.
    rests: usize,
    home: usize,
    done: bool,
}

/// What a thread of the crew needs to run groups of one pipeline.
struct Bench {
    shared: Vec<u128>,
    scratch: Vec<u128>,
    /// Words of it that a bundle has.
    each: usize,
    bundles: Vec<Bundle>,
    stacks: Option<Stacks>,
    /// The pipeline's, which `Bundle::program` points to.
    _program: Arc<dyn Program>,
}

// SAFETY: the pointers in it are into itself (its lists never grow) and to
// what the root names while a group runs; one thread at a time has a bench.
unsafe impl Send for Bench {}

fn zeroed(bytes: usize) -> Result<Vec<u128>, Error> {
    let mut list = Vec::new();
    let count = bytes.div_ceil(size_of::<u128>());
    list.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
    list.resize(count, 0);
    Ok(list)
}

impl Bench {
    fn new(of: &Compute) -> Result<Box<Bench>, Error> {
        let shader = &*of.shader;
        let [wide, high, _] = shader.group;
        let threads = of.threads() as usize;
        let count = threads.div_ceil(LANES);
        let shared = zeroed(shader.shared as usize)?;
        let each = (shader.scratch as usize * LANES).div_ceil(size_of::<u128>());
        let scratch = zeroed(each * size_of::<u128>() * count)?;
        let mut bundles = Vec::new();
        bundles.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        for i in 0..count {
            let mut system = [[0; LANES]; SYSTEM_VALUES];
            let live = (threads - i * LANES).min(LANES);
            for lane in 0..live {
                let thread = (i * LANES + lane) as u32;
                system[SysValue::LocalX as usize][lane] = thread % wide;
                system[SysValue::LocalY as usize][lane] = thread / wide % high;
                system[SysValue::LocalZ as usize][lane] = thread / wide / high;
                system[SysValue::LaneAlive as usize][lane] = u32::MAX;
            }
            let call = Call {
                live: ((1_u32 << live) - 1),
                helpers: 0,
                killed: 0,
                reserved: 0,
                inputs: core::ptr::null(),
                outputs: core::ptr::null_mut(),
                system: core::ptr::null(),
                root: core::ptr::null(),
                views: core::ptr::null(),
                samplers: core::ptr::null(),
                shared: core::ptr::null_mut(),
                scratch: core::ptr::null_mut(),
                help: core::ptr::null(),
            };
            let help = Help { barrier, ..HELP };
            bundles.push(Bundle { help, system, call, program: &*of.program, rests: 0, home: 0, done: false });
        }
        let stacks = if of.barrier && count > 1 { Some(Stacks::new(count, STACK + depth(shader, 0) * STACK_A_BLOCK)?) } else { None };
        Ok(Box::new(Bench { shared, scratch, each, bundles, stacks, _program: of.program.clone() }))
    }

    /// Runs one group.
    ///
    /// # Safety
    /// As for [`Compute::dispatch`].
    unsafe fn group(&mut self, id: [u32; 3], root: &Root) {
        // Direct3D leaves both open; a reference gives the same every time.
        self.shared.fill(0);
        self.scratch.fill(0);
        let (shared, scratch) = (self.shared.as_mut_ptr(), self.scratch.as_mut_ptr());
        for (i, bundle) in self.bundles.iter_mut().enumerate() {
            for (value, n) in [SysValue::GroupX, SysValue::GroupY, SysValue::GroupZ].into_iter().zip(id) {
                bundle.system[value as usize] = [n; LANES];
            }
            bundle.call.killed = 0;
            bundle.call.system = bundle.system.as_ptr();
            bundle.call.shared = shared.cast();
            // SAFETY: inside the list, or its end where nothing is needed.
            bundle.call.scratch = unsafe { scratch.add(i * self.each) }.cast();
            (bundle.call.root, bundle.call.views, bundle.call.samplers) = (root.words.as_ptr(), root.views, root.samplers);
            bundle.done = false;
        }
        let bundles = self.bundles.as_mut_ptr();
        let count = self.bundles.len();
        let Some(stacks) = &self.stacks else {
            for i in 0..count {
                // SAFETY: `i` is below the count; a barrier in a group of one
                // bundle finds it done and returns.
                unsafe {
                    let bundle = bundles.add(i);
                    (*bundle).done = true;
                    run(bundle);
                }
            }
            return;
        };
        // SAFETY: each bundle has a stack of its own, and all of them end
        // before this returns; this thread is the only one that touches them.
        unsafe {
            for i in 0..count {
                (*bundles.add(i)).rests = prepare(stacks.get(i), enter, bundles.add(i) as usize);
            }
            let mut left = count;
            while left > 0 {
                left = 0;
                for bundle in (0..count).map(|i| bundles.add(i)) {
                    if !(*bundle).done {
                        switch(&raw mut (*bundle).home, (*bundle).rests);
                        left += usize::from(!(*bundle).done);
                    }
                }
            }
        }
    }
}

/// Runs a bundle to its end.
///
/// # Safety
/// It is whole, and its call's pointers are valid.
unsafe fn run(bundle: *mut Bundle) {
    // SAFETY: the caller's promise. `help` gets the provenance of the bundle.
    unsafe {
        (*bundle).call.help = bundle.cast();
        (*(*bundle).program).run(&mut (*bundle).call);
    }
}

/// The start of a bundle's stack.
unsafe extern "C" fn enter(bundle: usize) -> ! {
    let bundle = bundle as *mut Bundle;
    // SAFETY: `group` prepared this stack for this bundle, and waits at home.
    unsafe {
        run(bundle);
        (*bundle).done = true;
        switch(&raw mut (*bundle).rests, (*bundle).home);
    }
    unreachable!("a bundle that was over went on")
}

/// `Help::barrier`: the next bundle's turn.
unsafe extern "C" fn barrier(call: *const Call) {
    // SAFETY: programs call it with the `help` they were given, which is the
    // start of the bundle; on its own stack, unless it is marked as done.
    unsafe {
        let bundle = (*call).help.cast::<Bundle>().cast_mut();
        if !(*bundle).done {
            switch(&raw mut (*bundle).rests, (*bundle).home);
        }
    }
}

#[cfg(test)]
mod tests;
