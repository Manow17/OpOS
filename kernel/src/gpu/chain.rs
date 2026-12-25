//! Chains: windows that present whole pictures (Phase 8 piece 15).
//! ARCHITECTURE.md, "Windows that present whole pictures", has the design.
//!
//! ```text
//!  what a program or the compositor says, checked   here
//!  whose picture shows, and which are free again    chain/turns.rs
//!  the table, the windows' links, the clock         chain/live.rs
//!  where a window inside another shows its picture  chain/places.rs
//! ```
//!
//! A program makes a chain (CHAIN) and presents its pictures (PRESENT); the
//! display's owner asks for the one that is due (SHOWN), for its section
//! (LOOK), and says what it is done with (RELEASE). A picture is the
//! program's again when `released` says so: when another shows and the
//! compositor has let go of it, and the screen, if it read it itself (SCAN).
//!
//! Without a compositor nobody holds a picture, and presents have their
//! turns all the same. A program that hangs stands in nobody's way: its
//! chain keeps the last picture that was ready.

mod live;
mod places;
pub mod turns;

#[allow(unused_imports)] // the self-tests
pub use live::{MAX_CHAINS, STAND_IN, count};
pub use live::{Links, device_ending, looker, looks, of_window};
pub use places::{places, thin_out};
use live::{Chain, find};

use super::share::{Kind, Share};
use super::{Handle, abi, fence_of, fits, get, give, memory_of, nothing, put};
use crate::gui::wm::WM;
use crate::mm::pmm;
use crate::mm::section::DataSection;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::syscall::section::{SectionHandle, SectionObject, map_access};
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::plain::Plain;
use turns::Present;

/// Longest side of a picture (Direct3D's).
const MAX_SIDE: u32 = 16384;
/// What rows and pictures are aligned to.
const ALIGNED: u32 = 64;
const GENERIC_READ: u32 = 0x8000_0000;

/// The device's calls CHAIN, PRESENT, SHOWN, RELEASE, LOOK, SCAN
/// and PLACES.
pub fn ioctl(h: &Handle, p: &Arc<Process>, code: u32, inp: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
    match code {
        abi::CHAIN => {
            let how = get(inp)?;
            fits::<abi::ChainId>(out)?;
            put(out, &abi::ChainId { chain: new(h, p, how)?, reserved: 0 })
        }
        abi::PRESENT => {
            let how = get(inp)?;
            nothing(out)?;
            present(h, p, &how)?;
            Ok(0)
        }
        abi::SHOWN => {
            let ask: abi::AskChain = get(inp)?;
            fits::<abi::Shown>(out)?;
            the_owner(p)?;
            let shown = of_window(ask.window).and_then(|c| c.look(p.pid));
            put(out, &shown.unwrap_or(abi::Shown::zeroed()))
        }
        abi::RELEASE => {
            let how: abi::Release = get(inp)?;
            nothing(out)?;
            the_owner(p)?;
            find(how.chain).filter(|_| how.reserved == 0).ok_or(INVALID_PARAMETER)?.release(p.pid, how.serial)?;
            Ok(0)
        }
        abi::LOOK => {
            let how: abi::Look = get(inp)?;
            fits::<abi::NewHandle>(out)?;
            the_owner(p)?;
            let section = find(how.chain).ok_or(INVALID_PARAMETER)?.section(&how)?;
            let size = section.size;
            let object = Arc::new(SectionObject::Data(section));
            let handle = give(p, Object::Section(Arc::new(SectionHandle { object, access: map_access(GENERIC_READ) })))?;
            put(out, &abi::NewHandle { handle, size })
        }
        abi::SCAN => {
            let how: abi::Scan = get(inp)?;
            nothing(out)?;
            the_owner(p)?;
            find(how.chain).filter(|_| how.reserved == 0).ok_or(INVALID_PARAMETER)?.scan(p.pid, &how)?;
            Ok(0)
        }
        abi::PLACES => {
            nothing(inp)?;
            the_owner(p)?;
            places(out)
        }
        _ => Err(INVALID_DEVICE_REQUEST),
    }
}

fn the_owner(p: &Process) -> Result<(), NtStatus> {
    if live::looks(p.pid) { Ok(()) } else { Err(ACCESS_DENIED) }
}

/// Bytes of a pixel of DXGI's format `n`, if a chain may have it.
fn pixel(n: u32) -> Option<u32> {
    match n {
        24 | 28 | 87 | 88 => Some(4), // RGB10A2, RGBA8, BGRA8, BGRX8
        10 => Some(8),                // RGBA16F
        _ => None,
    }
}

/// CHAIN.
fn new(h: &Handle, p: &Arc<Process>, how: abi::NewChain) -> Result<u32, NtStatus> {
    let device = h.device(p)?;
    let count = how.buffers as usize;
    let side = |v: u32| (1..=MAX_SIDE).contains(&v);
    if how.reserved != 0 || !(2..=abi::MAX_BUFFERS).contains(&count) || !side(how.width) || !side(how.height) {
        return Err(INVALID_PARAMETER);
    }
    // (A side has 15 bits, so the row fits 32 and the picture 64.)
    let row = how.width * pixel(how.format).ok_or(INVALID_PARAMETER)?;
    if how.stride % ALIGNED != 0 || how.stride < row {
        return Err(INVALID_PARAMETER);
    }
    let bytes = u64::from(how.stride) * u64::from(how.height - 1) + u64::from(row);
    if how.memory[count..].iter().chain(&how.offset[count..]).any(|v| *v != 0) {
        return Err(INVALID_PARAMETER);
    }
    let mut memory: Vec<Arc<DataSection>> = Vec::with_capacity(count);
    for (section, offset) in how.memory.iter().zip(how.offset).take(count) {
        let section = memory_of(p, *section, false)?.0;
        let fits = offset.checked_add(bytes).is_some_and(|end| end <= section.size);
        if !fits || offset % u64::from(ALIGNED) != 0 {
            return Err(INVALID_PARAMETER);
        }
        memory.push(section);
    }
    let released = fence_of(p, how.released)?;
    {
        let wm = WM.lock();
        let w = wm.get(how.window).ok_or(INVALID_PARAMETER)?;
        if w.pid != p.pid {
            return Err(ACCESS_DENIED);
        }
    }
    if !pmm::user_headroom(4) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    Chain::new(p.pid, &device, &h.waits, how, memory, released)
}

/// PRESENT.
fn present(h: &Handle, p: &Arc<Process>, how: &abi::Present) -> Result<(), NtStatus> {
    let device = h.device(p)?;
    let chain = find(how.chain).filter(|c| c.is_on(&device)).ok_or(INVALID_PARAMETER)?;
    if how.reserved != 0 || how.flags & !abi::PRESENT_NO_FLIP != 0 || how.buffer >= chain.how.buffers {
        return Err(INVALID_PARAMETER);
    }
    let damage = how.damage.get(..how.count as usize).ok_or(INVALID_PARAMETER)?;
    let (width, height) = (chain.how.width as i32, chain.how.height as i32);
    let inside = |r: &[i32; 4]| 0 <= r[0] && r[0] < r[2] && r[2] <= width && 0 <= r[1] && r[1] < r[3] && r[3] <= height;
    if !damage.iter().all(inside) {
        return Err(INVALID_PARAMETER);
    }
    let ready = if how.ready.fence == 0 { None } else { Some((fence_of(p, how.ready.fence)?, how.ready.value)) };
    if !pmm::user_headroom(1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let share = Share::new(p.pid, Kind::Event)?;
    let flips = how.flags & abi::PRESENT_NO_FLIP == 0;
    let present = Present { serial: how.serial, buffer: how.buffer, interval: how.interval, flips, damage: damage.to_vec() };
    chain.present(&h.waits, present, ready, share)
}
