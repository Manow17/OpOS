//! A program that never runs, with a device of the software adapter and
//! windows: the tests make its calls.

use super::super::gpu::rig::{Memory, Nothing, Program, failed, make, make_with, soon};
use super::{TestResult, check};
use crate::gpu::{abi, adapter, chain};
use crate::gui::queue;
use crate::gui::wm::{self, Lookup, WM, WS_POPUP, WS_VISIBLE};
use crate::mm::PAGE_SIZE;
use crate::ntstatus::NtStatus;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_winabi::plain::Plain;
use opos_winabi::user;

/// Threads that made windows (numbers no thread has).
static MAKERS: AtomicU64 = AtomicU64::new(0xC4A1_0000_0000);

pub struct Stage {
    pub program: Arc<Program>,
    pub device: u64,
}

/// A window of a stage's program; it goes with this.
pub struct Window {
    pub handle: u64,
    maker: u64,
}

impl Drop for Window {
    fn drop(&mut self) {
        wm::thread_ending(self.maker);
    }
}

/// A chain, with all its pictures in one section.
pub struct Presenter {
    program: Arc<Program>,
    pub device: u64,
    pub how: abi::NewChain,
    pub chain: u32,
    pub released: u64,
    pub memory: Memory,
}

/// A present of `serial` as programs make them: in turn, everything drawn.
pub fn present(chain: u32, serial: u64, interval: u32, ready: (u64, u64)) -> abi::Present {
    let mut p = abi::Present::zeroed();
    (p.chain, p.serial, p.interval) = (chain, serial, interval);
    p.buffer = (serial % 3) as u32;
    p.ready = abi::FencePoint { fence: ready.0, value: ready.1 };
    p
}

impl Stage {
    pub fn new() -> Result<Stage, String> {
        Stage::of(Program::new()?)
    }

    pub fn of(program: Arc<Program>) -> Result<Stage, String> {
        let device = Stage::open(&program)?;
        Ok(Stage { program, device })
    }

    /// Another device of the program.
    pub fn open(program: &Program) -> Result<u64, String> {
        let all = adapter::list();
        let software = all.list[..all.count as usize].iter().find(|a| a.kind == abi::KIND_SOFTWARE).ok_or("no software adapter")?;
        let device = program.open()?;
        program.call::<_, abi::Adapter>(device, abi::OPEN, &abi::OpenAdapter { id: software.id, reserved: 0 }).map_err(failed("OPEN"))?;
        Ok(device)
    }

    pub fn window(&self) -> Result<Window, String> {
        self.window_in(0)
    }

    /// A visible window, inside `parent` or (0) on the desktop.
    pub fn window_in(&self, parent: u64) -> Result<Window, String> {
        let maker = MAKERS.fetch_add(1, Ordering::Relaxed);
        let pid = self.program.pid();
        let name: Vec<u16> = "ChainTest".encode_utf16().collect();
        let mut m = WM.lock();
        // (It is there from the second window on.)
        let _ = m.register_class(pid, &user::ClassInfo { instance: 1, ..Default::default() }, &name);
        let mut how = user::CreateParams { style: if parent == 0 { WS_POPUP } else { wm::WS_CHILD }, x: 10, y: 10, cx: 64, cy: 48, parent, ..Default::default() };
        m.create(&mut how, &Lookup { name: Some(&name), atom: 0, instance: 1, pid }, &queue::new_queue(maker, pid)).map_err(failed("a window"))?;
        if let Some(w) = m.get_mut(how.hwnd) {
            w.style |= WS_VISIBLE;
        }
        m.sync(how.hwnd as u32);
        Ok(Window { handle: how.hwnd, maker })
    }

    pub fn call<I: Plain, O: Plain>(&self, code: u32, input: &I) -> Result<O, NtStatus> {
        self.program.call(self.device, code, input)
    }

    pub fn tell<I: Plain>(&self, code: u32, input: &I) -> Result<(), NtStatus> {
        self.call::<I, Nothing>(code, input).map(|_| ())
    }

    pub fn fence(&self) -> Result<u64, String> {
        self.call::<_, abi::NewHandle>(abi::FENCE, &abi::NewFence { value: 0 }).map(|n| n.handle).map_err(failed("FENCE"))
    }

    pub fn signal(&self, fence: u64, value: u64) -> TestResult {
        self.tell(abi::SIGNAL, &abi::FencePoint { fence, value }).map_err(failed("SIGNAL"))
    }

    /// What a chain of three pictures of 64 by 48 is made of.
    pub fn asks(&self, window: &Window) -> Result<(abi::NewChain, Memory), String> {
        let memory = make(&self.program, self.device, 9).map_err(failed("MEMORY"))?;
        let mut how = abi::NewChain::zeroed();
        (how.window, how.width, how.height, how.stride, how.format, how.buffers) = (window.handle, 64, 48, 256, 87, 3);
        for i in 0..3 {
            (how.memory[i], how.offset[i]) = (memory.handle, i as u64 * 3 * PAGE_SIZE);
        }
        how.released = self.fence()?;
        Ok((how, memory))
    }

    /// A chain of three pictures of `size` that a screen can show.
    pub fn large(&self, window: &Window, size: [u32; 2]) -> Result<Presenter, String> {
        let stride = (4 * size[0]).next_multiple_of(64);
        let pages = (u64::from(stride) * u64::from(size[1])).div_ceil(PAGE_SIZE);
        let memory = make_with(&self.program, self.device, 3 * pages, abi::MEMORY_SCREEN).map_err(failed("MEMORY"))?;
        let mut how = abi::NewChain::zeroed();
        (how.window, how.width, how.height, how.stride, how.format, how.buffers) = (window.handle, size[0], size[1], stride, 88, 3);
        for i in 0..3 {
            (how.memory[i], how.offset[i]) = (memory.handle, i as u64 * pages * PAGE_SIZE);
        }
        how.released = self.fence()?;
        let new: abi::ChainId = self.call(abi::CHAIN, &how).map_err(failed("CHAIN"))?;
        Ok(Presenter { program: self.program.clone(), device: self.device, how, chain: new.chain, released: how.released, memory })
    }

    pub fn chain(&self, window: &Window) -> Result<Presenter, String> {
        let (how, memory) = self.asks(window)?;
        let new: abi::ChainId = self.call(abi::CHAIN, &how).map_err(failed("CHAIN"))?;
        Ok(Presenter { program: self.program.clone(), device: self.device, how, chain: new.chain, released: how.released, memory })
    }
}

impl Presenter {
    /// Fills the picture of present `serial` with one colour.
    pub fn paint(&self, serial: u64, color: u32) {
        let from = self.how.offset[(serial % 3) as usize] / 8;
        let words = u64::from(self.how.stride) * u64::from(self.how.height) / 8;
        (from..from + words).for_each(|i| self.memory.set(i as usize, u64::from(color) << 32 | u64::from(color)));
    }

    /// Presents picture `serial`, ready at the point.
    pub fn present(&self, serial: u64, interval: u32, ready: (u64, u64)) -> Result<(), NtStatus> {
        self.tell(&present(self.chain, serial, interval, ready))
    }

    pub fn tell(&self, how: &abi::Present) -> Result<(), NtStatus> {
        self.program.call::<_, Nothing>(self.device, abi::PRESENT, how).map(|_| ())
    }

    /// The serial up to which pictures are the program's again.
    pub fn freed(&self) -> u64 {
        self.program.call(self.device, abi::VALUE, &abi::FencePoint { fence: self.released, value: 0 }).unwrap_or(u64::MAX)
    }

    pub fn frees(&self, serial: u64) -> TestResult {
        soon(&alloc::format!("released at {serial}"), || self.freed() == serial).map_err(|e| alloc::format!("{e} (it is at {})", self.freed()))
    }
}

/// A program that has the display, as far as chains know, until this goes.
pub struct Compositor(pub Stage);

impl Compositor {
    pub fn new() -> Result<Compositor, String> {
        let stage = Stage::new()?;
        chain::STAND_IN.store(stage.program.pid(), Ordering::Release);
        Ok(Compositor(stage))
    }

    pub fn shown(&self, window: &Window) -> Result<abi::Shown, String> {
        self.0.call(abi::SHOWN, &abi::AskChain { window: window.handle }).map_err(failed("SHOWN"))
    }

    pub fn release(&self, chain: u32, serial: u64) -> Result<(), NtStatus> {
        self.0.tell(abi::RELEASE, &abi::Release { chain, reserved: 0, serial })
    }

    /// Has the screen show the picture itself.
    pub fn scan(&self, s: &abi::Shown, rects: &[[i32; 4]]) -> Result<(), NtStatus> {
        let mut how = abi::Scan::zeroed();
        (how.chain, how.buffer, how.serial, how.count) = (s.chain, s.buffer, s.serial, rects.len() as u32);
        how.damage[..rects.len()].copy_from_slice(rects);
        self.0.tell(abi::SCAN, &how)
    }

    pub fn look(&self, chain: u32, buffer: u32) -> Result<abi::NewHandle, NtStatus> {
        self.0.call(abi::LOOK, &abi::Look { chain, buffer })
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        chain::STAND_IN.store(0, Ordering::Release);
    }
}

/// Runs `f` twice; it must leave no chain, device, section or page.
pub fn leaves_nothing(mut f: impl FnMut() -> TestResult) -> TestResult {
    super::super::gpu::rig::leaves_nothing(|| {
        f()?;
        soon("no chain left", || chain::count() == 0)
    })?;
    check!(chain::STAND_IN.load(Ordering::Acquire) == 0);
    Ok(())
}
