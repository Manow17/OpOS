//! How many pictures may be on their way to the screen, and the object that
//! programs wait for in place of Present.

use crate::device::Settings;
use crate::sys::*;
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::ffi::c_void;
use opos_com::{E_OUTOFMEMORY, S_OK};
use opos_d3d_abi::dxgi::DXGI_ERROR_INVALID_CALL;
use opos_d3d_common::Lock;
use opos_gpu::Fence;

/// Whose number counts.
pub enum Pace {
    Device(Arc<Settings>),
    Own(Waitable),
}

impl Pace {
    pub fn most(&self) -> u32 {
        match self {
            // 0 stands for the usual number.
            Pace::Device(settings) => Some(settings.latency()).filter(|&n| n != 0).unwrap_or(3),
            Pace::Own(waitable) => waitable.0.now.lock().most,
        }
    }

    pub fn waitable(&self) -> Option<&Waitable> {
        if let Pace::Own(waitable) = self { Some(waitable) } else { None }
    }
}

/// A semaphore that counts the pictures that may still be presented: each one
/// that comes to the screen gives one back.
pub struct Waitable(Box<Shared>);

struct Shared {
    semaphore: usize,
    /// Set when a picture may have come to the screen.
    event: usize,
    /// kernel32's wait for the event.
    wait: usize,
    now: Lock<Now>,
}

struct Now {
    most: u32,
    /// Of the chain: presents so far, and those given back.
    presented: u64,
    given: u64,
    /// The first picture's drawing, then the fence of those that left.
    first: Option<(Fence, u64)>,
    released: Option<Fence>,
}

impl Waitable {
    /// One picture at a time, as Windows begins.
    pub fn new() -> Result<Waitable, i32> {
        const MOST: i32 = i32::MAX;
        let now = Now { most: 1, presented: 0, given: 0, first: None, released: None };
        // SAFETY: plain calls without names.
        let (semaphore, event) = unsafe { (CreateSemaphoreW(0, 1, MOST, 0), CreateEventW(0, 0, 0, 0)) };
        let mut made = Waitable(Box::new(Shared { semaphore, event, wait: 0, now: Lock::new(now) }));
        const ALWAYS: u32 = u32::MAX;
        let (shared, mut wait) = (&raw const *made.0, 0);
        // SAFETY: the wait ends in `drop`, before what it is given goes.
        let waits = semaphore != 0 && event != 0 && unsafe { RegisterWaitForSingleObject(&mut wait, event, came, shared.cast(), ALWAYS, 0) } != 0;
        made.0.wait = wait;
        if waits { Ok(made) } else { Err(E_OUTOFMEMORY) }
    }

    /// Another handle each time, which the program closes.
    pub fn handle(&self) -> usize {
        duplicate(self.0.semaphore)
    }

    pub fn set(&self, most: u32) -> i32 {
        if most == 0 {
            return DXGI_ERROR_INVALID_CALL;
        }
        let before = core::mem::replace(&mut self.0.now.lock().most, most);
        // Fewer take nothing back.
        self.0.give(u64::from(most.saturating_sub(before)));
        S_OK
    }

    /// Present number `serial` of a chain, whose drawing ends at `ready`.
    pub fn presented(&self, serial: u64, ready: (Fence, u64), released: &Fence) {
        let mut now = self.0.now.lock();
        now.presented = serial;
        // It is on the screen when the one before has left it; before the
        // first there is none.
        let (fence, value) = if serial == 1 { &ready } else { &(released.clone(), serial - 1) };
        let told = fence.event(*value, self.0.event);
        if serial == 1 {
            now.first = Some(ready);
            now.released = Some(released.clone());
        }
        drop(now);
        if told.is_err() {
            self.0.over();
        }
    }

    /// The chain is over: what is on its way does not come any more.
    pub fn over(&self) {
        self.0.over();
    }

    /// A present that went nowhere, its window being gone.
    pub fn skipped(&self) {
        self.0.give(1);
    }
}

impl Shared {
    fn give(&self, count: u64) {
        if count != 0 {
            // SAFETY: our semaphore.
            unsafe { ReleaseSemaphore(self.semaphore, count as i32, core::ptr::null_mut()) };
        }
    }

    fn over(&self) {
        let mut now = self.now.lock();
        let left = now.presented - now.given;
        (now.presented, now.given, now.first, now.released) = (0, 0, None, None);
        drop(now);
        self.give(left);
    }

    /// Gives back what came to the screen since.
    fn count(&self) {
        let mut now = self.now.lock();
        let left = now.released.as_ref().map_or(0, Fence::value);
        let first = now.first.as_ref().is_some_and(|(fence, value)| fence.value() >= *value);
        let shown = if left != 0 { left + 1 } else { u64::from(first) }.min(now.presented);
        let new = shown.saturating_sub(now.given);
        now.given += new;
        drop(now);
        self.give(new);
    }
}

unsafe extern "system" fn came(shared: *const c_void, _: u8) {
    // SAFETY: `Waitable::new` gave it, and `drop` waits for this call.
    unsafe { &*shared.cast::<Shared>() }.count();
}

impl Drop for Waitable {
    fn drop(&mut self) {
        // SAFETY: our own handles; no call of `came` runs after the first line.
        unsafe {
            if self.0.wait != 0 {
                UnregisterWaitEx(self.0.wait, INVALID_HANDLE);
            }
            [self.0.event, self.0.semaphore].into_iter().filter(|&h| h != 0).for_each(|h| {
                CloseHandle(h);
            });
        }
    }
}
