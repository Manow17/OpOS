//! A system of sections and counters, so that the layer and its back ends
//! run in host tests as they do in OpOS. Sections are Windows' own; fences
//! are numbers of the test program, which work across its devices like the
//! kernel's.

use super::screen;
use super::section::{self, Handle, check};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_gputypes::backend::{Crew, Point, System};
use opos_gputypes::{Error, Memory};
use opos_winabi::gpu as abi;
use std::collections::BTreeMap;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtSetEvent(h: usize, before: *mut i32) -> i32;
    fn NtCreateSection(out: *mut usize, access: u32, oa: usize, size: *const i64, protect: u32, attributes: u32, file: usize) -> i32;
}

struct Counter {
    value: u64,
    /// Values and the Win32 events to set at them.
    events: Vec<(u64, u64)>,
}

#[derive(Default)]
struct Objects {
    last: u64,
    fences: BTreeMap<u64, Counter>,
}

// Fences are numbered far above any handle of Windows'.
static OBJECTS: Mutex<Objects> = Mutex::new(Objects { last: 1 << 32, fences: BTreeMap::new() });
/// Some fence was raised.
static RAISED: Condvar = Condvar::new();

const BAD_HANDLE: Error = Error::Os(0xC000_0008_u32 as i32);

fn objects() -> MutexGuard<'static, Objects> {
    OBJECTS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Objects {
    fn reached(&self, p: &Point) -> Result<bool, Error> {
        self.fences.get(&p.fence).map(|f| f.value >= p.value).ok_or(BAD_HANDLE)
    }
}

/// Whether a fence of the screen's is there, a point is reached (one of a
/// closed fence is), and raising a fence, for `screen.rs`.
pub(super) fn is_open(fence: u64) -> bool {
    objects().fences.contains_key(&fence)
}

pub(super) fn is_reached(point: &Point) -> bool {
    objects().reached(point).unwrap_or(true)
}

pub(super) fn raise(point: Point) -> Result<(), Error> {
    let mut objects = objects();
    let fence = objects.fences.get_mut(&point.fence).ok_or(BAD_HANDLE)?;
    if point.value < fence.value {
        return Err(Error::Invalid("a fence does not go back"));
    }
    fence.value = point.value;
    fence.events.retain(|&(value, event)| {
        let waits = value > point.value;
        if !waits {
            set(event);
        }
        waits
    });
    RAISED.notify_all();
    Ok(())
}

/// The host as a [`System`]: the software adapter, without engines.
pub struct Host {
    crew: Arc<dyn Crew>,
}

pub fn system() -> Arc<dyn System> {
    // More would be in the way of the other tests of a run.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    Arc::new(Host { crew: opos_crew::shared(threads) })
}

/// A device over [`null`](crate::null) on the host.
pub fn null_device() -> crate::Device {
    let system = system();
    let back = crate::null::open(system.clone());
    crate::Device::over(system, back)
}

pub fn adapters() -> Vec<abi::Adapter> {
    let mut name = [0; 64];
    name.iter_mut().zip("OpOS Software Adapter (host)".encode_utf16()).for_each(|(to, c)| *to = c);
    let units = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    let flags = abi::ADAPTER_CACHED;
    let timer = 10_000_000;
    alloc::vec![abi::Adapter { id: 1, kind: abi::KIND_SOFTWARE, vendor: 0, device: 0, revision: 0, flags, queues: [0; 3], units, memory: 8 << 30, timer, address_bits: 64, unproven: 0, name }]
}

pub fn open(adapter: u32) -> Result<(Arc<dyn System>, abi::Adapter), Error> {
    let adapter = adapters().into_iter().find(|a| a.id == adapter).ok_or(Error::Invalid("no such adapter"))?;
    Ok((system(), adapter))
}

impl System for Host {
    fn memory(&self, size: u64, _flags: u32) -> Result<Memory, Error> {
        const ALL: u32 = 0xF_001F;
        const PAGE_READWRITE: u32 = 4;
        const SEC_COMMIT: u32 = 0x0800_0000;
        let bytes = i64::try_from(size).map_err(|_| Error::NoMemory)?;
        let mut section = 0;
        // SAFETY: a plain call; `section` is ours if it succeeds.
        check(unsafe { NtCreateSection(&mut section, ALL, 0, &bytes, PAGE_READWRITE, SEC_COMMIT, 0) })?;
        section::map(Handle(section), size, true)
    }

    fn import(&self, section: u64, size: u64, write: bool) -> Result<Memory, Error> {
        section::import(section, size, write)
    }

    fn free(&self, memory: &Memory) {
        section::free(memory);
    }

    fn bind(&self, _: &Memory, _: u64, _: u32) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    fn unbind(&self, _: u64, _: u64) {}

    fn queue(&self, _: u32) -> Result<u32, Error> {
        Err(Error::Unsupported)
    }

    fn submit(&self, _: u32, _: u64, _: u64, _: &[Point], _: &[Point]) -> Result<(), Error> {
        Err(Error::Unsupported)
    }

    fn fence(&self, value: u64) -> Result<u64, Error> {
        let mut objects = objects();
        objects.last += 4;
        let handle = objects.last;
        objects.fences.insert(handle, Counter { value, events: Vec::new() });
        Ok(handle)
    }

    fn close_fence(&self, fence: u64) {
        objects().fences.remove(&fence);
    }

    fn value(&self, fence: u64) -> u64 {
        objects().fences.get(&fence).map_or(0, |f| f.value)
    }

    fn signal(&self, point: Point) -> Result<(), Error> {
        raise(point)?;
        screen::look();
        Ok(())
    }

    fn wait(&self, points: &[Point], all: bool, timeout: i64) -> Result<bool, Error> {
        let end = u64::try_from(timeout).ok().map(|t| Instant::now() + Duration::from_nanos(t.saturating_mul(100)));
        let mut objects = objects();
        loop {
            let mut reached = 0;
            for p in points {
                reached += usize::from(objects.reached(p)?);
            }
            if reached == points.len() || !all && reached > 0 {
                return Ok(true);
            }
            let Some(end) = end else {
                objects = RAISED.wait(objects).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            objects = RAISED.wait_timeout(objects, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn event(&self, point: Point, event: u64) -> Result<(), Error> {
        let mut objects = objects();
        let fence = objects.fences.get_mut(&point.fence).ok_or(BAD_HANDLE)?;
        if fence.value >= point.value { set(event) } else { fence.events.push((point.value, event)) }
        Ok(())
    }

    fn state(&self) -> Option<abi::DeviceState> {
        None
    }

    fn chain(&self, new: &abi::NewChain) -> Result<u32, Error> {
        // (Which others there are is known to the tests alone.)
        if new.window == 0 { Err(Error::Invalid("no such window")) } else { Ok(screen::chain(new)) }
    }

    fn present(&self, present: &abi::Present) -> Result<(), Error> {
        screen::present(present)
    }

    fn crew(&self) -> Arc<dyn Crew> {
        self.crew.clone()
    }
}

fn set(event: u64) {
    // SAFETY: a plain call; an event that is no more gives an error.
    unsafe { NtSetEvent(event as usize, core::ptr::null_mut()) };
}
