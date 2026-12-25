//! What the GPU's tests stand on: programs that lend their handle table,
//! devices with memory and jobs, and a second program that draws on.

use super::{Commands, check};
use crate::arch::cpu;
use crate::gpu::{abi, adapter, device, memory, share};
use crate::mm::section::DataSection;
use crate::mm::{PAGE_SIZE, phys_to_virt, pmm};
use crate::ntstatus::{self as nt, NtStatus};
use crate::proc::handle::Object;
use crate::proc::{self, Process};
use crate::sched::{self, Thread};
use crate::sync::SpinLock;
use crate::tests::TestResult;
use crate::{gpu, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use opos_winabi::plain::Plain;

/// Where a client's commands lie, and where tests bind their data.
const CODE: u64 = 0x12_3400_0000;
pub const DATA: u64 = 0x40_0000_0000;
/// Bytes for one job's commands.
const SLOT: u64 = 512;
pub const KILLED: NtStatus = 0xDEAD;
pub const KINDS: [u32; 3] = [abi::QUEUE_GRAPHICS, abi::QUEUE_COMPUTE, abi::QUEUE_COPY];

/// Longest anything here takes on a busy host.
const LONG_US: u64 = 20_000_000;

pub fn failed(what: &str) -> impl Fn(NtStatus) -> String {
    move |e| format!("{what}: {}", nt::name(e))
}

/// Waits until `done`.
pub fn soon(what: &str, mut done: impl FnMut() -> bool) -> TestResult {
    let deadline = cpu::rdtsc() + time::us_to_ticks(LONG_US);
    while !done() {
        check!(cpu::rdtsc() < deadline, "not within {} s: {what}", LONG_US / 1_000_000);
        sched::sleep_ms(2);
    }
    Ok(())
}

/// The sections made by MEMORY, and the bindings, that stay for good: a
/// given-up adapter's.
pub struct Kept(usize, usize);

impl Kept {
    /// Those there are now.
    pub fn now() -> Kept {
        Kept(memory::sections(), share::counted())
    }

    /// The others there are.
    pub fn others(&self) -> usize {
        memory::sections() - self.0
    }

    /// Waits until no device is left, and no other section.
    pub fn alone(&self) -> TestResult {
        soon("no device and no memory left", || device::all().is_empty() && self.others() == 0 && share::counted() == self.1)
    }
}

/// Runs `f` twice; the second time must leave no device, section or page.
/// (The first loads what stays: the programs' images.)
pub fn leaves_nothing(mut f: impl FnMut() -> TestResult) -> TestResult {
    let kept = Kept::now();
    let gone = || kept.alone();
    f()?;
    gone()?;
    sched::sleep_ms(50);
    let frames = pmm::user_frames();
    f()?;
    gone()?;
    soon("the pages back", || pmm::user_frames() <= frames).map_err(|_| format!("user pages {frames} -> {}", pmm::user_frames()))
}

/// Seeded numbers (xorshift).
pub struct Random(pub u64);

impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % n
    }
}

/// A part of a test on a thread of its own.
pub struct Aside {
    result: Arc<SpinLock<Option<TestResult>>>,
}

pub fn aside(f: impl FnOnce() -> TestResult + Send + 'static) -> Aside {
    let result = Arc::new(SpinLock::new(None));
    let to = result.clone();
    sched::spawn("gpu-aside", move || {
        let r = f();
        *to.lock() = Some(r);
    });
    Aside { result }
}

impl Aside {
    pub fn join(self) -> TestResult {
        soon("a thread's end", || self.result.lock().is_some())?;
        self.result.lock().take().unwrap_or(Ok(()))
    }
}

/// An adapter and its engine's programs.
#[derive(Clone, Copy)]
pub struct Rig {
    pub commands: &'static dyn Commands,
    pub adapter: u32,
}

impl Rig {
    pub fn new(commands: &'static dyn Commands) -> Result<Rig, String> {
        let all = adapter::list();
        let of_kind = all.list[..all.count as usize].iter().find(|a| a.kind == commands.kind());
        let adapter = of_kind.ok_or_else(|| format!("no adapter of kind {}", commands.kind()))?.id;
        Ok(Rig { commands, adapter })
    }
}

/// What a call takes or gives when that is nothing.
#[derive(Clone, Copy)]
pub struct Nothing;

// SAFETY: it has no bytes.
unsafe impl Plain for Nothing {}

// ----------------------------------------------- a process that only lends

/// A process whose thread never runs: the test makes its calls.
pub struct Program {
    pub process: Arc<Process>,
    thread: Arc<Thread>,
}

impl Program {
    pub fn new() -> Result<Arc<Program>, String> {
        Program::named("spin.exe")
    }

    pub fn named(name: &'static str) -> Result<Arc<Program>, String> {
        let (process, thread) = proc::spawn_suspended(name, 0).map_err(failed(name))?;
        Ok(Arc::new(Program { process, thread }))
    }

    /// As if `parent` had started it.
    pub fn started_by(name: &'static str, parent: &Arc<Process>) -> Result<Arc<Program>, String> {
        let family = proc::Family { parent, handles: proc::Inherited::None, breakaway: false, jobs: &[] };
        let (process, thread, _) = proc::spawn_child(&family, name, proc::default_params(name), None, true, proc::ConsoleChoice::Detached, false).map_err(failed(name))?;
        Ok(Arc::new(Program { process, thread }))
    }

    /// Lets its thread run after all.
    pub fn run(&self) {
        proc::resume_new_thread(self.thread.clone());
    }

    pub fn pid(&self) -> u64 {
        self.process.pid
    }

    /// A handle to `\Device\Gpu`.
    pub fn open(&self) -> Result<u64, String> {
        self.give(Object::Gpu(gpu::open()))
    }

    pub fn object(&self, h: u64) -> Result<Object, String> {
        self.process.handles.lock().get(h).ok_or(format!("no handle {h:#x}"))
    }

    pub fn give(&self, object: Object) -> Result<u64, String> {
        let r = self.process.handles.lock().insert(object);
        r.map_err(|(e, _)| format!("a handle: {}", nt::name(e)))
    }

    /// Gives `to` a handle to the same object.
    pub fn share(&self, handle: u64, to: &Program) -> Result<u64, String> {
        let object = self.process.handles.lock().get(handle).ok_or("no such handle")?;
        to.give(object)
    }

    pub fn close(&self, handle: u64) {
        let gone = self.process.handles.lock().remove(handle);
        drop(gone);
    }

    /// One control call on the device `h`, as the system call makes it: a
    /// structure in, a structure out.
    pub fn call<I: Plain, O: Plain>(&self, h: u64, code: u32, input: &I) -> Result<O, NtStatus> {
        let mut reply = vec![0u8; size_of::<O>()];
        let n = self.ioctl(h, code, input.as_bytes(), &mut reply)?;
        assert!(n == size_of::<O>(), "{n} bytes of reply to code {code:#x}");
        Ok(O::from_bytes(&reply).expect("as long as it is"))
    }

    /// The same, of any bytes; how many came back.
    pub fn ioctl(&self, h: u64, code: u32, input: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        let object = self.process.handles.lock().get(h).ok_or(nt::INVALID_HANDLE)?;
        let Object::Gpu(device) = object else { return Err(nt::OBJECT_TYPE_MISMATCH) };
        gpu::ioctl(&device, &self.process, code, input, reply)
    }

    pub fn end(&self) -> TestResult {
        proc::terminate(&self.process, KILLED);
        proc::wait_exit(&self.process, LONG_US / 1000).map(|_| ()).ok_or_else(|| String::from("a process that never ran did not end"))
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

// --------------------------------------------------- a device to work with

/// A section made by MEMORY, which it keeps, and its words.
pub struct Memory {
    pub handle: u64,
    section: Arc<DataSection>,
    frames: Arc<[u64]>,
}

impl Memory {
    pub fn word(&self, i: usize) -> &AtomicU64 {
        let frame = self.frames[i / 512];
        // SAFETY: a frame of the section, which `section` keeps, in the
        // direct map; programs and engines write it too, hence the atomic.
        unsafe { &*((phys_to_virt(frame) as *const AtomicU64).add(i % 512)) }
    }

    pub fn get(&self, i: usize) -> u64 {
        self.word(i).load(Ordering::Acquire)
    }

    pub fn set(&self, i: usize, value: u64) {
        self.word(i).store(value, Ordering::Release);
    }

    pub fn frames(&self) -> &[u64] {
        &self.frames
    }

    pub fn bytes(&self) -> u64 {
        self.section.size
    }
}

/// A program's open device, with memory for its jobs' commands.
pub struct Client {
    pub program: Arc<Program>,
    pub handle: u64,
    commands: &'static dyn Commands,
    code: Memory,
    next: AtomicUsize,
}

/// A job's commands: where, and how long.
pub type Written = (u64, u64);

impl Client {
    pub fn new(rig: &Rig, program: &Arc<Program>) -> Result<Client, String> {
        Client::with_jobs(rig, program, 64)
    }

    /// One whose last `jobs` jobs may be on their way at a time.
    pub fn with_jobs(rig: &Rig, program: &Arc<Program>, jobs: usize) -> Result<Client, String> {
        let handle = program.open()?;
        let how = abi::OpenAdapter { id: rig.adapter, reserved: 0 };
        let adapter: abi::Adapter = program.call(handle, abi::OPEN, &how).map_err(failed("OPEN"))?;
        check!(adapter.id == rig.adapter, "adapter {} opened, not {}", adapter.id, rig.adapter);
        let code = make(program, handle, (jobs as u64 * SLOT).div_ceil(PAGE_SIZE)).map_err(failed("MEMORY for commands"))?;
        let client = Client { program: program.clone(), handle, commands: rig.commands, code, next: AtomicUsize::new(0) };
        client.bind(CODE, &client.code, 0).map_err(failed("BIND of commands"))?;
        Ok(client)
    }

    pub fn call<I: Plain, O: Plain>(&self, code: u32, input: &I) -> Result<O, NtStatus> {
        self.program.call(self.handle, code, input)
    }

    pub fn tell<I: Plain>(&self, code: u32, input: &I) -> Result<(), NtStatus> {
        self.call::<I, Nothing>(code, input).map(|_| ())
    }

    pub fn memory(&self, pages: u64) -> Result<Memory, String> {
        make(&self.program, self.handle, pages).map_err(failed("MEMORY"))
    }

    /// Binds all of `m`.
    pub fn bind(&self, address: u64, m: &Memory, flags: u32) -> Result<(), NtStatus> {
        self.tell(abi::BIND, &abi::Bind { address, size: m.bytes(), memory: m.handle, offset: 0, flags, reserved: 0 })
    }

    pub fn unbind(&self, address: u64, pages: u64) -> Result<(), NtStatus> {
        self.tell(abi::BIND, &abi::Bind { address, size: pages * PAGE_SIZE, memory: 0, offset: 0, flags: 0, reserved: 0 })
    }

    pub fn queue(&self, kind: u32) -> Result<u32, String> {
        self.call::<_, abi::QueueId>(abi::QUEUE, &abi::NewQueue { kind, priority: 0 }).map(|q| q.queue).map_err(failed("QUEUE"))
    }

    pub fn fence(&self) -> Result<u64, String> {
        self.call::<_, abi::NewHandle>(abi::FENCE, &abi::NewFence { value: 0 }).map(|n| n.handle).map_err(failed("FENCE"))
    }

    pub fn value(&self, fence: u64) -> Result<u64, String> {
        self.call(abi::VALUE, &abi::FencePoint { fence, value: 0 }).map_err(failed("VALUE"))
    }

    pub fn signal(&self, fence: u64, value: u64) -> TestResult {
        self.tell(abi::SIGNAL, &abi::FencePoint { fence, value }).map_err(failed("SIGNAL"))
    }

    pub fn state(&self) -> Result<abi::DeviceState, String> {
        self.call(abi::STATE, &Nothing).map_err(failed("STATE"))
    }

    pub fn figures(&self, adapter: u32) -> Result<abi::Figures, String> {
        self.call(abi::FIGURES, &abi::AskFigures { adapter, reserved: 0, process: self.program.pid() }).map_err(failed("FIGURES"))
    }

    /// Starts to write a job.
    pub fn job(&self) -> JobWriter<'_> {
        let slots = self.code.bytes() / SLOT;
        let slot = self.next.fetch_add(1, Ordering::Relaxed) as u64 % slots;
        JobWriter { client: self, slot, words: Vec::new() }
    }

    pub fn submit(&self, queue: u32, job: Written, waits: &[(u64, u64)], signals: &[(u64, u64)]) -> Result<(), NtStatus> {
        let mut how = abi::Submit::zeroed();
        (how.queue, how.commands, how.length) = (queue, job.0, job.1);
        (how.waits, how.signals) = (waits.len() as u32, signals.len() as u32);
        for (to, from) in how.wait.iter_mut().zip(waits).chain(how.signal.iter_mut().zip(signals)) {
            *to = abi::FencePoint { fence: from.0, value: from.1 };
        }
        self.tell(abi::SUBMIT, &how)
    }

    /// Waits for all of `points`.
    pub fn wait(&self, points: &[(u64, u64)]) -> TestResult {
        for some in points.chunks(abi::MAX_POINTS) {
            let mut how = abi::WaitPoints { count: some.len() as u32, all: 1, timeout: LONG_US as i64 * 10, ..Plain::zeroed() };
            for (to, from) in how.points.iter_mut().zip(some) {
                *to = abi::FencePoint { fence: from.0, value: from.1 };
            }
            self.call::<_, abi::Waited>(abi::WAIT, &how).map_err(failed("WAIT"))?;
        }
        Ok(())
    }

    /// Everything it needs works: a job on a queue of each kind.
    pub fn works(&self) -> TestResult {
        let m = self.memory(1)?;
        let at = DATA + (1 << 30);
        self.bind(at, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
        let fence = self.fence()?;
        for (i, kind) in KINDS.into_iter().enumerate() {
            let job = self.job().write(at + 8 * i as u64, 0x77).end();
            self.submit(self.queue(kind)?, job, &[], &[(fence, i as u64 + 1)]).map_err(failed("SUBMIT"))?;
            self.wait(&[(fence, i as u64 + 1)])?;
            check!(m.get(i) == 0x77, "a job of kind {kind} wrote {:#x}", m.get(i));
        }
        self.unbind(at, 1).map_err(failed("BIND of nothing"))?;
        self.program.close(m.handle);
        self.program.close(fence);
        Ok(())
    }
}

/// Memory made on the device `handle` of `program`.
pub fn make(program: &Program, handle: u64, pages: u64) -> Result<Memory, NtStatus> {
    make_with(program, handle, pages, 0)
}

/// The same with `MEMORY_*`.
pub fn make_with(program: &Program, handle: u64, pages: u64, flags: u32) -> Result<Memory, NtStatus> {
    let how = abi::NewMemory { size: pages * PAGE_SIZE, flags, reserved: 0 };
    let new: abi::NewHandle = program.call(handle, abi::MEMORY, &how)?;
    assert!(new.size == how.size, "{} bytes made, not {}", new.size, how.size);
    let (section, frames) = memory::memory_of(&program.process, new.handle, true)?;
    Ok(Memory { handle: new.handle, section, frames })
}

/// A job being written.
pub struct JobWriter<'a> {
    client: &'a Client,
    slot: u64,
    words: Vec<u32>,
}

impl JobWriter<'_> {
    pub fn write(mut self, to: u64, value: u64) -> Self {
        self.client.commands.write(&mut self.words, to, value);
        self
    }

    pub fn copy(mut self, to: u64, from: u64) -> Self {
        self.client.commands.copy(&mut self.words, to, from);
        self
    }

    pub fn wait(mut self, at: u64, value: u64) -> Self {
        self.client.commands.wait(&mut self.words, at, value);
        self
    }

    /// A command of the test engine's own.
    pub fn words(mut self, command: [u64; 4]) -> Self {
        self.words.extend(command.iter().flat_map(|w| [*w as u32, (*w >> 32) as u32]));
        self
    }

    pub fn hang(mut self) -> Self {
        let here = CODE + self.slot * SLOT + self.words.len() as u64 * 4;
        self.client.commands.hang(&mut self.words, here);
        self
    }

    pub fn end(mut self) -> Written {
        self.client.commands.end(&mut self.words);
        let bytes = self.words.len() as u64 * 4;
        assert!(bytes <= SLOT, "{bytes} bytes of commands");
        for (i, w) in self.words.chunks(2).enumerate() {
            let high = w.get(1).copied().unwrap_or(0);
            self.client.code.set((self.slot * SLOT / 8) as usize + i, u64::from(w[0]) | u64::from(high) << 32);
        }
        (CODE + self.slot * SLOT, bytes)
    }
}

// ------------------------------------------- the program that draws on --

/// A second program with a job on each kind of queue at any time, which
/// nothing another one does may stop.
pub struct Drawing {
    shared: Arc<(AtomicBool, AtomicU64)>,
    thread: Option<Aside>,
}

impl Drawing {
    pub fn start(rig: &Rig) -> Result<Drawing, String> {
        let shared = Arc::new((AtomicBool::new(false), AtomicU64::new(0)));
        let (told, program) = (shared.clone(), Program::new()?);
        let client = Client::new(rig, &program)?;
        let thread = aside(move || {
            let m = client.memory(1)?;
            client.bind(DATA, &m, abi::BIND_WRITE).map_err(failed("BIND"))?;
            let queues = [client.queue(KINDS[0])?, client.queue(KINDS[1])?, client.queue(KINDS[2])?];
            let fences = [client.fence()?, client.fence()?, client.fence()?];
            let mut n = 0;
            while !told.0.load(Ordering::Acquire) {
                n += 1;
                for (i, q) in queues.into_iter().enumerate() {
                    let job = client.job().write(DATA + 8 * i as u64, n).end();
                    client.submit(q, job, &[], &[(fences[i], n)]).map_err(failed("who draws on: SUBMIT"))?;
                }
                client.wait(&fences.map(|f| (f, n)))?;
                let state = client.state()?;
                check!(state.state == abi::DEVICE_WELL, "who draws on lost its device: {state:?}", state = (state.state, state.queue, state.address));
                check!((0..3).all(|i| m.get(i) == n), "round {n} drew {:?}", [m.get(0), m.get(1), m.get(2)]);
                told.1.store(n, Ordering::Release);
            }
            Ok(())
        });
        let drawing = Drawing { shared, thread: Some(thread) };
        drawing.goes_on()?;
        Ok(drawing)
    }

    /// It has drawn since.
    pub fn goes_on(&self) -> TestResult {
        let before = self.shared.1.load(Ordering::Acquire);
        let failed = || self.thread.as_ref().is_some_and(|t| t.result.lock().is_some());
        soon("who draws on, to draw", || self.shared.1.load(Ordering::Acquire) >= before + 3 || failed())?;
        check!(!failed(), "who draws on stopped");
        Ok(())
    }

    pub fn stop(mut self) -> TestResult {
        self.shared.0.store(true, Ordering::Release);
        self.thread.take().map_or(Ok(()), Aside::join)
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        self.shared.0.store(true, Ordering::Release);
        if let Some(Err(e)) = self.thread.take().map(Aside::join) {
            kprintln!("  who drew on: {e}");
        }
    }
}
