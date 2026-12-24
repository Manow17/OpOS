//! virtio-gpu in 2D mode (OASIS virtio 1.x, "GPU Device"), over modern
//! virtio-pci: the control queue and the cursor queue, display
//! information, 2D resources backed by guest pages, scan-outs, transfers
//! and flushes of rectangles, and the cursor plane.
//!
//! * **Commands are synchronous for the caller.** A batch of commands goes
//!   on the control queue at once (one chain each: the request, then a
//!   buffer for the response), the last one fenced, and the caller sleeps
//!   until the device has given back every chain (MSI-X), then reads each
//!   response. If no interrupt wakes it within `POLL_US`, it looks at the
//!   used ring itself (counted in `Stats::polled`), so a lost interrupt
//!   delays a command instead of stopping it. An error response fails the
//!   batch with the command, its place in the batch and the response
//!   code; the queue stays usable.
//! * **Cursor commands** go on the cursor queue one at a time; the device
//!   answers them only by giving the buffer back.
//! * **A device that stops answering** (a batch not given back within
//!   `block::TIMEOUT_MS`) is reset, which makes it drop its queues and
//!   every buffer in them, and is dead from then on: every command fails.
//! * **Display events** (the host changed the displays' configuration)
//!   arrive as configuration-change interrupts; they are acknowledged and
//!   counted, and the display device is told (`gui::display`).
//! * **Long requests**: a request whose data does not fit a slot (a
//!   backing's list of pages) or whose answer does not (EDID) goes alone,
//!   as one chain with a descriptor for each part.
//!
//! The display device (`gui::display`) uses a [`VirtioScreen`]
//! (`screen.rs`): a [`Scanout`] (a resource the size of the screen, whose
//! memory, a [`Backing`], the kernel draws into) and a [`CursorPlane`].

mod backing;
mod screen;

pub use backing::{Backing, IN_SINGLE_PAGES};
pub use screen::{MAX_SIZE, MIN_SIZE, VirtioScreen};

use super::block::{Completion, TIMEOUT_MS};
use super::dma::DmaBuffer;
use super::pci::{Bar, Function};
use super::virtio::{DESC_NEXT, DESC_WRITE, F_VERSION_1, SplitQueue, Transport, mmio_r32, mmio_w32};
use crate::arch::cpu;
use crate::sched::Mutex;
use crate::sync::SpinLock;
use crate::{irq, time};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};

pub const CMD_GET_DISPLAY_INFO: u32 = 0x0100;
pub const CMD_RESOURCE_CREATE_2D: u32 = 0x0101;
pub const CMD_RESOURCE_UNREF: u32 = 0x0102;
pub const CMD_SET_SCANOUT: u32 = 0x0103;
pub const CMD_RESOURCE_FLUSH: u32 = 0x0104;
pub const CMD_TRANSFER_TO_HOST_2D: u32 = 0x0105;
pub const CMD_RESOURCE_ATTACH_BACKING: u32 = 0x0106;
pub const CMD_RESOURCE_DETACH_BACKING: u32 = 0x0107;
pub const CMD_GET_EDID: u32 = 0x010A;
pub const CMD_UPDATE_CURSOR: u32 = 0x0300;
pub const CMD_MOVE_CURSOR: u32 = 0x0301;

pub const RESP_OK_NODATA: u32 = 0x1100;
pub const RESP_OK_DISPLAY_INFO: u32 = 0x1101;
pub const RESP_OK_EDID: u32 = 0x1104;
pub const RESP_ERR_UNSPEC: u32 = 0x1200;
pub const RESP_ERR_OUT_OF_MEMORY: u32 = 0x1201;
pub const RESP_ERR_INVALID_SCANOUT_ID: u32 = 0x1202;
pub const RESP_ERR_INVALID_RESOURCE_ID: u32 = 0x1203;
pub const RESP_ERR_INVALID_PARAMETER: u32 = 0x1205;

/// Feature: the device answers GET_EDID (VIRTIO_GPU_F_EDID).
const F_EDID: u64 = 1 << 1;

/// The request (and its response) carry a fence.
pub const FLAG_FENCE: u32 = 1;

/// Bytes B, G, R, A in memory (a little-endian 0xAARRGGBB).
pub const FORMAT_B8G8R8A8: u32 = 1;
/// Bytes B, G, R, unused: the display's BGRX pixels.
pub const FORMAT_B8G8R8X8: u32 = 2;

pub const MAX_SCANOUTS: usize = 16;
/// Cursor images are 64x64.
pub const CURSOR_SIZE: u32 = 64;
/// `events_read` bit: the displays' configuration changed.
pub const EVENT_DISPLAY: u32 = 1;

/// Size of the request/response header (`virtio_gpu_ctrl_hdr`).
const HDR: usize = 24;
/// Largest request but for a backing's list (a backing with two entries).
pub const MAX_REQUEST: usize = 64;
/// Bytes per command in the control queue's buffer: the request at 0, the
/// response at [`RESP`] (the display information is the largest, 408
/// bytes).
const SLOT: usize = 512;
const RESP: usize = 64;
/// Largest batch on the control queue (two descriptors each).
const MAX_BATCH: usize = 64;

/// One request, laid out as the device reads it.
#[derive(Clone, Copy)]
pub struct Cmd {
    buf: [u8; MAX_REQUEST],
    len: usize,
}

impl Cmd {
    /// A request of `kind` with an empty header.
    pub fn new(kind: u32) -> Cmd {
        let mut c = Cmd { buf: [0; MAX_REQUEST], len: HDR };
        c.buf[..4].copy_from_slice(&kind.to_le_bytes());
        c
    }

    /// Exactly these bytes (for the self-tests' malformed requests).
    pub fn raw(bytes: &[u8]) -> Cmd {
        let mut c = Cmd { buf: [0; MAX_REQUEST], len: bytes.len().min(MAX_REQUEST) };
        c.buf[..c.len].copy_from_slice(&bytes[..c.len]);
        c
    }

    fn u32(mut self, v: u32) -> Cmd {
        self.buf[self.len..self.len + 4].copy_from_slice(&v.to_le_bytes());
        self.len += 4;
        self
    }

    fn u64(mut self, v: u64) -> Cmd {
        self.buf[self.len..self.len + 8].copy_from_slice(&v.to_le_bytes());
        self.len += 8;
        self
    }

    fn rect(self, r: [u32; 4]) -> Cmd {
        self.u32(r[0]).u32(r[1]).u32(r[2]).u32(r[3])
    }

    /// The command's type.
    pub fn kind(&self) -> u32 {
        le32(&self.buf, 0)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.buf[..self.len]
    }

    /// The same request asking for fence `id`.
    pub fn fenced(mut self, id: u64) -> Cmd {
        let flags = le32(&self.buf, 4) | FLAG_FENCE;
        self.buf[4..8].copy_from_slice(&flags.to_le_bytes());
        self.buf[8..16].copy_from_slice(&id.to_le_bytes());
        self
    }
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn le64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// GET_DISPLAY_INFO.
pub fn get_display_info() -> Cmd {
    Cmd::new(CMD_GET_DISPLAY_INFO)
}

/// RESOURCE_CREATE_2D: resource `id`, `format`, `w` x `h`.
pub fn create_2d(id: u32, format: u32, w: u32, h: u32) -> Cmd {
    Cmd::new(CMD_RESOURCE_CREATE_2D).u32(id).u32(format).u32(w).u32(h)
}

/// RESOURCE_UNREF.
pub fn unref(id: u32) -> Cmd {
    Cmd::new(CMD_RESOURCE_UNREF).u32(id).u32(0)
}

/// SET_SCANOUT: scan-out `scanout` shows rectangle `r` (x, y, width,
/// height) of resource `id` (0: the scan-out is off).
pub fn set_scanout(scanout: u32, id: u32, r: [u32; 4]) -> Cmd {
    Cmd::new(CMD_SET_SCANOUT).rect(r).u32(scanout).u32(id)
}

/// RESOURCE_FLUSH of rectangle `r` (x, y, width, height) of resource `id`.
pub fn flush(id: u32, r: [u32; 4]) -> Cmd {
    Cmd::new(CMD_RESOURCE_FLUSH).rect(r).u32(id).u32(0)
}

/// TRANSFER_TO_HOST_2D of rectangle `r` of resource `id`, read from its
/// backing starting at byte `offset` (rows as far apart as the resource's
/// rows).
pub fn transfer(id: u32, r: [u32; 4], offset: u64) -> Cmd {
    Cmd::new(CMD_TRANSFER_TO_HOST_2D).rect(r).u64(offset).u32(id).u32(0)
}

/// RESOURCE_ATTACH_BACKING: resource `id` is backed by `entries` (physical
/// address, length), at most two.
pub fn attach(id: u32, entries: &[(u64, u32)]) -> Cmd {
    let mut c = Cmd::new(CMD_RESOURCE_ATTACH_BACKING).u32(id).u32(entries.len() as u32);
    for &(addr, len) in entries.iter().take(2) {
        c = c.u64(addr).u32(len).u32(0);
    }
    c
}

/// RESOURCE_ATTACH_BACKING's part before a list of `entries` entries.
fn attach_header(id: u32, entries: u32) -> Cmd {
    Cmd::new(CMD_RESOURCE_ATTACH_BACKING).u32(id).u32(entries)
}

/// RESOURCE_DETACH_BACKING.
pub fn detach(id: u32) -> Cmd {
    Cmd::new(CMD_RESOURCE_DETACH_BACKING).u32(id).u32(0)
}

/// UPDATE_CURSOR: scan-out `scanout`'s cursor shows resource `id` (0:
/// none) with its hot spot (`hot_x`, `hot_y`) at (`x`, `y`).
pub fn update_cursor(scanout: u32, x: u32, y: u32, id: u32, hot_x: u32, hot_y: u32) -> Cmd {
    Cmd::new(CMD_UPDATE_CURSOR).u32(scanout).u32(x).u32(y).u32(0).u32(id).u32(hot_x).u32(hot_y).u32(0)
}

/// MOVE_CURSOR: the hot spot to (`x`, `y`).
pub fn move_cursor(scanout: u32, x: u32, y: u32) -> Cmd {
    Cmd::new(CMD_MOVE_CURSOR).u32(scanout).u32(x).u32(y).u32(0).u32(0).u32(0).u32(0).u32(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuError {
    /// The device answered command `cmd` (the `index`th of the batch) with
    /// error response `resp`.
    Response { cmd: u32, resp: u32, index: usize },
    /// The device did not give a batch back in time; it was reset.
    Timeout,
    /// The device was reset after a timeout.
    Dead,
    /// No memory for a resource's backing.
    NoMemory,
    /// Arguments the driver refuses (sizes, scan-out numbers).
    Invalid,
}

/// The response of a command, as the device wrote it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Response {
    pub kind: u32,
    pub flags: u32,
    pub fence: u64,
}

/// One scan-out's entry of the display information.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub enabled: bool,
}

/// Counts since the device was found.
#[derive(Default)]
pub struct Stats {
    pub batches: AtomicU64,
    pub commands: AtomicU64,
    pub errors: AtomicU64,
    pub cursor_commands: AtomicU64,
    pub events: AtomicU64,
    /// Waits that found their commands done without an interrupt having
    /// come within [`POLL_US`] (0 while interrupts arrive as they should).
    pub polled: AtomicU64,
}

/// How long a wait for the device sleeps before it looks at the used ring
/// itself: a missed interrupt (or wake-up) costs at most this much.
pub const POLL_US: u64 = 20_000;

struct Ctrl {
    q: SplitQueue,
    /// [`SLOT`] bytes per command of a batch.
    slots: DmaBuffer,
    batch: usize,
}

struct CursorQ {
    q: SplitQueue,
    slot: DmaBuffer,
}

pub struct Gpu {
    pub function: Function,
    t: Transport,
    /// Scan-outs the device has.
    pub scanouts: u32,
    /// The device gives its displays' EDID.
    has_edid: bool,
    ctrl: Mutex<Ctrl>,
    /// What `ctrl` holds, for a panic.
    ctrl_data: AtomicPtr<Ctrl>,
    cursor: Mutex<CursorQ>,
    ctrl_done: Completion,
    cursor_done: Completion,
    dead: AtomicBool,
    next_fence: AtomicU64,
    next_resource: AtomicU32,
    /// Event bits raised by the device and not yet taken.
    events: AtomicU32,
    pub stats: Stats,
}

static DEVICES: SpinLock<Vec<&'static Gpu>> = SpinLock::new(Vec::new());

/// Every virtio-gpu found at boot, in PCI order.
pub fn devices() -> Vec<&'static Gpu> {
    DEVICES.lock().clone()
}

/// Probes every virtio-gpu function (needs interrupts and the scheduler).
/// Returns how many work.
pub fn init() -> usize {
    let mut n = 0;
    for f in super::pci::functions() {
        if (f.vendor, f.device) != (0x1AF4, 0x1050) {
            continue;
        }
        match probe(&f) {
            Ok(g) => {
                DEVICES.lock().push(g);
                n += 1;
            }
            Err(e) => kwarn!("virtio-gpu {}: {}", f.addr, e),
        }
    }
    n
}

fn on_ctrl(ctx: usize) {
    // SAFETY: `ctx` is a leaked Gpu (never freed).
    let g = unsafe { &*(ctx as *const Gpu) };
    g.ctrl_done.complete(0);
}

fn on_cursor(ctx: usize) {
    // SAFETY: as above.
    let g = unsafe { &*(ctx as *const Gpu) };
    g.cursor_done.complete(0);
}

fn on_config(ctx: usize) {
    // SAFETY: as above.
    let g = unsafe { &*(ctx as *const Gpu) };
    g.config_changed();
}

/// One vector for everything (a device with fewer than three entries).
fn on_any(ctx: usize) {
    on_ctrl(ctx);
    on_cursor(ctx);
    on_config(ctx);
}

/// Sets up virtio-gpu function `f`; returns the device, or why not.
pub fn probe(f: &Function) -> Result<&'static Gpu, &'static str> {
    if !f.bars.iter().any(|b| matches!(b, Bar::Memory { .. })) {
        return Err("no memory BAR");
    }
    let t = Transport::start(f)?;
    let failed = |why: &'static str| {
        t.fail();
        Err(why)
    };
    if t.device_features() & F_VERSION_1 == 0 {
        return failed("device does not offer VIRTIO_F_VERSION_1");
    }
    // 2D only: no virgl, no blobs.
    let edid = t.device_features() & F_EDID;
    if !t.set_features(F_VERSION_1 | edid) {
        return failed("device rejected the feature set");
    }
    let scanouts = mmio_r32(t.device + 8);
    if scanouts == 0 || scanouts as usize > MAX_SCANOUTS {
        return failed("no scan-outs");
    }
    let ctrl = match SplitQueue::new(&t, 0, 2 * MAX_BATCH as u16) {
        Ok(q) if q.size >= 2 => q,
        Ok(_) => return failed("the control queue is too small"),
        Err(e) => return failed(e),
    };
    let cursor = match SplitQueue::new(&t, 1, 16) {
        Ok(q) => q,
        Err(e) => return failed(e),
    };
    let batch = usize::from(ctrl.size / 2).min(MAX_BATCH);
    let (Some(slots), Some(slot)) = (DmaBuffer::new(batch * SLOT), DmaBuffer::new(4096)) else { return failed("out of memory") };
    let g: &'static Gpu = Box::leak(Box::new(Gpu {
        function: *f,
        t,
        scanouts,
        has_edid: edid != 0,
        ctrl: Mutex::new(Ctrl { q: ctrl, slots, batch }),
        ctrl_data: AtomicPtr::new(core::ptr::null_mut()),
        cursor: Mutex::new(CursorQ { q: cursor, slot }),
        ctrl_done: Completion::new(),
        cursor_done: Completion::new(),
        dead: AtomicBool::new(false),
        next_fence: AtomicU64::new(0),
        next_resource: AtomicU32::new(1),
        events: AtomicU32::new(0),
        stats: Stats::default(),
    }));
    // (The device is never freed, so the queue stays where it is.)
    g.ctrl_data.store(&raw mut *g.ctrl.lock(), Ordering::Release);
    let Some(msix) = f.msix() else { return failed("no MSI-X") };
    let ctx = g as *const Gpu as usize;
    // Entry 0: the control queue, 1: the cursor queue, 2: configuration
    // changes; or all on entry 0.
    let vectors: [u16; 3] = if msix.entries >= 3 {
        for (i, handler) in [on_ctrl as fn(usize), on_cursor, on_config].into_iter().enumerate() {
            let Some(msg) = irq::allocate(handler, ctx) else { return failed("no free interrupt vector") };
            msix.set(i, msg);
        }
        [0, 1, 2]
    } else {
        let Some(msg) = irq::allocate(on_any, ctx) else { return failed("no free interrupt vector") };
        msix.set(0, msg);
        [0, 0, 0]
    };
    msix.enable();
    let ok = t.set_config_vector(vectors[2]) && t.enable_queue(&g.ctrl.lock().q, vectors[0]) && t.enable_queue(&g.cursor.lock().q, vectors[1]);
    if !ok {
        msix.disable();
        return failed("device refused the MSI-X vectors");
    }
    t.driver_ok();
    // Events raised before the driver listened.
    g.config_changed();
    Ok(g)
}

impl Gpu {
    /// A resource id not used before on this device.
    pub fn new_resource_id(&self) -> u32 {
        self.next_resource.fetch_add(1, Ordering::Relaxed)
    }

    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    /// Takes the event bits the device raised since the last call.
    pub fn take_events(&self) -> u32 {
        self.events.swap(0, Ordering::AcqRel)
    }

    fn config_changed(&self) {
        let ev = mmio_r32(self.t.device);
        if ev != 0 {
            mmio_w32(self.t.device + 4, ev);
            self.events.fetch_or(ev, Ordering::AcqRel);
            self.stats.events.fetch_add(1, Ordering::Relaxed);
            crate::gui::display::device_event();
        }
    }

    /// Resets the device after a timeout: it lets go of every buffer.
    fn give_up(&self) {
        super::virtio::reset(self.t.common, &self.function);
        self.dead.store(true, Ordering::Release);
        kwarn!("virtio-gpu {} reset after a command timed out; it is offline", self.function.addr);
    }

    /// Waits until the device has given back every chain offered on `q`
    /// (armed `done` before the notify). The interrupt only says
    /// "something happened"; if none comes for [`POLL_US`] the ring is
    /// looked at anyway, so a lost interrupt or wake-up delays the caller
    /// instead of stopping it. After [`TIMEOUT_MS`] the device is given up.
    fn wait_used(&self, done: &Completion, q: &SplitQueue) -> Result<(), GpuError> {
        let limit = cpu::rdtsc().saturating_add(time::us_to_ticks(TIMEOUT_MS * 1000));
        while !q.all_used() {
            let now = cpu::rdtsc();
            if now >= limit {
                self.give_up();
                return Err(GpuError::Timeout);
            }
            if done.wait_deadline(now.saturating_add(time::us_to_ticks(POLL_US)).min(limit)) {
                done.reset();
            } else if q.all_used() {
                if self.stats.polled.fetch_add(1, Ordering::Relaxed) == 0 {
                    kwarn!("virtio-gpu {}: commands done without an interrupt within {} ms", self.function.addr, POLL_US / 1000);
                }
            }
        }
        Ok(())
    }

    /// Runs `cmds` on the control queue; see [`submit_with`](Self::submit_with).
    pub fn submit(&self, cmds: &[Cmd]) -> Result<(), GpuError> {
        self.submit_with(cmds.iter().copied(), |_, _| {})
    }

    /// Runs `cmds` on the control queue, in batches, the last of each batch
    /// fenced; calls `each(index, response bytes)` for every command once
    /// its batch is back. The first error response fails the call (after
    /// its batch has been read).
    pub fn submit_with(&self, cmds: impl Iterator<Item = Cmd>, mut each: impl FnMut(usize, &[u8])) -> Result<(), GpuError> {
        if self.is_dead() {
            return Err(GpuError::Dead);
        }
        let mut c = self.ctrl.lock();
        let mut cmds = cmds.peekable();
        let mut index = 0usize;
        while cmds.peek().is_some() {
            let phys = c.slots.phys();
            let mut kinds = [0u32; MAX_BATCH];
            let mut n = 0usize;
            while n < c.batch {
                let Some(mut cmd) = cmds.next() else { break };
                // The batch's last command carries a fence (unless the
                // caller gave it one).
                if (n + 1 == c.batch || cmds.peek().is_none()) && le32(&cmd.buf, 4) & FLAG_FENCE == 0 {
                    cmd = cmd.fenced(self.next_fence.fetch_add(1, Ordering::Relaxed) + 1);
                }
                let at = n * SLOT;
                // SAFETY: the slot lies inside the buffer (n < batch); the
                // device reads it only after `notify`.
                unsafe { core::ptr::copy_nonoverlapping(cmd.buf.as_ptr(), c.slots.ptr().add(at), cmd.len) };
                c.slots.write::<u32>(at + RESP, 0);
                let d = (2 * n) as u16;
                c.q.set_desc(d, phys + at as u64, cmd.len as u32, DESC_NEXT, d + 1);
                c.q.set_desc(d + 1, phys + (at + RESP) as u64, (SLOT - RESP) as u32, DESC_WRITE, 0);
                c.q.push(d);
                kinds[n] = cmd.kind();
                n += 1;
            }
            self.ctrl_done.reset();
            c.q.notify();
            self.wait_used(&self.ctrl_done, &c.q)?;
            c.q.take_used();
            self.stats.batches.fetch_add(1, Ordering::Relaxed);
            self.stats.commands.fetch_add(n as u64, Ordering::Relaxed);
            let mut error = None;
            for (i, &kind) in kinds.iter().enumerate().take(n) {
                let at = i * SLOT + RESP;
                let resp = &c.slots.as_slice()[at..at + (SLOT - RESP)];
                let code = le32(resp, 0);
                if !(RESP_OK_NODATA..RESP_ERR_UNSPEC).contains(&code) && error.is_none() {
                    error = Some(GpuError::Response { cmd: kind, resp: code, index: index + i });
                }
                each(index + i, resp);
            }
            index += n;
            if let Some(e) = error {
                self.stats.errors.fetch_add(1, Ordering::Relaxed);
                return Err(e);
            }
        }
        Ok(())
    }

    /// Runs one command; returns its response header.
    pub fn command(&self, cmd: Cmd) -> Result<Response, GpuError> {
        let mut r = Response::default();
        let result = self.submit_with(core::iter::once(cmd), |_, b| {
            r = Response { kind: le32(b, 0), flags: le32(b, 4), fence: le64(b, 8) };
        });
        match result {
            Ok(()) | Err(GpuError::Response { .. }) => Ok(r),
            Err(e) => Err(e),
        }
    }

    /// The scan-outs' modes (GET_DISPLAY_INFO).
    pub fn display_info(&self) -> Result<[Mode; MAX_SCANOUTS], GpuError> {
        let mut modes = [Mode::default(); MAX_SCANOUTS];
        let mut kind = 0;
        self.submit_with(core::iter::once(get_display_info()), |_, b| {
            kind = le32(b, 0);
            for (i, m) in modes.iter_mut().enumerate() {
                let o = HDR + i * 24;
                *m = Mode { x: le32(b, o), y: le32(b, o + 4), width: le32(b, o + 8), height: le32(b, o + 12), enabled: le32(b, o + 16) != 0 };
            }
        })?;
        if kind != RESP_OK_DISPLAY_INFO {
            return Err(GpuError::Response { cmd: CMD_GET_DISPLAY_INFO, resp: kind, index: 0 });
        }
        Ok(modes)
    }

    /// Runs `cmd` followed by the memory `more` (address and length of each
    /// part) alone on the control queue; the answer goes into `answer`, or
    /// is only looked at. Returns its type.
    fn exchange(&self, cmd: Cmd, more: impl ExactSizeIterator<Item = (u64, u32)>, answer: Option<&DmaBuffer>) -> Result<u32, GpuError> {
        if self.is_dead() {
            return Err(GpuError::Dead);
        }
        let mut c = self.ctrl.lock();
        let parts = more.len();
        if parts + 2 > usize::from(c.q.size) {
            return Err(GpuError::NoMemory);
        }
        // SAFETY: a request fits the first slot; the device reads it only
        // after `notify`.
        unsafe { core::ptr::copy_nonoverlapping(cmd.buf.as_ptr(), c.slots.ptr(), cmd.len) };
        let (to, len) = answer.map_or((c.slots.phys() + RESP as u64, SLOT - RESP), |a| (a.phys(), a.len()));
        c.slots.write::<u32>(RESP, 0);
        c.q.set_desc(0, c.slots.phys(), cmd.len as u32, DESC_NEXT, 1);
        for (i, (at, len)) in more.enumerate() {
            c.q.set_desc(i as u16 + 1, at, len, DESC_NEXT, i as u16 + 2);
        }
        c.q.set_desc(parts as u16 + 1, to, len as u32, DESC_WRITE, 0);
        c.q.push(0);
        self.ctrl_done.reset();
        c.q.notify();
        self.wait_used(&self.ctrl_done, &c.q)?;
        c.q.take_used();
        self.stats.batches.fetch_add(1, Ordering::Relaxed);
        self.stats.commands.fetch_add(1, Ordering::Relaxed);
        let kind = answer.map_or_else(|| c.slots.read::<u32>(RESP), |a| a.read::<u32>(0));
        if !(RESP_OK_NODATA..RESP_ERR_UNSPEC).contains(&kind) {
            self.stats.errors.fetch_add(1, Ordering::Relaxed);
            return Err(GpuError::Response { cmd: cmd.kind(), resp: kind, index: 0 });
        }
        Ok(kind)
    }

    /// Gives resource `id` the memory of `backing`.
    pub fn attach_backing(&self, id: u32, backing: &Backing) -> Result<(), GpuError> {
        self.exchange(attach_header(id, backing.count() as u32), backing.list(), None).map(|_| ())
    }

    /// The EDID of the display on `scanout`; empty if the device has none.
    pub fn edid(&self, scanout: u32) -> Result<Vec<u8>, GpuError> {
        /// Where the answer has the size, and the bytes (at most 1,024).
        const SIZE: usize = HDR;
        const BYTES: usize = HDR + 8;
        if !self.has_edid {
            return Ok(Vec::new());
        }
        let answer = DmaBuffer::new(BYTES + 1024).ok_or(GpuError::NoMemory)?;
        let kind = self.exchange(Cmd::new(CMD_GET_EDID).u32(scanout).u32(0), core::iter::empty(), Some(&answer))?;
        if kind != RESP_OK_EDID {
            return Err(GpuError::Response { cmd: CMD_GET_EDID, resp: kind, index: 0 });
        }
        let n = (answer.read::<u32>(SIZE) as usize).min(1024);
        Ok(answer.as_slice()[BYTES..BYTES + n].to_vec())
    }

    /// Runs one command on the cursor queue and waits until the device
    /// has taken it.
    pub fn cursor_command(&self, cmd: Cmd) -> Result<(), GpuError> {
        if self.is_dead() {
            return Err(GpuError::Dead);
        }
        let mut c = self.cursor.lock();
        // SAFETY: the request fits the slot's page; the device reads it
        // only after `notify`.
        unsafe { core::ptr::copy_nonoverlapping(cmd.buf.as_ptr(), c.slot.ptr(), cmd.len) };
        c.q.set_desc(0, c.slot.phys(), cmd.len as u32, 0, 0);
        c.q.push(0);
        self.cursor_done.reset();
        c.q.notify();
        self.wait_used(&self.cursor_done, &c.q)?;
        c.q.take_used();
        self.stats.cursor_commands.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// The panic screen: transfers and flushes the whole of resource `id`
    /// (`w` x `h`) without sleeping or waiting for locks. Often a present
    /// holds the queue then, asleep until its commands are done: they are
    /// waited for first. Waits at most half a second.
    pub fn panic_flush(&self, id: u32, w: u32, h: u32) {
        if self.is_dead() || !crate::panic::is_panicking() {
            return;
        }
        // SAFETY: the queue, once the probe has set it. Whoever has it
        // locked never runs again: the other CPUs are halted, and this one
        // only reports the panic.
        let Some(c) = (unsafe { self.ctrl_data.load(Ordering::Acquire).as_mut() }) else { return };
        if c.batch < 2 {
            return;
        }
        // Its holder may have been stopped before it told the device.
        c.q.notify();
        let deadline = cpu::rdtsc() + time::us_to_ticks(500_000);
        while !c.q.all_used() {
            if cpu::rdtsc() > deadline {
                return;
            }
            core::hint::spin_loop();
        }
        c.q.take_used();
        let (base, phys) = (c.slots.ptr(), c.slots.phys());
        let full = [0, 0, w, h];
        for (n, cmd) in [transfer(id, full, 0), flush(id, full)].into_iter().enumerate() {
            let at = n * SLOT;
            // SAFETY: slots 0 and 1 exist (the batch is at least two).
            unsafe { core::ptr::copy_nonoverlapping(cmd.buf.as_ptr(), base.add(at), cmd.len) };
            let d = (2 * n) as u16;
            c.q.set_desc(d, phys + at as u64, cmd.len as u32, DESC_NEXT, d + 1);
            c.q.set_desc(d + 1, phys + (at + RESP) as u64, (SLOT - RESP) as u32, DESC_WRITE, 0);
            c.q.push(d);
        }
        c.q.notify();
        while !c.q.all_used() && cpu::rdtsc() < deadline {
            core::hint::spin_loop();
        }
        c.q.take_used();
    }
}

/// A resource of the screen's size for a scan-out: the kernel draws into
/// its backing (`pixels`, cached memory, rows `width` pixels apart) and then
/// transfers and flushes the rectangles that changed.
pub struct Scanout {
    pub gpu: &'static Gpu,
    pub index: u32,
    pub resource: u32,
    pub width: u32,
    pub height: u32,
    backing: Backing,
    /// The scan-out shows it.
    on: AtomicBool,
}

impl Scanout {
    /// Makes a black B8G8R8X8 resource of `width` x `height` with memory of
    /// its own; nothing shows it yet. Undoes what it did on failure.
    pub fn new(gpu: &'static Gpu, index: u32, width: u32, height: u32) -> Result<Scanout, GpuError> {
        if index >= gpu.scanouts || width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(GpuError::Invalid);
        }
        let backing = Backing::new(width as usize * height as usize * 4).ok_or(GpuError::NoMemory)?;
        let resource = gpu.new_resource_id();
        gpu.submit(&[create_2d(resource, FORMAT_B8G8R8X8, width, height)])?;
        // From here on the resource goes with the object.
        let s = Scanout { gpu, index, resource, width, height, backing, on: AtomicBool::new(false) };
        gpu.attach_backing(resource, &s.backing)?;
        Ok(s)
    }

    /// Shows it, as it is now, in the place of what the scan-out showed.
    pub fn show(&self) -> Result<(), GpuError> {
        let (id, full) = (self.resource, [0, 0, self.width, self.height]);
        self.gpu.submit(&[transfer(id, full, 0), set_scanout(self.index, id, full), flush(id, full)])?;
        self.on.store(true, Ordering::Release);
        Ok(())
    }

    /// Another one is shown in its place.
    fn replaced(&self) {
        self.on.store(false, Ordering::Release);
    }

    /// Kernel address of the backing's first pixel.
    pub fn pixels(&self) -> u64 {
        self.backing.base()
    }

    /// How many pieces its memory has.
    pub fn pieces(&self) -> usize {
        self.backing.count()
    }

    /// Transfers and flushes the parts of rectangles `(left, top, right,
    /// bottom)` that lie on the screen: every transfer first, then every
    /// flush, in batches.
    pub fn flush_rects(&self, rects: &[[i32; 4]]) -> Result<(), GpuError> {
        let (w, h, id) = (self.width, self.height, self.resource);
        let clip = |r: &[i32; 4]| {
            let at = |v: i32, max: u32| (v.max(0) as u32).min(max);
            let (x0, y0, x1, y1) = (at(r[0], w), at(r[1], h), at(r[2], w), at(r[3], h));
            (x0 < x1 && y0 < y1).then(|| [x0, y0, x1 - x0, y1 - y0])
        };
        let transfers = rects.iter().filter_map(clip).map(|r| transfer(id, r, (u64::from(r[1]) * u64::from(w) + u64::from(r[0])) * 4));
        let flushes = rects.iter().filter_map(clip).map(|r| flush(id, r));
        self.gpu.submit_with(transfers.chain(flushes), |_, _| {})
    }
}

impl Drop for Scanout {
    fn drop(&mut self) {
        // The device lets go of the backing before it is freed (a dead one
        // already has).
        if *self.on.get_mut() {
            let _ = self.gpu.submit(&[set_scanout(self.index, 0, [0; 4])]);
        }
        let _ = self.gpu.submit(&[unref(self.resource)]);
    }
}

/// The cursor plane of a scan-out: a 64x64 B8G8R8A8 resource with
/// straight (not premultiplied) alpha.
pub struct CursorPlane {
    pub gpu: &'static Gpu,
    pub scanout: u32,
    pub resource: u32,
    image: DmaBuffer,
}

impl CursorPlane {
    pub fn new(gpu: &'static Gpu, scanout: u32) -> Result<CursorPlane, GpuError> {
        if scanout >= gpu.scanouts {
            return Err(GpuError::Invalid);
        }
        let bytes = (CURSOR_SIZE * CURSOR_SIZE * 4) as usize;
        let image = DmaBuffer::new(bytes).ok_or(GpuError::NoMemory)?;
        let id = gpu.new_resource_id();
        gpu.submit(&[create_2d(id, FORMAT_B8G8R8A8, CURSOR_SIZE, CURSOR_SIZE)])?;
        if let Err(e) = gpu.submit(&[attach(id, &[(image.phys(), bytes as u32)])]) {
            let _ = gpu.submit(&[unref(id)]);
            return Err(e);
        }
        Ok(CursorPlane { gpu, scanout, resource: id, image })
    }

    /// Writes the image (64x64 pixels, rows 64 apart) and transfers it.
    pub fn set_image(&self, pixels: &[u32]) -> Result<(), GpuError> {
        for (i, &p) in pixels.iter().take((CURSOR_SIZE * CURSOR_SIZE) as usize).enumerate() {
            self.image.write::<u32>(4 * i, p);
        }
        self.gpu.submit(&[transfer(self.resource, [0, 0, CURSOR_SIZE, CURSOR_SIZE], 0)])
    }

    /// Shows the image with its hot spot at (x, y) (the device reads the
    /// image again).
    pub fn show(&self, x: i32, y: i32, hot_x: u32, hot_y: u32) -> Result<(), GpuError> {
        self.gpu.cursor_command(update_cursor(self.scanout, x as u32, y as u32, self.resource, hot_x, hot_y))
    }

    pub fn move_to(&self, x: i32, y: i32) -> Result<(), GpuError> {
        self.gpu.cursor_command(move_cursor(self.scanout, x as u32, y as u32))
    }

    pub fn hide(&self) -> Result<(), GpuError> {
        self.gpu.cursor_command(update_cursor(self.scanout, 0, 0, 0, 0, 0))
    }
}

impl Drop for CursorPlane {
    fn drop(&mut self) {
        let _ = self.hide();
        let _ = self.gpu.submit(&[unref(self.resource)]);
    }
}

// SAFETY: MMIO addresses are only touched under the queue mutexes, during
// probe, or by the configuration interrupt (two registers of its own).
unsafe impl Send for Gpu {}
unsafe impl Sync for Gpu {}
