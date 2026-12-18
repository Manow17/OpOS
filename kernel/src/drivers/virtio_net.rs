//! virtio-net over modern virtio-pci (OASIS virtio 1.x, "Network Device"):
//! one receive and one transmit split queue, MSI-X, the MAC address
//! (VIRTIO_NET_F_MAC) and the link status (VIRTIO_NET_F_STATUS, changes
//! come as a configuration interrupt). Every buffer starts with the
//! 12-byte header. Three offloads are taken when the device offers them
//! (QEMU offers the checksum ones only over a backend that carries the
//! header itself, such as tap: not over `user` or `stream`):
//!
//! * **Checksums sent** (VIRTIO_NET_F_CSUM): a TCP or UDP checksum the
//!   stack leaves to the device goes as NEEDS_CSUM with its start and
//!   offset; the IPv4 header's checksum is always done here.
//! * **Checksums received** (VIRTIO_NET_F_GUEST_CSUM): DATA_VALID marks a
//!   frame whose TCP or UDP checksum the device checked; NEEDS_CSUM marks
//!   one that never had its checksum finished (from another guest on the
//!   host), which is finished here, its start and offset checked first.
//! * **Merged receive buffers** (VIRTIO_NET_F_MRG_RXBUF): the device may
//!   spread a frame over several buffers, the first one's header saying
//!   how many. The parts are gathered into one frame (copied: a frame of
//!   one buffer, the usual case, is handed on in place).
//!
//! * **Receive:** the queue is kept full of 2 KiB buffers, one descriptor
//!   each (two buffers per page, so each is physically contiguous; a frame
//!   of 1514 bytes and its header fit). The `net` thread takes used
//!   buffers, checks what the device says about them (the buffer must be
//!   one on the ring, the length must hold a header and fit the buffer,
//!   the frame must hold an Ethernet header and be no longer than the
//!   longest, no segmentation offload it did not ask for, a buffer count
//!   the ring can hold), hands the frame on and puts the buffers straight
//!   back. A test can make the driver post shorter buffers, so frames
//!   must be spread ([`Device::set_rx_buffer_length`]).
//! * **Transmit:** a free buffer gets the header and the frame (padded to
//!   60 bytes), goes on the queue, and the device is notified unless it
//!   said it needs no notification. Finished buffers are reclaimed by the
//!   `net` thread and by a sender that finds none free.
//! * **Interrupts:** the receive interrupt's handler asks the device for no
//!   more interrupts (VIRTQ_AVAIL_F_NO_INTERRUPT) and wakes the `net`
//!   thread, which asks for them again once the ring is empty. Transmit
//!   interrupts stay off unless a sender waits for a free buffer.
//!
//! The device's memory (queues and buffers) is never freed: devices are
//! found at boot and live as long as the system.

use super::dma::DmaBuffer;
use super::net::{self, Checksum, Counters, Device, Fault, Filter, HEADER, L4Checksum, Link, MAX_FRAME, MIN_TX_FRAME, Offloads, RxInfo, TxChecksum, TxError};
use super::pci::{Bar, Function};
use super::virtio::{C_CONFIG_GENERATION, DESC_WRITE, F_VERSION_1, SplitQueue, Transport, mask_queue, mmio_r8, mmio_r16, mmio_r32};
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{irq, random};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

const F_CSUM: u64 = 1 << 0;
const F_GUEST_CSUM: u64 = 1 << 1;
const F_MAC: u64 = 1 << 5;
const F_MRG_RXBUF: u64 = 1 << 15;
const F_STATUS: u64 = 1 << 16;
const F_SPEED_DUPLEX: u64 = 1 << 63;
const S_LINK_UP: u16 = 1;
/// virtio_net_hdr flags: the checksum from csum_start is left to finish;
/// the device checked the checksum.
const HDR_F_NEEDS_CSUM: u8 = 1;
const HDR_F_DATA_VALID: u8 = 2;
/// The shortest receive buffer the test hook posts.
const MIN_RX_BUF: usize = 64;

/// virtio_net_hdr with num_buffers (always there in virtio 1.x).
pub const NET_HDR: usize = 12;
/// One receive or transmit buffer.
pub const BUF: usize = 2048;
const RX_QUEUE: u16 = 0;
const TX_QUEUE: u16 = 1;
/// Entries asked for in each queue (the device may offer fewer).
const QUEUE_SIZE: u16 = 256;
/// A head the hook reports for a buffer that does not exist.
const BOGUS_ID: u32 = 0xFFFF_0001;

/// A queue and its buffers, buffer `i` belonging to descriptor `i`.
struct Ring {
    q: SplitQueue,
    pages: Vec<DmaBuffer>,
    /// Buffers the device holds.
    in_flight: Vec<bool>,
    /// The length each receive buffer was posted with (the device may
    /// write no more of it).
    posted: Vec<u32>,
    /// A frame gathered from several buffers.
    scratch: Vec<u8>,
    /// Receive buffers read in this batch, posted again at its end: until
    /// then a used element naming one again is the device's mistake, not
    /// a frame (a buffer posted at once would pass for one it holds).
    later: Vec<u16>,
}

impl Ring {
    fn new(q: SplitQueue) -> Option<Ring> {
        let n = usize::from(q.size);
        let mut pages = Vec::with_capacity(n.div_ceil(2));
        for _ in 0..n.div_ceil(2) {
            pages.push(DmaBuffer::new(4096)?);
        }
        Some(Ring { q, pages, in_flight: vec![false; n], posted: vec![0; n], scratch: Vec::new(), later: Vec::with_capacity(n) })
    }

    fn phys(&self, i: u16) -> u64 {
        self.pages[usize::from(i) / 2].phys() + (usize::from(i) % 2 * BUF) as u64
    }

    fn buffer(&mut self, i: u16) -> &mut [u8] {
        let page = &self.pages[usize::from(i) / 2];
        // SAFETY: half of a page this ring owns; the device does not hold
        // it (callers only touch buffers that are not in flight).
        unsafe { core::slice::from_raw_parts_mut(page.ptr().add(usize::from(i) % 2 * BUF), BUF) }
    }

    /// Puts receive buffer `i` on the ring, `len` bytes of it (published
    /// later).
    fn post_rx(&mut self, i: u16, len: u32) {
        self.q.set_desc(i, self.phys(i), len, DESC_WRITE, 0);
        self.in_flight[usize::from(i)] = true;
        self.posted[usize::from(i)] = len;
        self.q.push(i);
    }
}

struct Tx {
    ring: Ring,
    free: Vec<u16>,
}

pub struct VirtioNet {
    function: Function,
    t: Transport,
    mac: [u8; 6],
    has_status: bool,
    mbps: u32,
    /// The offloads taken (see the module's documentation).
    tx_csum: bool,
    rx_csum: bool,
    merged: bool,
    /// Bytes of each receive buffer posted (the test hook shortens it).
    rx_post: AtomicU32,
    rx: Mutex<Ring>,
    tx: SpinLock<Tx>,
    rx_size: u16,
    tx_size: u16,
    /// Driver-ring flags of each queue (the interrupt handlers mask there).
    rx_flags: u64,
    tx_flags: u64,
    link_up: AtomicBool,
    /// A configuration interrupt came and has not been looked at.
    config_pending: AtomicBool,
    /// A transmit interrupt came since a sender started waiting.
    tx_irq: AtomicBool,
    tx_waiters: WaitQueue,
    fault: SpinLock<Option<Fault>>,
    /// The real buffer behind an id the hook made up (to put back).
    hidden: SpinLock<Option<u16>>,
    counters: Counters,
    dead: AtomicBool,
}

fn device(ctx: usize) -> &'static VirtioNet {
    // SAFETY: `ctx` is a VirtioNet whose Arc was leaked for the interrupt
    // context: it is never freed.
    unsafe { &*(ctx as *const VirtioNet) }
}

fn on_rx(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    mask_queue(d.rx_flags);
    net::wake();
}

fn on_tx(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    mask_queue(d.tx_flags);
    d.tx_irq.store(true, Ordering::Release);
    d.tx_waiters.wake_all();
}

fn on_config(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    d.config_pending.store(true, Ordering::Release);
    net::wake();
}

/// One vector for everything (a device with fewer than three entries).
fn on_any(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    mask_queue(d.rx_flags);
    mask_queue(d.tx_flags);
    d.tx_irq.store(true, Ordering::Release);
    d.config_pending.store(true, Ordering::Release);
    d.tx_waiters.wake_all();
    net::wake();
}

/// Probes every virtio-net function and registers each that works as an
/// interface. Returns how many.
pub fn init() -> usize {
    let mut n = 0;
    for f in super::pci::functions() {
        if f.vendor != 0x1AF4 || !matches!(f.device, 0x1000 | 0x1041) {
            continue;
        }
        match probe(&f) {
            Ok(d) => {
                let iface = net::register(d.clone());
                let taken = [(d.merged, ", merged buffers"), (d.tx_csum, ", checksums sent"), (d.rx_csum, ", checksums received")];
                let extra: String = taken.iter().filter(|t| t.0).map(|t| t.1).collect();
                kok!(
                    "Network: {} is {} ({}), MAC {}, link {}",
                    iface.name,
                    d.describe(),
                    format!("{} + {} buffers{extra}", d.rx_size, d.tx_size),
                    net::mac_string(&d.mac),
                    if d.link().up { "up" } else { "down" }
                );
                n += 1;
            }
            Err(e) => kwarn!("virtio-net {}: {}", f.addr, e),
        }
    }
    n
}

/// Reads the device configuration consistently (again while the device
/// changes it under the driver: the configuration generation).
fn read_config<T>(t: &Transport, mut read: impl FnMut() -> T) -> T {
    loop {
        let before = mmio_r8(t.common + C_CONFIG_GENERATION);
        let v = read();
        if mmio_r8(t.common + C_CONFIG_GENERATION) == before {
            return v;
        }
    }
}

/// Sets up virtio-net function `f`; returns the device, or why not.
pub fn probe(f: &Function) -> Result<Arc<VirtioNet>, &'static str> {
    if !f.bars.iter().any(|b| matches!(b, Bar::Memory { .. })) {
        return Err("no memory BAR");
    }
    let t = Transport::start(f)?;
    let failed = |why: &'static str| {
        t.fail();
        Err(why)
    };
    let offered = t.device_features();
    if offered & F_VERSION_1 == 0 {
        return failed("device does not offer VIRTIO_F_VERSION_1");
    }
    let wanted = offered & (F_VERSION_1 | F_MAC | F_STATUS | F_SPEED_DUPLEX | F_CSUM | F_GUEST_CSUM | F_MRG_RXBUF);
    if !t.set_features(wanted) {
        return failed("device rejected the feature set");
    }
    let mac = if wanted & F_MAC != 0 {
        read_config(&t, || core::array::from_fn(|i| mmio_r8(t.device + i as u64)))
    } else {
        // A random locally administered unicast address.
        let mut m = [0u8; 6];
        random::fill(&mut m);
        m[0] = (m[0] & !1) | 2;
        m
    };
    let mbps = if wanted & F_SPEED_DUPLEX != 0 {
        match read_config(&t, || mmio_r32(t.device + 12)) {
            u32::MAX => 0,
            s => s,
        }
    } else {
        0
    };
    let (rxq, txq) = match (SplitQueue::new(&t, RX_QUEUE, QUEUE_SIZE), SplitQueue::new(&t, TX_QUEUE, QUEUE_SIZE)) {
        (Ok(r), Ok(t)) if r.size >= 2 && t.size >= 2 => (r, t),
        (Err(e), _) | (_, Err(e)) => return failed(e),
        _ => return failed("a queue is too small"),
    };
    let (Some(mut rx), Some(tx)) = (Ring::new(rxq), Ring::new(txq)) else { return failed("out of memory") };
    let (rx_size, tx_size) = (rx.q.size, tx.q.size);
    for i in 0..rx_size {
        rx.post_rx(i, BUF as u32);
    }
    let (rx_flags, tx_flags) = (rx.q.avail_flags_address(), tx.q.avail_flags_address());
    let d = Arc::new(VirtioNet {
        function: *f,
        t,
        mac,
        has_status: wanted & F_STATUS != 0,
        mbps,
        tx_csum: wanted & F_CSUM != 0,
        rx_csum: wanted & F_GUEST_CSUM != 0,
        merged: wanted & F_MRG_RXBUF != 0,
        rx_post: AtomicU32::new(BUF as u32),
        rx: Mutex::new(rx),
        tx: SpinLock::new(Tx { ring: tx, free: (0..tx_size).rev().collect() }),
        rx_size,
        tx_size,
        rx_flags,
        tx_flags,
        link_up: AtomicBool::new(true),
        config_pending: AtomicBool::new(false),
        tx_irq: AtomicBool::new(false),
        tx_waiters: WaitQueue::new(),
        fault: SpinLock::new(None),
        hidden: SpinLock::new(None),
        counters: Counters::default(),
        dead: AtomicBool::new(false),
    });
    let Some(msix) = f.msix() else { return failed("no MSI-X") };
    // The interrupt context outlives everything: this reference is never
    // given back.
    let ctx = Arc::into_raw(d.clone()) as usize;
    // Entry 0: receive, 1: transmit, 2: configuration changes; or all on 0.
    let vectors: [u16; 3] = if msix.entries >= 3 {
        for (i, handler) in [on_rx as fn(usize), on_tx, on_config].into_iter().enumerate() {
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
    let ok = {
        let rx = d.rx.lock();
        let tx = d.tx.lock();
        tx.ring.q.set_interrupts(false);
        d.t.set_config_vector(vectors[2]) && d.t.enable_queue(&rx.q, vectors[0]) && d.t.enable_queue(&tx.ring.q, vectors[1])
    };
    if !ok {
        msix.disable();
        // The device was given the queues: it lets go of them before the
        // driver gives up (the memory stays allocated regardless).
        super::virtio::reset(d.t.common, f);
        return Err("device refused the MSI-X vectors");
    }
    d.t.driver_ok();
    {
        let rx = d.rx.lock();
        rx.q.publish();
        rx.q.kick();
    }
    d.link_up.store(d.read_link(), Ordering::Release);
    Ok(d)
}

impl VirtioNet {
    fn read_link(&self) -> bool {
        !self.has_status || read_config(&self.t, || mmio_r16(self.t.device + 6)) & S_LINK_UP != 0
    }

    /// Takes back finished transmit buffers (the lock held).
    fn reclaim_locked(tx: &mut Tx, counters: &Counters) -> usize {
        let mut n = 0;
        while let Some((id, _)) = tx.ring.q.pop_used() {
            let ok = id < u32::from(tx.ring.q.size) && tx.ring.in_flight[id as usize];
            if !ok {
                Counters::add(&counters.tx_bad_completions, 1);
                continue;
            }
            tx.ring.in_flight[id as usize] = false;
            tx.free.push(id as u16);
            n += 1;
        }
        n
    }

    /// Takes receive buffer `id` back from the device; None if the device
    /// named one it does not hold (the buffer behind an id the fault hook
    /// made up goes back on the ring).
    fn take_rx(&self, ring: &mut Ring, id: u32, post: u32) -> Option<u16> {
        if id >= u32::from(ring.q.size) || !ring.in_flight[id as usize] {
            if let Some(real) = self.hidden.lock().take() {
                ring.in_flight[usize::from(real)] = false;
                ring.post_rx(real, post);
            }
            return None;
        }
        ring.in_flight[id as usize] = false;
        Some(id as u16)
    }

    /// What header `hdr` says of the checksums of `frame` (one whose
    /// checksum was left to finish is finished); None if it says what
    /// cannot be.
    fn rx_checksum(&self, hdr: &[u8; NET_HDR], frame: &mut [u8]) -> Option<RxInfo> {
        if !self.rx_csum {
            return Some(RxInfo { checksum: Checksum::NotChecked });
        }
        let checked = RxInfo { checksum: Checksum::Checked { ipv4: None, l4: Some(true) } };
        if hdr[0] & HDR_F_NEEDS_CSUM != 0 {
            let start = u16::from_le_bytes([hdr[6], hdr[7]]);
            let offset = u16::from_le_bytes([hdr[8], hdr[9]]);
            if usize::from(start) < HEADER || usize::from(start) + usize::from(offset) + 2 > frame.len() {
                return None;
            }
            net::complete_checksums(frame, TxChecksum { ipv4_header: None, l4: Some(L4Checksum { start, offset }) });
            return Some(checked);
        }
        Some(if hdr[0] & HDR_F_DATA_VALID != 0 { checked } else { RxInfo { checksum: Checksum::NotChecked } })
    }

    /// Sends a frame of `len` bytes after header `hdr`.
    fn send(&self, len: usize, hdr: [u8; NET_HDR], fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        if self.dead.load(Ordering::Acquire) {
            return Err(TxError::Dead);
        }
        if !(HEADER..=MAX_FRAME).contains(&len) {
            Counters::add(&self.counters.tx_errors, 1);
            return Err(TxError::Length);
        }
        if !self.link_up.load(Ordering::Acquire) {
            Counters::add(&self.counters.tx_errors, 1);
            return Err(TxError::LinkDown);
        }
        let mut tx = self.tx.lock();
        if tx.free.is_empty() {
            Self::reclaim_locked(&mut tx, &self.counters);
        }
        let Some(i) = tx.free.pop() else {
            Counters::add(&self.counters.tx_full, 1);
            return Err(TxError::Full);
        };
        let wire = len.max(MIN_TX_FRAME);
        let buf = tx.ring.buffer(i);
        buf[..NET_HDR].copy_from_slice(&hdr);
        // Zero padding adds nothing to a checksum the device finishes.
        buf[NET_HDR + len..NET_HDR + wire].fill(0);
        fill(&mut buf[NET_HDR..NET_HDR + len]);
        let phys = tx.ring.phys(i);
        tx.ring.q.set_desc(i, phys, (NET_HDR + wire) as u32, 0, 0);
        tx.ring.in_flight[usize::from(i)] = true;
        tx.ring.q.push(i);
        tx.ring.q.publish();
        tx.ring.q.kick();
        Counters::add(&self.counters.tx_frames, 1);
        Counters::add(&self.counters.tx_bytes, wire as u64);
        Ok(())
    }

    /// Applies a fault the test asked for to the next used receive element.
    fn apply_fault(&self, ring: &mut Ring) {
        let mut slot = self.fault.lock();
        let Some(fault) = *slot else { return };
        let Some((id, _)) = ring.q.peek_used() else { return };
        match fault {
            Fault::RxLength(len) => {
                ring.q.corrupt_next_used(None, Some(len));
            }
            Fault::RxUnknownBuffer => {
                if id < u32::from(ring.q.size) {
                    *self.hidden.lock() = Some(id as u16);
                }
                ring.q.corrupt_next_used(Some(BOGUS_ID), None);
            }
            // Refused by inject_fault: the used ring has no error field.
            Fault::RxError => {}
        }
        *slot = None;
    }
}

impl Device for VirtioNet {
    fn describe(&self) -> String {
        format!("virtio-net {}", self.function.addr)
    }

    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&self) -> Link {
        Link { up: self.link_up.load(Ordering::Acquire), mbps: self.mbps }
    }

    fn offloads(&self) -> Offloads {
        Offloads { tx_ipv4_checksum: false, tx_l4_checksum: self.tx_csum, rx_checksum: self.rx_csum }
    }

    fn filter(&self) -> Filter {
        // Without the control queue the device passes every frame.
        Filter::Everything
    }

    fn counters(&self) -> &Counters {
        &self.counters
    }

    fn receive(&self, budget: usize, f: &mut dyn FnMut(&[u8], RxInfo)) -> usize {
        if self.dead.load(Ordering::Acquire) {
            return 0;
        }
        let mut ring = self.rx.lock();
        let post = self.rx_post.load(Ordering::Relaxed);
        let mut taken = 0;
        let mut posted = false;
        while taken < budget {
            self.apply_fault(&mut ring);
            let Some((id, len)) = ring.q.pop_used() else { break };
            taken += 1;
            posted = true;
            let Some(id) = self.take_rx(&mut ring, id, post) else {
                Counters::add(&self.counters.rx_errors, 1);
                continue;
            };
            let len = len as usize;
            let most = usize::from(ring.q.size);
            let room = (ring.posted[usize::from(id)] as usize).min(BUF);
            let buf = ring.buffer(id);
            // gso_type (byte 1) must be VIRTIO_NET_HDR_GSO_NONE: no
            // segmentation offload was negotiated. The buffer count is
            // there only with merged buffers (the device wrote it whatever
            // length it reports).
            let parts = if self.merged { usize::from(u16::from_le_bytes([buf[10], buf[11]])) } else { 1 };
            if len < NET_HDR || len > room || buf[1] != 0 || parts == 0 || parts > most {
                Counters::add(&self.counters.rx_errors, 1);
                ring.later.push(id);
                // The frame's other buffers are its, not frames: they go
                // back on the ring unread.
                if (2..=most).contains(&parts) {
                    for _ in 1..parts {
                        let Some((id, _)) = ring.q.pop_used() else { break };
                        taken += 1;
                        if let Some(id) = self.take_rx(&mut ring, id, post) {
                            ring.later.push(id);
                        }
                    }
                }
                continue;
            }
            let hdr: [u8; NET_HDR] = buf[..NET_HDR].try_into().unwrap();
            if parts == 1 {
                let frame = &mut buf[NET_HDR..len];
                match self.rx_checksum(&hdr, frame).filter(|_| (HEADER..=MAX_FRAME).contains(&frame.len())) {
                    Some(info) => {
                        Counters::add(&self.counters.rx_frames, 1);
                        Counters::add(&self.counters.rx_bytes, frame.len() as u64);
                        f(frame, info);
                    }
                    None => Counters::add(&self.counters.rx_errors, 1),
                }
                ring.later.push(id);
                continue;
            }
            // A frame in several buffers: the rest come next on the used
            // ring. Each is taken and put back whatever it holds.
            let mut frame = core::mem::take(&mut ring.scratch);
            frame.clear();
            frame.extend_from_slice(&ring.buffer(id)[NET_HDR..len]);
            ring.later.push(id);
            let mut good = true;
            for _ in 1..parts {
                let Some((id, len)) = ring.q.pop_used() else {
                    good = false;
                    break;
                };
                taken += 1;
                let Some(id) = self.take_rx(&mut ring, id, post) else {
                    good = false;
                    continue;
                };
                let len = len as usize;
                if len > (ring.posted[usize::from(id)] as usize).min(BUF) || frame.len() + len > MAX_FRAME {
                    good = false;
                } else if good {
                    frame.extend_from_slice(&ring.buffer(id)[..len]);
                }
                ring.later.push(id);
            }
            match self.rx_checksum(&hdr, &mut frame).filter(|_| good && (HEADER..=MAX_FRAME).contains(&frame.len())) {
                Some(info) => {
                    Counters::add(&self.counters.rx_frames, 1);
                    Counters::add(&self.counters.rx_merged, 1);
                    Counters::add(&self.counters.rx_bytes, frame.len() as u64);
                    f(&frame, info);
                }
                None => Counters::add(&self.counters.rx_errors, 1),
            }
            ring.scratch = frame;
        }
        let later = core::mem::take(&mut ring.later);
        for &id in &later {
            ring.post_rx(id, post);
        }
        ring.later = later;
        ring.later.clear();
        if posted {
            ring.q.publish();
            ring.q.kick();
        }
        taken
    }

    fn transmit(&self, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        self.send(len, [0; NET_HDR], fill)
    }

    fn transmit_with(&self, len: usize, csum: TxChecksum, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        // The device finishes a TCP or UDP checksum that lies inside the
        // frame; the rest is done here.
        let device = csum.l4.filter(|l| self.tx_csum && usize::from(l.start) >= HEADER && usize::from(l.start) + usize::from(l.offset) + 2 <= len);
        let mut hdr = [0u8; NET_HDR];
        if let Some(l) = device {
            hdr[0] = HDR_F_NEEDS_CSUM;
            hdr[6..8].copy_from_slice(&l.start.to_le_bytes());
            hdr[8..10].copy_from_slice(&l.offset.to_le_bytes());
        }
        let here = TxChecksum { ipv4_header: csum.ipv4_header, l4: if device.is_some() { None } else { csum.l4 } };
        self.send(len, hdr, &mut |b| {
            fill(b);
            net::complete_checksums(b, here);
        })
    }

    fn reclaim(&self) -> usize {
        let mut tx = self.tx.lock();
        Self::reclaim_locked(&mut tx, &self.counters)
    }

    fn tx_free(&self) -> usize {
        self.tx.lock().free.len()
    }

    fn tx_capacity(&self) -> usize {
        usize::from(self.tx_size)
    }

    fn wait_tx(&self, deadline: u64) -> bool {
        loop {
            {
                let mut tx = self.tx.lock();
                if !tx.free.is_empty() || Self::reclaim_locked(&mut tx, &self.counters) > 0 {
                    tx.ring.q.set_interrupts(false);
                    return true;
                }
                self.tx_irq.store(false, Ordering::Release);
                tx.ring.q.set_interrupts(true);
                // A completion before the interrupts were on: take it.
                if tx.ring.q.has_used() {
                    continue;
                }
            }
            if self.dead.load(Ordering::Acquire) {
                return false;
            }
            if self.tx_waiters.wait_timeout(|| self.tx_irq.load(Ordering::Acquire), Some(deadline), || false) != WaitResult::Satisfied {
                let mut tx = self.tx.lock();
                tx.ring.q.set_interrupts(false);
                Self::reclaim_locked(&mut tx, &self.counters);
                return !tx.free.is_empty();
            }
        }
    }

    fn rearm(&self) -> bool {
        let ring = self.rx.lock();
        ring.q.set_interrupts(true);
        let pending = ring.q.has_used() || self.config_pending.load(Ordering::Acquire);
        if pending {
            ring.q.set_interrupts(false);
        }
        pending
    }

    fn take_link_event(&self) -> Option<Link> {
        if !self.config_pending.swap(false, Ordering::AcqRel) {
            return None;
        }
        let up = self.read_link();
        if self.link_up.swap(up, Ordering::AcqRel) == up {
            return None;
        }
        Counters::add(&self.counters.link_changes, 1);
        Some(self.link())
    }

    fn inject_fault(&self, fault: Fault) -> bool {
        if fault == Fault::RxError {
            return false;
        }
        *self.fault.lock() = Some(fault);
        true
    }

    fn set_rx_buffer_length(&self, len: usize) -> bool {
        if !self.merged {
            return false;
        }
        let len = if len == 0 { BUF } else { len.clamp(MIN_RX_BUF, BUF) };
        self.rx_post.store(len as u32, Ordering::Relaxed);
        true
    }
}

// SAFETY: the MMIO addresses are only touched under the queue locks, by
// the interrupt handlers (the flags word of a driver ring) or during probe.
unsafe impl Send for VirtioNet {}
unsafe impl Sync for VirtioNet {}
