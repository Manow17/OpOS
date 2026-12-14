//! The network device interface, the list of interfaces and the `net`
//! kernel thread that drains them.
//!
//! * A [`Device`] has a MAC address, an MTU of 1500, a link state, a
//!   receive filter, the offloads it offers, and receive and transmit rings
//!   of 2 KiB DMA buffers that its driver keeps. Received frames are handed
//!   out as borrowed slices ([`Device::receive`]) and their buffers go back
//!   on the ring at once; a frame to send is written straight into a free
//!   transmit buffer ([`Device::transmit`]).
//! * Interrupts do no protocol work: a driver's handler turns the device's
//!   interrupts off and calls [`wake`]. The `net` thread drains each
//!   interface's receive ring up to [`BUDGET`] frames (so one busy device
//!   cannot starve the others), reclaims finished transmissions, reports
//!   link changes, and turns the interrupts back on when a ring is empty
//!   ([`Device::rearm`] looks at the rings once more afterwards, so a frame
//!   that came in between is not left waiting).
//! * Received frames go to the interface's [`Sink`] (the protocol stack,
//!   from Phase 6 piece 2; a test while it runs); with none they are
//!   counted and dropped.
//!
//! Everything a device reports is checked as hostile input: a length
//! larger than the buffer or shorter than an Ethernet header, an unknown
//! buffer, a header the driver did not ask for are counted in
//! [`Counters::rx_errors`] and dropped, never followed.

use crate::sched::{self, WaitQueue};
use crate::sync::SpinLock;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use alloc::format;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// The largest IP packet a frame carries (no jumbo frames).
pub const MTU: usize = 1500;
/// Ethernet II header: destination, source, EtherType.
pub const HEADER: usize = 14;
/// The longest frame (without the frame check sequence, which devices add
/// and remove).
pub const MAX_FRAME: usize = HEADER + MTU;
/// Frames shorter than this are padded with zeros when sent (Ethernet's
/// minimum of 64 bytes less the frame check sequence). Received frames may
/// be as short as [`HEADER`]: virtual devices do not pad.
pub const MIN_TX_FRAME: usize = 60;
/// Frames the thread takes from one device before it looks at the others.
pub const BUDGET: usize = 64;
/// The interface index of the loopback interface, as on Windows (piece 2).
pub const LOOPBACK_INDEX: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub up: bool,
    /// Megabits a second; 0 when the device does not say.
    pub mbps: u32,
}

/// What a device can compute for the stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offloads {
    /// IPv4 header checksums of frames sent.
    pub tx_ipv4_checksum: bool,
    /// TCP and UDP checksums of frames sent.
    pub tx_l4_checksum: bool,
    /// Checksums of received frames checked by the device.
    pub rx_checksum: bool,
}

/// Which received frames the device lets through. Devices that filter by
/// their own address, broadcast and the multicast groups the stack joins
/// come with the e1000e and virtio-net's control queue (pieces 4 and 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Every frame (the device cannot filter; the stack does).
    Everything,
}

/// What the device says about a received frame's checksums (verdicts come
/// with checksum offload, piece 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checksum {
    NotChecked,
}

#[derive(Clone, Copy, Debug)]
pub struct RxInfo {
    pub checksum: Checksum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxError {
    /// Every transmit buffer is in flight.
    Full,
    /// Shorter than an Ethernet header or longer than [`MAX_FRAME`].
    Length,
    /// The link is down: the frame would go nowhere.
    LinkDown,
    /// The device stopped working.
    Dead,
}

/// Faults a test can make a device report (its driver's test hooks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The next received frame's length is reported as this (beyond the
    /// buffer, or shorter than a header).
    RxLength(u32),
    /// The next received frame is reported in a buffer that does not exist.
    RxUnknownBuffer,
}

/// A device's counters, kept by its driver.
#[derive(Default)]
pub struct Counters {
    pub rx_frames: AtomicU64,
    pub rx_bytes: AtomicU64,
    /// Entries the device reported wrongly (lengths, buffers, headers).
    pub rx_errors: AtomicU64,
    pub tx_frames: AtomicU64,
    pub tx_bytes: AtomicU64,
    /// Frames refused (lengths, a down link) or not taken (ring full).
    pub tx_errors: AtomicU64,
    pub tx_full: AtomicU64,
    /// Transmit completions the device reported wrongly.
    pub tx_bad_completions: AtomicU64,
    /// Interrupts taken (all of the device's vectors).
    pub interrupts: AtomicU64,
    pub link_changes: AtomicU64,
}

/// A copy of [`Counters`] at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub rx_frames: u64,
    pub rx_bytes: u64,
    pub rx_errors: u64,
    pub tx_frames: u64,
    pub tx_bytes: u64,
    pub tx_errors: u64,
    pub tx_full: u64,
    pub tx_bad_completions: u64,
    pub interrupts: u64,
    pub link_changes: u64,
}

impl Counters {
    pub fn snapshot(&self) -> Snapshot {
        let r = |a: &AtomicU64| a.load(Ordering::Relaxed);
        Snapshot {
            rx_frames: r(&self.rx_frames),
            rx_bytes: r(&self.rx_bytes),
            rx_errors: r(&self.rx_errors),
            tx_frames: r(&self.tx_frames),
            tx_bytes: r(&self.tx_bytes),
            tx_errors: r(&self.tx_errors),
            tx_full: r(&self.tx_full),
            tx_bad_completions: r(&self.tx_bad_completions),
            interrupts: r(&self.interrupts),
            link_changes: r(&self.link_changes),
        }
    }

    pub fn add(c: &AtomicU64, n: u64) {
        c.fetch_add(n, Ordering::Relaxed);
    }
}

/// A network device, as a driver presents it.
pub trait Device: Send + Sync {
    /// The driver and where the device is ("virtio-net 00:03.0").
    fn describe(&self) -> String;
    fn mac(&self) -> [u8; 6];
    fn link(&self) -> Link;
    fn offloads(&self) -> Offloads;
    fn filter(&self) -> Filter;
    fn counters(&self) -> &Counters;
    /// Hands up to `budget` received frames to `f` (each a borrowed slice
    /// from the start of the Ethernet header) and puts their buffers back
    /// on the ring; returns how many ring entries it took, frames and
    /// refused entries together. Only the `net` thread (or a test that
    /// holds the interface) calls it.
    fn receive(&self, budget: usize, f: &mut dyn FnMut(&[u8], RxInfo)) -> usize;
    /// Sends a frame of `len` bytes, which `fill` writes into a transmit
    /// buffer (zeroed beyond `len` up to [`MIN_TX_FRAME`]). Never waits.
    fn transmit(&self, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError>;
    /// Takes back the transmit buffers the device has finished with;
    /// returns how many.
    fn reclaim(&self) -> usize;
    /// Transmit buffers free now.
    fn tx_free(&self) -> usize;
    /// Transmit buffers in all.
    fn tx_capacity(&self) -> usize;
    /// Sleeps until a transmit buffer is free or TSC `deadline` passes;
    /// returns whether one is.
    fn wait_tx(&self, deadline: u64) -> bool;
    /// Turns the device's receive and link interrupts back on; returns true
    /// if work arrived meanwhile (the thread drains again instead of
    /// sleeping).
    fn rearm(&self) -> bool;
    /// The link's state if it changed since the last call.
    fn take_link_event(&self) -> Option<Link>;
    /// Makes the device report `fault` (test hooks); false if the driver
    /// has no such hook.
    fn inject_fault(&self, fault: Fault) -> bool;
}

/// Where an interface's received frames and link changes go.
pub trait Sink: Send + Sync {
    fn frame(&self, iface: &Interface, frame: &[u8], info: RxInfo);
    fn link(&self, _iface: &Interface, _link: Link) {}
}

pub struct Interface {
    /// Windows's interface index (from 2; 1 is the loopback interface).
    pub index: u32,
    /// "Ethernet", "Ethernet 2", ... as Windows names them.
    pub name: String,
    pub dev: Arc<dyn Device>,
    sink: SpinLock<Option<Arc<dyn Sink>>>,
    /// Frames received while no sink was set.
    pub unclaimed: AtomicU64,
    /// Times the thread drained this interface.
    pub drains: AtomicU64,
}

impl Interface {
    /// Sets where received frames go; returns what was there.
    pub fn set_sink(&self, sink: Option<Arc<dyn Sink>>) -> Option<Arc<dyn Sink>> {
        core::mem::replace(&mut *self.sink.lock(), sink)
    }

    /// Sends a frame, waiting up to `timeout_us` for a transmit buffer.
    pub fn send_wait(&self, len: usize, timeout_us: u64, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        let deadline = crate::arch::cpu::rdtsc().saturating_add(crate::time::us_to_ticks(timeout_us));
        loop {
            match self.dev.transmit(len, fill) {
                Err(TxError::Full) => {
                    if self.dev.reclaim() == 0 && !self.dev.wait_tx(deadline) {
                        return Err(TxError::Full);
                    }
                }
                other => return other,
            }
        }
    }
}

static INTERFACES: SpinLock<Vec<Arc<Interface>>> = SpinLock::new(Vec::new());
static NEXT_INDEX: AtomicU32 = AtomicU32::new(LOOPBACK_INDEX + 1);
static WORK: AtomicBool = AtomicBool::new(false);
static WAITERS: WaitQueue = WaitQueue::new();
static STARTED: AtomicBool = AtomicBool::new(false);
/// Times the thread woke up.
static WAKEUPS: AtomicU64 = AtomicU64::new(0);

/// Adds a device; returns its interface.
pub fn register(dev: Arc<dyn Device>) -> Arc<Interface> {
    let index = NEXT_INDEX.fetch_add(1, Ordering::Relaxed);
    let mut list = INTERFACES.lock();
    let n = list.len() + 1;
    let name = if n == 1 { String::from("Ethernet") } else { format!("Ethernet {n}") };
    let iface = Arc::new(Interface { index, name, dev, sink: SpinLock::new(None), unclaimed: AtomicU64::new(0), drains: AtomicU64::new(0) });
    list.push(iface.clone());
    iface
}

/// Every interface, in the order the devices were found.
pub fn interfaces() -> Vec<Arc<Interface>> {
    INTERFACES.lock().clone()
}

/// Asks the `net` thread to look at the devices (interrupt handlers call
/// this; safe in any context).
pub fn wake() {
    WORK.store(true, Ordering::Release);
    WAITERS.wake_one();
}

/// How often the thread has woken up.
pub fn wakeups() -> u64 {
    WAKEUPS.load(Ordering::Relaxed)
}

/// Starts the `net` thread (once, after the drivers have registered their
/// devices; it runs even with none, as later pieces add interfaces).
pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    sched::spawn_with("net", 11, None, net_thread);
}

fn net_thread() {
    loop {
        WAITERS.wait_until(|| WORK.swap(false, Ordering::AcqRel));
        WAKEUPS.fetch_add(1, Ordering::Relaxed);
        let mut again = false;
        for iface in interfaces() {
            iface.drains.fetch_add(1, Ordering::Relaxed);
            if drain(&iface) {
                again = true;
            }
        }
        if again {
            WORK.store(true, Ordering::Release);
        }
    }
}

/// One pass over an interface; true if it has more work.
fn drain(iface: &Arc<Interface>) -> bool {
    let sink = iface.sink.lock().clone();
    let taken = iface.dev.receive(BUDGET, &mut |frame, info| match &sink {
        Some(s) => s.frame(iface, frame, info),
        None => {
            iface.unclaimed.fetch_add(1, Ordering::Relaxed);
        }
    });
    iface.dev.reclaim();
    if let Some(link) = iface.dev.take_link_event() {
        kprintln!("Network: {} link {}", iface.name, if link.up { "up" } else { "down" });
        if let Some(s) = &sink {
            s.link(iface, link);
        }
    }
    taken >= BUDGET || iface.dev.rearm()
}

/// `aa:bb:cc:dd:ee:ff`.
pub fn mac_string(m: &[u8; 6]) -> String {
    format!("{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", m[0], m[1], m[2], m[3], m[4], m[5])
}
