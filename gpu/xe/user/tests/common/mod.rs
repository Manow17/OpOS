//! What the tests share: a system whose engines are the test's own, so that
//! the back end works under the layer as it does over the kernel's driver.
#![allow(dead_code)] // each test program uses a part

pub mod counts;
pub mod stream;

use opos_gpu::Device;
use opos_gputypes::*;
use opos_winabi::gpu::{self as abi, Adapter};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// What an engine is given: the kind of queue, where to begin, how much.
pub type Engine = dyn Fn(&Space, u32, u64, u64) + Send + Sync;

/// Memory by the addresses of the device's own space.
#[derive(Default)]
pub struct Space {
    /// Where each binding begins: the host's address and its size.
    bound: Mutex<BTreeMap<u64, (usize, u64)>>,
}

impl Space {
    fn host(&self, address: u64, bytes: u64) -> Option<usize> {
        let bound = self.bound.lock().unwrap();
        let (&start, &(cpu, size)) = bound.range(..=address).next_back()?;
        (address + bytes <= start + size).then(|| cpu + (address - start) as usize)
    }

    pub fn read<const N: usize>(&self, address: u64) -> Option<[u8; N]> {
        let host = self.host(address, N as u64)?;
        // SAFETY: inside a mapping that the layer keeps while its work runs.
        Some(unsafe { (host as *const [u8; N]).read_unaligned() })
    }

    pub fn write<const N: usize>(&self, address: u64, bytes: [u8; N]) -> Option<()> {
        let host = self.host(address, N as u64)?;
        // SAFETY: as in `read`.
        unsafe { (host as *mut [u8; N]).write_unaligned(bytes) };
        Some(())
    }

    pub fn word(&self, address: u64) -> u32 {
        u32::from_le_bytes(self.read(address).unwrap_or_else(|| panic!("a read of {address:#x}, where nothing is")))
    }

    pub fn put(&self, address: u64, word: u32) {
        self.write(address, word.to_le_bytes()).unwrap_or_else(|| panic!("a write to {address:#x}, where nothing is"));
    }
}

/// The host's memory and fences with engines that run at once.
struct Chip {
    host: Arc<dyn System>,
    space: Arc<Space>,
    engine: Box<Engine>,
}

impl System for Chip {
    fn memory(&self, size: u64, flags: u32) -> Result<Memory, Error> {
        self.host.memory(size, flags)
    }
    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error> {
        self.host.import(section, size, write)
    }
    fn free(&self, memory: &Memory) {
        self.host.free(memory);
    }
    fn bind(&self, memory: &Memory, address: u64, _: u32) -> Result<(), Error> {
        assert!(address.is_multiple_of(4096) && memory.size.is_multiple_of(4096), "a binding of parts of pages");
        self.space.bound.lock().unwrap().insert(address, (memory.cpu as usize, memory.size));
        Ok(())
    }
    fn unbind(&self, address: u64, size: u64) {
        let old = self.space.bound.lock().unwrap().remove(&address);
        assert_eq!(old.map(|o| o.1), Some(size), "{address:#x} was not bound so");
    }
    fn queue(&self, kind: u32) -> Result<u32, Error> {
        Ok(kind)
    }
    fn submit(&self, queue: u32, commands: u64, length: u64, wait: &[Point], signal: &[Point]) -> Result<(), Error> {
        assert!(self.host.wait(wait, true, 600_000_000)?, "a wait for what never comes");
        if length != 0 {
            (self.engine)(&self.space, queue, commands, length);
        }
        signal.iter().try_for_each(|&p| self.host.signal(p))
    }
    fn fence(&self, value: u64) -> Result<u64, Error> {
        self.host.fence(value)
    }
    fn close_fence(&self, fence: u64) {
        self.host.close_fence(fence);
    }
    fn value(&self, fence: u64) -> u64 {
        self.host.value(fence)
    }
    fn signal(&self, point: Point) -> Result<(), Error> {
        self.host.signal(point)
    }
    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error> {
        self.host.wait(points, all, timeout)
    }
    fn event(&self, point: Point, event: u64) -> Result<(), Error> {
        self.host.event(point, event)
    }
    fn state(&self) -> Option<abi::DeviceState> {
        None
    }
    fn chain(&self, _: &abi::NewChain) -> Result<u32, Error> {
        Err(Error::Unsupported)
    }
    fn present(&self, _: &abi::Present) -> Result<(), Error> {
        Err(Error::Unsupported)
    }
    fn crew(&self) -> Arc<dyn Crew> {
        self.host.crew()
    }
}

/// A Tiger Lake with 96 units.
fn adapter() -> Adapter {
    Adapter {
        id: 1,
        kind: abi::KIND_XE,
        vendor: 0x8086,
        device: 0x9a49,
        revision: 1,
        flags: abi::ADAPTER_CACHED,
        queues: [1; 3],
        units: 96,
        memory: 8 << 30,
        timer: 19_200_000,
        address_bits: 48,
        unproven: 0,
        name: [0; 64],
    }
}

/// A device over the back end whose batches go to `engine`.
pub fn device(engine: Box<Engine>) -> Device {
    let host = opos_gpu::host::system();
    let system: Arc<dyn System> = Arc::new(Chip { host, space: Arc::default(), engine });
    let back = opos_xe_user::backend(system.clone(), &adapter()).unwrap();
    Device::over(system, back)
}

/// The same with an engine that writes down what it was given.
pub fn recorder() -> (Device, Arc<Mutex<Vec<stream::Told>>>) {
    let told = Arc::<Mutex<Vec<stream::Told>>>::default();
    let to = told.clone();
    let device = device(Box::new(move |space, queue, address, _| {
        stream::Stream::new(space).run(queue, address, &mut |_, t| to.lock().unwrap().push(t));
    }));
    (device, told)
}
