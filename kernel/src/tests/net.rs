//! Self-tests of the network devices against the harness's frame-level
//! peers (`xtask/src/netpeer`), on lossless, ordered QEMU stream links.
//!
//! The harness gives the machine one device of each model it tests
//! (virtio-net and e1000e), each on a link to a peer of its own; the
//! guest's address on link `n` is the harness's address with `n` added to
//! its last byte, which is how a test finds a device's peer. Every test
//! below runs on every device (as the desktop's scenes run on both display
//! back ends), except the one named for e1000e.
//!
//! A test asks for a peer script with an `OPOS-NETPEER@<link> <script>`
//! line; the harness runs it and types `netpeer: <verdict>` back on the
//! serial port, which the test reads from the shell's input stream (the
//! shell does not run during the self-tests).
//!
//! * `net_interface_is_listed`: the interfaces the harness asked for, with
//!   Windows's names and indexes, the harness's MAC addresses, the link up,
//!   the filter and offloads each model has, and every transmit buffer
//!   free.
//! * `net_frames_of_every_length`: test frames of every length from 14 to
//!   1514 bytes received and sent, byte for byte (those under 60 bytes
//!   arrive at the peer padded with zeros); 13- and 1515-byte frames
//!   refused, nothing sent for them.
//! * `net_frames_burst`: 20,000 frames of 1514 bytes each way, in order,
//!   none lost (both rings wrap many times); round trips through the
//!   peer's echo. OPOS-METRIC `net_frames` (frames and MB a second each
//!   way, interrupts per thousand frames) and `net_frame_rtt`, per device.
//! * `net_link_down_and_up`: QMP `set_link` takes the link down and up; the
//!   change comes as an interrupt, the sink hears of it, frames are refused
//!   while it is down and flow again afterwards.
//! * `net_device_reports_are_checked`: a test hook makes the device report
//!   a length beyond its buffer, beyond the longest frame, shorter than a
//!   header, a buffer that does not exist (virtio-net) and a receive error
//!   (e1000e): each refused and counted, never handed on, and the ring
//!   keeps all its buffers.
//! * `net_virtio_merged_buffers`: frames spread over 256-byte buffers are
//!   gathered whole; one refused, or said to take more buffers than the
//!   longest frame needs, goes back on the ring whole.
//! * `net_stopped_device_is_given_up_on`: a device that finishes no more
//!   frames, or asks for a reset, is marked dead once: the stack hears its
//!   link go down, a sender waiting for a buffer is told, frames are
//!   refused, and the `net` thread does not spin on what still comes.
//! * `net_tx_watch_counts_looks`: what the watch over transmissions takes
//!   for a dead device, and what not (a slow one, a link that is down, a
//!   machine that stood still).
//! * `net_tx_sleepers_share_the_interrupt`: a sender that gives up waiting
//!   for a buffer leaves the transmit interrupt on for one that waits on.
//! * `net_link_speed_change_is_reported`: a new speed of a link that stays
//!   up is a link change.
//! * `net_busy_configuration_is_left_for_later`: a virtio configuration
//!   that never holds still ends the read, the link stays as it was and is
//!   read again later.
//! * `net_adapter_keys_fill_gaps`: a new adapter's registry key takes the
//!   first free number, not one another adapter has.
//! * `net_checksum_offload`: UDP and TCP in IPv4 sent with their checksums
//!   left to the device (or, without the offload, to the interface's
//!   software fallback), and frames with a wrong IPv4 or UDP checksum: the
//!   peer checks each with its own code and sends it back, and a device
//!   that checks received checksums says which are wrong.
//! * `net_receive_filter`: frames to another address, to broadcast, to a
//!   multicast group and to the device's own address; each device passes
//!   what its filter says.
//! * `net_full_receive_ring_holds_frames`: the `net` thread is held while
//!   the peer sends three rings' worth of frames; the device stops taking
//!   them when its ring is full and nothing is lost.
//! * `net_e1000e_interrupt_throttling`: the e1000e's receive interrupts
//!   fixed at 100 a second keep to that interval during a burst, a rate
//!   well under the one the burst takes unthrottled (the driver's adaptive
//!   throttling is measured too); every frame arrives (OPOS-METRIC
//!   `net_e1000e_itr`).

use super::TestResult;
use crate::arch::cpu;
use crate::drivers::net::{self, Checksum, Fault, Interface, L4Checksum, Link, LinkState, Look, RxInfo, Sink, TX_LOOK_US, TX_LOOKS, TxChecksum, TxError, TxWatch};
use crate::drivers::virtio::{CONFIG_TRIES, read_stable};
use crate::drivers::virtio_net::{BUF, NET_HDR, most_buffers};
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The guest's address on link 0, as the harness gives it to QEMU.
const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
/// The peers' address.
const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x01];
const ETHERTYPE_TEST: u16 = 0x88B5;
const BURST: u32 = 20_000;
const BURST_LEN: usize = 1514;
const ROUND_TRIPS: u32 = 500;
/// The e1000e's receive buffers (the descriptor reports the frame's length
/// alone: no header in front of it).
const E1000E_BUF: usize = 2048;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

// ------------------------------------------------------ the peer's side ----

/// The device models the harness links to peers, in link order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    VirtioNet,
    E1000e,
}

impl Model {
    fn of(link: usize) -> Option<Model> {
        [Model::VirtioNet, Model::E1000e].get(link).copied()
    }

    fn name(self) -> &'static str {
        match self {
            Model::VirtioNet => "virtio-net",
            Model::E1000e => "e1000e",
        }
    }

    /// The shortest frame the device hands on: QEMU's e1000e pads shorter
    /// ones with zeros to 60 bytes, as a frame on a real wire would be
    /// (virtio-net passes them as they are).
    fn rx_min(self) -> usize {
        match self {
            Model::VirtioNet => 14,
            Model::E1000e => 60,
        }
    }

    /// Bytes the device reports in front of a received frame, and its
    /// receive buffers' size (what the length hooks are measured against).
    fn rx_layout(self) -> (usize, usize) {
        match self {
            Model::VirtioNet => (NET_HDR, BUF),
            Model::E1000e => (0, E1000E_BUF),
        }
    }
}

/// Keeps the protocol stack off an interface while a test drives its
/// device directly (so nothing the stack sends, such as its DHCP
/// requests, mixes with the test's frames or counters).
struct StackAside(u32);

impl StackAside {
    fn new(index: u32) -> StackAside {
        crate::net::pause(index);
        StackAside(index)
    }
}

impl Drop for StackAside {
    fn drop(&mut self) {
        crate::net::resume(self.0);
    }
}

/// A device on a link to one of the harness's peers, the stack kept off
/// it while the `Wire` lives.
struct Wire {
    iface: Arc<Interface>,
    link: usize,
    model: Model,
    /// The guest's address on this link.
    mac: [u8; 6],
    _aside: StackAside,
}

impl Wire {
    /// Asks this link's peer for a script.
    fn ask(&self, script: &str) {
        while crate::input::try_read_byte().is_some() {}
        kprintln!("OPOS-NETPEER@{} {script}", self.link);
    }

    fn peer(&self, script: &str, timeout_ms: u64) -> Result<String, String> {
        self.ask(script);
        verdict(timeout_ms)
    }

    fn expected(&self, seq: u32, len: usize) -> Vec<u8> {
        let mut f = alloc::vec![0u8; len];
        test_frame(&mut f, self.mac, PEER_MAC, seq);
        f
    }

    /// Test frame `seq` of `len` bytes as this device hands it on (padded
    /// to [`Model::rx_min`]).
    fn expected_rx(&self, seq: u32, len: usize) -> Vec<u8> {
        let mut f = self.expected(seq, len);
        f.resize(len.max(self.model.rx_min()), 0);
        f
    }

    fn send(&self, seq: u32, len: usize) -> Result<(), String> {
        self.iface.send_wait(len, 10_000_000, &mut |b| test_frame(b, PEER_MAC, self.mac, seq)).map_err(|e| format!("sending frame {seq} ({len} bytes): {e:?}"))
    }
}

/// The devices on the peers' links, by link. Each must be there: the
/// harness asked for one of each model.
fn wires() -> Result<Vec<Wire>, String> {
    check!(fwcfg::has_flag("opos.netpeer"), "the harness did not link network devices to its peers (no opos.netpeer)");
    let mut out: Vec<Wire> = Vec::new();
    for iface in net::interfaces() {
        let mac = iface.dev.mac();
        if mac[..5] != GUEST_MAC[..5] {
            continue;
        }
        let link = usize::from(mac[5].wrapping_sub(GUEST_MAC[5]));
        let Some(model) = Model::of(link) else { continue };
        let _aside = StackAside::new(iface.index);
        out.push(Wire { iface, link, model, mac, _aside });
    }
    out.sort_by_key(|w| w.link);
    for (link, w) in out.iter().enumerate() {
        check!(w.link == link, "no device on the peer's link {link}");
    }
    let names: Vec<&str> = out.iter().map(|w| w.model.name()).collect();
    check!(names == ["virtio-net", "e1000e"], "devices on the peers' links: {names:?}, expected virtio-net and e1000e");
    Ok(out)
}

/// Runs `f` on every device, each after its peer's queue is emptied of
/// whatever an earlier test left in it.
fn each_wire(mut f: impl FnMut(&Wire) -> TestResult) -> TestResult {
    for w in wires()? {
        let r = w.peer("drain 200", 60_000).and_then(|v| if v.starts_with("drained ") { Ok(()) } else { Err(format!("drain: the peer says {v:?}")) });
        r.and_then(|()| f(&w)).map_err(|e| format!("{} ({}): {e}", w.model.name(), w.iface.name))?;
    }
    Ok(())
}

/// One line from the serial port: None if none comes by `deadline`, or
/// if its bytes stop for two seconds before its end (QEMU's serial input
/// can drop bytes, the line feed among them).
pub(super) fn serial_line(deadline: u64) -> Option<String> {
    let mut line = Vec::new();
    let mut quiet_since = cpu::rdtsc();
    loop {
        match crate::input::try_read_byte() {
            Some(b'\n') => return Some(String::from_utf8_lossy(&line).into_owned()),
            Some(b) => {
                line.push(b);
                quiet_since = cpu::rdtsc();
            }
            None => {
                let now = cpu::rdtsc();
                if now > deadline || (!line.is_empty() && now - quiet_since > time::us_to_ticks(2_000_000)) {
                    return None;
                }
                crate::sched::sleep_ms(2);
            }
        }
    }
}

/// Asks the first peer (link 0) for a script: the network step's tests
/// (`netstack.rs`) have one peer.
pub(super) fn ask(script: &str) {
    while crate::input::try_read_byte().is_some() {}
    kprintln!("OPOS-NETPEER {script}");
}

pub(super) fn peer(script: &str, timeout_ms: u64) -> Result<String, String> {
    ask(script);
    verdict(timeout_ms)
}

/// The verdict of the script asked for last. It comes as `netpeer: <text>
/// |<length of text>`; a line that does not add up was cut short by the
/// serial port, and is asked for again.
pub(super) fn verdict(timeout_ms: u64) -> Result<String, String> {
    let mut deadline = cpu::rdtsc() + time::us_to_ticks(timeout_ms * 1000);
    let mut garbled = Vec::new();
    for _ in 0..8 {
        let line = serial_line(deadline);
        if let Some(line) = &line {
            if let Some((text, len)) = line.strip_prefix("netpeer: ").and_then(|v| v.rsplit_once(" |")) {
                if len.parse() == Ok(text.len()) {
                    return Ok(String::from(text));
                }
            }
        } else if garbled.is_empty() && cpu::rdtsc() > deadline {
            return Err(format!("no verdict from the network peer within {timeout_ms} ms"));
        }
        garbled.push(line.unwrap_or_default());
        while crate::input::try_read_byte().is_some() {}
        kprintln!("OPOS-NETPEER-AGAIN");
        deadline = cpu::rdtsc() + time::us_to_ticks(30_000_000);
    }
    Err(format!("the network peer's verdict never came whole: {garbled:?}"))
}

/// Byte `k` (`k` >= 18) of test frame `seq`: the rule the peer uses
/// (`xtask/src/netpeer/frame.rs`), written again here.
fn pattern_byte(seq: u32, k: usize) -> u8 {
    (seq.wrapping_mul(31).wrapping_add(k as u32 * 7) ^ (k as u32 >> 8)) as u8
}

/// Writes test frame `seq` (`out.len()` bytes, at least 14).
fn test_frame(out: &mut [u8], dst: [u8; 6], src: [u8; 6], seq: u32) {
    let len = out.len();
    out[..6].copy_from_slice(&dst);
    out[6..12].copy_from_slice(&src);
    out[12..14].copy_from_slice(&ETHERTYPE_TEST.to_be_bytes());
    let s = seq.to_be_bytes();
    for (k, b) in out.iter_mut().enumerate().take(len).skip(14) {
        *b = if k < 18 { s[k - 14] } else { pattern_byte(seq, k) };
    }
}

fn seq_of(frame: &[u8]) -> Option<u32> {
    let s = frame.get(14..18)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

// ------------------------------------------------------------- sinks ----

/// Keeps every frame (with what the device said about it) and link change.
struct Collect {
    frames: Mutex<Vec<(Vec<u8>, RxInfo)>>,
    links: Mutex<Vec<Link>>,
    count: AtomicUsize,
    link_count: AtomicUsize,
    waiters: WaitQueue,
    /// While set, the first frame holds the `net` thread for this many
    /// milliseconds.
    hold_ms: AtomicU64,
}

impl Collect {
    fn new() -> Arc<Collect> {
        Arc::new(Collect {
            frames: Mutex::new(Vec::new()),
            links: Mutex::new(Vec::new()),
            count: AtomicUsize::new(0),
            link_count: AtomicUsize::new(0),
            waiters: WaitQueue::new(),
            hold_ms: AtomicU64::new(0),
        })
    }

    /// Waits until `n` frames have come in all.
    fn wait_frames(&self, n: usize, timeout_ms: u64) -> bool {
        let deadline = cpu::rdtsc() + time::us_to_ticks(timeout_ms * 1000);
        self.waiters.wait_timeout(|| self.count.load(Ordering::Acquire) >= n, Some(deadline), || false) == WaitResult::Satisfied
    }

    fn wait_links(&self, n: usize, timeout_ms: u64) -> bool {
        let deadline = cpu::rdtsc() + time::us_to_ticks(timeout_ms * 1000);
        self.waiters.wait_timeout(|| self.link_count.load(Ordering::Acquire) >= n, Some(deadline), || false) == WaitResult::Satisfied
    }

    fn take_all(&self) -> Vec<(Vec<u8>, RxInfo)> {
        let v = core::mem::take(&mut *self.frames.lock());
        self.count.store(0, Ordering::Release);
        v
    }

    /// The frames, after checking that the device checked no checksum of
    /// any (test frames are not IP).
    fn take(&self) -> Vec<Vec<u8>> {
        self.take_all().into_iter().map(|(f, i)| if i.checksum == Checksum::NotChecked { f } else { Vec::new() }).collect()
    }
}

impl Sink for Collect {
    fn frame(&self, _iface: &Interface, frame: &[u8], info: RxInfo) {
        let hold = self.hold_ms.swap(0, Ordering::AcqRel);
        if hold != 0 {
            crate::sched::sleep_ms(hold);
        }
        self.frames.lock().push((frame.to_vec(), info));
        self.count.fetch_add(1, Ordering::AcqRel);
        self.waiters.wake_all();
    }

    fn link(&self, _iface: &Interface, link: Link) {
        self.links.lock().push(link);
        self.link_count.fetch_add(1, Ordering::AcqRel);
        self.waiters.wake_all();
    }
}

/// Checks a burst as it comes: in order, the right length and sequence
/// number, a sample of bytes in every frame and every byte of every 100th.
struct Burst {
    len: usize,
    n: u32,
    mac: [u8; 6],
    next: AtomicU32,
    first: AtomicU64,
    last: AtomicU64,
    bad: Mutex<Option<String>>,
    failed: AtomicU32,
    waiters: WaitQueue,
}

impl Burst {
    fn new(mac: [u8; 6], n: u32, len: usize) -> Arc<Burst> {
        Arc::new(Burst { len, n, mac, next: AtomicU32::new(0), first: AtomicU64::new(0), last: AtomicU64::new(0), bad: Mutex::new(None), failed: AtomicU32::new(0), waiters: WaitQueue::new() })
    }

    /// Waits for the whole burst; the frames that came.
    fn wait(&self, timeout_ms: u64) -> Result<u32, String> {
        let deadline = cpu::rdtsc() + time::us_to_ticks(timeout_ms * 1000);
        let done = || self.next.load(Ordering::Acquire) >= self.n || self.failed.load(Ordering::Acquire) != 0;
        self.waiters.wait_timeout(done, Some(deadline), || false);
        match self.bad.lock().take() {
            Some(bad) => Err(bad),
            None => Ok(self.next.load(Ordering::Acquire)),
        }
    }
}

impl Sink for Burst {
    fn frame(&self, _iface: &Interface, f: &[u8], _info: RxInfo) {
        let now = cpu::rdtsc();
        let seq = self.next.load(Ordering::Relaxed);
        if seq == 0 {
            self.first.store(now, Ordering::Relaxed);
        }
        self.last.store(now, Ordering::Relaxed);
        let full = seq % 100 == 0;
        let sample = [18usize, 19, 100, 777, self.len - 2, self.len - 1].map(|k| k.min(self.len - 1));
        let ok = f.len() == self.len
            && f[..6] == self.mac
            && f[6..12] == PEER_MAC
            && seq_of(f) == Some(seq)
            && if full { (18..f.len()).all(|k| f[k] == pattern_byte(seq, k)) } else { sample.iter().all(|&k| f[k] == pattern_byte(seq, k)) };
        if !ok && self.failed.swap(1, Ordering::AcqRel) == 0 {
            *self.bad.lock() = Some(format!("burst frame {seq}: {} bytes, sequence {:?}, not the frame sent", f.len(), seq_of(f)));
        }
        self.next.store(seq + 1, Ordering::Release);
        if seq + 1 == self.n || !ok {
            self.waiters.wake_all();
        }
    }
}

/// The interface's sink while a test runs; the one before afterwards.
struct SinkGuard<'a> {
    iface: &'a Interface,
    before: Option<Arc<dyn Sink>>,
}

impl<'a> SinkGuard<'a> {
    fn set(iface: &'a Interface, sink: Arc<dyn Sink>) -> SinkGuard<'a> {
        SinkGuard { iface, before: iface.set_sink(Some(sink)) }
    }
}

impl Drop for SinkGuard<'_> {
    fn drop(&mut self) {
        self.iface.set_sink(self.before.take());
    }
}

/// Brings the link back up if a test fails while it is down.
struct LinkGuard<'a>(&'a Wire);

impl Drop for LinkGuard<'_> {
    fn drop(&mut self) {
        if !self.0.iface.dev.link().up {
            let _ = self.0.peer("link up", 30_000);
            let deadline = cpu::rdtsc() + time::us_to_ticks(5_000_000);
            while !self.0.iface.dev.link().up && cpu::rdtsc() < deadline {
                crate::sched::sleep_ms(5);
            }
        }
    }
}

/// Lifts a test's lasting faults, and waits until the link is up again.
struct Mended<'a>(&'a Wire);

impl Drop for Mended<'_> {
    fn drop(&mut self) {
        let d = &self.0.iface.dev;
        d.mend();
        let deadline = cpu::rdtsc() + time::us_to_ticks(5_000_000);
        while !d.link().up && cpu::rdtsc() < deadline {
            crate::sched::sleep_ms(5);
        }
    }
}

/// `a` per second when `n` took `ticks`, in hundredths.
fn per_second_x100(n: u64, ticks: u64) -> u64 {
    let us = time::ticks_to_us(ticks).max(1);
    n.saturating_mul(100_000_000) / us
}

fn hundredths(v: u64) -> String {
    format!("{}.{:02}", v / 100, v % 100)
}

// ------------------------------------------------------------- tests ----

pub fn kernel_random_numbers() -> TestResult {
    // Different every time, every byte value about as often as the others,
    // and a reseed once a megabyte has been handed out.
    let (out0, reseeds0) = crate::random::stats();
    let (a, b) = (crate::random::u64(), crate::random::u64());
    check!(a != b && a != 0, "two draws gave {a:#x} and {b:#x}");
    let mut counts = [0u32; 256];
    let mut buf = alloc::vec![0u8; 64 * 1024];
    let t = cpu::rdtsc();
    for _ in 0..20 {
        crate::random::fill(&mut buf);
        for &x in &buf {
            counts[usize::from(x)] += 1;
        }
    }
    let ticks = cpu::rdtsc() - t;
    let expected = 20 * 64 * 1024 / 256;
    for (v, &c) in counts.iter().enumerate() {
        check!(c.abs_diff(expected) < expected / 8, "byte {v:#04x} came {c} times in 1.25 MiB (expected about {expected})");
    }
    let (out1, reseeds1) = crate::random::stats();
    check!(out1 - out0 >= 20 * 64 * 1024, "{} bytes counted", out1 - out0);
    check!(reseeds1 > reseeds0, "no reseed after {} bytes", out1 - out0);
    kprintln!("OPOS-METRIC kernel_random mb_per_s={} reseeds={reseeds1}", hundredths(per_second_x100(20 * 64 * 1024, ticks) / 1_000_000));
    Ok(())
}

pub fn net_interface_is_listed() -> TestResult {
    let list = net::interfaces();
    if let Some(n) = fwcfg::value("opos.expect_nics") {
        let n: usize = n.parse().map_err(|_| "bad opos.expect_nics")?;
        check!(list.len() == n, "{} network interface(s), expected {n}", list.len());
    }
    for (k, i) in list.iter().enumerate() {
        let name = if k == 0 { String::from("Ethernet") } else { format!("Ethernet {}", k + 1) };
        check!(i.name == name && i.index == net::LOOPBACK_INDEX + 1 + k as u32, "interface {k}: {} {:?}", i.index, i.name);
    }
    each_wire(|w| {
        let d = &w.iface.dev;
        check!(d.describe().starts_with(&format!("{} ", w.model.name())), "device {:?}", d.describe());
        let link = d.link();
        check!(link.up, "the link is down");
        let all = net::Offloads { tx_ipv4_checksum: true, tx_l4_checksum: true, rx_checksum: true };
        match w.model {
            // The checksum offloads come only over a backend that carries
            // virtio's header (not the harness's `stream` link).
            Model::VirtioNet => check!(d.filter() == net::Filter::Everything && !d.offloads().tx_ipv4_checksum, "filter {:?}, offloads {:?}", d.filter(), d.offloads()),
            Model::E1000e => {
                check!(d.filter() == net::Filter::OwnAndMulticast && d.offloads() == all, "filter {:?}, offloads {:?}", d.filter(), d.offloads());
                check!(link.mbps == 1000, "the link says {} Mb/s", link.mbps);
            }
        }
        let free = d.tx_capacity();
        check!((2..=256).contains(&free) && d.tx_free() <= free, "{} of {free} transmit buffers free", d.tx_free());
        let c = d.counters().snapshot();
        check!(c.rx_errors == 0 && c.tx_errors == 0 && c.tx_bad_completions == 0, "errors before any test: {c:?}");
        kprintln!("  {} {}: {}, MAC {}, link up, {} Mb/s, {} transmit buffers", w.iface.index, w.iface.name, d.describe(), net::mac_string(&d.mac()), link.mbps, free);
        Ok(())
    })
}

pub fn net_frames_of_every_length() -> TestResult {
    each_wire(|w| {
        let iface = &w.iface;
        let c0 = iface.dev.counters().snapshot();
        let sink = Collect::new();
        let _guard = SinkGuard::set(iface, sink.clone());

        // Received: every length from 14 (a bare header) to 1514.
        let v = w.peer("rx-lengths 14 1514", 120_000)?;
        check!(v == "sent 1501", "rx-lengths: the peer says {v:?}");
        check!(sink.wait_frames(1501, 60_000), "only {} of 1501 frames arrived", sink.count.load(Ordering::Acquire));
        let frames = sink.take();
        for (i, f) in frames.iter().enumerate() {
            let len = 14 + i;
            check!(*f == w.expected_rx(len as u32, len), "received frame {i}: {} bytes, expected the {len}-byte test frame (an empty one: the device checked a checksum)", f.len());
        }

        // Sent: every length, those under 60 bytes padded by the driver.
        w.ask("tx-lengths 14 1514");
        for len in 14..=1514usize {
            w.send(len as u32, len)?;
        }
        let v = verdict(120_000)?;
        check!(v == "ok 1501", "tx-lengths: the peer says {v:?}");

        // Lengths no frame may have are refused, and nothing leaves.
        for len in [0usize, 13, 1515, 2048] {
            let r = iface.dev.transmit(len, &mut |b| b.fill(0xEE));
            check!(r == Err(TxError::Length), "a {len}-byte frame: {r:?}");
        }
        let v = w.peer("expect-none 300", 30_000)?;
        check!(v == "none", "after the refused frames the peer says {v:?}");
        let c1 = iface.dev.counters().snapshot();
        check!(c1.rx_frames - c0.rx_frames == 1501 && c1.tx_frames - c0.tx_frames == 1501, "counted {} received and {} sent", c1.rx_frames - c0.rx_frames, c1.tx_frames - c0.tx_frames);
        let bytes: u64 = (14..=1514u64).map(|l| l.max(w.model.rx_min() as u64)).sum();
        let padded: u64 = (14..=1514u64).map(|l| l.max(60)).sum();
        check!(c1.rx_bytes - c0.rx_bytes == bytes && c1.tx_bytes - c0.tx_bytes == padded, "byte counts {} and {}", c1.rx_bytes - c0.rx_bytes, c1.tx_bytes - c0.tx_bytes);
        check!(c1.rx_errors == c0.rx_errors && c1.tx_errors - c0.tx_errors == 4, "errors: {c1:?}");
        Ok(())
    })
}

pub fn net_frames_burst() -> TestResult {
    each_wire(|w| {
        let iface = &w.iface;
        let d = &iface.dev;
        let ring = d.tx_capacity();

        // Received.
        let burst = Burst::new(w.mac, BURST, BURST_LEN);
        let c0 = d.counters().snapshot();
        let wake0 = net::wakeups();
        let (rx_verdict, got) = {
            let _guard = SinkGuard::set(iface, burst.clone());
            let v = w.peer(&format!("rx-burst {BURST} {BURST_LEN}"), 300_000)?;
            (v, burst.wait(120_000)?)
        };
        check!(got == BURST, "{got} of {BURST} frames arrived (peer: {rx_verdict:?})");
        let c1 = d.counters().snapshot();
        check!(c1.rx_errors == c0.rx_errors, "{} receive errors in the burst", c1.rx_errors - c0.rx_errors);
        let rx_ticks = burst.last.load(Ordering::Relaxed) - burst.first.load(Ordering::Relaxed);
        let rx_irqs = c1.interrupts - c0.interrupts;
        let rx_wakeups = net::wakeups() - wake0;

        // Sent.
        let c1 = d.counters().snapshot();
        w.ask(&format!("tx-burst {BURST} {BURST_LEN}"));
        let t0 = cpu::rdtsc();
        for seq in 0..BURST {
            w.send(seq, BURST_LEN)?;
        }
        // Until the device has finished with every buffer.
        let deadline = cpu::rdtsc() + time::us_to_ticks(30_000_000);
        while d.tx_free() < ring {
            d.reclaim();
            check!(cpu::rdtsc() < deadline, "the device kept {} transmit buffers", ring - d.tx_free());
            crate::sched::yield_now();
        }
        let tx_ticks = cpu::rdtsc() - t0;
        let v = verdict(300_000)?;
        check!(v.starts_with(&format!("ok {BURST} in ")), "tx-burst: the peer says {v:?}");
        let c2 = d.counters().snapshot();
        let tx_irqs = c2.interrupts - c1.interrupts;
        check!(c2.tx_frames - c1.tx_frames == u64::from(BURST) && c2.tx_bad_completions == 0, "sent {}, bad completions {}", c2.tx_frames - c1.tx_frames, c2.tx_bad_completions);

        // Round trips through the peer's echo.
        let sink = Collect::new();
        let (mut sum, mut min, mut max) = (0u64, u64::MAX, 0u64);
        {
            let _guard = SinkGuard::set(iface, sink.clone());
            w.ask(&format!("echo {ROUND_TRIPS}"));
            for seq in 0..ROUND_TRIPS {
                let t = cpu::rdtsc();
                w.send(seq, 60)?;
                check!(sink.wait_frames(seq as usize + 1, 10_000), "echo {seq} did not come back");
                let us = time::ticks_to_ns(cpu::rdtsc() - t) / 1000;
                sum += us;
                min = min.min(us);
                max = max.max(us);
            }
            let v = verdict(30_000)?;
            check!(v == format!("echoed {ROUND_TRIPS}"), "echo: the peer says {v:?}");
        }
        for (i, f) in sink.take().iter().enumerate() {
            check!(f.len() == 60 && f[..6] == w.mac && f[6..12] == PEER_MAC && seq_of(f) == Some(i as u32), "echo {i} came back as {} bytes, sequence {:?}", f.len(), seq_of(f));
        }

        let mb = |n: u64, ticks: u64| hundredths(per_second_x100(n * BURST_LEN as u64, ticks) / 1_000_000);
        let n = u64::from(BURST);
        let device = w.model.name();
        kprintln!(
            "OPOS-METRIC net_frames device={device} frames={n} len={BURST_LEN} rx_fps={} rx_mbps={} rx_irq_per_1000={} rx_wakeups={rx_wakeups} tx_fps={} tx_mbps={} tx_irq_per_1000={} tx_ring={ring} peer_rx=\"{}\" peer_tx=\"{}\"",
            per_second_x100(n, rx_ticks) / 100,
            mb(n, rx_ticks),
            hundredths(rx_irqs * 100_000 / n),
            per_second_x100(n, tx_ticks) / 100,
            mb(n, tx_ticks),
            hundredths(tx_irqs * 100_000 / n),
            rx_verdict,
            v
        );
        kprintln!("OPOS-METRIC net_frame_rtt device={device} len=60 n={ROUND_TRIPS} avg_us={} min_us={min} max_us={max}", sum / u64::from(ROUND_TRIPS));
        Ok(())
    })
}

pub fn net_link_down_and_up() -> TestResult {
    each_wire(|w| {
        let iface = &w.iface;
        let d = &iface.dev;
        let c0 = d.counters().snapshot();
        let sink = Collect::new();
        let _guard = SinkGuard::set(iface, sink.clone());
        let _link = LinkGuard(w);

        let v = w.peer("link down", 30_000)?;
        check!(v == "link down", "the peer says {v:?}");
        check!(sink.wait_links(1, 5_000), "the sink heard of no link change");
        check!(!d.link().up, "the device still says the link is up");
        check!(*sink.links.lock() == [Link { up: false, mbps: d.link().mbps }], "link events {:?}", sink.links.lock().clone());
        let r = d.transmit(60, &mut |b| test_frame(b, PEER_MAC, w.mac, 1));
        check!(r == Err(TxError::LinkDown), "sending on a down link: {r:?}");
        let v = w.peer("expect-none 300", 30_000)?;
        check!(v == "none", "while the link was down the peer says {v:?}");

        let v = w.peer("link up", 30_000)?;
        check!(v == "link up", "the peer says {v:?}");
        check!(sink.wait_links(2, 5_000), "the sink did not hear that the link came back");
        check!(d.link().up && sink.links.lock().last() == Some(&Link { up: true, mbps: d.link().mbps }), "link events {:?}", sink.links.lock().clone());

        // Frames flow again both ways.
        w.ask("echo 3");
        for seq in 0..3 {
            w.send(100 + seq, 100)?;
        }
        let v = verdict(30_000)?;
        check!(v == "echoed 3", "echo after the link came back: {v:?}");
        check!(sink.wait_frames(3, 5_000), "{} of 3 echoes came back", sink.count.load(Ordering::Acquire));
        let c1 = d.counters().snapshot();
        check!(c1.link_changes - c0.link_changes == 2, "{} link changes counted", c1.link_changes - c0.link_changes);
        check!(c1.tx_errors - c0.tx_errors == 1, "{} refused frames counted", c1.tx_errors - c0.tx_errors);
        Ok(())
    })
}

pub fn net_device_reports_are_checked() -> TestResult {
    each_wire(|w| {
        let iface = &w.iface;
        let d = &iface.dev;
        let sink = Collect::new();
        let _guard = SinkGuard::set(iface, sink.clone());
        let (hdr, buf) = w.model.rx_layout();
        let cases = [
            ("beyond its buffer", Fault::RxLength(buf as u32 + 1)),
            ("far beyond its buffer", Fault::RxLength(u32::MAX)),
            ("beyond the longest frame", Fault::RxLength((hdr + 1515) as u32)),
            ("shorter than an Ethernet header", Fault::RxLength((hdr + 13) as u32)),
            ("shorter than the device's header", Fault::RxLength(3)),
            ("of zero bytes", Fault::RxLength(0)),
            ("in a buffer that does not exist", Fault::RxUnknownBuffer),
            ("with a receive error", Fault::RxError),
        ];
        for (i, (what, fault)) in cases.iter().enumerate() {
            // Each driver has the hooks its device's reports can carry:
            // virtio-net's used ring names buffers, the e1000e's
            // descriptors have error bits.
            let has = match (w.model, fault) {
                (Model::VirtioNet, Fault::RxError) => false,
                (Model::E1000e, Fault::RxUnknownBuffer) => false,
                _ => true,
            };
            check!(d.inject_fault(*fault) == has, "{what}: the driver's hook for {fault:?} says {}", !has);
            if !has {
                continue;
            }
            let before = d.counters().snapshot();
            // The faulty report, then a good frame after it.
            let len = 200 + i;
            let v = w.peer(&format!("rx-lengths {len} {}", len + 1), 30_000)?;
            check!(v == "sent 2", "the peer says {v:?}");
            check!(sink.wait_frames(1, 5_000), "{what}: the good frame after the bad one did not arrive");
            crate::sched::sleep_ms(20);
            let frames = sink.take();
            check!(frames.len() == 1 && frames[0] == w.expected(len as u32 + 1, len + 1), "{what}: {} frame(s) handed on, the first {} bytes", frames.len(), frames.first().map_or(0, Vec::len));
            let after = d.counters().snapshot();
            check!(after.rx_errors - before.rx_errors == 1, "{what}: {} errors counted", after.rx_errors - before.rx_errors);
            check!(after.rx_frames - before.rx_frames == 1, "{what}: {} frames counted", after.rx_frames - before.rx_frames);
        }
        // The ring kept every buffer: more frames than it holds still arrive.
        let v = w.peer("rx-burst 600 300", 60_000)?;
        check!(v.starts_with("sent 600"), "the peer says {v:?}");
        check!(sink.wait_frames(600, 30_000), "{} of 600 frames arrived after the faults", sink.count.load(Ordering::Acquire));
        for (i, f) in sink.take().iter().enumerate() {
            check!(*f == w.expected(i as u32, 300), "frame {i} after the faults differs");
        }
        Ok(())
    })
}

/// The sum of an IPv4 pseudo-header (folded, not complemented), as the
/// checksum field holds it before a device completes the checksum.
fn pseudo_sum(ip: &[u8], proto: u8, l4_len: usize) -> u16 {
    let mut p = [0u8; 12];
    p[..8].copy_from_slice(&ip[12..20]);
    p[9] = proto;
    p[10..].copy_from_slice(&(l4_len as u16).to_be_bytes());
    net::fold(net::ones_sum(&p))
}

/// A UDP (17) or TCP (6) segment in IPv4 from the guest to the peer, with
/// the IPv4 checksum field holding 0xDEAD and the TCP or UDP one the
/// pseudo-header's sum: what a device that completes them expects.
fn ipv4_frame(w: &Wire, proto: u8, id: u16) -> Vec<u8> {
    ipv4_frame_of(w, proto, id, 32 + usize::from(id) % 7)
}

/// [`ipv4_frame`] with `payload` bytes after the TCP or UDP header.
fn ipv4_frame_of(w: &Wire, proto: u8, id: u16, payload: usize) -> Vec<u8> {
    let l4_head = if proto == 6 { 20 } else { 8 };
    let total = 20 + l4_head + payload;
    let mut f = alloc::vec![0u8; 14 + total];
    f[..6].copy_from_slice(&PEER_MAC);
    f[6..12].copy_from_slice(&w.mac);
    f[12..14].copy_from_slice(&0x0800u16.to_be_bytes());
    let ip = &mut f[14..34];
    ip.copy_from_slice(&[0x45, 0, 0, 0, 0, 0, 0x40, 0, 128, proto, 0xDE, 0xAD, 10, 0, 0, 2, 10, 0, 0, 1]);
    ip[2..4].copy_from_slice(&(total as u16).to_be_bytes());
    ip[4..6].copy_from_slice(&id.to_be_bytes());
    let l4 = &mut f[34..];
    l4[..4].copy_from_slice(&[0xC0, 0x00, 0x00, 0x07]); // 49152 -> 7
    if proto == 6 {
        l4[4..8].copy_from_slice(&0x0102_0304u32.to_be_bytes());
        l4[12] = 5 << 4;
        l4[13] = 0x18; // PSH, ACK
        l4[14..16].copy_from_slice(&0xFAF0u16.to_be_bytes());
    } else {
        l4[4..6].copy_from_slice(&((l4_head + payload) as u16).to_be_bytes());
    }
    for (k, b) in l4[l4_head..].iter_mut().enumerate() {
        *b = (k as u8).wrapping_mul(13).wrapping_add(id as u8);
    }
    let field = 34 + if proto == 6 { 16 } else { 6 };
    let ps = pseudo_sum(&f[14..34], proto, l4_head + payload);
    f[field..field + 2].copy_from_slice(&ps.to_be_bytes());
    f
}

pub fn net_checksum_offload() -> TestResult {
    each_wire(|w| {
        let iface = &w.iface;
        let d = &iface.dev;
        let sink = Collect::new();
        let _guard = SinkGuard::set(iface, sink.clone());
        let both = |l4: u16| TxChecksum { ipv4_header: Some(14), l4: Some(L4Checksum { start: 34, offset: l4 }) };
        // 1 and 2: UDP and TCP with both checksums left to the device (or
        // to the software fallback); 3 and 4: an IPv4 checksum and a UDP
        // checksum that are wrong, sent as they are; 5: a TCP segment of
        // one byte, shorter than the 60 bytes a frame is padded to (the
        // padding is not part of the segment), and 6: the same with only
        // the TCP checksum left to the device, as TCP sends.
        let udp = ipv4_frame(w, 17, 1);
        let tcp = ipv4_frame(w, 6, 2);
        let mut bad_ip = ipv4_frame(w, 17, 3);
        net::complete_checksums(&mut bad_ip, both(6));
        bad_ip[24] ^= 0x10;
        let mut bad_udp = ipv4_frame(w, 17, 4);
        net::complete_checksums(&mut bad_udp, both(6));
        bad_udp[40] ^= 0x01;
        let short = ipv4_frame_of(w, 6, 5, 1);
        let mut short_l4 = ipv4_frame_of(w, 6, 6, 3);
        net::complete_checksums(&mut short_l4, TxChecksum { ipv4_header: Some(14), l4: None });
        let l4_only = TxChecksum { ipv4_header: None, l4: Some(L4Checksum { start: 34, offset: 16 }) };
        w.ask("echo-ipv4 6");
        let sends: [(&[u8], TxChecksum); 6] = [(&udp, both(6)), (&tcp, both(16)), (&bad_ip, TxChecksum::default()), (&bad_udp, TxChecksum::default()), (&short, both(16)), (&short_l4, l4_only)];
        for (i, (frame, csum)) in sends.iter().enumerate() {
            iface.send_wait_with(frame.len(), *csum, 10_000_000, &mut |b| b.copy_from_slice(frame)).map_err(|e| format!("sending IPv4 frame {i}: {e:?}"))?;
        }
        // Longer than the peer waits for a frame (60 s), so a verdict that
        // comes late is not taken for the next script's.
        let v = verdict(90_000)?;
        check!(v == "echoed 6: ok ok bad-ip bad-l4 ok ok", "the peer found {v:?} (expected the device's checksums right and the wrong ones wrong)");
        check!(sink.wait_frames(6, 5_000), "{} of 6 IPv4 frames came back", sink.count.load(Ordering::Acquire));
        let back = sink.take_all();
        for (i, (f, _)) in back.iter().enumerate() {
            check!(f.len() >= 60 && f[..6] == w.mac && f[14..16] == [0x45, 0] && f[18..20] == (i as u16 + 1).to_be_bytes(), "echo {i}: {} bytes, not frame {}", f.len(), i + 1);
        }
        let got: Vec<Checksum> = back.iter().map(|(_, i)| i.checksum).collect();
        if d.offloads().rx_checksum && w.model == Model::VirtioNet {
            // virtio-net checks TCP and UDP only, and passes a frame it
            // found wrong without a word.
            let fine = |c: &Checksum| matches!(c, Checksum::NotChecked | Checksum::Checked { ipv4: None, l4: Some(true) });
            check!(fine(&got[0]) && fine(&got[1]) && fine(&got[2]), "the device says {:?} of the frames whose TCP or UDP checksum is right", &got[..3]);
            check!(got[3] == Checksum::NotChecked, "the device says {:?} of the frame with a wrong UDP checksum", got[3]);
        } else if d.offloads().rx_checksum {
            let good = Checksum::Checked { ipv4: Some(true), l4: Some(true) };
            check!(got[0] == good && got[1] == good, "the device says {:?} of the good frames", &got[..2]);
            check!(matches!(got[2], Checksum::Checked { ipv4: Some(false), .. }), "the device says {:?} of the frame with a wrong IPv4 checksum", got[2]);
            check!(got[3] == Checksum::Checked { ipv4: Some(true), l4: Some(false) }, "the device says {:?} of the frame with a wrong UDP checksum", got[3]);
        } else {
            check!(got.iter().all(|c| *c == Checksum::NotChecked), "a device without the offload says {got:?}");
        }
        Ok(())
    })
}

pub fn net_receive_filter() -> TestResult {
    each_wire(|w| {
        let d = &w.iface.dev;
        let sink = Collect::new();
        let _guard = SinkGuard::set(&w.iface, sink.clone());
        let own = net::mac_string(&w.mac);
        let sent = [("02:00:5e:00:00:99", 1u32, "another address"), ("ff:ff:ff:ff:ff:ff", 2, "broadcast"), ("01:00:5e:00:00:fb", 3, "a multicast group"), (own.as_str(), 4, "its own address")];
        for (dst, seq, _) in sent {
            let v = w.peer(&format!("rx-to {dst} {seq} 64"), 30_000)?;
            check!(v == "sent 1", "rx-to {dst}: the peer says {v:?}");
        }
        let want: &[u32] = match d.filter() {
            net::Filter::Everything => &[1, 2, 3, 4],
            net::Filter::OwnAndMulticast => &[2, 3, 4],
        };
        check!(sink.wait_frames(want.len(), 5_000), "{} of {} frames came", sink.count.load(Ordering::Acquire), want.len());
        crate::sched::sleep_ms(100);
        let got: Vec<u32> = sink.take().iter().filter_map(|f| seq_of(f)).collect();
        let what = |s: &u32| sent.iter().find(|x| x.1 == *s).map_or("?", |x| x.2);
        check!(got == want, "with filter {:?} the device passed frames to {:?}", d.filter(), got.iter().map(what).collect::<Vec<_>>());
        Ok(())
    })
}

pub fn net_full_receive_ring_holds_frames() -> TestResult {
    // The first frame holds the `net` thread inside the sink for 500 ms
    // while the peer sends three rings' worth (each device's ring has at
    // most 256 buffers): the device fills its ring and stops taking
    // frames, QEMU holds the rest, and none is lost.
    const N: u32 = 3 * 256 + 32;
    each_wire(|w| {
        let d = &w.iface.dev;
        let c0 = d.counters().snapshot();
        let sink = Collect::new();
        sink.hold_ms.store(500, Ordering::Release);
        let _guard = SinkGuard::set(&w.iface, sink.clone());
        let v = w.peer(&format!("rx-burst {N} 100"), 60_000)?;
        check!(v.starts_with(&format!("sent {N}")), "the peer says {v:?}");
        check!(sink.wait_frames(N as usize, 30_000), "{} of {N} frames arrived", sink.count.load(Ordering::Acquire));
        for (i, f) in sink.take().iter().enumerate() {
            check!(*f == w.expected(i as u32, 100), "frame {i} of {N} differs (sequence {:?})", seq_of(f));
        }
        let c1 = d.counters().snapshot();
        check!(c1.rx_errors == c0.rx_errors && c1.rx_frames - c0.rx_frames == u64::from(N), "counted {} frames, {} errors", c1.rx_frames - c0.rx_frames, c1.rx_errors - c0.rx_errors);
        Ok(())
    })
}

pub fn net_virtio_merged_buffers() -> TestResult {
    // virtio-net with merged receive buffers, its buffers posted 256 bytes
    // long: once a burst has cycled the ring, a frame of every length
    // arrives whole, those over 244 bytes (256 less the header) gathered
    // from two to six buffers.
    const POST: usize = 256;
    each_wire(|w| {
        if w.model != Model::VirtioNet {
            return Ok(());
        }
        let d = &w.iface.dev;
        check!(d.set_rx_buffer_length(POST), "the driver cannot post shorter buffers (were merged buffers negotiated?)");
        let r = (|| {
            let sink = Collect::new();
            let _guard = SinkGuard::set(&w.iface, sink.clone());
            let v = w.peer("rx-burst 300 60", 60_000)?;
            check!(v.starts_with("sent 300"), "the peer says {v:?}");
            check!(sink.wait_frames(300, 30_000), "{} of 300 frames arrived", sink.count.load(Ordering::Acquire));
            sink.take();
            let c0 = d.counters().snapshot();
            let v = w.peer("rx-lengths 14 1514", 120_000)?;
            check!(v == "sent 1501", "rx-lengths: the peer says {v:?}");
            check!(sink.wait_frames(1501, 60_000), "only {} of 1501 frames arrived", sink.count.load(Ordering::Acquire));
            for (i, f) in sink.take().iter().enumerate() {
                let len = 14 + i;
                check!(*f == w.expected_rx(len as u32, len), "received frame {i}: {} bytes, expected the {len}-byte test frame", f.len());
            }
            let c1 = d.counters().snapshot();
            let spread = (14..=1514).filter(|l| l + NET_HDR > POST).count() as u64;
            check!(c1.rx_merged - c0.rx_merged == spread, "{} frames came in several buffers, expected {spread}", c1.rx_merged - c0.rx_merged);
            check!(c1.rx_errors == c0.rx_errors && c1.rx_frames - c0.rx_frames == 1501, "counted {} frames, {} errors", c1.rx_frames - c0.rx_frames, c1.rx_errors - c0.rx_errors);
            // The device reports more than the buffer was posted with, on
            // the first of a frame's three buffers: the frame is refused
            // whole (one error), its other two are not read as frames, and
            // the next frame comes.
            check!(d.inject_fault(Fault::RxLength(POST as u32 + 1)), "the driver has no hook for the length");
            let v = w.peer("rx-lengths 600 601", 30_000)?;
            check!(v == "sent 2", "rx-lengths 600 601: the peer says {v:?}");
            check!(sink.wait_frames(1, 5_000), "the frame after the refused one did not arrive");
            crate::sched::sleep_ms(20);
            let frames = sink.take();
            check!(frames.len() == 1 && frames[0] == w.expected_rx(601, 601), "{} frame(s) handed on after the refused one, the first {} bytes", frames.len(), frames.first().map_or(0, Vec::len));
            let c2 = d.counters().snapshot();
            check!(c2.rx_errors - c1.rx_errors == 1 && c2.rx_frames - c1.rx_frames == 1, "counted {} frames, {} errors for one refused and one good", c2.rx_frames - c1.rx_frames, c2.rx_errors - c1.rx_errors);
            // Thirty short frames wait on the ring (the first holds the
            // `net` thread), and the device says the second is spread over
            // nine buffers. The longest frame needs six of these: it is
            // refused with the eight buffers after it, however little they
            // hold, and the other frames come.
            const CLAIMED: u32 = 9;
            check!(most_buffers(POST, POST) == 6, "the longest frame needs {} buffers of {POST} bytes", most_buffers(POST, POST));
            check!(most_buffers(BUF, BUF) == 1 && most_buffers(POST, 64) == 21, "{} full buffers, {} after a longer one", most_buffers(BUF, BUF), most_buffers(POST, 64));
            sink.hold_ms.store(1500, Ordering::Release);
            let v = w.peer("rx-burst 30 60", 60_000)?;
            check!(v.starts_with("sent 30"), "the peer says {v:?}");
            crate::sched::sleep_ms(200);
            check!(d.inject_fault(Fault::RxBuffers(CLAIMED as u16)), "the driver has no hook for the buffer count");
            check!(sink.wait_frames(30 - CLAIMED as usize, 10_000), "{} of 30 frames came", sink.count.load(Ordering::Acquire));
            crate::sched::sleep_ms(20);
            let got: Vec<(Option<u32>, usize)> = sink.take().iter().map(|f| (seq_of(f), f.len())).collect();
            let want: Vec<(Option<u32>, usize)> = (0..30).filter(|s| !(1..=CLAIMED).contains(s)).map(|s| (Some(s), 60)).collect();
            check!(got == want, "with nine buffers claimed for frame 1 the frames handed on (sequence, length) are {got:?}");
            let c3 = d.counters().snapshot();
            check!(c3.rx_errors - c2.rx_errors == 1 && c3.rx_merged == c2.rx_merged, "{} errors counted, {} frames gathered", c3.rx_errors - c2.rx_errors, c3.rx_merged - c2.rx_merged);
            // Every buffer went back: more frames than the ring holds come.
            let v = w.peer("rx-burst 600 60", 60_000)?;
            check!(v.starts_with("sent 600") && sink.wait_frames(600, 30_000), "after the refused frame: {v:?}, {} of 600 frames", sink.count.load(Ordering::Acquire));
            Ok(())
        })();
        // Full buffers again, the ring cycled for the tests after this.
        d.set_rx_buffer_length(0);
        let sink = Collect::new();
        let _guard = SinkGuard::set(&w.iface, sink.clone());
        let v = w.peer("rx-burst 300 60", 60_000)?;
        check!(v.starts_with("sent 300") && sink.wait_frames(300, 30_000), "after the test: {v:?}, {} of 300 frames", sink.count.load(Ordering::Acquire));
        r
    })
}

pub fn net_e1000e_interrupt_throttling() -> TestResult {
    // The same burst with the receive interrupt not throttled, with the
    // driver's adaptive throttling (8,000 a second once frames come in
    // batches) and fixed at 100 a second (an interval of 10 ms). Fixed, the
    // interrupts keep to the interval, a rate well under the one the burst
    // takes unthrottled (the driver masks the interrupt while it drains, so
    // that rate is far from 8,000), and every frame arrives each time. The
    // datasheet's interval is a minimum gap, but under QEMU a burst takes
    // more interrupts than intervals (as if a message postponed to an
    // interval's end were followed at once by the next): two an interval
    // are allowed.
    const RATE: u32 = 100;
    const N: u32 = 8000;
    use crate::drivers::e1000e::set_rx_interrupt_rate;
    let w = wires()?.into_iter().find(|w| w.model == Model::E1000e).ok_or("no e1000e")?;
    let v = w.peer("drain 200", 60_000)?;
    check!(v.starts_with("drained "), "drain: the peer says {v:?}");
    let d = &w.iface.dev;
    let mut figures = Vec::new();
    let mut unthrottled_rate = 0;
    for rate in [Some(0), None, Some(RATE)] {
        check!(set_rx_interrupt_rate(w.mac, rate), "the driver did not set the rate");
        let burst = Burst::new(w.mac, N, 1514);
        let c0 = d.counters().snapshot();
        let got = {
            let _guard = SinkGuard::set(&w.iface, burst.clone());
            let v = w.peer(&format!("rx-burst {N} 1514"), 120_000)?;
            check!(v.starts_with(&format!("sent {N}")), "the peer says {v:?}");
            burst.wait(60_000)?
        };
        let irqs = d.counters().snapshot().interrupts - c0.interrupts;
        let us = time::ticks_to_us(burst.last.load(Ordering::Relaxed) - burst.first.load(Ordering::Relaxed)).max(1);
        let name = match rate {
            None => String::from("adaptive"),
            Some(0) => String::from("unthrottled"),
            Some(r) => format!("rate{r}"),
        };
        check!(got == N, "{got} of {N} frames arrived ({name})");
        figures.push(format!("{name}_irqs={irqs} {name}_us={us}"));
        match rate {
            Some(0) => unthrottled_rate = irqs * 1_000_000 / us,
            Some(rate) => {
                // Two per interval, and the first of the burst and one
                // either side of it.
                let bound = 2 * (us * u64::from(rate)).div_ceil(1_000_000) + 3;
                check!(irqs <= bound, "{irqs} interrupts in {us} us at {rate} a second (at most {bound})");
                check!(unthrottled_rate > 3 * u64::from(rate), "not throttled the burst took only {unthrottled_rate} interrupts a second: {rate} a second proves nothing");
            }
            None => {}
        }
    }
    check!(set_rx_interrupt_rate(w.mac, None), "the driver did not make the rate adaptive again");
    kprintln!("OPOS-METRIC net_e1000e_itr frames={N} len=1514 {}", figures.join(" "));
    Ok(())
}

/// Fills the device's transmit ring with test frames; how many it took.
fn fill_ring(w: &Wire) -> Result<u32, String> {
    let d = &w.iface.dev;
    for seq in 0..=d.tx_capacity() as u32 {
        match d.transmit(60, &mut |b| test_frame(b, PEER_MAC, w.mac, seq)) {
            Ok(()) => {}
            Err(TxError::Full) => return Ok(seq),
            Err(e) => return Err(format!("frame {seq} into a stalled device: {e:?}")),
        }
    }
    Err(format!("the ring took more than its {} frames", d.tx_capacity()))
}

/// Starts a thread that runs `f` and waits until it sleeps; its result is
/// left behind the lock with the milliseconds it took.
fn sleeping_sender<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<Arc<Mutex<Option<(T, u64)>>>, String> {
    let out = Arc::new(Mutex::new(None));
    let slot = out.clone();
    let t = crate::sched::spawn("net-sender", move || {
        let start = cpu::rdtsc();
        let r = f();
        *slot.lock() = Some((r, time::ticks_to_ms(cpu::rdtsc() - start)));
    });
    let deadline = cpu::rdtsc() + time::us_to_ticks(2_000_000);
    while t.state() != crate::sched::State::Blocked {
        check!(cpu::rdtsc() < deadline && out.lock().is_none(), "the sender did not wait for a transmit buffer");
        crate::sched::sleep_ms(1);
    }
    Ok(out)
}

/// What a [`sleeping_sender`] left, waited for up to `timeout_ms`.
fn sender_result<T: Clone>(out: &Mutex<Option<(T, u64)>>, timeout_ms: u64) -> Option<(T, u64)> {
    let deadline = cpu::rdtsc() + time::us_to_ticks(timeout_ms * 1000);
    loop {
        if let Some(r) = out.lock().clone() {
            return Some(r);
        }
        if cpu::rdtsc() > deadline {
            return None;
        }
        crate::sched::sleep_ms(5);
    }
}

pub fn net_stopped_device_is_given_up_on() -> TestResult {
    each_wire(|w| {
        let d = &w.iface.dev;
        for fault in [Fault::TxStall(20_000), Fault::NeedsReset] {
            if fault == Fault::NeedsReset && w.model == Model::E1000e {
                // The e1000e has no such report.
                check!(!d.inject_fault(fault), "the e1000e's driver has a hook for a reset request");
                continue;
            }
            let c0 = d.counters().snapshot();
            let sink = Collect::new();
            let _guard = SinkGuard::set(&w.iface, sink.clone());
            let mended = Mended(w);
            check!(d.inject_fault(fault), "the driver has no hook for {fault:?}");
            if matches!(fault, Fault::TxStall(_)) {
                // A full ring, and a sender asleep until a buffer is free.
                fill_ring(w)?;
                let (iface, mac) = (w.iface.clone(), w.mac);
                let sender = sleeping_sender(move || iface.send_wait(60, 20_000_000, &mut |b| test_frame(b, PEER_MAC, mac, 0)))?;
                let r = sender_result(&sender, 15_000);
                check!(matches!(r, Some((Err(TxError::Dead), _))), "the waiting sender was told {r:?}");
            }
            check!(sink.wait_links(1, 5_000), "{fault:?}: the sink heard of no link change");
            check!(d.link() == Link::DOWN, "{fault:?}: the driver says {:?}", d.link());
            let r = d.transmit(60, &mut |b| b.fill(0xEE));
            check!(r == Err(TxError::Dead), "{fault:?}: sending on a dead device: {r:?}");
            check!(d.wait_tx(cpu::rdtsc() + time::us_to_ticks(10_000_000)), "{fault:?}: waiting for a buffer of a dead device");
            // Its frames are left on the ring, and nothing is reported
            // again; the thread sleeps although they wait there.
            let v = w.peer("rx-burst 20 60", 30_000)?;
            check!(v.starts_with("sent 20"), "the peer says {v:?}");
            let before = net::wakeups();
            crate::sched::sleep_ms(300);
            let woken = net::wakeups() - before;
            check!(woken < 20, "{fault:?}: the net thread ran {woken} times in 300 ms");
            check!(sink.count.load(Ordering::Acquire) == 0, "{fault:?}: a dead device's frames were handed on");
            check!(*sink.links.lock() == [Link::DOWN], "{fault:?}: link events {:?}", sink.links.lock().clone());

            // Mended (the hook only: a real device stays dead), the frames
            // on both rings come, and new ones flow.
            drop(mended);
            check!(sink.wait_links(2, 5_000) && d.link().up, "{fault:?}: mended, link events {:?}", sink.links.lock().clone());
            check!(sink.wait_frames(20, 10_000), "{fault:?}: mended, {} of 20 frames came", sink.count.load(Ordering::Acquire));
            let v = w.peer("drain 200", 60_000)?;
            check!(v.starts_with("drained "), "drain: the peer says {v:?}");
            sink.take();
            w.ask("echo 3");
            for seq in 0..3 {
                w.send(100 + seq, 100)?;
            }
            let v = verdict(30_000)?;
            check!(v == "echoed 3" && sink.wait_frames(3, 5_000), "{fault:?}: mended, echo says {v:?}, {} of 3 came back", sink.count.load(Ordering::Acquire));
            let c1 = d.counters().snapshot();
            check!(c1.link_changes - c0.link_changes == 2, "{fault:?}: {} link changes counted", c1.link_changes - c0.link_changes);
        }
        Ok(())
    })
}

pub fn net_tx_watch_counts_looks() -> TestResult {
    const P: u64 = 1000;
    // From the first frame on: a look at once, then one every period.
    let started = || {
        let mut t = TxWatch::new(P);
        assert!(t.due().is_none() && t.start() && !t.start());
        t
    };
    // Looks once a period from `now` until the answer is not Again; the
    // looks it took (at most `most`) and the answer.
    fn looks(t: &mut TxWatch, now: &mut u64, most: u32, mut state: impl FnMut(u32) -> (u64, usize, bool)) -> (u32, Look) {
        for n in 1..=most {
            let (done, waiting, up) = state(n);
            match t.look(*now, done, waiting, up) {
                Look::Again(due) => *now = due,
                other => return (n, other),
            }
        }
        (most, Look::Again(*now))
    }

    // Nothing waiting and nothing sent since: it sleeps until a frame is.
    let (mut t, mut now) = (started(), 5);
    let r = looks(&mut t, &mut now, 10, |_| (7, 0, true));
    check!(r == (2, Look::Asleep) && t.due().is_none(), "an idle device: {r:?}");
    check!(t.look(now + P, 7, 3, true) == Look::Asleep, "a look while asleep");
    check!(t.start(), "asleep, a frame does not wake it");

    // Frames waiting and none finished: dead at the look after the first
    // that makes TX_LOOKS, and looks before their time count for nothing.
    let (mut t, mut now) = (started(), 5);
    check!(t.look(now, 7, 3, true) == Look::Again(now + P), "the first look");
    for _ in 0..3 * TX_LOOKS {
        check!(t.look(now + P - 1, 7, 3, true) == Look::Again(now + P), "a look before its time");
    }
    now += P;
    let r = looks(&mut t, &mut now, 1000, |_| (7, 3, true));
    check!(r == (TX_LOOKS, Look::Stopped), "a stopped device: {r:?}");
    check!(now >= 5 + u64::from(TX_LOOKS) * P, "given up on after {now} ticks");

    // One frame finished every so often is progress; so is a ring that was
    // empty at a look.
    let (mut t, mut now) = (started(), 5);
    let r = looks(&mut t, &mut now, 1000, |n| (u64::from(n / (TX_LOOKS - 1)), 255, true));
    check!(matches!(r, (1000, Look::Again(_))), "a slow device: {r:?}");
    // While the link is down frames may wait for ever; the count starts
    // again when it comes back.
    let (mut t, mut now) = (started(), 5);
    let r = looks(&mut t, &mut now, 1000, |_| (7, 3, false));
    check!(matches!(r, (1000, Look::Again(_))), "a device without a link: {r:?}");
    let r = looks(&mut t, &mut now, 1000, |_| (7, 3, true));
    check!(r == (TX_LOOKS, Look::Stopped), "a stopped device whose link came back: {r:?}");

    // The machine stands still for an hour with frames waiting: one look,
    // and the device, running again too, finishes before the next.
    let (mut t, mut now) = (started(), 5);
    let r = looks(&mut t, &mut now, 3, |_| (7, 3, true));
    check!(matches!(r, (3, Look::Again(_))), "before the pause: {r:?}");
    now += 3600 * P;
    let r = t.look(now, 7, 3, true);
    check!(r == Look::Again(now + P), "after an hour's pause: {r:?}");
    now += P;
    let r = looks(&mut t, &mut now, TX_LOOKS - 1, |_| (10, 1, true));
    check!(matches!(r.1, Look::Again(_)), "sending again after the pause: {r:?}");
    check!(u64::from(TX_LOOKS) * TX_LOOK_US >= 20_000_000, "a device is given up on after {TX_LOOKS} looks of {TX_LOOK_US} us");
    Ok(())
}

pub fn net_tx_sleepers_share_the_interrupt() -> TestResult {
    each_wire(|w| {
        let d = &w.iface.dev;
        let mended = Mended(w);
        // Stalled, but looked at as seldom as ever: the device is not given
        // up on while this test lasts.
        check!(d.inject_fault(Fault::TxStall(TX_LOOK_US)), "the driver has no hook to stall the device");
        fill_ring(w)?;
        const LONG_MS: u64 = 15_000;
        let dev = d.clone();
        let sleeper = sleeping_sender(move || dev.wait_tx(cpu::rdtsc() + time::us_to_ticks(LONG_MS * 1000)))?;
        // A second one gives up; the device then finishes every frame.
        check!(!d.wait_tx(cpu::rdtsc() + time::us_to_ticks(50_000)), "a buffer was free on a stalled device");
        drop(mended);
        let r = sender_result(&sleeper, LONG_MS + 5_000);
        check!(matches!(r, Some((true, ms)) if ms < LONG_MS / 2), "the sender that waited on got (a buffer, after ms) {r:?}");
        let v = w.peer("drain 200", 60_000)?;
        check!(v.starts_with("drained "), "drain: the peer says {v:?}");
        Ok(())
    })
}

pub fn net_link_speed_change_is_reported() -> TestResult {
    let l = LinkState::new(Link::DOWN);
    let up = |mbps| Link { up: true, mbps };
    let steps = [(up(1000), true), (up(1000), false), (up(100), true), (Link::DOWN, true), (Link { up: false, mbps: 10 }, false), (up(10), true)];
    for (i, (now, heard)) in steps.into_iter().enumerate() {
        check!(l.change(now) == heard && l.get() == now, "step {i}: {now:?} is reported: {}, stored {:?}", !heard, l.get());
    }
    each_wire(|w| {
        let d = &w.iface.dev;
        let sink = Collect::new();
        let _guard = SinkGuard::set(&w.iface, sink.clone());
        let mended = Mended(w);
        let (c0, first) = (d.counters().snapshot(), d.link());
        check!(first.up && first.mbps != 100, "the link is {first:?}");
        check!(d.inject_fault(Fault::LinkSpeed(100)), "the driver has no hook for the link's speed");
        check!(sink.wait_links(1, 5_000), "the sink did not hear of the new speed");
        check!(d.link() == up(100), "the driver says {:?}", d.link());
        w.ask("echo 1");
        w.send(1, 100)?;
        let v = verdict(30_000)?;
        check!(v == "echoed 1", "echo at the new speed: {v:?}");
        drop(mended);
        check!(sink.wait_links(2, 5_000), "the sink did not hear of the old speed again");
        crate::sched::sleep_ms(20);
        check!(*sink.links.lock() == [up(100), first], "link events {:?}", sink.links.lock().clone());
        let c1 = d.counters().snapshot();
        check!(c1.link_changes - c0.link_changes == 2, "{} link changes counted", c1.link_changes - c0.link_changes);
        Ok(())
    })
}

pub fn net_busy_configuration_is_left_for_later() -> TestResult {
    // A generation that moves on at every look ends the read; one that
    // moves on a few times only delays it, and what is read last counts.
    let (mut g, mut reads) = (0u8, 0usize);
    let moving = read_stable(
        || {
            g = g.wrapping_add(1);
            g
        },
        || reads += 1,
    );
    check!(moving.is_none() && reads == CONFIG_TRIES, "a configuration that never holds still: {moving:?} after {reads} reads");
    let (mut looks, mut reads) = (0u8, 0usize);
    let settled = read_stable(
        || {
            looks += 1;
            looks.min(6)
        },
        || {
            reads += 1;
            reads
        },
    );
    check!(settled == Some(4), "a configuration that settles: read {settled:?}");

    each_wire(|w| {
        let d = &w.iface.dev;
        if w.model != Model::VirtioNet {
            check!(!d.inject_fault(Fault::ConfigBusy(true)), "the e1000e's driver has a hook for a busy configuration");
            return Ok(());
        }
        let sink = Collect::new();
        let _guard = SinkGuard::set(&w.iface, sink.clone());
        let _link = LinkGuard(w);
        check!(d.inject_fault(Fault::ConfigBusy(true)), "the driver has no hook for a busy configuration");
        let r = (|| {
            let v = w.peer("link down", 30_000)?;
            check!(v == "link down", "the peer says {v:?}");
            crate::sched::sleep_ms(100);
            let before = net::wakeups();
            crate::sched::sleep_ms(1500);
            let woken = net::wakeups() - before;
            check!(woken < 20, "the net thread ran {woken} times in 1500 ms");
            check!(d.link().up && sink.links.lock().is_empty(), "the link did not stay as it was: {:?}", d.link());
            Ok(())
        })();
        d.inject_fault(Fault::ConfigBusy(false));
        r?;
        // Nothing but the driver's own second look tells it now.
        check!(sink.wait_links(1, 5_000) && !d.link().up, "the link was not looked at again: {:?}", d.link());
        let v = w.peer("link up", 30_000)?;
        check!(v == "link up" && sink.wait_links(2, 5_000), "the peer says {v:?}, {} link changes", sink.link_count.load(Ordering::Acquire));
        Ok(())
    })
}

pub fn net_adapter_keys_fill_gaps() -> TestResult {
    use crate::net::config::{CLASS_KEY, NETWORK_KEY, adapter};
    use crate::registry::{self, KEY_ALL_ACCESS, Pick};
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let open = |path: &str| registry::open(None, &wide(path), None, KEY_ALL_ACCESS).map(|k| k.0).map_err(|e| format!("open {path}: {e:#x}"));
    // The name of the key of the adapter with `guid`.
    let key_of = |guid: &str| -> Result<String, String> {
        let class = open(CLASS_KEY)?;
        let data: Vec<u8> = guid.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        for info in (0..).map_while(|i| registry::enumerate_key(&class, i).ok()) {
            let name = String::from_utf16_lossy(&info.name);
            let k = open(&format!("{CLASS_KEY}\\{name}"))?;
            if registry::with_value(&k, Pick::Name(&wide("NetCfgInstanceId")), |v| v.data == data) == Ok(true) {
                return Ok(name);
            }
        }
        Err(format!("no adapter {guid} in the registry"))
    };
    let delete = |path: &str| registry::delete(&open(path)?).map_err(|e| format!("delete {path}: {e:#x}"));
    let mac = |n: u8| [0x02, 0x00, 0x5E, 0x77, 0x00, n];
    let new = |n: u8| adapter(100 + u32::from(n), "Test adapter", mac(n), "a test's adapter");

    // Two adapters; the first one's key goes, and a third comes.
    let (a, b) = (new(1), new(2));
    let (key_a, key_b) = (key_of(&a.guid)?, key_of(&b.guid)?);
    check!(key_a < key_b, "keys {key_a} and {key_b}");
    delete(&format!("{CLASS_KEY}\\{key_a}"))?;
    let c = new(3);
    let key_c = key_of(&c.guid)?;
    let kept = key_of(&b.guid);
    let again = new(2);
    // Whatever was found, nothing of the test's stays.
    let mut guids = alloc::vec![a.guid, b.guid.clone(), c.guid];
    if !guids.contains(&again.guid) {
        guids.push(again.guid.clone());
    }
    for g in &guids {
        if let Ok(k) = key_of(g) {
            delete(&format!("{CLASS_KEY}\\{k}"))?;
        }
        delete(&format!("{NETWORK_KEY}\\{g}\\Connection"))?;
        delete(&format!("{NETWORK_KEY}\\{g}"))?;
    }
    check!(kept == Ok(key_b.clone()), "the new adapter took key {key_c}, and the second one's ({key_b}) is {kept:?}");
    check!(again.guid == b.guid && again.luid == b.luid, "the second adapter came back as {again:?}, was {b:?}");
    check!(key_c == key_a, "the new adapter's key is {key_c}, the first free one was {key_a}");
    check!(c.luid != b.luid, "two adapters with LUID {:#x}", c.luid);
    Ok(())
}
