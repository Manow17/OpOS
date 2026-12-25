//! The kernel's GPU device (`\Device\Gpu`, interface D) as a [`System`].

use super::section::{self, Handle, check};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::backend::{Crew, Point, System};
use opos_gputypes::{Error, Memory};
use opos_winabi::gpu as abi;
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
}

const STATUS_TIMEOUT: i32 = 0x102;

/// OBJECT_ATTRIBUTES.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

impl Handle {
    /// A handle on the GPU device. Not a synchronous one, so that a call
    /// that waits holds up no other.
    fn gpu() -> Result<Handle, Error> {
        let path: Vec<u16> = abi::GPU.encode_utf16().collect();
        let bytes = (path.len() * 2) as u16;
        let name = UnicodeString { length: bytes, maximum: bytes, buffer: path.as_ptr() };
        // OBJ_CASE_INSENSITIVE, not inherited.
        let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, security: 0, qos: 0 };
        let (mut handle, mut iosb) = (0, [0; 2]);
        // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
        // SAFETY: our structures, alive during the call.
        check(unsafe { NtCreateFile(&mut handle, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, core::ptr::null(), 0) })?;
        Ok(Handle(handle))
    }

    /// A control code; the lengths are exactly the structures'.
    fn control(&self, code: u32, inp: &[u8], out: &mut [u8]) -> Result<i32, Error> {
        let mut iosb = [0; 2];
        // SAFETY: our buffers, with their lengths. The device's codes are
        // synchronous whatever the handle.
        check(unsafe { NtDeviceIoControlFile(self.0, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) })
    }

    fn tell(&self, code: u32, inp: &impl Plain) -> Result<(), Error> {
        self.control(code, inp.as_bytes(), &mut []).map(|_| ())
    }

    fn ask<O: Plain>(&self, code: u32, inp: &[u8]) -> Result<O, Error> {
        let mut out = O::zeroed();
        self.control(code, inp, out.as_bytes_mut())?;
        Ok(out)
    }
}

fn listed(gpu: &Handle) -> Result<Vec<abi::Adapter>, Error> {
    let all: abi::Adapters = gpu.ask(abi::ADAPTERS, &[])?;
    Ok(all.list.into_iter().take(all.count as usize).collect())
}

pub fn adapters() -> Vec<abi::Adapter> {
    Handle::gpu().and_then(|gpu| listed(&gpu)).unwrap_or_default()
}

/// A device of this process on an adapter.
pub struct Kernel {
    device: Handle,
    /// Threads for the software GPU, as many as there are processors.
    crew: Arc<dyn Crew>,
}

pub fn open(adapter: u32) -> Result<(Arc<dyn System>, abi::Adapter), Error> {
    let device = Handle::gpu()?;
    let adapter: abi::Adapter = device.ask(abi::OPEN, abi::OpenAdapter { id: adapter, reserved: 0 }.as_bytes())?;
    let crew = if adapter.kind == abi::KIND_SOFTWARE { opos_crew::shared(adapter.units as usize) } else { opos_crew::alone() };
    Ok((Arc::new(Kernel { device, crew }), adapter))
}

/// The points in the form the kernel takes.
fn points(from: &[Point]) -> Result<(u32, [abi::FencePoint; abi::MAX_POINTS]), Error> {
    let mut all = [abi::FencePoint { fence: 0, value: 0 }; abi::MAX_POINTS];
    let used = all.get_mut(..from.len()).ok_or(Error::Invalid("more fence points than one call takes"))?;
    for (to, p) in used.iter_mut().zip(from) {
        *to = abi::FencePoint { fence: p.fence, value: p.value };
    }
    Ok((from.len() as u32, all))
}

impl System for Kernel {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error> {
        let made: abi::NewHandle = self.device.ask(abi::MEMORY, abi::NewMemory { size, flags, reserved: 0 }.as_bytes())?;
        section::map(Handle(made.handle as usize), made.size, true)
    }

    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error> {
        section::import(section, size, write)
    }

    fn free(&self, memory: &Memory) {
        section::free(memory);
    }

    fn bind(&self, memory: &Memory, address: u64, flags: u32) -> Result<(), Error> {
        self.device.tell(abi::BIND, &abi::Bind { address, size: memory.size, memory: memory.handle, offset: 0, flags, reserved: 0 })
    }

    fn unbind(&self, address: u64, size: u64) {
        // It can only fail on a lost device, whose addresses are gone.
        _ = self.device.tell(abi::BIND, &abi::Bind { address, size, memory: 0, offset: 0, flags: 0, reserved: 0 });
    }

    fn queue(&self, kind: u32) -> Result<u32, Error> {
        let made: abi::QueueId = self.device.ask(abi::QUEUE, abi::NewQueue { kind, priority: 0 }.as_bytes())?;
        Ok(made.queue)
    }

    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        let ((waits, wait), (signals, signal)) = (points(wait)?, points(signal)?);
        self.device.tell(abi::SUBMIT, &abi::Submit { queue, waits, signals, reserved: 0, commands, length, wait, signal })
    }

    fn fence(&self, value: u64) -> Result<u64, Error> {
        let made: abi::NewHandle = self.device.ask(abi::FENCE, abi::NewFence { value }.as_bytes())?;
        Ok(made.handle)
    }

    fn close_fence(&self, fence: u64) {
        drop(Handle(fence as usize));
    }

    fn value(&self, fence: u64) -> u64 {
        self.device.ask(abi::VALUE, abi::FencePoint { fence, value: 0 }.as_bytes()).unwrap_or(0)
    }

    fn signal(&self, point: Point) -> Result<(), Error> {
        self.device.tell(abi::SIGNAL, &abi::FencePoint { fence: point.fence, value: point.value })
    }

    fn wait(&self, on: &[Point], all: bool, timeout: i64) -> Result<bool, Error> {
        if on.is_empty() {
            return Ok(true);
        }
        let (count, points) = points(on)?;
        let ask = abi::WaitPoints { count, all: all.into(), timeout, points };
        let mut out = abi::Waited::zeroed();
        let status = self.device.control(abi::WAIT, ask.as_bytes(), out.as_bytes_mut())?;
        Ok(status != STATUS_TIMEOUT)
    }

    fn event(&self, point: Point, event: u64) -> Result<(), Error> {
        self.device.tell(abi::EVENT, &abi::FenceEvent { fence: point.fence, value: point.value, event })
    }

    fn state(&self) -> Option<abi::DeviceState> {
        let state: abi::DeviceState = self.device.ask(abi::STATE, &[]).ok()?;
        (state.state != abi::DEVICE_WELL).then_some(state)
    }

    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error> {
        let made: abi::ChainId = self.device.ask(abi::CHAIN, new.as_bytes())?;
        Ok(made.chain)
    }

    fn present(&self, present: &abi::Present) -> Result<(), Error> {
        self.device.tell(abi::PRESENT, present)
    }

    fn crew(&self) -> Arc<dyn Crew> {
        self.crew.clone()
    }
}
