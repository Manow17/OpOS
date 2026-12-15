//! Intel's 82574L Gigabit Ethernet controller (QEMU's `e1000e`, the network
//! device the q35 machine adds when nothing else is asked for), written
//! from Intel's "82574 GbE Controller Family" datasheet.
//!
//! * **Set-up** (the datasheet's initialisation sequence): interrupts
//!   masked, receive and transmit stopped, a global reset (CTRL.RST), the
//!   interrupts masked again; then the MAC address from the receive address
//!   registers the device loads from its NVM (the NVM itself through EERD
//!   when they hold none), the link set up (CTRL.SLU, speed and duplex
//!   from the PHY's auto-negotiation, no flow control), the receive and
//!   transmit rings, the filter, checksum offload, and MSI-X.
//! * **Receive:** a ring of 256 legacy descriptors, each with a 2 KiB
//!   buffer (two per page). The device writes the frame's length, status
//!   and errors back into the descriptor; the `net` thread takes the
//!   descriptors whose Descriptor Done bit is set, checks what the device
//!   says (a length that holds a header and fits the buffer and the longest
//!   frame, the end-of-packet bit, no receive errors), hands the frame on
//!   with the checksum verdict, and gives the descriptor straight back
//!   (the tail register is written once per batch). The frame check
//!   sequence is stripped by the device (RCTL.SECRC).
//! * **Filter:** frames to the device's own address (receive address 0),
//!   broadcast frames and every multicast frame (RCTL.BAM and MPE) until
//!   the stack names its groups.
//! * **Transmit:** a ring of 256 descriptors, buffer `i` belonging to
//!   descriptor `i`. A frame without offloads is one legacy descriptor; a
//!   frame whose checksums the device fills in is a data descriptor after
//!   a context descriptor (which sets where the IPv4 header and the TCP or
//!   UDP header start), the context written only when it changes. Every
//!   frame asks for a status write-back (RS) and is reclaimed when its
//!   Descriptor Done bit is set.
//! * **Interrupts:** MSI-X, vector 0 for receive (queue 0), 1 for transmit,
//!   2 for "other" causes (the link change), through IVAR; their cause bits
//!   clear themselves when the message is sent (EIAC). The receive handler
//!   masks the receive cause (IMC) and wakes the `net` thread, which
//!   unmasks it once the ring is empty. The receive interrupt is throttled
//!   adaptively (EITR): not at all while frames come a few at a time (a
//!   lone frame is not kept waiting for an interval to end), and to
//!   [`RX_INTERRUPT_RATE`] a second once the thread finds a batch of
//!   [`BULK`] or more. Transmit interrupts stay masked unless a sender
//!   waits for a free descriptor.
//! * **Link:** STATUS.LU and STATUS.SPEED say what the PHY negotiated; a
//!   change raises the link status change cause on the "other" vector,
//!   whose handler only notes it for the `net` thread.
//!
//! The device's memory (rings and buffers) is never freed: devices are found
//! at boot and live as long as the system.

use super::dma::DmaBuffer;
use super::net::{self, Checksum, Counters, Device, Fault, Filter, HEADER, Link, MAX_FRAME, MIN_TX_FRAME, Offloads, RxInfo, TxChecksum, TxError};
use super::pci::{Bar, Function};
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{irq, time};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering, compiler_fence};

// Registers (byte offsets in BAR 0).
const CTRL: u64 = 0x0000;
const STATUS: u64 = 0x0008;
const EECD: u64 = 0x0010;
const EERD: u64 = 0x0014;
const CTRL_EXT: u64 = 0x0018;
const MDIC: u64 = 0x0020;
const FCAL: u64 = 0x0028;
const FCAH: u64 = 0x002C;
const FCT: u64 = 0x0030;
const FCTTV: u64 = 0x0170;
const ICR: u64 = 0x00C0;
const ITR: u64 = 0x00C4;
const IMS: u64 = 0x00D0;
const IMC: u64 = 0x00D8;
const EIAC: u64 = 0x00DC;
const IVAR: u64 = 0x00E4;
const fn eitr(n: u64) -> u64 {
    0x00E8 + 4 * n
}
const RCTL: u64 = 0x0100;
const TCTL: u64 = 0x0400;
const TIPG: u64 = 0x0410;
const RDBAL: u64 = 0x2800;
const RDBAH: u64 = 0x2804;
const RDLEN: u64 = 0x2808;
const RDH: u64 = 0x2810;
const RDT: u64 = 0x2818;
const RDTR: u64 = 0x2820;
const RADV: u64 = 0x282C;
const TDBAL: u64 = 0x3800;
const TDBAH: u64 = 0x3804;
const TDLEN: u64 = 0x3808;
const TDH: u64 = 0x3810;
const TDT: u64 = 0x3818;
const TIDV: u64 = 0x3820;
const TADV: u64 = 0x382C;
const RXCSUM: u64 = 0x5000;
const RFCTL: u64 = 0x5008;
const MTA: u64 = 0x5200;
const RAL0: u64 = 0x5400;
const RAH0: u64 = 0x5404;

const CTRL_SLU: u32 = 1 << 6;
const CTRL_FRCSPD: u32 = 1 << 11;
const CTRL_FRCDPLX: u32 = 1 << 12;
const CTRL_RST: u32 = 1 << 26;
const CTRL_RFCE: u32 = 1 << 27;
const CTRL_TFCE: u32 = 1 << 28;
const CTRL_VME: u32 = 1 << 30;
const CTRL_PHY_RST: u32 = 1 << 31;
const STATUS_LU: u32 = 1 << 1;
const EECD_AUTO_RD: u32 = 1 << 9;
const EERD_START: u32 = 1;
const EERD_DONE: u32 = 1 << 1;
const CTRL_EXT_DRV_LOAD: u32 = 1 << 28;
const CTRL_EXT_PBA_CLR: u32 = 1 << 31;
const MDIC_READ: u32 = 2 << 26;
const MDIC_WRITE: u32 = 1 << 26;
const MDIC_READY: u32 = 1 << 28;
const MDIC_ERROR: u32 = 1 << 30;
/// The 82574's internal PHY answers at MDIO address 1.
const PHY_ADDR: u32 = 1;
const PHY_BMCR: u32 = 0;
const PHY_ID1: u32 = 2;
const PHY_ID2: u32 = 3;
const BMCR_AN_ENABLE: u16 = 1 << 12;
const BMCR_AN_RESTART: u16 = 1 << 9;

// Interrupt causes (ICR, IMS, IMC, EIAC).
const IC_LSC: u32 = 1 << 2;
const IC_RXQ0: u32 = 1 << 20;
const IC_RXQ1: u32 = 1 << 21;
const IC_TXQ0: u32 = 1 << 22;
const IC_TXQ1: u32 = 1 << 23;
const IC_OTHER: u32 = 1 << 24;
const IVAR_VALID: u32 = 1 << 3;
/// The causes the "other" vector takes.
const OTHER_CAUSES: u32 = IC_OTHER | IC_LSC;

const RCTL_EN: u32 = 1 << 1;
const RCTL_MPE: u32 = 1 << 4;
const RCTL_BAM: u32 = 1 << 15;
const RCTL_SECRC: u32 = 1 << 26;
const TCTL_EN: u32 = 1 << 1;
const TCTL_PSP: u32 = 1 << 3;
const TCTL_RTLC: u32 = 1 << 24;
const RXCSUM_IPOFLD: u32 = 1 << 8;
const RXCSUM_TUOFLD: u32 = 1 << 9;

// Receive descriptor status and errors.
const RX_DD: u8 = 1 << 0;
const RX_EOP: u8 = 1 << 1;
const RX_IXSM: u8 = 1 << 2;
const RX_UDPCS: u8 = 1 << 4;
const RX_TCPCS: u8 = 1 << 5;
const RX_IPCS: u8 = 1 << 6;
const RXE_CE: u8 = 1 << 0;
const RXE_TCPE: u8 = 1 << 5;
const RXE_IPE: u8 = 1 << 6;
/// CRC, symbol, sequence, carrier extension and receive data errors.
const RXE_FRAME: u8 = 0x01 | 0x02 | 0x04 | 0x10 | 0x80;

// Transmit descriptor command bits (legacy CMD, and DCMD/TUCMD).
const TX_EOP: u8 = 1 << 0;
const TX_IFCS: u8 = 1 << 1;
const TX_RS: u8 = 1 << 3;
const TX_DEXT: u8 = 1 << 5;
const TUCMD_TCP: u8 = 1 << 0;
const TUCMD_IP: u8 = 1 << 1;
const POPTS_IXSM: u8 = 1 << 0;
const POPTS_TXSM: u8 = 1 << 1;
const TX_DD: u8 = 1 << 0;
/// DTYP of an extended data descriptor (a context descriptor's is 0).
const DTYP_DATA: u32 = 1 << 20;

/// One receive or transmit buffer.
pub const BUF: usize = 2048;
/// Descriptors in each ring (a ring is one page of 16-byte descriptors).
const RING: usize = 256;
/// Receive interrupts a second the driver allows by default (EITR).
pub const RX_INTERRUPT_RATE: u32 = 8000;
/// Frames found at once from which receive interrupts are throttled; at
/// [`QUIET`] or fewer they no longer are.
const BULK: usize = 32;
const QUIET: usize = 2;

/// A ring of descriptors and the buffers that belong to them.
struct Ring {
    desc: DmaBuffer,
    pages: Vec<DmaBuffer>,
}

impl Ring {
    fn new() -> Option<Ring> {
        let desc = DmaBuffer::new(RING * 16)?;
        let mut pages = Vec::with_capacity(RING / 2);
        for _ in 0..RING / 2 {
            pages.push(DmaBuffer::new(4096)?);
        }
        Some(Ring { desc, pages })
    }

    fn phys(&self, i: usize) -> u64 {
        self.pages[i / 2].phys() + (i % 2 * BUF) as u64
    }

    fn buffer(&mut self, i: usize) -> &mut [u8] {
        let page = &self.pages[i / 2];
        // SAFETY: half of a page this ring owns; callers only touch buffers
        // whose descriptors the device does not hold.
        unsafe { core::slice::from_raw_parts_mut(page.ptr().add(i % 2 * BUF), BUF) }
    }

    fn write64(&self, i: usize, off: usize, v: u64) {
        self.desc.write(i * 16 + off, v);
    }

    fn read8(&self, i: usize, off: usize) -> u8 {
        self.desc.read(i * 16 + off)
    }

    fn read16(&self, i: usize, off: usize) -> u16 {
        self.desc.read(i * 16 + off)
    }
}

struct Rx {
    ring: Ring,
    /// The next descriptor the device will write back.
    next: usize,
    /// Descriptors of a frame without its end-of-packet bit are being
    /// thrown away up to the one that has it.
    discarding: bool,
}

impl Rx {
    /// Gives descriptor `i` (with its buffer) to the device again.
    fn post(&self, i: usize) {
        self.ring.write64(i, 0, self.ring.phys(i));
        self.ring.write64(i, 8, 0);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Free,
    /// A context descriptor; its frame is the data descriptor after it.
    Context,
    Data,
}

/// What the device's offload context holds: (IPCSS, IPCSE, TUCSS, TUCSO,
/// TUCMD).
type Context = (u8, u16, u8, u8, u8);

struct Tx {
    ring: Ring,
    slots: Vec<Slot>,
    /// The descriptor the next frame goes into (the tail).
    next: usize,
    /// The oldest descriptor the device has not finished with.
    clean: usize,
    used: usize,
    context: Option<Context>,
}

impl Tx {
    fn free(&self) -> usize {
        RING - 1 - self.used
    }

    /// Takes back the descriptors of frames the device has sent.
    fn reclaim(&mut self) -> usize {
        let mut n = 0;
        while self.used > 0 {
            let first = self.clean;
            let data = if self.slots[first] == Slot::Context { (first + 1) % RING } else { first };
            if self.slots[data] != Slot::Data || self.ring.read8(data, 12) & TX_DD == 0 {
                break;
            }
            compiler_fence(Ordering::Acquire);
            let mut i = first;
            loop {
                self.slots[i] = Slot::Free;
                self.used -= 1;
                if i == data {
                    break;
                }
                i = (i + 1) % RING;
            }
            self.clean = (data + 1) % RING;
            n += 1;
        }
        n
    }
}

pub struct E1000e {
    function: Function,
    /// BAR 0's registers.
    regs: u64,
    mac: [u8; 6],
    phy_id: u32,
    rx: Mutex<Rx>,
    tx: SpinLock<Tx>,
    link_up: AtomicBool,
    mbps: core::sync::atomic::AtomicU32,
    /// A link change was signalled and has not been looked at.
    link_pending: AtomicBool,
    /// A transmit interrupt came since a sender started waiting.
    tx_irq: AtomicBool,
    tx_waiters: WaitQueue,
    fault: SpinLock<Option<Fault>>,
    counters: Counters,
    dead: AtomicBool,
    /// A receive interrupt rate a test fixed (0: adaptive).
    fixed_rate: core::sync::atomic::AtomicU32,
    /// The EITR value of the receive vector now.
    itr: core::sync::atomic::AtomicU32,
}

/// The drivers' devices, for the tests' hooks.
static DEVICES: SpinLock<Vec<Arc<E1000e>>> = SpinLock::new(Vec::new());

fn rd(regs: u64, r: u64) -> u32 {
    // SAFETY: a register of a mapped BAR 0.
    unsafe { ((regs + r) as *const u32).read_volatile() }
}

fn wr(regs: u64, r: u64, v: u32) {
    // SAFETY: as above.
    unsafe { ((regs + r) as *mut u32).write_volatile(v) }
}

fn device(ctx: usize) -> &'static E1000e {
    // SAFETY: `ctx` is an E1000e whose Arc was leaked for the interrupt
    // context: it is never freed.
    unsafe { &*(ctx as *const E1000e) }
}

fn on_rx(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    wr(d.regs, IMC, IC_RXQ0);
    net::wake();
}

fn on_tx(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    wr(d.regs, IMC, IC_TXQ0);
    d.tx_irq.store(true, Ordering::Release);
    d.tx_waiters.wake_all();
}

fn on_other(ctx: usize) {
    let d = device(ctx);
    Counters::add(&d.counters.interrupts, 1);
    // Reading ICR does not clear it under MSI-X: the causes seen are
    // written back to clear them (the queues' bits are left alone).
    let icr = rd(d.regs, ICR);
    wr(d.regs, ICR, icr & !(IC_RXQ0 | IC_RXQ1 | IC_TXQ0 | IC_TXQ1));
    if icr & IC_LSC != 0 {
        d.link_pending.store(true, Ordering::Release);
        net::wake();
    }
    // Sending the message masked the cause as well as clearing it (EIAC
    // without CTRL_EXT.IAME): unmask it for the next change.
    wr(d.regs, IMS, OTHER_CAUSES);
}

/// One vector for everything (a device with fewer than three entries).
fn on_any(ctx: usize) {
    let d = device(ctx);
    on_other(ctx);
    wr(d.regs, IMC, IC_RXQ0 | IC_TXQ0);
    d.tx_irq.store(true, Ordering::Release);
    d.tx_waiters.wake_all();
    net::wake();
}

/// Probes every 82574 and registers each that works as an interface.
/// Returns how many.
pub fn init() -> usize {
    let mut n = 0;
    for f in super::pci::functions() {
        // 82574L and 82574LA.
        if f.vendor != 0x8086 || !matches!(f.device, 0x10D3 | 0x10F6) {
            continue;
        }
        match probe(&f) {
            Ok(d) => {
                let iface = net::register(d.clone());
                kok!(
                    "Network: {} is {} (PHY {:08x}, {} + {} descriptors), MAC {}, link {}",
                    iface.name,
                    d.describe(),
                    d.phy_id,
                    RING,
                    RING,
                    net::mac_string(&d.mac),
                    if d.link().up { "up" } else { "down" }
                );
                DEVICES.lock().push(d);
                n += 1;
            }
            Err(e) => kwarn!("e1000e {}: {}", f.addr, e),
        }
    }
    n
}

/// Waits up to `ms` milliseconds for `cond`, sleeping between looks.
fn wait_ms(ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let deadline = crate::arch::cpu::rdtsc().saturating_add(time::us_to_ticks(ms * 1000));
    loop {
        if cond() {
            return true;
        }
        if crate::arch::cpu::rdtsc() > deadline {
            return false;
        }
        crate::sched::sleep_ms(1);
    }
}

/// Reads PHY register `reg` through MDIC.
fn phy_read(regs: u64, reg: u32) -> Option<u16> {
    wr(regs, MDIC, MDIC_READ | (PHY_ADDR << 21) | (reg << 16));
    let mut v = 0;
    if !wait_ms(10, || {
        v = rd(regs, MDIC);
        v & MDIC_READY != 0
    }) || v & MDIC_ERROR != 0
    {
        return None;
    }
    Some(v as u16)
}

fn phy_write(regs: u64, reg: u32, value: u16) -> bool {
    wr(regs, MDIC, MDIC_WRITE | (PHY_ADDR << 21) | (reg << 16) | u32::from(value));
    let mut v = 0;
    wait_ms(10, || {
        v = rd(regs, MDIC);
        v & MDIC_READY != 0
    }) && v & MDIC_ERROR == 0
}

/// Reads NVM word `word` through EERD.
fn nvm_read(regs: u64, word: u32) -> Option<u16> {
    wr(regs, EERD, EERD_START | (word << 2));
    let mut v = 0;
    wait_ms(10, || {
        v = rd(regs, EERD);
        v & EERD_DONE != 0
    })
    .then_some((v >> 16) as u16)
}

/// The EITR / ITR value for `per_second` interrupts a second (in units of
/// 256 ns; 0 = not throttled).
fn interval(per_second: u32) -> u32 {
    if per_second == 0 { 0 } else { (1_000_000_000 / 256 / per_second).clamp(1, 0xFFFF) }
}

/// Sets up 82574 function `f`; returns the device, or why not.
pub fn probe(f: &Function) -> Result<Arc<E1000e>, &'static str> {
    if !matches!(f.bars[0], Bar::Memory { .. }) {
        return Err("BAR 0 is not memory");
    }
    f.enable_decode();
    let (regs, size) = f.map_bar(0).ok_or("BAR 0 cannot be mapped")?;
    if size < 0x8000 {
        return Err("BAR 0 is too small");
    }
    // Stop everything, then the global reset (datasheet 4.6: masked
    // interrupts, receive and transmit off, pending requests given time
    // to finish).
    wr(regs, IMC, u32::MAX);
    wr(regs, RCTL, 0);
    wr(regs, TCTL, TCTL_PSP);
    let _ = rd(regs, STATUS);
    crate::sched::sleep_ms(10);
    wr(regs, CTRL, rd(regs, CTRL) | CTRL_RST);
    crate::sched::sleep_ms(1);
    if !wait_ms(100, || rd(regs, CTRL) & CTRL_RST == 0) {
        return Err("the device did not finish its reset");
    }
    wr(regs, IMC, u32::MAX);
    let _ = rd(regs, ICR);
    // The NVM is read after a reset (into the receive address registers
    // among others).
    wait_ms(50, || rd(regs, EECD) & EECD_AUTO_RD != 0);
    // Reset: nothing is in flight, so the device may master the bus now.
    f.set_bus_master(true);
    wr(regs, CTRL_EXT, rd(regs, CTRL_EXT) | CTRL_EXT_DRV_LOAD);

    // The MAC address: receive address 0 (valid bit 31 of RAH), or else
    // the NVM's words 0 to 2.
    let (ral, rah) = (rd(regs, RAL0), rd(regs, RAH0));
    let mac = if rah & (1 << 31) != 0 {
        let a = ral.to_le_bytes();
        let b = rah.to_le_bytes();
        [a[0], a[1], a[2], a[3], b[0], b[1]]
    } else {
        let mut m = [0u8; 6];
        for w in 0..3 {
            let v = nvm_read(regs, w).ok_or("the NVM cannot be read")?;
            m[w as usize * 2..w as usize * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
        wr(regs, RAL0, u32::from_le_bytes([m[0], m[1], m[2], m[3]]));
        wr(regs, RAH0, u32::from_le_bytes([m[4], m[5], 0, 0]) | (1 << 31));
        m
    };
    if mac[0] & 1 != 0 || mac == [0; 6] {
        return Err("the device's MAC address is not a unicast address");
    }

    // The link: the MAC takes speed and duplex from the PHY's
    // auto-negotiation; no flow control, no VLANs.
    let ctrl = rd(regs, CTRL);
    wr(regs, CTRL, (ctrl | CTRL_SLU) & !(CTRL_FRCSPD | CTRL_FRCDPLX | CTRL_RFCE | CTRL_TFCE | CTRL_VME | CTRL_PHY_RST));
    for r in [FCAL, FCAH, FCT, FCTTV] {
        wr(regs, r, 0);
    }
    let phy_id = match (phy_read(regs, PHY_ID1), phy_read(regs, PHY_ID2)) {
        (Some(a), Some(b)) => (u32::from(a) << 16) | u32::from(b),
        _ => return Err("the PHY does not answer"),
    };
    let bmcr = phy_read(regs, PHY_BMCR).ok_or("the PHY does not answer")?;
    if bmcr & BMCR_AN_ENABLE == 0 && !phy_write(regs, PHY_BMCR, bmcr | BMCR_AN_ENABLE | BMCR_AN_RESTART) {
        return Err("the PHY refused auto-negotiation");
    }

    // Receive: the ring full of buffers, the device holding all but one
    // descriptor.
    let (Some(rx_ring), Some(tx_ring)) = (Ring::new(), Ring::new()) else { return Err("out of memory") };
    let rx = Rx { ring: rx_ring, next: 0, discarding: false };
    for i in 0..RING {
        rx.post(i);
    }
    for i in 0..128 {
        wr(regs, MTA + 4 * i, 0);
    }
    let rbase = rx.ring.desc.phys();
    wr(regs, RDBAL, rbase as u32);
    wr(regs, RDBAH, (rbase >> 32) as u32);
    wr(regs, RDLEN, (RING * 16) as u32);
    wr(regs, RDH, 0);
    wr(regs, RDT, 0);
    // No receive delay timers: the interrupt is throttled by EITR.
    wr(regs, RDTR, 0);
    wr(regs, RADV, 0);
    wr(regs, RXCSUM, RXCSUM_IPOFLD | RXCSUM_TUOFLD);
    // Legacy descriptors.
    wr(regs, RFCTL, 0);
    // 2 KiB buffers (BSIZE 0), no long frames, the CRC stripped.
    wr(regs, RCTL, RCTL_EN | RCTL_BAM | RCTL_MPE | RCTL_SECRC);
    wr(regs, RDT, (RING - 1) as u32);

    // Transmit.
    let tbase = tx_ring.desc.phys();
    wr(regs, TDBAL, tbase as u32);
    wr(regs, TDBAH, (tbase >> 32) as u32);
    wr(regs, TDLEN, (RING * 16) as u32);
    wr(regs, TDH, 0);
    wr(regs, TDT, 0);
    wr(regs, TIDV, 0);
    wr(regs, TADV, 0);
    // The datasheet's inter-packet gap for copper: IPGT 8, IPGR1 8, IPGR2 6.
    wr(regs, TIPG, 8 | (8 << 10) | (6 << 20));
    // Collision threshold 15, collision distance 63 (full duplex).
    wr(regs, TCTL, TCTL_EN | TCTL_PSP | (0x0F << 4) | (0x3F << 12) | TCTL_RTLC);

    let d = Arc::new(E1000e {
        function: *f,
        regs,
        mac,
        phy_id,
        rx: Mutex::new(rx),
        tx: SpinLock::new(Tx { ring: tx_ring, slots: vec![Slot::Free; RING], next: 0, clean: 0, used: 0, context: None }),
        link_up: AtomicBool::new(false),
        mbps: core::sync::atomic::AtomicU32::new(0),
        link_pending: AtomicBool::new(false),
        tx_irq: AtomicBool::new(false),
        tx_waiters: WaitQueue::new(),
        fault: SpinLock::new(None),
        counters: Counters::default(),
        dead: AtomicBool::new(false),
        fixed_rate: core::sync::atomic::AtomicU32::new(0),
        itr: core::sync::atomic::AtomicU32::new(0),
    });

    // Interrupts: MSI-X entry 0 receive, 1 transmit, 2 other causes.
    let Some(msix) = f.msix() else {
        stop(regs, f);
        return Err("no MSI-X");
    };
    // The interrupt context outlives everything: this reference is never
    // given back.
    let ctx = Arc::into_raw(d.clone()) as usize;
    let one_vector = msix.entries < 3;
    let handlers: &[fn(usize)] = if one_vector { &[on_any] } else { &[on_rx, on_tx, on_other] };
    for (i, h) in handlers.iter().enumerate() {
        let Some(msg) = irq::allocate(*h, ctx) else {
            stop(regs, f);
            return Err("no free interrupt vector");
        };
        msix.set(i, msg);
    }
    let (rxv, txv, otherv) = if one_vector { (0, 0, 0) } else { (0, 1, 2) };
    wr(regs, IVAR, (rxv | IVAR_VALID) | ((txv | IVAR_VALID) << 8) | ((otherv | IVAR_VALID) << 16));
    wr(regs, EIAC, IC_RXQ0 | IC_TXQ0 | IC_OTHER);
    wr(regs, CTRL_EXT, rd(regs, CTRL_EXT) | CTRL_EXT_PBA_CLR);
    // Not throttled until frames come in batches.
    wr(regs, ITR, 0);
    wr(regs, eitr(u64::from(rxv)), 0);
    msix.enable();
    let _ = rd(regs, ICR);
    d.read_link();
    wr(regs, IMS, IC_RXQ0 | OTHER_CAUSES);
    Ok(d)
}

/// Stops a device the driver gives up on: interrupts masked, receive and
/// transmit off, and a reset, so it lets go of the rings.
fn stop(regs: u64, f: &Function) {
    wr(regs, IMC, u32::MAX);
    wr(regs, RCTL, 0);
    wr(regs, TCTL, 0);
    wr(regs, CTRL, rd(regs, CTRL) | CTRL_RST);
    if !wait_ms(100, || rd(regs, CTRL) & CTRL_RST == 0) {
        f.set_bus_master(false);
    }
}

/// Fixes the receive interrupt rate (EITR of the receive vector) of the
/// e1000e with address `mac` (a test hook), or with None makes it adaptive
/// again. False if there is no such device.
pub fn set_rx_interrupt_rate(mac: [u8; 6], per_second: Option<u32>) -> bool {
    let Some(d) = DEVICES.lock().iter().find(|d| d.mac == mac).cloned() else { return false };
    match per_second {
        Some(rate) => {
            d.fixed_rate.store(rate.max(1), Ordering::Release);
            d.set_itr(interval(rate));
        }
        None => d.fixed_rate.store(0, Ordering::Release),
    }
    true
}

impl E1000e {
    fn set_itr(&self, itr: u32) {
        if self.itr.swap(itr, Ordering::AcqRel) != itr {
            wr(self.regs, ITR, itr);
            wr(self.regs, eitr(0), itr);
        }
    }

    /// Reads the link from STATUS; returns whether it changed.
    fn read_link(&self) -> bool {
        let s = rd(self.regs, STATUS);
        if s == u32::MAX {
            // The device is gone from the bus.
            self.dead.store(true, Ordering::Release);
            return false;
        }
        let up = s & STATUS_LU != 0;
        let mbps = if !up {
            0
        } else {
            match (s >> 6) & 3 {
                0 => 10,
                1 => 100,
                _ => 1000,
            }
        };
        self.mbps.store(mbps, Ordering::Release);
        self.link_up.swap(up, Ordering::AcqRel) != up
    }

    /// Applies a fault the test asked for to the next written-back receive
    /// descriptor `i`.
    fn apply_fault(&self, rx: &Rx, i: usize) {
        let mut slot = self.fault.lock();
        let Some(fault) = *slot else { return };
        if rx.ring.read8(i, 12) & RX_DD == 0 {
            return;
        }
        let at = i * 16;
        match fault {
            Fault::RxLength(len) => rx.ring.desc.write(at + 8, len.min(0xFFFF) as u16),
            Fault::RxError => rx.ring.desc.write(at + 13, rx.ring.read8(i, 13) | RXE_CE),
            // Refused by inject_fault: descriptors name no buffers.
            Fault::RxUnknownBuffer => {}
        }
        *slot = None;
    }

    fn send(&self, len: usize, csum: TxChecksum, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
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
        let offload = csum != TxChecksum::default();
        // Offsets the context's byte fields cannot hold are done in
        // software, and so is a TCP or UDP checksum in a frame the driver
        // pads to 60 bytes: QEMU's e1000e counts the padding as part of
        // the segment (its pseudo-header takes the frame's length, not
        // the IPv4 header's), so a pure ACK would go out with a wrong
        // checksum (found by Phase 6 piece 4, the first to offload TCP).
        let fits = csum.ipv4_header.is_none_or(|o| o + 10 < 256) && csum.l4.is_none_or(|l| l.start + l.offset < 256 && len >= MIN_TX_FRAME);
        if offload && !fits {
            return self.send(len, TxChecksum::default(), &mut |b| {
                fill(b);
                net::complete_checksums(b, csum);
            });
        }
        let wire = len.max(MIN_TX_FRAME);
        let mut tx = self.tx.lock();
        // A frame takes one descriptor, or two with a context before it.
        let need = 1 + usize::from(offload);
        if tx.free() < need {
            tx.reclaim();
        }
        if tx.free() < need {
            Counters::add(&self.counters.tx_full, 1);
            return Err(TxError::Full);
        }
        // The frame goes into the buffer of its first descriptor (whose
        // descriptors are all reclaimed together).
        let first = tx.next;
        let addr = tx.ring.phys(first);
        let buf = tx.ring.buffer(first);
        buf[len..wire].fill(0);
        fill(&mut buf[..len]);
        let mut data = first;
        let mut popts = 0;
        if offload {
            // IPCSE is the IPv4 header's last byte (its length read from
            // the frame the stack wrote).
            let (ipcss, ipcse) = match csum.ipv4_header {
                Some(o) => {
                    let ihl = usize::from(buf.get(usize::from(o)).map_or(5, |v| v & 0xF)).max(5);
                    (o as u8, (usize::from(o) + ihl * 4 - 1) as u16)
                }
                None => (0, 0),
            };
            let (tucss, tucso, tcp) = match csum.l4 {
                Some(l) => (l.start as u8, (l.start + l.offset) as u8, l.is_tcp()),
                None => (0, 0, false),
            };
            let ipv4 = csum.ipv4_header.is_some() || buf[12..14] == [0x08, 0x00];
            let tucmd = TX_DEXT | if ipv4 { TUCMD_IP } else { 0 } | if tcp { TUCMD_TCP } else { 0 };
            let c: Context = (ipcss, ipcse, tucss, tucso, tucmd);
            if tx.context != Some(c) {
                let lo = u64::from(ipcss) | (u64::from(ipcss) + 10) << 8 | u64::from(ipcse) << 16 | u64::from(tucss) << 32 | u64::from(tucso) << 40;
                tx.ring.write64(first, 0, lo);
                tx.ring.write64(first, 8, u64::from(tucmd) << 24);
                tx.slots[first] = Slot::Context;
                tx.used += 1;
                tx.context = Some(c);
                data = (first + 1) % RING;
            }
            popts = if csum.ipv4_header.is_some() { POPTS_IXSM } else { 0 } | if csum.l4.is_some() { POPTS_TXSM } else { 0 };
        }
        tx.ring.write64(data, 0, addr);
        if offload {
            let dcmd = TX_EOP | TX_IFCS | TX_RS | TX_DEXT;
            tx.ring.write64(data, 8, wire as u64 | u64::from(DTYP_DATA) | u64::from(dcmd) << 24 | u64::from(popts) << 40);
        } else {
            tx.ring.write64(data, 8, wire as u64 | u64::from(TX_EOP | TX_IFCS | TX_RS) << 24);
        }
        tx.slots[data] = Slot::Data;
        tx.used += 1;
        tx.next = (data + 1) % RING;
        // The descriptors are in memory before the device is told.
        compiler_fence(Ordering::Release);
        wr(self.regs, TDT, tx.next as u32);
        Counters::add(&self.counters.tx_frames, 1);
        Counters::add(&self.counters.tx_bytes, wire as u64);
        Ok(())
    }
}

impl Device for E1000e {
    fn describe(&self) -> String {
        format!("e1000e {}", self.function.addr)
    }

    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&self) -> Link {
        Link { up: self.link_up.load(Ordering::Acquire), mbps: self.mbps.load(Ordering::Acquire) }
    }

    fn offloads(&self) -> Offloads {
        Offloads { tx_ipv4_checksum: true, tx_l4_checksum: true, rx_checksum: true }
    }

    fn filter(&self) -> Filter {
        Filter::OwnAndMulticast
    }

    fn counters(&self) -> &Counters {
        &self.counters
    }

    fn receive(&self, budget: usize, f: &mut dyn FnMut(&[u8], RxInfo)) -> usize {
        if self.dead.load(Ordering::Acquire) {
            return 0;
        }
        let mut rx = self.rx.lock();
        let mut taken = 0;
        while taken < budget {
            let i = rx.next;
            self.apply_fault(&rx, i);
            let status = rx.ring.read8(i, 12);
            if status & RX_DD == 0 {
                break;
            }
            compiler_fence(Ordering::Acquire);
            taken += 1;
            let len = usize::from(rx.ring.read16(i, 8));
            let errors = rx.ring.read8(i, 13);
            if rx.discarding {
                // The rest of a frame whose first part was refused.
                rx.discarding = status & RX_EOP == 0;
            } else if status & RX_EOP == 0 {
                // Long frames were not allowed: a frame over several
                // descriptors is refused whole.
                Counters::add(&self.counters.rx_errors, 1);
                rx.discarding = true;
            } else if errors & RXE_FRAME != 0 || !(HEADER..=MAX_FRAME).contains(&len) || len > BUF {
                Counters::add(&self.counters.rx_errors, 1);
            } else {
                let checksum = if status & RX_IXSM != 0 {
                    Checksum::NotChecked
                } else {
                    let ipv4 = (status & RX_IPCS != 0).then_some(errors & RXE_IPE == 0);
                    let l4 = (status & (RX_TCPCS | RX_UDPCS) != 0).then_some(errors & RXE_TCPE == 0);
                    if ipv4.is_none() && l4.is_none() { Checksum::NotChecked } else { Checksum::Checked { ipv4, l4 } }
                };
                Counters::add(&self.counters.rx_frames, 1);
                Counters::add(&self.counters.rx_bytes, len as u64);
                let buf = rx.ring.buffer(i);
                f(&buf[..len], RxInfo { checksum });
            }
            rx.post(i);
            rx.next = (i + 1) % RING;
        }
        if taken > 0 {
            compiler_fence(Ordering::Release);
            // The device holds every descriptor but the one before `next`.
            wr(self.regs, RDT, ((rx.next + RING - 1) % RING) as u32);
        }
        // Adaptive throttling: a batch means frames come faster than the
        // thread runs; a frame or two means a lone one would wait.
        if self.fixed_rate.load(Ordering::Acquire) == 0 {
            if taken >= BULK {
                self.set_itr(interval(RX_INTERRUPT_RATE));
            } else if taken <= QUIET {
                self.set_itr(0);
            }
        }
        taken
    }

    fn transmit(&self, len: usize, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        self.send(len, TxChecksum::default(), fill)
    }

    fn transmit_with(&self, len: usize, csum: TxChecksum, fill: &mut dyn FnMut(&mut [u8])) -> Result<(), TxError> {
        self.send(len, csum, fill)
    }

    fn reclaim(&self) -> usize {
        self.tx.lock().reclaim()
    }

    fn tx_free(&self) -> usize {
        self.tx.lock().free()
    }

    fn tx_capacity(&self) -> usize {
        RING - 1
    }

    fn wait_tx(&self, deadline: u64) -> bool {
        loop {
            {
                let mut tx = self.tx.lock();
                if tx.free() > 1 || tx.reclaim() > 0 {
                    wr(self.regs, IMC, IC_TXQ0);
                    return true;
                }
                self.tx_irq.store(false, Ordering::Release);
                wr(self.regs, IMS, IC_TXQ0);
                // A completion before the interrupt was on: take it.
                if tx.reclaim() > 0 {
                    wr(self.regs, IMC, IC_TXQ0);
                    return true;
                }
            }
            if self.dead.load(Ordering::Acquire) {
                return false;
            }
            if self.tx_waiters.wait_timeout(|| self.tx_irq.load(Ordering::Acquire), Some(deadline), || false) != WaitResult::Satisfied {
                let mut tx = self.tx.lock();
                wr(self.regs, IMC, IC_TXQ0);
                tx.reclaim();
                return tx.free() > 1;
            }
        }
    }

    fn rearm(&self) -> bool {
        let rx = self.rx.lock();
        // A cause left from while it was masked would interrupt at once.
        wr(self.regs, ICR, IC_RXQ0);
        wr(self.regs, IMS, IC_RXQ0);
        let pending = rx.ring.read8(rx.next, 12) & RX_DD != 0 || self.link_pending.load(Ordering::Acquire);
        if pending {
            wr(self.regs, IMC, IC_RXQ0);
        }
        pending
    }

    fn take_link_event(&self) -> Option<Link> {
        if !self.link_pending.swap(false, Ordering::AcqRel) || !self.read_link() {
            return None;
        }
        Counters::add(&self.counters.link_changes, 1);
        Some(self.link())
    }

    fn inject_fault(&self, fault: Fault) -> bool {
        if fault == Fault::RxUnknownBuffer {
            return false;
        }
        *self.fault.lock() = Some(fault);
        true
    }
}

// SAFETY: the registers are only touched under the ring locks, by the
// interrupt handlers (single-register writes) or during probe.
unsafe impl Send for E1000e {}
unsafe impl Sync for E1000e {}
