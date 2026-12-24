//! Intel's Xe-LP graphics: `opos-xe` joined to PCI, interrupts and threads
//! (Phase 8 piece 20). What the chip is told is `opos-xe`'s; here is who
//! calls it, and when.
//!
//! * **Which chip:** one whose family Intel documents, as `gpu::choice` says;
//!   a relative only with `opos.gpu=try`. Any other is not touched, not even
//!   read. With `opos.xe=model`, in a kernel with the feature `xe-model`, a
//!   model takes the place of any chip ([`model`]).
//! * **One lock** around every call of `opos-xe`, with interrupts off. What
//!   has to wait for the engines (memory taken away, a queue's end, a reset)
//!   asks under it, lets go of it, sleeps and asks again.
//! * **The interrupt** only notes what the chip told and wakes the driver's
//!   thread. It gives ends to the kernel with no spinlock held; `telling`
//!   keeps them in order when the end of a queue or a reset does the same.
//!
//! None of it has run on a chip.

use super::pci::{self, Bar, Function};
use super::xe_display;
use crate::gpu::{self, Choice, Done, Engine, Job, Outcome, Queue, Space, abi, memory};
use crate::mm::{PAGE_SIZE, phys_to_virt};
use crate::ntstatus::{self, NtStatus};
use crate::sched::{self, Mutex, WaitQueue};
use crate::sync::SpinLock;
use crate::{fwcfg, irq, time};
use alloc::collections::BTreeMap;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_gputypes::Error;
use opos_winabi::plain::Plain;
use opos_xe::{Frames, GlobalTable, Mmio, Ticket, Xe, XeFault, is_proven};

const INTEL: u16 = 0x8086;
/// PCI's class of what drives a screen.
const DISPLAY: u8 = 0x03;
const MSI: u8 = 0x05;
/// Registers and the global table (Intel's volume 13, "GTTMMADR").
const REGISTERS: u64 = 16 << 20;
const ADDRESS_BITS: u32 = 48;
/// Like the kernel's other service threads.
const PRIORITY: u8 = 16;
/// Between two looks at whether the engines have got somewhere.
const LOOK_US: u64 = 50;
/// Pages bound or taken away under one hold of the lock.
const AT_ONCE: usize = 1024;

/// Finds the chip and starts it, as `gpu::choice` says; with `opos.xe=model`
/// (and the feature `xe-model`) the model takes the chip's place.
pub fn init() {
    let choice = gpu::choice();
    if choice == Choice::Off {
        return;
    }
    match fwcfg::value("opos.xe") {
        None => {}
        Some("model") => return model::init(),
        Some(other) => kwarn!("Xe: opos.xe={} is not model", other),
    }
    for f in pci::functions().iter().filter(|f| f.vendor == INTEL && f.class == DISPLAY) {
        if !is_wanted(f.device, choice) {
            if is_proven(f.device.into()).is_some() {
                kprintln!("  Xe        {:04x} is only taken for a relative of a documented chip: not used (opos.gpu=try)", f.device);
            }
            continue;
        }
        match start(f) {
            Ok(id) => return kok!("Xe: {} is adapter {}", name(f.device), id),
            Err(e) => kwarn!("Xe: {} is not used: {}", name(f.device), e),
        }
    }
}

/// Whether a chip of Intel's with this number is started.
pub fn is_wanted(device: u16, choice: Choice) -> bool {
    match is_proven(u32::from(device)) {
        Some(true) => choice != Choice::Off,
        Some(false) => choice == Choice::Try,
        None => false,
    }
}

fn name(device: u16) -> &'static str {
    match device {
        0x4C8A => "Intel UHD Graphics 750",
        0x4C8B => "Intel UHD Graphics 730",
        0x4C90 => "Intel UHD Graphics P750",
        0xA780 => "Intel UHD Graphics 770",
        _ => "Intel UHD Graphics",
    }
}

/// Starts the chip; the adapter's id.
fn start(f: &Function) -> Result<u32, &'static str> {
    if f.capability(MSI).is_none() {
        return Err("it has no message-signalled interrupts");
    }
    f.enable_decode();
    let (at, size) = f.map_bar(0).ok_or("it has no registers")?;
    if size < REGISTERS {
        return Err("its registers are not of the size the manual gives");
    }
    let Some(Bar::Memory { base: aperture, .. }) = f.bars.get(2) else { return Err("it has no aperture") };
    // The firmware's picture may need what is on already.
    f.set_bus_master(true);
    let mmio = Arc::new(Registers(at));
    let table = GlobalTable::over(mmio.clone());
    let xe = Xe::start(mmio.clone(), Arc::new(Memory), table.clone(), f.device.into(), f.revision.into());
    // The screen does not need the engine.
    let chip = xe_display::Chip { mmio, table, frames: Arc::new(Memory), aperture: Some(*aperture), alone: xe.is_err() };
    let screen = xe_display::find(chip).inspect_err(|e| kwarn!("Xe: the screen stays the firmware's: {}", e)).is_ok();
    let xe = match xe {
        Ok(xe) => xe,
        Err(e) => {
            if screen && let Some(message) = irq::allocate(|_| xe_display::interrupt(), 0) {
                f.enable_msi(message);
                xe_display::take();
            }
            return Err(what(e));
        }
    };
    let driver = Driver::new(xe, f.device, f.revision);
    // For the handler, which outlives everything.
    let Some(message) = irq::allocate(on_interrupt, Arc::into_raw(driver.clone()) as usize) else {
        return Err("no free interrupt vector");
    };
    f.enable_msi(message);
    // One that came before there was a vector is not sent again.
    driver.interrupt();
    if screen {
        xe_display::take();
    }
    Ok(gpu::add(driver))
}

fn what(e: Error) -> &'static str {
    match e {
        Error::NoMemory => "no memory",
        Error::Lost => "it does not answer",
        Error::Invalid(what) => what,
        _ => "it is not what the manual describes",
    }
}

fn on_interrupt(context: usize) {
    // SAFETY: `start` gave a driver's address and never takes it back.
    unsafe { &*(context as *const Driver) }.interrupt();
}

// --------------------------------------------- what `opos-xe` stands on --

/// The chip's registers, mapped uncached.
struct Registers(u64);

impl Mmio for Registers {
    fn read(&self, reg: u32) -> u32 {
        assert!(u64::from(reg) < REGISTERS && reg % 4 == 0);
        // SAFETY: a register inside the mapped BAR.
        unsafe { ((self.0 + u64::from(reg)) as *const u32).read_volatile() }
    }

    fn write(&self, reg: u32, value: u32) {
        assert!(u64::from(reg) < REGISTERS && reg % 4 == 0);
        // SAFETY: as above.
        unsafe { ((self.0 + u64::from(reg)) as *mut u32).write_volatile(value) }
    }
}

/// Ordinary memory, counted like page tables.
struct Memory;

impl Frames for Memory {
    fn take(&self) -> Option<u64> {
        memory::map_table().ok()
    }

    fn give(&self, frame: u64) {
        memory::unmap_table(frame);
    }

    fn read(&self, address: u64) -> u64 {
        // SAFETY: a page of `take`'s, in the direct map; aligned.
        unsafe { (phys_to_virt(address) as *const u64).read_volatile() }
    }

    fn write(&self, address: u64, value: u64) {
        // SAFETY: as above.
        unsafe { (phys_to_virt(address) as *mut u64).write_volatile(value) }
    }

    fn flush(&self, address: u64, bytes: u64) {
        const LINE: u64 = 64;
        let mut at = address & !(LINE - 1);
        while at < address + bytes {
            // SAFETY: writes a line of the direct map back; changes nothing.
            unsafe { core::arch::asm!("clflush [{}]", in(reg) phys_to_virt(at), options(nostack, preserves_flags)) };
            at += LINE;
        }
        // SAFETY: a fence.
        unsafe { core::arch::asm!("mfence", options(nostack, preserves_flags)) };
    }

    fn now(&self) -> u64 {
        time::now_100ns()
    }
}

// ------------------------------------------------------------- the engine --

pub struct Driver {
    me: Weak<Driver>,
    device: u16,
    revision: u8,
    xe: SpinLock<Arc<Xe>>,
    /// The same, for the interrupt, which takes no lock.
    told: Arc<Xe>,
    /// Who is told of a queue's ends.
    queues: SpinLock<BTreeMap<u32, Arc<dyn Done>>>,
    /// Held from taking ends to having told them. Taken before `xe`.
    telling: Mutex<()>,
    there: AtomicBool,
    wake: WaitQueue,
}

impl Driver {
    fn new(xe: Arc<Xe>, device: u16, revision: u8) -> Arc<Driver> {
        let driver = Arc::new_cyclic(|me| Driver {
            me: me.clone(),
            device,
            revision,
            told: xe.clone(),
            xe: SpinLock::new(xe),
            queues: SpinLock::new(BTreeMap::new()),
            telling: Mutex::new(()),
            there: AtomicBool::new(false),
            wake: WaitQueue::new(),
        });
        let serving = driver.clone();
        sched::spawn_with("gpu-xe", PRIORITY, None, move || serving.serve());
        driver
    }

    /// From the chip's interrupt.
    fn interrupt(&self) {
        xe_display::interrupt();
        if self.told.interrupt() {
            self.there.store(true, Ordering::Release);
            self.wake.wake_all();
        }
    }

    /// The driver's thread.
    fn serve(&self) {
        loop {
            let again = self.xe.lock().again().map(ticks_at);
            self.wake.wait_timeout(|| self.there.swap(false, Ordering::AcqRel), again, || false);
            self.tell();
        }
    }

    /// Tells the kernel of the jobs that have ended.
    fn tell(&self) {
        let _telling = self.telling.lock();
        let mut ends = Vec::new();
        self.xe.lock().work(&mut |queue, serial, how| ends.push((queue, serial, how)));
        for (queue, serial, how) in ends {
            let done = self.queues.lock().get(&queue).cloned();
            if let Some(done) = done {
                done.done(serial, outcome(how));
            }
        }
    }

    /// No engine has the queue any more, and its jobs have ended.
    fn end(&self, queue: u32) {
        let ticket = self.xe.lock().ask_kill(queue);
        let _ = self.settle(ticket);
        self.tell();
        let done = self.queues.lock().remove(&queue);
        drop(done); // with no lock held
    }

    /// Waits until the engines have done what was asked for, which
    /// `opos-xe` never lets take long.
    fn settle(&self, ticket: Ticket) -> Result<(), Error> {
        loop {
            let settled = self.xe.lock().settled(&ticket);
            if let Some(how) = settled {
                // It may have seen ends that no interrupt tells of any more.
                self.there.store(true, Ordering::Release);
                self.wake.wake_all();
                return how;
            }
            sched::sleep_us(LOOK_US);
        }
    }
}

fn outcome(how: Result<(), XeFault>) -> Outcome {
    match how {
        Ok(()) => Outcome::Done,
        Err(XeFault::Page(address)) => Outcome::Fault { address },
        Err(XeFault::Hung) => Outcome::Hung,
        Err(XeFault::Killed) => Outcome::Killed,
    }
}

fn status(e: Error) -> NtStatus {
    match e {
        Error::NoMemory => ntstatus::NO_MEMORY,
        Error::Lost => ntstatus::DEVICE_REMOVED,
        _ => ntstatus::INVALID_PARAMETER,
    }
}

/// The TSC's value at a time of [`Frames::now`].
fn ticks_at(when: u64) -> u64 {
    let left = when.saturating_sub(time::now_100ns());
    crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(left.div_ceil(10)))
}

/// The driver as the kernel holds it.
impl Engine for Driver {
    fn adapter(&self) -> abi::Adapter {
        let figures = self.told.figures();
        let mut a = abi::Adapter::zeroed();
        a.kind = abi::KIND_XE;
        a.vendor = INTEL.into();
        a.device = self.device.into();
        a.revision = self.revision.into();
        a.flags = abi::ADAPTER_CACHED | if xe_display::get().is_some() { abi::ADAPTER_SCREEN } else { 0 };
        a.queues = [1; 3];
        a.units = figures.units;
        a.timer = figures.timer;
        a.address_bits = ADDRESS_BITS;
        a.unproven = (is_proven(self.device.into()) != Some(true)).into();
        // (Shorter than the field, which ends with 0.)
        for (to, unit) in a.name.iter_mut().zip(name(self.device).encode_utf16()) {
            *to = unit;
        }
        a
    }

    fn space(&self) -> Result<Arc<dyn Space>, NtStatus> {
        let driver = self.me.upgrade().ok_or(ntstatus::DEVICE_REMOVED)?;
        let id = self.xe.lock().space().map_err(status)?;
        let space = Arc::new(XeSpace { driver, id });
        SPACES.lock().push(Arc::downgrade(&space));
        Ok(space)
    }

    fn queue(&self, kind: u32, priority: u32, space: Arc<dyn Space>, done: Arc<dyn Done>) -> Result<Arc<dyn Queue>, NtStatus> {
        let space = XeSpace::of(&space).ok_or(ntstatus::INVALID_PARAMETER)?;
        let id = self.xe.lock().queue(space.id, kind == abi::QUEUE_COPY, priority != 0).map_err(status)?;
        self.queues.lock().insert(id, done);
        Ok(Arc::new(XeQueue { space, id, killed: AtomicBool::new(false) }))
    }

    fn busy(&self) -> [u64; 3] {
        let [render, copy] = self.xe.lock().busy();
        [render, 0, copy]
    }

    fn reset(&self) -> Result<(), NtStatus> {
        let ticket = self.xe.lock().ask_reset();
        let how = self.settle(ticket);
        self.tell();
        how.map_err(status)
    }
}

/// A device's addresses.
struct XeSpace {
    driver: Arc<Driver>,
    id: u32,
}

/// Those there are: how the engine knows its own behind a `dyn Space`.
static SPACES: SpinLock<Vec<Weak<XeSpace>>> = SpinLock::new(Vec::new());

impl XeSpace {
    fn of(space: &Arc<dyn Space>) -> Option<Arc<XeSpace>> {
        let same = |s: &&Weak<XeSpace>| core::ptr::addr_eq(s.as_ptr(), Arc::as_ptr(space));
        SPACES.lock().iter().find(same).and_then(Weak::upgrade)
    }
}

impl Space for XeSpace {
    fn bind(&self, address: u64, frames: &[u64], flags: u32) -> Result<(), NtStatus> {
        for (i, some) in frames.chunks(AT_ONCE).enumerate() {
            let first = i * AT_ONCE;
            let bound = self.driver.xe.lock().bind(self.id, address + first as u64 * PAGE_SIZE, some, flags);
            if let Err(e) = bound {
                // An engine may have run into the first of them.
                self.unbind(address, (first + some.len()) as u64);
                return Err(status(e));
            }
        }
        Ok(())
    }

    fn unbind(&self, address: u64, pages: u64) {
        let mut ticket = None;
        for first in (0..pages).step_by(AT_ONCE) {
            let some = (pages - first).min(AT_ONCE as u64);
            ticket = Some(self.driver.xe.lock().ask_unbind(self.id, address + first * PAGE_SIZE, some));
        }
        // The last one asked for is done after all others.
        if let Some(ticket) = ticket {
            let _ = self.driver.settle(ticket);
        }
    }
}

impl Drop for XeSpace {
    fn drop(&mut self) {
        SPACES.lock().retain(|s| !core::ptr::eq(s.as_ptr(), self));
        // No queue is left that runs in it.
        self.driver.xe.lock().free_space(self.id);
    }
}

struct XeQueue {
    space: Arc<XeSpace>,
    id: u32,
    killed: AtomicBool,
}

impl Queue for XeQueue {
    fn room(&self) -> u32 {
        self.space.driver.xe.lock().room(self.id) as u32
    }

    fn begun(&self) -> u64 {
        self.space.driver.xe.lock().begun(self.id)
    }

    fn submit(&self, job: Job) -> Result<(), NtStatus> {
        let xe = self.space.driver.xe.lock();
        if xe.room(self.id) == 0 && !self.killed.load(Ordering::Acquire) {
            return Err(ntstatus::DEVICE_NOT_READY);
        }
        xe.submit(self.id, job.serial, job.commands, job.length).map_err(status)
    }

    fn kill(&self) {
        if !self.killed.swap(true, Ordering::AcqRel) {
            self.space.driver.end(self.id);
        }
    }
}

impl Drop for XeQueue {
    /// One of an adapter that was given up is not killed; its memory is not
    /// to be lost with it.
    fn drop(&mut self) {
        if !self.killed.load(Ordering::Acquire) {
            let (space, id) = (self.space.clone(), self.id);
            gpu::later(alloc::boxed::Box::new(move || space.driver.end(id)));
        }
    }
}

// --------------------------------------------------------------- a model --

#[cfg(not(feature = "xe-model"))]
pub mod model {
    pub fn init() {
        kwarn!("Xe: this kernel was built without the model");
    }

    pub fn broken() -> Option<alloc::string::String> {
        None
    }
}

/// The driver on a model of the chip, which a thread and the driver's own
/// waiting set going.
#[cfg(feature = "xe-model")]
pub mod model {
    use super::*;
    use crate::sync::SetOnce;
    use alloc::format;
    use alloc::string::String;
    use opos_xe_model::Model;

    /// A UHD Graphics 750.
    const DEVICE: u16 = 0x4C8A;
    /// The most time it goes on at once (100 ns).
    const STEP: u64 = 1000;
    const IDLE_US: u64 = 10_000;
    /// What its firmware lit.
    const LIT: (u32, u32) = (1024, 768);

    static MODEL: SetOnce<Arc<Modelled>> = SetOnce::new();

    /// The model itself, for the tests.
    pub fn ask<R>(what: impl FnOnce(&Model) -> R) -> Option<R> {
        let m = MODEL.get()?;
        let _then = m.then.lock();
        Some(what(&m.model))
    }

    /// Where the manual tells of faults, which jobs may meet.
    const FAULTS: &str = "6:26";
    /// The first of the manual's rules that was broken.
    static BROKEN: SpinLock<Option<String>> = SpinLock::new(None);

    pub fn broken() -> Option<String> {
        BROKEN.lock().clone()
    }

    struct Modelled {
        model: Arc<Model>,
        /// Held in each of its calls: the time it has got to.
        then: SpinLock<u64>,
        written: AtomicBool,
        wake: WaitQueue,
    }

    impl Modelled {
        /// Lets it go on; whether its interrupt is up.
        fn step(&self) -> bool {
            let mut then = self.then.lock();
            let now = time::now_100ns();
            self.model.step(now.saturating_sub(*then).clamp(1, STEP), &mut |_| {});
            *then = now;
            self.model.irq()
        }
    }

    /// The registers, as the driver sees them.
    struct Side(Arc<Modelled>);

    impl Mmio for Side {
        fn read(&self, reg: u32) -> u32 {
            let _then = self.0.then.lock();
            self.0.model.read(reg)
        }

        fn write(&self, reg: u32, value: u32) {
            {
                let _then = self.0.then.lock();
                self.0.model.write(reg, value);
            }
            if !self.0.written.swap(true, Ordering::AcqRel) {
                self.0.wake.wake_all();
            }
        }
    }

    /// The driver's memory: it looks at the clock where it waits.
    struct Waiting(Arc<Modelled>);

    impl Frames for Waiting {
        fn take(&self) -> Option<u64> {
            Memory.take()
        }
        fn give(&self, frame: u64) {
            Memory.give(frame);
        }
        fn read(&self, address: u64) -> u64 {
            Memory.read(address)
        }
        fn write(&self, address: u64, value: u64) {
            Memory.write(address, value);
        }
        fn flush(&self, address: u64, bytes: u64) {
            Memory.flush(address, bytes);
        }
        fn now(&self) -> u64 {
            self.0.step();
            Memory.now()
        }
    }

    pub fn init() {
        let m = Arc::new(Modelled { model: Model::new(Arc::new(Memory), DEVICE.into(), Some(LIT)), then: SpinLock::new(time::now_100ns()), written: AtomicBool::new(false), wake: WaitQueue::new() });
        MODEL.get_or_set(|| m.clone());
        let side = Arc::new(Side(m.clone()));
        let table = GlobalTable::over(side.clone());
        let xe = Xe::start(side.clone(), Arc::new(Waiting(m.clone())), table.clone(), DEVICE.into(), 0);
        // (The tests put it in use: the PC has another screen.)
        let chip = xe_display::Chip { mmio: side, table, frames: Arc::new(Waiting(m.clone())), aperture: None, alone: xe.is_err() };
        if let Err(e) = xe_display::find(chip) {
            kwarn!("Xe: the model's screen is not used: {}", e);
        }
        match xe {
            Ok(xe) => {
                let driver = Driver::new(xe, DEVICE, 0);
                let its = driver.clone();
                sched::spawn_with("gpu-xe-model", PRIORITY, None, move || run(&m, &its));
                kok!("Xe: the model is adapter {}", gpu::add(driver));
            }
            Err(e) => {
                kwarn!("Xe: the model is not used: {}", what(e));
                // Its screen may be.
                sched::spawn_with("gpu-xe-model", PRIORITY, None, move || {
                    loop {
                        if m.step() {
                            xe_display::interrupt();
                        }
                        sched::sleep_ms(1);
                    }
                });
            }
        }
    }

    fn run(m: &Modelled, driver: &Driver) {
        loop {
            if m.step() {
                driver.interrupt();
            }
            if let Some(b) = m.model.breaches().into_iter().find(|b| b.place != FAULTS) {
                let what = format!("{b:#x?}");
                BROKEN.lock().get_or_insert(what);
            }
            if driver.xe.lock().idle() {
                let until = crate::arch::cpu::rdtsc() + time::us_to_ticks(IDLE_US);
                m.wake.wait_timeout(|| m.written.swap(false, Ordering::AcqRel), Some(until), || false);
            } else {
                sched::sleep_us(LOOK_US);
            }
        }
    }
}
