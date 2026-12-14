//! Self-tests of the network devices against the harness's frame-level
//! peer (`xtask/src/netpeer`), on a lossless, ordered QEMU stream link.
//!
//! A test asks for a peer script with an `OPOS-NETPEER <script>` line; the
//! harness runs it and types `netpeer: <verdict>` back on the serial port,
//! which the test reads from the shell's input stream (the shell does not
//! run during the self-tests).
//!
//! * `net_interface_is_listed`: the interfaces the harness asked for, the
//!   first with Windows's name and index, the harness's MAC address, the
//!   link up, an MTU of 1500 and every transmit buffer free.
//! * `net_frames_of_every_length`: test frames of every length from 14 to
//!   1514 bytes received and sent, byte for byte (those under 60 bytes
//!   arrive at the peer padded with zeros); 13- and 1515-byte frames
//!   refused, nothing sent for them.
//! * `net_frames_burst`: 20,000 frames of 1514 bytes each way, in order,
//!   none lost (both rings wrap many times); round trips through the
//!   peer's echo. OPOS-METRIC `net_frames` (frames and MB a second each
//!   way, interrupts per thousand frames) and `net_frame_rtt`.
//! * `net_link_down_and_up`: QMP `set_link` takes the link down and up; the
//!   change comes as a configuration interrupt, the sink hears of it,
//!   frames are refused while it is down and flow again afterwards.
//! * `net_device_reports_are_checked`: a test hook makes the device report
//!   a length beyond its buffer, beyond the longest frame, shorter than a
//!   header, and a buffer that does not exist: each refused and counted,
//!   never handed on, and the ring keeps all its buffers.

use super::TestResult;
use crate::arch::cpu;
use crate::drivers::net::{self, Checksum, Fault, Interface, Link, RxInfo, Sink, TxError};
use crate::drivers::virtio_net::{BUF, NET_HDR};
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::{fwcfg, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// The guest's address, as the harness gives it to QEMU.
const GUEST_MAC: [u8; 6] = [0x52, 0x54, 0x00, 0x12, 0x34, 0x56];
/// The peer's address.
const PEER_MAC: [u8; 6] = [0x02, 0x00, 0x5E, 0x00, 0x00, 0x01];
const ETHERTYPE_TEST: u16 = 0x88B5;
const BURST: u32 = 20_000;
const BURST_LEN: usize = 1514;
const ROUND_TRIPS: u32 = 500;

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

/// Asks the harness for a peer script.
fn ask(script: &str) {
    while crate::input::try_read_byte().is_some() {}
    kprintln!("OPOS-NETPEER {script}");
}

/// One line from the serial port: None if none comes by `deadline`, or
/// if its bytes stop for two seconds before its end (QEMU's serial input
/// can drop bytes, the line feed among them).
fn serial_line(deadline: u64) -> Option<String> {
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

/// The verdict of the script asked for last. It comes as `netpeer: <text>
/// |<length of text>`; a line that does not add up was cut short by the
/// serial port, and is asked for again.
fn verdict(timeout_ms: u64) -> Result<String, String> {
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

fn peer(script: &str, timeout_ms: u64) -> Result<String, String> {
    ask(script);
    verdict(timeout_ms)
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

fn expected(seq: u32, len: usize) -> Vec<u8> {
    let mut f = alloc::vec![0u8; len];
    test_frame(&mut f, GUEST_MAC, PEER_MAC, seq);
    f
}

fn seq_of(frame: &[u8]) -> Option<u32> {
    let s = frame.get(14..18)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

// ------------------------------------------------------------- sinks ----

/// Keeps every frame and link change.
struct Collect {
    frames: Mutex<Vec<Vec<u8>>>,
    links: Mutex<Vec<Link>>,
    count: AtomicUsize,
    link_count: AtomicUsize,
    waiters: WaitQueue,
}

impl Collect {
    fn new() -> Arc<Collect> {
        Arc::new(Collect { frames: Mutex::new(Vec::new()), links: Mutex::new(Vec::new()), count: AtomicUsize::new(0), link_count: AtomicUsize::new(0), waiters: WaitQueue::new() })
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

    fn take(&self) -> Vec<Vec<u8>> {
        let v = core::mem::take(&mut *self.frames.lock());
        self.count.store(0, Ordering::Release);
        v
    }
}

impl Sink for Collect {
    fn frame(&self, _iface: &Interface, frame: &[u8], info: RxInfo) {
        // No checksum offload was negotiated: the device checks nothing.
        if info.checksum != Checksum::NotChecked {
            return;
        }
        self.frames.lock().push(frame.to_vec());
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
    next: AtomicU32,
    first: AtomicU64,
    last: AtomicU64,
    bad: Mutex<Option<String>>,
    failed: AtomicU32,
    waiters: WaitQueue,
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
        let sample = [18usize, 19, 100, 777, self.len - 2, self.len - 1];
        let ok = f.len() == self.len
            && f[..6] == GUEST_MAC
            && f[6..12] == PEER_MAC
            && seq_of(f) == Some(seq)
            && if full { (18..f.len()).all(|k| f[k] == pattern_byte(seq, k)) } else { sample.iter().all(|&k| f[k] == pattern_byte(seq, k)) };
        if !ok && self.failed.swap(1, Ordering::AcqRel) == 0 {
            *self.bad.lock() = Some(format!("burst frame {seq}: {} bytes, sequence {:?}, not the frame sent", f.len(), seq_of(f)));
        }
        self.next.store(seq + 1, Ordering::Release);
        if seq + 1 == BURST || !ok {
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

/// The interface on the peer's link (the first), with the peer's queue
/// emptied of whatever an earlier test left in it.
fn peer_interface() -> Result<Arc<Interface>, String> {
    check!(fwcfg::has_flag("opos.netpeer"), "the harness did not link a network device to its peer (no opos.netpeer)");
    let list = net::interfaces();
    let iface = list.into_iter().next().ok_or_else(|| String::from("no network interface"))?;
    let v = peer("drain 200", 60_000)?;
    check!(v.starts_with("drained "), "drain: the peer says {v:?}");
    Ok(iface)
}

/// Brings the link back up if a test fails while it is down.
struct LinkGuard<'a>(&'a Interface);

impl Drop for LinkGuard<'_> {
    fn drop(&mut self) {
        if !self.0.dev.link().up {
            let _ = peer("link up", 30_000);
            let deadline = cpu::rdtsc() + time::us_to_ticks(5_000_000);
            while !self.0.dev.link().up && cpu::rdtsc() < deadline {
                crate::sched::sleep_ms(5);
            }
        }
    }
}

fn send(iface: &Interface, seq: u32, len: usize) -> Result<(), String> {
    iface.send_wait(len, 10_000_000, &mut |b| test_frame(b, PEER_MAC, GUEST_MAC, seq)).map_err(|e| format!("sending frame {seq} ({len} bytes): {e:?}"))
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
    let iface = peer_interface()?;
    check!(iface.index == net::LOOPBACK_INDEX + 1 && iface.name == "Ethernet", "first interface: {} {:?}", iface.index, iface.name);
    for (k, i) in list.iter().enumerate().skip(1) {
        check!(i.name == format!("Ethernet {}", k + 1) && i.index == iface.index + k as u32, "interface {k}: {} {:?}", i.index, i.name);
    }
    let d = &iface.dev;
    check!(d.describe().starts_with("virtio-net "), "device {:?}", d.describe());
    check!(d.mac() == GUEST_MAC, "MAC {} (the harness gave {})", net::mac_string(&d.mac()), net::mac_string(&GUEST_MAC));
    check!(d.link().up, "the link is down");
    check!(d.filter() == net::Filter::Everything && d.offloads() == net::Offloads::default(), "filter or offloads");
    let free = d.tx_capacity();
    check!((2..=256).contains(&free) && d.tx_free() <= free, "{} of {free} transmit buffers free", d.tx_free());
    let c = d.counters().snapshot();
    check!(c.rx_errors == 0 && c.tx_errors == 0 && c.tx_bad_completions == 0, "errors before any test: {c:?}");
    kprintln!("  {} {}: {}, MAC {}, link up, {} transmit buffers", iface.index, iface.name, d.describe(), net::mac_string(&d.mac()), free);
    Ok(())
}

pub fn net_frames_of_every_length() -> TestResult {
    let iface = peer_interface()?;
    let c0 = iface.dev.counters().snapshot();
    let sink = Collect::new();
    let _guard = SinkGuard::set(&iface, sink.clone());

    // Received: every length from 14 (a bare header) to 1514.
    let v = peer("rx-lengths 14 1514", 120_000)?;
    check!(v == "sent 1501", "rx-lengths: the peer says {v:?}");
    check!(sink.wait_frames(1501, 60_000), "only {} of 1501 frames arrived", sink.count.load(Ordering::Acquire));
    let frames = sink.take();
    for (i, f) in frames.iter().enumerate() {
        let len = 14 + i;
        check!(*f == expected(len as u32, len), "received frame {i}: {} bytes, expected the {len}-byte test frame", f.len());
    }

    // Sent: every length, those under 60 bytes padded by the driver.
    ask("tx-lengths 14 1514");
    for len in 14..=1514usize {
        send(&iface, len as u32, len)?;
    }
    let v = verdict(120_000)?;
    check!(v == "ok 1501", "tx-lengths: the peer says {v:?}");

    // Lengths no frame may have are refused, and nothing leaves.
    for len in [0usize, 13, 1515, 2048] {
        let r = iface.dev.transmit(len, &mut |b| b.fill(0xEE));
        check!(r == Err(TxError::Length), "a {len}-byte frame: {r:?}");
    }
    let v = peer("expect-none 300", 30_000)?;
    check!(v == "none", "after the refused frames the peer says {v:?}");
    let c1 = iface.dev.counters().snapshot();
    check!(c1.rx_frames - c0.rx_frames == 1501 && c1.tx_frames - c0.tx_frames == 1501, "counted {} received and {} sent", c1.rx_frames - c0.rx_frames, c1.tx_frames - c0.tx_frames);
    let bytes: u64 = (14..=1514u64).sum();
    let padded: u64 = (14..=1514u64).map(|l| l.max(60)).sum();
    check!(c1.rx_bytes - c0.rx_bytes == bytes && c1.tx_bytes - c0.tx_bytes == padded, "byte counts {} and {}", c1.rx_bytes - c0.rx_bytes, c1.tx_bytes - c0.tx_bytes);
    check!(c1.rx_errors == c0.rx_errors && c1.tx_errors - c0.tx_errors == 4, "errors: {c1:?}");
    Ok(())
}

pub fn net_frames_burst() -> TestResult {
    let iface = peer_interface()?;
    let d = &iface.dev;
    let ring = d.tx_capacity();

    // Received.
    let burst = Arc::new(Burst {
        len: BURST_LEN,
        next: AtomicU32::new(0),
        first: AtomicU64::new(0),
        last: AtomicU64::new(0),
        bad: Mutex::new(None),
        failed: AtomicU32::new(0),
        waiters: WaitQueue::new(),
    });
    let c0 = d.counters().snapshot();
    let wake0 = net::wakeups();
    let rx_verdict = {
        let _guard = SinkGuard::set(&iface, burst.clone());
        let v = peer(&format!("rx-burst {BURST} {BURST_LEN}"), 300_000)?;
        let deadline = cpu::rdtsc() + time::us_to_ticks(120_000_000);
        let done = || burst.next.load(Ordering::Acquire) >= BURST || burst.failed.load(Ordering::Acquire) != 0;
        burst.waiters.wait_timeout(done, Some(deadline), || false);
        v
    };
    if let Some(bad) = burst.bad.lock().take() {
        return Err(bad);
    }
    let got = burst.next.load(Ordering::Acquire);
    check!(got == BURST, "{got} of {BURST} frames arrived (peer: {rx_verdict:?})");
    let c1 = d.counters().snapshot();
    check!(c1.rx_errors == c0.rx_errors, "{} receive errors in the burst", c1.rx_errors - c0.rx_errors);
    let rx_ticks = burst.last.load(Ordering::Relaxed) - burst.first.load(Ordering::Relaxed);
    let rx_irqs = c1.interrupts - c0.interrupts;
    let rx_wakeups = net::wakeups() - wake0;

    // Sent.
    let c1 = d.counters().snapshot();
    ask(&format!("tx-burst {BURST} {BURST_LEN}"));
    let t0 = cpu::rdtsc();
    for seq in 0..BURST {
        send(&iface, seq, BURST_LEN)?;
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
        let _guard = SinkGuard::set(&iface, sink.clone());
        ask(&format!("echo {ROUND_TRIPS}"));
        for seq in 0..ROUND_TRIPS {
            let t = cpu::rdtsc();
            send(&iface, seq, 60)?;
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
        check!(f.len() == 60 && f[..6] == GUEST_MAC && f[6..12] == PEER_MAC && seq_of(f) == Some(i as u32), "echo {i} came back as {} bytes, sequence {:?}", f.len(), seq_of(f));
    }

    let mb = |n: u64, ticks: u64| hundredths(per_second_x100(n * BURST_LEN as u64, ticks) / 1_000_000);
    let n = u64::from(BURST);
    kprintln!(
        "OPOS-METRIC net_frames device=virtio-net frames={n} len={BURST_LEN} rx_fps={} rx_mbps={} rx_irq_per_1000={} rx_wakeups={rx_wakeups} tx_fps={} tx_mbps={} tx_irq_per_1000={} tx_ring={ring} peer_rx=\"{}\" peer_tx=\"{}\"",
        per_second_x100(n, rx_ticks) / 100,
        mb(n, rx_ticks),
        hundredths(rx_irqs * 100_000 / n),
        per_second_x100(n, tx_ticks) / 100,
        mb(n, tx_ticks),
        hundredths(tx_irqs * 100_000 / n),
        rx_verdict,
        v
    );
    kprintln!("OPOS-METRIC net_frame_rtt device=virtio-net len=60 n={ROUND_TRIPS} avg_us={} min_us={min} max_us={max}", sum / u64::from(ROUND_TRIPS));
    Ok(())
}

pub fn net_link_down_and_up() -> TestResult {
    let iface = peer_interface()?;
    let d = &iface.dev;
    let c0 = d.counters().snapshot();
    let sink = Collect::new();
    let _guard = SinkGuard::set(&iface, sink.clone());
    let _link = LinkGuard(&iface);

    let v = peer("link down", 30_000)?;
    check!(v == "link down", "the peer says {v:?}");
    check!(sink.wait_links(1, 5_000), "the sink heard of no link change");
    check!(!d.link().up, "the device still says the link is up");
    check!(*sink.links.lock() == [Link { up: false, mbps: d.link().mbps }], "link events {:?}", sink.links.lock().clone());
    let r = d.transmit(60, &mut |b| test_frame(b, PEER_MAC, GUEST_MAC, 1));
    check!(r == Err(TxError::LinkDown), "sending on a down link: {r:?}");
    let v = peer("expect-none 300", 30_000)?;
    check!(v == "none", "while the link was down the peer says {v:?}");

    let v = peer("link up", 30_000)?;
    check!(v == "link up", "the peer says {v:?}");
    check!(sink.wait_links(2, 5_000), "the sink did not hear that the link came back");
    check!(d.link().up && sink.links.lock().last() == Some(&Link { up: true, mbps: d.link().mbps }), "link events {:?}", sink.links.lock().clone());

    // Frames flow again both ways.
    ask("echo 3");
    for seq in 0..3 {
        send(&iface, 100 + seq, 100)?;
    }
    let v = verdict(30_000)?;
    check!(v == "echoed 3", "echo after the link came back: {v:?}");
    check!(sink.wait_frames(3, 5_000), "{} of 3 echoes came back", sink.count.load(Ordering::Acquire));
    let c1 = d.counters().snapshot();
    check!(c1.link_changes - c0.link_changes == 2, "{} link changes counted", c1.link_changes - c0.link_changes);
    check!(c1.tx_errors - c0.tx_errors == 1, "{} refused frames counted", c1.tx_errors - c0.tx_errors);
    Ok(())
}

pub fn net_device_reports_are_checked() -> TestResult {
    let iface = peer_interface()?;
    let d = &iface.dev;
    let sink = Collect::new();
    let _guard = SinkGuard::set(&iface, sink.clone());
    let cases = [
        ("beyond its buffer", Fault::RxLength(BUF as u32 + 1)),
        ("far beyond its buffer", Fault::RxLength(u32::MAX)),
        ("beyond the longest frame", Fault::RxLength((NET_HDR + 1515) as u32)),
        ("shorter than an Ethernet header", Fault::RxLength((NET_HDR + 13) as u32)),
        ("shorter than the device's header", Fault::RxLength(3)),
        ("in a buffer that does not exist", Fault::RxUnknownBuffer),
    ];
    for (i, (what, fault)) in cases.iter().enumerate() {
        let before = d.counters().snapshot();
        check!(d.inject_fault(*fault), "the driver has no hook for {fault:?}");
        // The faulty report, then a good frame after it.
        let len = 200 + i;
        let v = peer(&format!("rx-lengths {len} {}", len + 1), 30_000)?;
        check!(v == "sent 2", "the peer says {v:?}");
        check!(sink.wait_frames(1, 5_000), "{what}: the good frame after the bad one did not arrive");
        crate::sched::sleep_ms(20);
        let frames = sink.take();
        check!(frames.len() == 1 && frames[0] == expected(len as u32 + 1, len + 1), "{what}: {} frame(s) handed on, the first {} bytes", frames.len(), frames.first().map_or(0, Vec::len));
        let after = d.counters().snapshot();
        check!(after.rx_errors - before.rx_errors == 1, "{what}: {} errors counted", after.rx_errors - before.rx_errors);
        check!(after.rx_frames - before.rx_frames == 1, "{what}: {} frames counted", after.rx_frames - before.rx_frames);
    }
    // The ring kept every buffer: more frames than it holds still arrive.
    let v = peer("rx-burst 600 300", 60_000)?;
    check!(v.starts_with("sent 600"), "the peer says {v:?}");
    check!(sink.wait_frames(600, 30_000), "{} of 600 frames arrived after the faults", sink.count.load(Ordering::Acquire));
    for (i, f) in sink.take().iter().enumerate() {
        check!(*f == expected(i as u32, 300), "frame {i} after the faults differs");
    }
    Ok(())
}
