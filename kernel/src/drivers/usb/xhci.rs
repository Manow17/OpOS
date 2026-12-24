//! xHCI host controllers (eXtensible Host Controller Interface for USB,
//! revision 1.2): the controller's rings, device slots and their
//! contexts, the commands, control and interrupt transfers, and the root
//! hub's ports.
//!
//! * **Rings.** The command ring and every transfer ring are one page of
//!   256 TRBs whose last TRB links back to the first and toggles the
//!   cycle bit. The event ring of interrupter 0 is one page too, described
//!   by a one-entry segment table. Software writes a TRB's cycle bit last,
//!   so the controller never sees half a TRB.
//! * **Interrupts.** Interrupter 0 raises MSI-X entry 0 (MSI if the
//!   function has no MSI-X table). The handler drains the event ring:
//!   command completions and transfer completions wake the thread that
//!   waits for them; reports of interrupt pipes are handed to their class
//!   driver right there (keys and pointer events reach the raw input
//!   queue without a thread switch) and the pipe is armed again; port
//!   status changes are left to the USB thread (`usb::kick`).
//! * **Commands** run one at a time (the command lock) and are waited for
//!   with a timeout. **Control transfers** run one at a time per device
//!   (the EP0 lock, which also owns the transfer's bounce buffer).
//!   **Bulk transfers** are one TD each, from a buffer the caller owns,
//!   waited for the same way (callers keep one per endpoint); a short
//!   packet ends one. An endpoint that stalls or times out is reset (Reset
//!   Endpoint or Stop Endpoint, then Set TR Dequeue Pointer past the
//!   failed transfer).
//! * **Interrupt OUT pipes** ([`Device::start_out`]) queue packets without
//!   waiting ([`Device::send`]), also from the interrupt handler: a pipe
//!   has [`OUT_SLOTS`] buffers, sent in order, and only the oldest packet
//!   is on the transfer ring; its completion puts the next one there. A
//!   packet that fails stays the oldest while the USB thread resets the
//!   endpoint, then goes out again; the third failure closes the pipe.
//! * **Endpoint locks.** The handler takes the event ring's lock, the slot
//!   table's, then the endpoint's. The report of an IN pipe is handled
//!   under that pipe's lock and may send on an OUT pipe, so the order is
//!   IN before OUT; nothing takes an endpoint's lock under an OUT pipe's.
//! * **Slots.** A device's slot (its output device context, input
//!   context and rings) lives in [`Device`]; the controller's slot table
//!   holds the devices by slot ID for the interrupt handler, which uses a
//!   device only under the table's lock, so a device taken out of the
//!   table is no longer used by the handler.

use super::{Driver, Setup, Speed, UsbError};
use crate::drivers::dma::DmaBuffer;
use crate::drivers::pci::Function;
use crate::irq;
use crate::sched::{self, Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{arch::cpu, time};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering, fence};

// ------------------------------------------------------------ registers ----

// Capability registers.
/// The length of these, and the version above it.
const CAP_LENGTH: u64 = 0x00;
const CAP_HCSPARAMS1: u64 = 0x04;
const CAP_HCSPARAMS2: u64 = 0x08;
const CAP_HCCPARAMS1: u64 = 0x10;
const CAP_DBOFF: u64 = 0x14;
const CAP_RTSOFF: u64 = 0x18;

// Operational registers.
const OP_USBCMD: u64 = 0x00;
const OP_USBSTS: u64 = 0x04;
const OP_PAGESIZE: u64 = 0x08;
const OP_CRCR: u64 = 0x18;
const OP_DCBAAP: u64 = 0x30;
const OP_CONFIG: u64 = 0x38;
const OP_PORTS: u64 = 0x400;

const CMD_RUN: u32 = 1 << 0;
const CMD_RESET: u32 = 1 << 1;
const CMD_INTE: u32 = 1 << 2;
const CMD_HSEE: u32 = 1 << 3;

const STS_HALTED: u32 = 1 << 0;
const STS_HSE: u32 = 1 << 2;
const STS_EINT: u32 = 1 << 3;
const STS_PCD: u32 = 1 << 4;
const STS_CNR: u32 = 1 << 11;
const STS_HCE: u32 = 1 << 12;

// PORTSC bits.
pub const PORT_CCS: u32 = 1 << 0;
pub const PORT_PED: u32 = 1 << 1;
const PORT_PR: u32 = 1 << 4;
const PORT_PP: u32 = 1 << 9;
pub const PORT_CSC: u32 = 1 << 17;
const PORT_PEC: u32 = 1 << 18;
const PORT_WRC: u32 = 1 << 19;
const PORT_OCC: u32 = 1 << 20;
const PORT_PRC: u32 = 1 << 21;
const PORT_PLC: u32 = 1 << 22;
const PORT_CEC: u32 = 1 << 23;
const PORT_WPR: u32 = 1 << 31;
/// The change bits (write 1 to clear).
const PORT_CHANGES: u32 = PORT_CSC | PORT_PEC | PORT_WRC | PORT_OCC | PORT_PRC | PORT_PLC | PORT_CEC;
/// The bits a write must carry over unchanged: port power, the indicator
/// and the wake enables. Everything else is written as 0 (PED is "write 1
/// to disable", the change bits "write 1 to clear", PR/WPR start resets).
const PORT_KEEP: u32 = PORT_PP | (3 << 14) | (7 << 25);

// Interrupter 0's registers (runtime base + 0x20).
const IR_IMAN: u64 = 0x20;
const IR_IMOD: u64 = 0x24;
const IR_ERSTSZ: u64 = 0x28;
const IR_ERSTBA: u64 = 0x30;
const IR_ERDP: u64 = 0x38;
const IMAN_IP: u32 = 1 << 0;
const IMAN_IE: u32 = 1 << 1;
/// ERDP: Event Handler Busy (write 1 to clear).
const ERDP_EHB: u64 = 1 << 3;

// ----------------------------------------------------------------- TRBs ----

pub const TRB_NORMAL: u32 = 1;
const TRB_SETUP: u32 = 2;
const TRB_DATA: u32 = 3;
const TRB_STATUS: u32 = 4;
const TRB_LINK: u32 = 6;
const TRB_ENABLE_SLOT: u32 = 9;
const TRB_DISABLE_SLOT: u32 = 10;
const TRB_ADDRESS_DEVICE: u32 = 11;
const TRB_CONFIGURE_ENDPOINT: u32 = 12;
const TRB_EVALUATE_CONTEXT: u32 = 13;
const TRB_RESET_ENDPOINT: u32 = 14;
const TRB_STOP_ENDPOINT: u32 = 15;
const TRB_SET_TR_DEQUEUE: u32 = 16;
const TRB_NOOP_COMMAND: u32 = 23;
const EVENT_TRANSFER: u32 = 32;
const EVENT_COMMAND: u32 = 33;
const EVENT_PORT: u32 = 34;
const EVENT_HOST: u32 = 37;

const TRB_CYCLE: u32 = 1 << 0;
const TRB_LINK_TOGGLE: u32 = 1 << 1;
const TRB_ISP: u32 = 1 << 2;
const TRB_CHAIN: u32 = 1 << 4;
const TRB_IOC: u32 = 1 << 5;
const TRB_IDT: u32 = 1 << 6;
const TRB_DIR_IN: u32 = 1 << 16;

const fn trb_type(t: u32) -> u32 {
    t << 10
}

// Completion codes.
pub const CC_SUCCESS: u8 = 1;
pub const CC_STALL: u8 = 6;
pub const CC_SHORT_PACKET: u8 = 13;
pub const CC_STOPPED: u8 = 26;
pub const CC_STOPPED_LENGTH: u8 = 27;

/// TRBs per ring (one page); the last one is the link back.
const RING_TRBS: usize = 256;
/// Event TRBs in the event ring's one segment.
const EVENT_TRBS: usize = 256;

#[derive(Clone, Copy, Default, Debug)]
pub struct Trb {
    pub param: u64,
    pub status: u32,
    pub control: u32,
}

/// A command or transfer ring: one page of TRBs ending in a link TRB.
pub struct Ring {
    buf: DmaBuffer,
    enqueue: usize,
    cycle: bool,
}

impl Ring {
    fn new(limit: u64) -> Option<Ring> {
        let buf = DmaBuffer::new_below(RING_TRBS * 16, limit)?;
        let link = (RING_TRBS - 1) * 16;
        buf.write::<u64>(link, buf.phys());
        buf.write::<u32>(link + 12, trb_type(TRB_LINK) | TRB_LINK_TOGGLE);
        Some(Ring { buf, enqueue: 0, cycle: true })
    }

    /// The position the next TRB goes to, with the ring's cycle state in
    /// bit 0 (a dequeue pointer for the controller).
    fn enqueue_pointer(&self) -> u64 {
        self.buf.phys() + (self.enqueue * 16) as u64 | u64::from(self.cycle)
    }

    /// Queues `t`, handing it to the controller (its cycle bit written
    /// last); returns its physical address.
    fn push(&mut self, t: Trb) -> u64 {
        let off = self.enqueue * 16;
        self.buf.write::<u64>(off, t.param);
        self.buf.write::<u32>(off + 8, t.status);
        fence(Ordering::SeqCst);
        self.buf.write::<u32>(off + 12, (t.control & !TRB_CYCLE) | u32::from(self.cycle));
        let phys = self.buf.phys() + off as u64;
        self.enqueue += 1;
        if self.enqueue == RING_TRBS - 1 {
            // Hand over the link TRB (chained if the TD goes on) and wrap.
            let link = (RING_TRBS - 1) * 16;
            let c = trb_type(TRB_LINK) | TRB_LINK_TOGGLE | (t.control & TRB_CHAIN);
            fence(Ordering::SeqCst);
            self.buf.write::<u32>(link + 12, c | u32::from(self.cycle));
            self.cycle = !self.cycle;
            self.enqueue = 0;
        }
        phys
    }
}

struct EventRing {
    seg: DmaBuffer,
    _erst: DmaBuffer,
    dequeue: usize,
    cycle: bool,
}

impl EventRing {
    /// The next event, if the controller has written one.
    fn next(&mut self) -> Option<Trb> {
        let off = self.dequeue * 16;
        let control = self.seg.read::<u32>(off + 12);
        if (control & TRB_CYCLE != 0) != self.cycle {
            return None;
        }
        fence(Ordering::SeqCst);
        let t = Trb { param: self.seg.read::<u64>(off), status: self.seg.read::<u32>(off + 8), control };
        self.dequeue += 1;
        if self.dequeue == EVENT_TRBS {
            self.dequeue = 0;
            self.cycle = !self.cycle;
        }
        Some(t)
    }

    fn dequeue_pointer(&self) -> u64 {
        self.seg.phys() + (self.dequeue * 16) as u64
    }
}

// ------------------------------------------------------------- contexts ----

/// Endpoint types of the endpoint context.
pub const EP_ISOCH_OUT: u32 = 1;
pub const EP_BULK_OUT: u32 = 2;
pub const EP_INTERRUPT_OUT: u32 = 3;
pub const EP_CONTROL: u32 = 4;
pub const EP_ISOCH_IN: u32 = 5;
pub const EP_BULK_IN: u32 = 6;
pub const EP_INTERRUPT_IN: u32 = 7;

/// Endpoint states (output context).
pub const EP_STATE_RUNNING: u32 = 1;
pub const EP_STATE_HALTED: u32 = 2;

/// An endpoint for [`Device::configure`].
#[derive(Clone, Copy, Debug)]
pub struct EndpointConfig {
    /// Device context index: endpoint number * 2, plus 1 for IN.
    pub dci: u8,
    pub kind: u32,
    pub max_packet: u16,
    pub max_burst: u8,
    /// The xHCI interval: the period is 2^interval * 125 us.
    pub interval: u8,
}

/// Hub fields of the slot context, set when a hub is configured.
#[derive(Clone, Copy, Debug)]
pub struct HubConfig {
    pub ports: u8,
    /// TT think time (0-3) and whether the hub has one TT per port.
    pub think_time: u8,
    pub multi_tt: bool,
}

// --------------------------------------------------------------- errors ----

fn completion_error(code: u8) -> UsbError {
    match code {
        CC_STALL => UsbError::Stall,
        _ => UsbError::Completion(code),
    }
}

// ----------------------------------------------------------- controller ----

/// A supported-protocol range of root hub ports.
#[derive(Clone, Copy, Debug)]
struct Protocol {
    major: u8,
    minor: u8,
    first: u8,
    count: u8,
    slot_type: u8,
    /// Speed IDs the range defines (PSIV -> speed), when it lists them.
    psi: [Option<Speed>; 16],
}

pub struct Controller {
    pub index: usize,
    pub function: Function,
    pub version: u16,
    op: u64,
    rt: u64,
    db: u64,
    /// Bytes per context (32 or 64).
    ctx: usize,
    pub max_slots: u8,
    pub ports: u8,
    /// Physical addresses the controller can reach (all, or below 4 GiB).
    limit: u64,
    protocols: Vec<Protocol>,
    dcbaa: DmaBuffer,
    _scratch: Vec<DmaBuffer>,
    cmd_ring: SpinLock<Ring>,
    /// Held while a command runs.
    cmd_lock: Mutex<()>,
    cmd_expect: AtomicU64,
    cmd_result: AtomicU64,
    cmd_done: AtomicBool,
    cmd_wait: WaitQueue,
    events: SpinLock<EventRing>,
    /// Devices by slot ID.
    slots: SpinLock<Vec<Option<Arc<Device>>>>,
    /// Root ports whose status changed (bit n-1 for port n).
    changed: [AtomicU64; 4],
    pub vector: u8,
    pub msix: bool,
    pub interrupts: AtomicUsize,
    pub events_handled: AtomicUsize,
}

fn r32(a: u64) -> u32 {
    // SAFETY: a register in the controller's mapped BAR.
    unsafe { (a as *const u32).read_volatile() }
}

fn w32(a: u64, v: u32) {
    // SAFETY: as above.
    unsafe { (a as *mut u32).write_volatile(v) }
}

fn w64(a: u64, v: u64) {
    w32(a, v as u32);
    w32(a + 4, (v >> 32) as u32);
}

/// Polls `cond` every millisecond (sleeping in between) for up to `ms`.
fn poll_ms(ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let end = cpu::rdtsc() + time::us_to_ticks(ms * 1000);
    loop {
        if cond() {
            return true;
        }
        if cpu::rdtsc() > end {
            return cond();
        }
        sched::sleep_ms(1);
    }
}

/// Spins on `cond` for up to `ms` (before the scheduler may be used).
fn spin_ms(ms: u64, cond: impl FnMut() -> bool) -> bool {
    crate::drivers::block::poll_until(ms, cond)
}

static CONTROLLERS: SpinLock<Vec<&'static Controller>> = SpinLock::new(Vec::new());

/// Every controller set up so far.
pub fn controllers() -> Vec<&'static Controller> {
    CONTROLLERS.lock().clone()
}

fn on_interrupt(ctx: usize) {
    // SAFETY: controllers are leaked when set up and live forever.
    let c = unsafe { &*(ctx as *const Controller) };
    c.interrupts.fetch_add(1, Ordering::Relaxed);
    c.handle_events();
}

/// What a controller says of itself, and where its registers lie.
pub struct Capabilities {
    version: u16,
    hcs2: u32,
    op: u64,
    rt: u64,
    db: u64,
    ctx: usize,
    max_slots: u8,
    ports: u8,
    /// Software turns the ports' power on.
    switches_power: bool,
    /// Its DMA has to stay below this.
    limit: u64,
    protocols: Vec<Protocol>,
}

impl Capabilities {
    /// Reads the BAR of `size` bytes mapped at `cap`, and takes the
    /// controller from the firmware. What lies outside of the BAR, as it all
    /// does where a controller does not answer and reads as ones, is refused.
    pub fn read(cap: u64, size: u64) -> Result<Capabilities, &'static str> {
        const OUTSIDE: &str = "its registers lie outside of its BAR";
        if size < CAP_RTSOFF + 4 {
            return Err(OUTSIDE);
        }
        let first = r32(cap + CAP_LENGTH);
        if first == !0 {
            return Err("it does not answer");
        }
        let hcs1 = r32(cap + CAP_HCSPARAMS1);
        let hcs2 = r32(cap + CAP_HCSPARAMS2);
        let hcc1 = r32(cap + CAP_HCCPARAMS1);
        let op = u64::from(first & 0xFF);
        let rt = u64::from(r32(cap + CAP_RTSOFF) & !0x1F);
        let db = u64::from(r32(cap + CAP_DBOFF) & !0x3);
        let max_slots = (hcs1 & 0xFF) as u8;
        let ports = (hcs1 >> 24) as u8;
        if max_slots == 0 || ports == 0 {
            return Err("no device slots or no ports");
        }
        let ends = [op + OP_PORTS + 0x10 * u64::from(ports), rt + IR_ERDP + 8, db + 4 * (u64::from(max_slots) + 1)];
        if ends.iter().any(|end| *end > size) {
            return Err(OUTSIDE);
        }

        // Extended capabilities: take the controller from the firmware,
        // and learn which ports speak which protocol.
        let inside = |at: u64, bytes: u64| if at + bytes <= size { Ok(cap + at) } else { Err(OUTSIDE) };
        let mut protocols = Vec::new();
        let mut xecp = u64::from(hcc1 >> 16) * 4;
        let mut guard = 0;
        while xecp != 0 && guard < 64 {
            let v = r32(inside(xecp, 4)?);
            match v & 0xFF {
                1 => take_ownership(inside(xecp, 8)?),
                2 => {
                    let p = inside(xecp, 16)?;
                    let ports_dw = r32(p + 8);
                    let psic = (ports_dw >> 28) as u64;
                    inside(xecp, 16 + psic * 4)?;
                    let mut psi = [None; 16];
                    for i in 0..psic {
                        let d = r32(p + 16 + i * 4);
                        let mantissa = u64::from(d >> 16);
                        let bps = mantissa * [1, 1_000, 1_000_000, 1_000_000_000][((d >> 4) & 3) as usize];
                        psi[(d & 0xF) as usize] = Some(Speed::from_bits_per_second(bps));
                    }
                    protocols.push(Protocol {
                        major: (v >> 24) as u8,
                        minor: (v >> 16) as u8,
                        first: ports_dw as u8,
                        count: (ports_dw >> 8) as u8,
                        slot_type: (r32(p + 12) & 0x1F) as u8,
                        psi,
                    });
                }
                _ => {}
            }
            let next = u64::from((v >> 8) & 0xFF) * 4;
            xecp = if next == 0 { 0 } else { xecp + next };
            guard += 1;
        }
        Ok(Capabilities {
            version: (first >> 16) as u16,
            hcs2,
            op: cap + op,
            rt: cap + rt,
            db: cap + db,
            ctx: if hcc1 & (1 << 2) != 0 { 64 } else { 32 },
            max_slots,
            ports,
            switches_power: hcc1 & (1 << 3) != 0,
            limit: if hcc1 & 1 != 0 { u64::MAX } else { 1 << 32 },
            protocols,
        })
    }
}

impl Controller {
    /// Takes over xHCI function `f`, resets it and starts it with its
    /// root hub ports powered. Ports are handled by the USB thread.
    pub fn probe(f: &Function) -> Result<&'static Controller, &'static str> {
        f.enable_decode();
        let (cap, size) = f.map_bar(0).ok_or("no memory BAR 0")?;
        let Capabilities { version, hcs2, op, rt, db, ctx, max_slots, ports, switches_power, limit, protocols } = Capabilities::read(cap, size)?;

        // Stop and reset the controller (the firmware may have left it
        // running); only then may it do DMA again.
        w32(op + OP_USBCMD, r32(op + OP_USBCMD) & !(CMD_RUN | CMD_INTE));
        if !spin_ms(100, || r32(op + OP_USBSTS) & STS_HALTED != 0) {
            return Err("the controller did not halt");
        }
        w32(op + OP_USBCMD, CMD_RESET);
        if !spin_ms(1000, || r32(op + OP_USBCMD) & CMD_RESET == 0 && r32(op + OP_USBSTS) & STS_CNR == 0) {
            return Err("the controller did not come out of reset");
        }
        if r32(op + OP_PAGESIZE) & 1 == 0 {
            return Err("the controller does not support 4 KiB pages");
        }
        f.set_bus_master(true);

        let slots_enabled = max_slots.min(64);
        w32(op + OP_CONFIG, (r32(op + OP_CONFIG) & !0xFF) | u32::from(slots_enabled));

        // Device context base address array, with the scratchpad buffers
        // the controller asks for in entry 0.
        let dcbaa = DmaBuffer::new_below((usize::from(slots_enabled) + 1) * 8, limit).ok_or("out of memory")?;
        let scratch_count = (((hcs2 >> 21) & 0x1F) << 5 | (hcs2 >> 27)) as usize;
        let mut scratch = Vec::new();
        if scratch_count > 0 {
            let array = DmaBuffer::new_below(scratch_count * 8, limit).ok_or("out of memory")?;
            for i in 0..scratch_count {
                let page = DmaBuffer::new_below(4096, limit).ok_or("out of memory")?;
                array.write::<u64>(i * 8, page.phys());
                scratch.push(page);
            }
            dcbaa.write::<u64>(0, array.phys());
            scratch.push(array);
        }
        w64(op + OP_DCBAAP, dcbaa.phys());

        let cmd_ring = Ring::new(limit).ok_or("out of memory")?;
        w64(op + OP_CRCR, cmd_ring.buf.phys() | 1);

        // Interrupter 0's event ring: one segment.
        let seg = DmaBuffer::new_below(EVENT_TRBS * 16, limit).ok_or("out of memory")?;
        let erst = DmaBuffer::new_below(64, limit).ok_or("out of memory")?;
        erst.write::<u64>(0, seg.phys());
        erst.write::<u32>(8, EVENT_TRBS as u32);
        w32(rt + IR_ERSTSZ, 1);
        w64(rt + IR_ERDP, seg.phys());
        w64(rt + IR_ERSTBA, erst.phys());

        let c: &'static Controller = alloc::boxed::Box::leak(alloc::boxed::Box::new(Controller {
            index: CONTROLLERS.lock().len(),
            function: *f,
            version,
            op,
            rt,
            db,
            ctx,
            max_slots: slots_enabled,
            ports,
            limit,
            protocols,
            dcbaa,
            _scratch: scratch,
            cmd_ring: SpinLock::new(cmd_ring),
            cmd_lock: Mutex::new(()),
            cmd_expect: AtomicU64::new(0),
            cmd_result: AtomicU64::new(0),
            cmd_done: AtomicBool::new(false),
            cmd_wait: WaitQueue::new(),
            events: SpinLock::new(EventRing { seg, _erst: erst, dequeue: 0, cycle: true }),
            slots: SpinLock::new(alloc::vec![None; usize::from(slots_enabled) + 1]),
            changed: [const { AtomicU64::new(0) }; 4],
            vector: 0,
            msix: false,
            interrupts: AtomicUsize::new(0),
            events_handled: AtomicUsize::new(0),
        }));

        // Interrupts: MSI-X entry 0, else MSI.
        let msg = irq::allocate(on_interrupt, c as *const Controller as usize).ok_or("no free interrupt vector")?;
        let msix = match f.msix() {
            Some(t) => {
                t.set(0, msg);
                t.enable();
                true
            }
            None if f.enable_msi(msg) => false,
            None => return Err("no MSI-X or MSI"),
        };
        // SAFETY: the controller is not shared yet (its vector is idle until
        // the interrupter is enabled below).
        unsafe {
            let p = c as *const Controller as *mut Controller;
            (*p).vector = msg.vector;
            (*p).msix = msix;
        }
        w32(rt + IR_IMOD, 0);
        w32(rt + IR_IMAN, IMAN_IE | IMAN_IP);
        w32(op + OP_USBCMD, CMD_RUN | CMD_INTE | CMD_HSEE);
        if !spin_ms(100, || r32(op + OP_USBSTS) & STS_HALTED == 0) {
            return Err("the controller did not start");
        }

        // Power the ports (where software switches power) and look at
        // every port once.
        if switches_power {
            for p in 1..=ports {
                let v = c.portsc(p);
                if v & PORT_PP == 0 {
                    c.write_portsc(p, (v & PORT_KEEP) | PORT_PP);
                }
            }
        }
        for p in 1..=ports {
            c.changed[usize::from(p - 1) / 64].fetch_or(1 << ((p - 1) % 64), Ordering::Relaxed);
        }
        CONTROLLERS.lock().push(c);
        Ok(c)
    }

    // ------------------------------------------------------------ ports --

    pub fn portsc(&self, port: u8) -> u32 {
        r32(self.op + OP_PORTS + 0x10 * u64::from(port - 1))
    }

    fn write_portsc(&self, port: u8, v: u32) {
        w32(self.op + OP_PORTS + 0x10 * u64::from(port - 1), v);
    }

    /// Clears the port's change bits; returns the status before.
    pub fn clear_port_changes(&self, port: u8) -> u32 {
        let v = self.portsc(port);
        self.write_portsc(port, (v & PORT_KEEP) | (v & PORT_CHANGES));
        v
    }

    /// The protocol (major revision: 2 or 3) of root port `port`.
    pub fn port_protocol(&self, port: u8) -> Option<(u8, u8)> {
        self.protocol(port).map(|p| (p.major, p.minor))
    }

    fn protocol(&self, port: u8) -> Option<&Protocol> {
        self.protocols.iter().find(|p| port >= p.first && u16::from(port) < u16::from(p.first) + u16::from(p.count))
    }

    /// The speed of the device on an enabled root port.
    pub fn port_speed(&self, port: u8) -> Option<Speed> {
        let id = ((self.portsc(port) >> 10) & 0xF) as usize;
        if let Some(s) = self.protocol(port).and_then(|p| p.psi[id]) {
            return Some(s);
        }
        Speed::from_xhci_id(id as u8)
    }

    /// Takes root ports whose status changed since the last call.
    pub fn take_changed_ports(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (i, w) in self.changed.iter().enumerate() {
            let bits = w.swap(0, Ordering::AcqRel);
            for b in 0..64 {
                if bits & (1 << b) != 0 {
                    out.push((i * 64 + b + 1) as u8);
                }
            }
        }
        out
    }

    /// Resets root port `port` and waits until it is enabled; returns the
    /// speed of the device on it. USB 2 ports need a reset to enable;
    /// USB 3 ports enable themselves after link training (a warm reset
    /// is tried if one does not).
    pub fn reset_port(&self, port: u8) -> Result<Speed, UsbError> {
        let usb3 = self.protocol(port).is_some_and(|p| p.major >= 3);
        if usb3 {
            if !poll_ms(200, || self.portsc(port) & PORT_PED != 0) {
                let v = self.portsc(port);
                self.write_portsc(port, (v & PORT_KEEP) | PORT_WPR);
                if !poll_ms(500, || self.portsc(port) & (PORT_PRC | PORT_WRC) != 0) {
                    return Err(UsbError::Timeout);
                }
            }
        } else {
            let v = self.portsc(port);
            self.write_portsc(port, (v & PORT_KEEP) | PORT_PR);
            if !poll_ms(500, || self.portsc(port) & PORT_PRC != 0 && self.portsc(port) & PORT_PR == 0) {
                return Err(UsbError::Timeout);
            }
        }
        self.clear_port_changes(port);
        let v = self.portsc(port);
        if v & PORT_CCS == 0 {
            return Err(UsbError::Gone);
        }
        if v & PORT_PED == 0 {
            return Err(UsbError::PortDisabled);
        }
        // Reset recovery (TRSTRCY, 10 ms) before the device is addressed.
        sched::sleep_ms(10);
        self.port_speed(port).ok_or(UsbError::BadSpeed)
    }

    /// Slot type for devices behind root port `port`.
    fn slot_type(&self, port: u8) -> u8 {
        self.protocol(port).map_or(0, |p| p.slot_type)
    }

    // --------------------------------------------------------- commands --

    /// Runs a command and waits for its completion; returns the slot ID
    /// field of the completion (for Enable Slot).
    pub fn command(&self, t: Trb) -> Result<u8, UsbError> {
        self.command_unless(t, &AtomicBool::new(false))
    }

    /// [`command`](Self::command), unless `gone` is set once the command
    /// lock is held ([`UsbError::Gone`]).
    fn command_unless(&self, mut t: Trb, gone: &AtomicBool) -> Result<u8, UsbError> {
        let _g = self.cmd_lock.lock();
        if gone.load(Ordering::Acquire) {
            return Err(UsbError::Gone);
        }
        self.cmd_done.store(false, Ordering::Release);
        {
            let mut ring = self.cmd_ring.lock();
            t.control &= !TRB_CYCLE;
            let ptr = ring.enqueue_pointer() & !0xF;
            self.cmd_expect.store(ptr, Ordering::Release);
            ring.push(t);
        }
        fence(Ordering::SeqCst);
        w32(self.db, 0);
        let deadline = cpu::rdtsc() + time::us_to_ticks(5_000_000);
        let r = self.cmd_wait.wait_timeout(|| self.cmd_done.load(Ordering::Acquire), Some(deadline), || false);
        if r != WaitResult::Satisfied {
            self.cmd_expect.store(0, Ordering::Release);
            kwarn!("xHCI {}: command {} timed out", self.function.addr, (t.control >> 10) & 0x3F);
            return Err(UsbError::Timeout);
        }
        let result = self.cmd_result.load(Ordering::Acquire);
        let code = (result >> 24) as u8;
        if code != CC_SUCCESS {
            return Err(UsbError::Command(code));
        }
        Ok((result >> 56) as u8)
    }

    /// A No Op command (the ring self-test).
    pub fn noop(&self) -> Result<(), UsbError> {
        self.command(Trb { control: trb_type(TRB_NOOP_COMMAND), ..Trb::default() }).map(|_| ())
    }

    fn ring_doorbell(&self, slot: u8, target: u8) {
        fence(Ordering::SeqCst);
        w32(self.db + 4 * u64::from(slot), u32::from(target));
    }

    // ----------------------------------------------------------- events --

    /// Drains the event ring (the interrupt handler).
    fn handle_events(&self) {
        // Acknowledge first: an event written after this raises a new
        // interrupt.
        w32(self.rt + IR_IMAN, IMAN_IE | IMAN_IP);
        w32(self.op + OP_USBSTS, STS_EINT | STS_PCD);
        let mut ev = self.events.lock();
        let mut n = 0;
        while let Some(t) = ev.next() {
            n += 1;
            match (t.control >> 10) & 0x3F {
                EVENT_COMMAND => {
                    if t.param == self.cmd_expect.load(Ordering::Acquire) && t.param != 0 {
                        self.cmd_result.store(u64::from(t.status) | (u64::from(t.control) << 32), Ordering::Release);
                        self.cmd_done.store(true, Ordering::Release);
                        self.cmd_wait.wake_all();
                    }
                }
                EVENT_TRANSFER => {
                    let slot = (t.control >> 24) as usize;
                    let dci = ((t.control >> 16) & 0x1F) as u8;
                    let slots = self.slots.lock();
                    if let Some(Some(d)) = slots.get(slot) {
                        d.on_transfer(dci, (t.status >> 24) as u8, t.status & 0xFF_FFFF, t.param);
                    }
                }
                EVENT_PORT => {
                    let port = (t.param >> 24) as u8;
                    if port >= 1 && port <= self.ports {
                        self.changed[usize::from(port - 1) / 64].fetch_or(1 << ((port - 1) % 64), Ordering::Release);
                        super::kick();
                    }
                }
                EVENT_HOST => {
                    let sts = r32(self.op + OP_USBSTS);
                    if sts & (STS_HSE | STS_HCE) != 0 {
                        kwarn!("xHCI {}: host controller error (USBSTS {sts:#x})", self.function.addr);
                    }
                }
                _ => {}
            }
            // Give the controller room on a full ring.
            if n % 64 == 0 {
                w64(self.rt + IR_ERDP, ev.dequeue_pointer());
            }
        }
        w64(self.rt + IR_ERDP, ev.dequeue_pointer() | ERDP_EHB);
        self.events_handled.fetch_add(n, Ordering::Relaxed);
    }

    // ---------------------------------------------------------- devices --

    /// Gets a slot for a device that was just reset on `root_port` (behind
    /// hubs along `route`), and addresses it (SET_ADDRESS). The device's
    /// default control pipe is ready when this returns.
    pub fn address_device(&'static self, at: &super::Attach) -> Result<Arc<Device>, UsbError> {
        let slot = self.command(Trb {
            control: trb_type(TRB_ENABLE_SLOT) | (u32::from(self.slot_type(at.root_port)) << 16),
            ..Trb::default()
        })?;
        if slot == 0 || slot > self.max_slots {
            return Err(UsbError::Command(0));
        }
        match Device::new(self, slot, at) {
            Ok(d) => {
                let d = Arc::new(d);
                self.slots.lock()[usize::from(slot)] = Some(d.clone());
                self.dcbaa.write::<u64>(usize::from(slot) * 8, d.out_ctx.phys());
                match d.address() {
                    Ok(()) => Ok(d),
                    Err(e) => {
                        self.free_slot(&d);
                        Err(e)
                    }
                }
            }
            Err(e) => {
                let _ = self.command(Trb { control: trb_type(TRB_DISABLE_SLOT) | (u32::from(slot) << 24), ..Trb::default() });
                Err(e)
            }
        }
    }

    /// Disables the device's slot (the controller stops all its
    /// endpoints) and takes it out of the slot table. When the controller
    /// may still use the device's memory (the Disable Slot failed, or the
    /// device is [stuck](Device::stuck)), the device is never freed: its
    /// contexts, rings and buffers stay where the controller might write.
    pub fn free_slot(&self, d: &Arc<Device>) {
        d.gone.store(true, Ordering::Release);
        let disabled = self.command(Trb { control: trb_type(TRB_DISABLE_SLOT) | (u32::from(d.slot) << 24), ..Trb::default() });
        if disabled.is_err() {
            d.stuck.store(true, Ordering::Release);
        }
        let taken = self.slots.lock()[usize::from(d.slot)].take();
        self.dcbaa.write::<u64>(usize::from(d.slot) * 8, 0);
        // Wake anyone still waiting for a transfer of the device.
        d.wait.wake_all();
        if d.stuck.load(Ordering::Acquire) {
            kwarn!("xHCI {}: slot {} could not be stopped; its memory is kept", self.function.addr, d.slot);
            core::mem::forget(d.clone());
        }
        drop(taken);
    }

    /// Physical addresses the controller can reach: buffers handed to
    /// [`Device::bulk`] must lie below this.
    pub fn dma_limit(&self) -> u64 {
        self.limit
    }

    /// Slots in use.
    pub fn slots_in_use(&self) -> usize {
        self.slots.lock().iter().filter(|s| s.is_some()).count()
    }
}

/// Takes the controller from the firmware (USB Legacy Support capability):
/// sets the OS semaphore, waits for the BIOS to let go, and turns off the
/// firmware's SMIs.
fn take_ownership(p: u64) {
    let v = r32(p);
    if v & (1 << 16) != 0 {
        w32(p, v | (1 << 24));
        if !spin_ms(1000, || r32(p) & (1 << 16) == 0) {
            kwarn!("xHCI: the firmware did not release the controller; taking it anyway");
            w32(p, (r32(p) & !(1 << 16)) | (1 << 24));
        }
    }
    // SMI enables off; the SMI status bits are write-1-to-clear.
    let ctl = r32(p + 4);
    w32(p + 4, (ctl & !0xE01F) | (7 << 29));
}

// -------------------------------------------------------------- devices ----

/// Most TRBs in one synchronous transfer: a control transfer's three, or
/// a bulk transfer of [`BULK_MAX`] bytes cut at 64 KiB boundaries.
const TD_TRBS: usize = BULK_MAX / 0x10000 + 1;

/// Most bytes one [`Device::bulk`] transfer moves.
pub const BULK_MAX: usize = 1 << 20;

/// A transfer waited for by a thread.
#[derive(Clone, Copy)]
struct Pending {
    /// Every TRB of the TD: its address, and its length if it carries data
    /// (normal and data stage TRBs; 0 for setup and status stages).
    trbs: [(u64, u32, bool); TD_TRBS],
    count: usize,
    /// The TRB whose completion ends the transfer.
    last: u64,
    /// A short packet ends the transfer (bulk TDs: the controller goes on
    /// with the next TD). In a control transfer it goes on to the status
    /// stage, whose completion ends it.
    short_ends: bool,
    /// Data bytes moved: all of them, until a short packet says less.
    moved: u32,
}

enum Kind {
    /// Transfers that a thread starts and waits for.
    Sync(Option<Pending>),
    /// An interrupt IN pipe: one buffer always queued; each completion is
    /// handed to the class driver and the buffer queued again.
    Pipe { buf: DmaBuffer, len: u32, driver: Driver, errors: u32, armed: bool, reports: u64 },
    /// An interrupt OUT pipe: packets queued by [`Device::send`].
    Out(OutPipe),
}

impl Kind {
    /// Forgets what is on the transfer ring. A pipe then rests until it is
    /// armed again ([`arm`]); an OUT pipe keeps its packets.
    fn abandon(&mut self) {
        match self {
            Kind::Sync(p) => *p = None,
            Kind::Pipe { armed, .. } => *armed = false,
            Kind::Out(o) => {
                o.held = true;
                o.given = None;
            }
        }
    }
}

/// Packets an interrupt OUT pipe holds, the one being sent included.
pub const OUT_SLOTS: usize = 8;

/// Longest packet of an interrupt OUT pipe (a page).
pub const OUT_MAX: u16 = 4096;

/// Failures of one packet that close an interrupt OUT pipe.
const OUT_TRIES: u32 = 3;

#[derive(Clone, Copy)]
struct OutSlot {
    len: u32,
    /// From [`Device::send_latest`] and not given to the controller yet:
    /// the next one replaces it.
    latest: bool,
}

/// The queue of an interrupt OUT pipe: `count` packets from slot `head`
/// on, in the order they are sent.
struct OutPipe {
    /// The slots' buffers, `stride` bytes apart: a power of two and at most
    /// a page, so none crosses a page (and no TRB a 64 KiB boundary).
    buf: DmaBuffer,
    stride: usize,
    /// Longest packet.
    len: usize,
    slots: [OutSlot; OUT_SLOTS],
    head: usize,
    count: usize,
    /// The TRB of the packet at the head, while the controller has it.
    given: Option<u64>,
    /// The endpoint is being reset: packets are only queued.
    held: bool,
    /// Given up: nothing is sent any more, and the buffers stay untouched
    /// (the controller may still read one if the endpoint did not stop).
    closed: bool,
    /// Failures of the packet at the head.
    errors: u32,
    sent: u64,
    failed: u32,
}

impl OutPipe {
    /// Queues a packet; with `latest`, in place of a waiting one that was
    /// queued so too.
    fn queue(&mut self, data: &[u8], latest: bool) -> Result<(), UsbError> {
        if self.closed {
            return Err(UsbError::Stall);
        }
        if data.len() > self.len {
            return Err(UsbError::TooLong);
        }
        let at = |k: usize| (self.head + k) % OUT_SLOTS;
        let waiting = if latest { (0..self.count).map(at).find(|&i| self.slots[i].latest) } else { None };
        let i = match waiting {
            Some(i) => i,
            None if self.count == OUT_SLOTS => return Err(UsbError::Busy),
            None => {
                let i = at(self.count);
                self.count += 1;
                i
            }
        };
        // SAFETY: at most `stride` bytes into slot `i`, which the controller
        // does not have (a free slot, or one never given to it).
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), self.buf.ptr().add(i * self.stride), data.len()) };
        self.slots[i] = OutSlot { len: data.len() as u32, latest };
        Ok(())
    }

    /// Puts the packet at the head on the ring, unless one is there or the
    /// pipe rests. True if the doorbell must be rung.
    fn submit(&mut self, ring: &mut Ring) -> bool {
        if self.count == 0 || self.given.is_some() || self.held || self.closed {
            return false;
        }
        let param = self.buf.phys() + (self.head * self.stride) as u64;
        let s = &mut self.slots[self.head];
        s.latest = false;
        self.given = Some(ring.push(Trb { param, status: s.len, control: trb_type(TRB_NORMAL) | TRB_IOC }));
        true
    }

    /// The controller sent the packet at the head.
    fn complete(&mut self) {
        self.given = None;
        self.head = (self.head + 1) % OUT_SLOTS;
        self.count -= 1;
        self.errors = 0;
        self.sent += 1;
    }

    /// The packet at the head failed: it waits for the endpoint's reset, or
    /// closes the pipe the third time.
    fn fail(&mut self) {
        self.given = None;
        self.held = true;
        self.errors += 1;
        self.failed += 1;
        if self.errors >= OUT_TRIES {
            self.close();
        }
    }

    /// Gives the pipe up and drops its packets.
    fn close(&mut self) {
        self.closed = true;
        self.given = None;
        self.count = 0;
    }
}

/// Whether `dci` can be an OUT endpoint's (even, and not EP0's).
fn is_out(dci: u8) -> bool {
    (2..=30).contains(&dci) && dci % 2 == 0
}

struct Endpoint {
    ring: Ring,
    kind: Kind,
    /// How it was configured (None for EP0), to add it again.
    cfg: Option<EndpointConfig>,
}

/// A thread's view of its transfer's completion.
struct Done {
    done: AtomicBool,
    code: AtomicU32,
    moved: AtomicU32,
}

/// One device: its slot and contexts, its endpoints and their rings.
pub struct Device {
    pub ctrl: &'static Controller,
    pub slot: u8,
    pub speed: Speed,
    pub root_port: u8,
    pub route: u32,
    /// Hubs between the root port and the device.
    pub depth: u8,
    /// The hub (slot) and its port the device is on; None on a root port.
    pub parent: Option<(u8, u8)>,
    /// The transaction translator serving a low- or full-speed device
    /// behind a high-speed hub: (hub slot, port).
    pub tt: Option<(u8, u8)>,
    out_ctx: DmaBuffer,
    in_ctx: Mutex<DmaBuffer>,
    eps: [SpinLock<Option<Endpoint>>; 32],
    done: [Done; 32],
    wait: WaitQueue,
    /// Held during a control transfer; its buffer bounces the data.
    ep0: Mutex<DmaBuffer>,
    pub gone: AtomicBool,
    /// The controller may still use the device's memory: a command for its
    /// slot timed out, or an endpoint could not be stopped after a
    /// transfer timed out. The device is then gone, and never freed.
    pub stuck: AtomicBool,
    /// Hub ports whose status changed (bit n for port n).
    pub hub_changed: AtomicU64,
    /// Endpoints (by DCI) whose pipe failed and must be reset.
    pub broken: AtomicU32,
}

const CONTROL_TIMEOUT_US: u64 = 5_000_000;

impl Device {
    /// Runs a command for this device's slot, unless the device has gone:
    /// its slot may be another device's by now (a handle kept past an
    /// unplug, or a transfer that timed out as it went). Checked under the
    /// command lock, which the Disable Slot that frees the slot also takes
    /// (after marking the device gone), so no command of a gone device
    /// reaches the slot's next device.
    fn slot_command(&self, t: Trb) -> Result<u8, UsbError> {
        let r = self.ctrl.command_unless(t, &self.gone);
        if r == Err(UsbError::Timeout) {
            // The controller may still run it, on this device's contexts.
            self.give_up();
        }
        r
    }

    /// Takes the device out of use when the controller may still use its
    /// memory: no transfer or command is sent for it again, and its memory
    /// (and that of a class driver's buffers handed to it, see
    /// [`stuck`](Self::stuck)) is never freed.
    fn give_up(&self) {
        self.stuck.store(true, Ordering::Release);
        self.gone.store(true, Ordering::Release);
        self.wait.wake_all();
    }

    /// Rings the doorbell of endpoint `dci`, unless the device has gone (a
    /// doorbell of the slot's next device would only make it look at its
    /// own rings).
    fn doorbell(&self, dci: u8) {
        if !self.gone.load(Ordering::Acquire) {
            self.ctrl.ring_doorbell(self.slot, dci);
        }
    }

    fn new(ctrl: &'static Controller, slot: u8, at: &super::Attach) -> Result<Device, UsbError> {
        let page = || DmaBuffer::new_below(4096, ctrl.limit).ok_or(UsbError::NoMemory);
        let d = Device {
            ctrl,
            slot,
            speed: at.speed,
            root_port: at.root_port,
            route: at.route,
            depth: at.depth,
            parent: at.parent,
            tt: at.tt,
            out_ctx: page()?,
            in_ctx: Mutex::new(page()?),
            eps: [const { SpinLock::new(None) }; 32],
            done: [const { Done { done: AtomicBool::new(false), code: AtomicU32::new(0), moved: AtomicU32::new(0) } }; 32],
            wait: WaitQueue::new(),
            ep0: Mutex::new(page()?),
            gone: AtomicBool::new(false),
            stuck: AtomicBool::new(false),
            hub_changed: AtomicU64::new(0),
            broken: AtomicU32::new(0),
        };
        *d.eps[1].lock() = Some(Endpoint { ring: Ring::new(ctrl.limit).ok_or(UsbError::NoMemory)?, kind: Kind::Sync(None), cfg: None });
        Ok(d)
    }

    /// Byte offset of context `i` of the input context (0: input control).
    fn in_off(&self, i: usize) -> usize {
        i * self.ctrl.ctx
    }

    /// Byte offset of context `i` of the output context (0: slot).
    fn out_off(&self, i: usize) -> usize {
        i * self.ctrl.ctx
    }

    fn slot_dwords(&self) -> [u32; 4] {
        core::array::from_fn(|i| self.out_ctx.read::<u32>(self.out_off(0) + i * 4))
    }

    /// The slot context's USB address.
    pub fn address_assigned(&self) -> u8 {
        self.slot_dwords()[3] as u8
    }

    /// The state of endpoint `dci` in the output context.
    pub fn endpoint_state(&self, dci: u8) -> u32 {
        self.out_ctx.read::<u32>(self.out_off(usize::from(dci))) & 7
    }

    /// The default control endpoint's max packet size now.
    pub fn ep0_max_packet(&self) -> u16 {
        (self.out_ctx.read::<u32>(self.out_off(1) + 4) >> 16) as u16
    }

    /// Initial EP0 max packet size by speed (a full-speed device tells its
    /// own in the first 8 bytes of its device descriptor).
    fn default_mps(&self) -> u16 {
        match self.speed {
            Speed::Low | Speed::Full => 8,
            Speed::High => 64,
            Speed::Super | Speed::SuperPlus => 512,
        }
    }

    fn write_ep0_context(&self, ic: &DmaBuffer, mps: u16) {
        let o = self.in_off(2);
        let ring = self.eps[1].lock();
        let deq = ring.as_ref().map_or(0, |e| e.ring.enqueue_pointer());
        ic.write::<u32>(o, 0);
        ic.write::<u32>(o + 4, (3 << 1) | (EP_CONTROL << 3) | (u32::from(mps) << 16));
        ic.write::<u64>(o + 8, deq);
        ic.write::<u32>(o + 16, 8);
    }

    /// Address Device: the slot context and EP0, then SET_ADDRESS.
    fn address(&self) -> Result<(), UsbError> {
        let ic = self.in_ctx.lock();
        // SAFETY: plain memory of ours.
        unsafe { core::ptr::write_bytes(ic.ptr(), 0, ic.len()) };
        ic.write::<u32>(self.in_off(0) + 4, 0b11); // add the slot and EP0
        let s = self.in_off(1);
        ic.write::<u32>(s, (self.route & 0xF_FFFF) | (u32::from(self.speed.xhci_id()) << 20) | (1 << 27));
        ic.write::<u32>(s + 4, u32::from(self.root_port) << 16);
        if let Some((hub, port)) = self.tt {
            ic.write::<u32>(s + 8, u32::from(hub) | (u32::from(port) << 8));
        }
        self.write_ep0_context(&ic, self.default_mps());
        self.slot_command(Trb {
            param: ic.phys(),
            control: trb_type(TRB_ADDRESS_DEVICE) | (u32::from(self.slot) << 24),
            ..Trb::default()
        })?;
        drop(ic);
        // SET_ADDRESS recovery interval.
        sched::sleep_ms(2);
        Ok(())
    }

    /// Evaluate Context: EP0's max packet size becomes `mps`.
    pub fn set_ep0_max_packet(&self, mps: u16) -> Result<(), UsbError> {
        let ic = self.in_ctx.lock();
        // SAFETY: plain memory of ours.
        unsafe { core::ptr::write_bytes(ic.ptr(), 0, ic.len()) };
        ic.write::<u32>(self.in_off(0) + 4, 0b10);
        self.write_ep0_context(&ic, mps);
        self.slot_command(Trb {
            param: ic.phys(),
            control: trb_type(TRB_EVALUATE_CONTEXT) | (u32::from(self.slot) << 24),
            ..Trb::default()
        })?;
        Ok(())
    }

    /// Configure Endpoint: adds `eps` (with a ring each) and, for a hub,
    /// sets the hub fields of the slot context.
    pub fn configure(&self, eps: &[EndpointConfig], hub: Option<HubConfig>) -> Result<(), UsbError> {
        let mut rings = Vec::new();
        for e in eps {
            if e.dci < 2 || e.dci > 31 || self.eps[usize::from(e.dci)].lock().is_some() {
                return Err(UsbError::BadDescriptor);
            }
            rings.push(Ring::new(self.ctrl.limit).ok_or(UsbError::NoMemory)?);
        }
        let ic = self.in_ctx.lock();
        // SAFETY: plain memory of ours.
        unsafe { core::ptr::write_bytes(ic.ptr(), 0, ic.len()) };
        let mut add = 1u32;
        let mut entries = (self.slot_dwords()[0] >> 27) & 0x1F;
        for (e, r) in eps.iter().zip(&rings) {
            add |= 1 << e.dci;
            entries = entries.max(u32::from(e.dci));
            self.write_ep_context(&ic, e, r.enqueue_pointer());
        }
        ic.write::<u32>(self.in_off(0) + 4, add);
        let s = self.in_off(1);
        let mut slot = self.slot_dwords();
        slot[0] = (slot[0] & !(0x1F << 27)) | (entries << 27);
        if let Some(h) = hub {
            slot[0] |= 1 << 26;
            if h.multi_tt {
                slot[0] |= 1 << 25;
            }
            slot[1] = (slot[1] & 0x00FF_FFFF) | (u32::from(h.ports) << 24);
            slot[2] = (slot[2] & !(3 << 16)) | (u32::from(h.think_time & 3) << 16);
        }
        slot[3] = 0;
        for (i, v) in slot.iter().enumerate() {
            ic.write::<u32>(s + i * 4, *v);
        }
        self.slot_command(Trb {
            param: ic.phys(),
            control: trb_type(TRB_CONFIGURE_ENDPOINT) | (u32::from(self.slot) << 24),
            ..Trb::default()
        })?;
        drop(ic);
        for (e, ring) in eps.iter().zip(rings) {
            *self.eps[usize::from(e.dci)].lock() = Some(Endpoint { ring, kind: Kind::Sync(None), cfg: Some(*e) });
        }
        Ok(())
    }

    /// Writes endpoint `e`'s context into input context `ic`, its transfer
    /// ring starting at `deq` (with the cycle state in bit 0).
    fn write_ep_context(&self, ic: &DmaBuffer, e: &EndpointConfig, deq: u64) {
        let o = self.in_off(usize::from(e.dci) + 1);
        let mps = u32::from(e.max_packet & 0x7FF);
        let burst = u32::from(e.max_burst);
        let periodic = matches!(e.kind, EP_INTERRUPT_IN | EP_INTERRUPT_OUT | EP_ISOCH_IN | EP_ISOCH_OUT);
        // Max ESIT payload: what the endpoint moves per service interval.
        let esit = if periodic { mps * (burst + 1) } else { 0 };
        let cerr = if matches!(e.kind, EP_ISOCH_IN | EP_ISOCH_OUT) { 0 } else { 3 };
        ic.write::<u32>(o, (u32::from(e.interval) << 16) | ((esit >> 16) << 24));
        ic.write::<u32>(o + 4, (cerr << 1) | (e.kind << 3) | (burst << 8) | (mps << 16));
        ic.write::<u64>(o + 8, deq);
        let avg = if periodic { esit.min(1024) } else { 3072 };
        ic.write::<u32>(o + 16, avg | ((esit & 0xFFFF) << 16));
    }

    /// Drops endpoint `dci` and adds it again in one Configure Endpoint
    /// command: the controller forgets what was queued, starts the ring at
    /// its enqueue position and the data toggle (sequence number) at 0.
    /// Reset Endpoint does that only for a halted endpoint; this is how a
    /// running or stopped one is brought back in step with a device whose
    /// endpoint was cleared.
    fn reconfigure_endpoint(&self, dci: u8) -> Result<(), UsbError> {
        let (cfg, deq) = {
            let mut g = self.eps[usize::from(dci)].lock();
            let e = g.as_mut().ok_or(UsbError::NoEndpoint)?;
            e.kind.abandon();
            (e.cfg.ok_or(UsbError::NoEndpoint)?, e.ring.enqueue_pointer())
        };
        let ic = self.in_ctx.lock();
        // SAFETY: plain memory of ours.
        unsafe { core::ptr::write_bytes(ic.ptr(), 0, ic.len()) };
        ic.write::<u32>(self.in_off(0), 1 << dci);
        ic.write::<u32>(self.in_off(0) + 4, 1 | (1 << dci));
        let s = self.in_off(1);
        let mut slot = self.slot_dwords();
        slot[3] = 0;
        for (i, v) in slot.iter().enumerate() {
            ic.write::<u32>(s + i * 4, *v);
        }
        self.write_ep_context(&ic, &cfg, deq);
        self.slot_command(Trb {
            param: ic.phys(),
            control: trb_type(TRB_CONFIGURE_ENDPOINT) | (u32::from(self.slot) << 24),
            ..Trb::default()
        })?;
        Ok(())
    }

    // -------------------------------------------------------- transfers --

    /// A control transfer on EP0. IN data lands in `data`; OUT data is
    /// taken from it. Returns the bytes transferred in the data stage.
    pub fn control(&self, setup: Setup, data: &mut [u8]) -> Result<usize, UsbError> {
        let len = usize::from(setup.length).min(data.len());
        let bounce = self.ep0.lock();
        if len > bounce.len() {
            return Err(UsbError::TooLong);
        }
        if self.gone.load(Ordering::Acquire) {
            return Err(UsbError::Gone);
        }
        let input = setup.request_type & 0x80 != 0;
        if !input && len > 0 {
            // SAFETY: `len` fits the bounce buffer.
            unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), bounce.ptr(), len) };
        }
        let mut setup = setup;
        setup.length = len as u16;
        let trt = match (len, input) {
            (0, _) => 0,
            (_, false) => 2,
            (_, true) => 3,
        };
        let mut tds = [Trb::default(); 3];
        let mut n = 0;
        tds[n] = Trb { param: setup.to_u64(), status: 8, control: trb_type(TRB_SETUP) | TRB_IDT | (trt << 16) };
        n += 1;
        if len > 0 {
            tds[n] = Trb {
                param: bounce.phys(),
                status: len as u32,
                control: trb_type(TRB_DATA) | TRB_ISP | if input { TRB_DIR_IN } else { 0 },
            };
            n += 1;
        }
        // The status stage goes the other way (IN when there is no data).
        let status_in = len == 0 || !input;
        tds[n] = Trb { param: 0, status: 0, control: trb_type(TRB_STATUS) | TRB_IOC | if status_in { TRB_DIR_IN } else { 0 } };
        n += 1;
        let got = (self.run(1, &tds[..n], false, CONTROL_TIMEOUT_US)? as usize).min(len);
        if input && got > 0 {
            // SAFETY: `got` <= len, within both buffers.
            unsafe { core::ptr::copy_nonoverlapping(bounce.ptr(), data.as_mut_ptr(), got) };
        }
        Ok(got)
    }

    /// A bulk transfer on configured endpoint `dci` (its direction is the
    /// endpoint's): `len` bytes to or from the physically contiguous
    /// buffer at `phys`, which must lie below [`Controller::dma_limit`].
    /// One TD of normal TRBs, cut where the buffer crosses a 64 KiB
    /// boundary (no TRB may cross one), each with the packets left after it
    /// in its TD Size field. Waits up to `timeout_ms`. Returns the bytes
    /// moved, fewer than `len` when the device ends an IN transfer with a
    /// short packet. A stall resets the controller's side of the endpoint;
    /// the device's side stays halted until [`clear_halt`](Self::clear_halt).
    pub fn bulk(&self, dci: u8, phys: u64, len: usize, timeout_ms: u64) -> Result<usize, UsbError> {
        if !(2..=31).contains(&dci) {
            return Err(UsbError::NoEndpoint);
        }
        if len > BULK_MAX || phys.checked_add(len as u64).is_none_or(|end| end > self.ctrl.limit) {
            return Err(UsbError::TooLong);
        }
        if self.gone.load(Ordering::Acquire) {
            return Err(UsbError::Gone);
        }
        let mps = self.endpoint_max_packet(dci).max(1) as usize;
        let packets = len.div_ceil(mps);
        let mut trbs = [Trb::default(); TD_TRBS];
        let (mut n, mut at, mut done) = (0, phys, 0);
        loop {
            let piece = (len - done).min(0x10000 - (at & 0xFFFF) as usize);
            done += piece;
            let last = done == len;
            let td_size = if last { 0 } else { (packets - done / mps).min(31) as u32 };
            trbs[n] = Trb {
                param: at,
                status: piece as u32 | (td_size << 17),
                control: trb_type(TRB_NORMAL) | TRB_ISP | if last { TRB_IOC } else { TRB_CHAIN },
            };
            n += 1;
            at += piece as u64;
            if last {
                break;
            }
        }
        Ok(self.run(dci, &trbs[..n], true, timeout_ms.saturating_mul(1000))? as usize)
    }

    /// Data bytes the last transfer on endpoint `dci` moved, also when it
    /// ended with a stall (the controller says how far it got); 0 after a
    /// timeout.
    pub fn moved(&self, dci: u8) -> usize {
        self.done.get(usize::from(dci)).map_or(0, |d| d.moved.load(Ordering::Acquire) as usize)
    }

    /// Brings bulk or interrupt endpoint `dci` back after the device
    /// stalled it, or both sides of it in step after a class reset: the
    /// controller's side with Reset Endpoint when it is halted, otherwise
    /// by dropping and adding it (either way its data toggle or sequence
    /// number starts again at 0, and what was queued is forgotten), then
    /// the device's side with CLEAR_FEATURE(ENDPOINT_HALT). A pipe then
    /// goes on; an OUT pipe that cannot be brought back is given up.
    pub fn clear_halt(&self, dci: u8) -> Result<(), UsbError> {
        let halted = self.endpoint_state(dci) == EP_STATE_HALTED;
        let ours = if halted { self.reset_endpoint(dci) } else { self.reconfigure_endpoint(dci) };
        let r = ours.and_then(|()| self.clear_device_halt(dci)).and_then(|()| self.resume(dci));
        if r.is_err() {
            self.close_out(dci);
        }
        r
    }

    /// CLEAR_FEATURE(ENDPOINT_HALT): the device's side of endpoint `dci`.
    fn clear_device_halt(&self, dci: u8) -> Result<(), UsbError> {
        let address = u16::from(dci / 2) | if dci % 2 == 1 { 0x80 } else { 0 };
        let clear = Setup { request_type: 0x02, request: super::CLEAR_FEATURE, value: super::ENDPOINT_HALT, index: address, length: 0 };
        self.control(clear, &mut []).map(|_| ())
    }

    /// Endpoint `dci`'s max packet size (output context).
    pub fn endpoint_max_packet(&self, dci: u8) -> u16 {
        (self.out_ctx.read::<u32>(self.out_off(usize::from(dci)) + 4) >> 16) as u16
    }

    /// Queues `trbs` (one TD) on endpoint `dci`, rings its doorbell and
    /// waits for its end: the last TRB's completion, an error, or (if
    /// `short_ends`) a short packet. Returns the data bytes moved. On a
    /// stall or a timeout the endpoint is reset past the transfer.
    fn run(&self, dci: u8, trbs: &[Trb], short_ends: bool, timeout_us: u64) -> Result<u32, UsbError> {
        let i = usize::from(dci);
        if trbs.is_empty() || trbs.len() > TD_TRBS {
            return Err(UsbError::TooLong);
        }
        self.done[i].done.store(false, Ordering::Release);
        self.done[i].moved.store(0, Ordering::Relaxed);
        {
            let mut g = self.eps[i].lock();
            let ep = g.as_mut().ok_or(UsbError::NoEndpoint)?;
            if !matches!(ep.kind, Kind::Sync(None)) {
                return Err(UsbError::NoEndpoint);
            }
            let mut p = Pending { trbs: [(0, 0, false); TD_TRBS], count: 0, last: 0, short_ends, moved: 0 };
            for t in trbs {
                let phys = ep.ring.push(*t);
                let kind = (t.control >> 10) & 0x3F;
                let data = kind == TRB_NORMAL || kind == TRB_DATA;
                let len = if data { t.status & 0x1_FFFF } else { 0 };
                p.trbs[p.count] = (phys, len, data);
                p.count += 1;
                p.moved += len;
                p.last = phys;
            }
            match &mut ep.kind {
                Kind::Sync(pending) => *pending = Some(p),
                _ => return Err(UsbError::NoEndpoint),
            }
        }
        self.doorbell(dci);
        let deadline = cpu::rdtsc() + time::us_to_ticks(timeout_us);
        let done = &self.done[i];
        self.wait.wait_timeout(|| done.done.load(Ordering::Acquire) || self.gone.load(Ordering::Acquire), Some(deadline), || false);
        if !done.done.load(Ordering::Acquire) {
            // No completion: forget the transfer and move the endpoint past it.
            if let Some(Endpoint { kind: Kind::Sync(p), .. }) = self.eps[i].lock().as_mut() {
                *p = None;
            }
            if self.gone.load(Ordering::Acquire) {
                return Err(UsbError::Gone);
            }
            if self.reset_endpoint(dci).is_err() {
                // The controller may still move the transfer's data: its
                // buffers must stay as they are.
                kwarn!("USB slot {}: endpoint {dci} could not be stopped after a timeout", self.slot);
                self.give_up();
            }
            return Err(UsbError::Timeout);
        }
        let code = done.code.load(Ordering::Acquire) as u8;
        match code {
            CC_SUCCESS | CC_SHORT_PACKET => Ok(done.moved.load(Ordering::Acquire)),
            _ => {
                let _ = self.reset_endpoint(dci);
                Err(completion_error(code))
            }
        }
    }

    /// Brings a halted or busy endpoint back to Stopped with its dequeue
    /// pointer at the ring's enqueue position (abandoning what was
    /// queued). A pipe rests until [`restart_pipe`](Self::restart_pipe); an
    /// OUT pipe keeps its packets for then.
    pub fn reset_endpoint(&self, dci: u8) -> Result<(), UsbError> {
        // No packet may start the endpoint again between the commands.
        if let Some(Endpoint { kind: Kind::Out(o), .. }) = self.eps[usize::from(dci)].lock().as_mut() {
            o.held = true;
        }
        let slot = u32::from(self.slot) << 24;
        let ep = u32::from(dci) << 16;
        match self.endpoint_state(dci) {
            EP_STATE_HALTED => {
                self.slot_command(Trb { control: trb_type(TRB_RESET_ENDPOINT) | slot | ep, ..Trb::default() })?;
            }
            EP_STATE_RUNNING => {
                self.slot_command(Trb { control: trb_type(TRB_STOP_ENDPOINT) | slot | ep, ..Trb::default() })?;
            }
            _ => {}
        }
        let deq = {
            let mut g = self.eps[usize::from(dci)].lock();
            let e = g.as_mut().ok_or(UsbError::NoEndpoint)?;
            e.kind.abandon();
            e.ring.enqueue_pointer()
        };
        self.slot_command(Trb { param: deq, control: trb_type(TRB_SET_TR_DEQUEUE) | slot | ep, ..Trb::default() })?;
        Ok(())
    }

    /// Turns endpoint `dci` (configured, IN) into an interrupt pipe of
    /// `len`-byte reports handled by `driver`, and queues its first
    /// buffer.
    pub fn start_pipe(&self, dci: u8, len: u16, driver: Driver) -> Result<(), UsbError> {
        let buf = DmaBuffer::new_below(usize::from(len).max(1), self.ctrl.limit).ok_or(UsbError::NoMemory)?;
        {
            let mut g = self.eps[usize::from(dci)].lock();
            let e = g.as_mut().ok_or(UsbError::NoEndpoint)?;
            e.kind = Kind::Pipe { buf, len: u32::from(len), driver, errors: 0, armed: false, reports: 0 };
            arm(e);
        }
        self.doorbell(dci);
        Ok(())
    }

    /// Resets the endpoint of a pipe that failed ([`reset_endpoint`]),
    /// clears the device's halt if it was halted, and lets the pipe go on:
    /// an IN pipe's buffer or an OUT pipe's oldest packet is queued again (a
    /// closed OUT pipe has none). An OUT pipe that cannot be restarted is
    /// given up, so no packet waits for a completion that never comes.
    ///
    /// [`reset_endpoint`]: Self::reset_endpoint
    pub fn restart_pipe(&self, dci: u8) -> Result<(), UsbError> {
        let halted = self.endpoint_state(dci) == EP_STATE_HALTED;
        let mut r = self.reset_endpoint(dci);
        if halted {
            // A stall: the device's side of the endpoint is halted too.
            r = r.and_then(|()| self.clear_device_halt(dci));
        }
        if r.is_err() {
            self.close_out(dci);
            return r;
        }
        super::PIPE_RESTARTS.fetch_add(1, Ordering::Relaxed);
        self.resume(dci)
    }

    /// Clears the endpoint's broken bit (first: the transfer queued here may
    /// fail at once and set it again) and queues the pipe's next transfer.
    fn resume(&self, dci: u8) -> Result<(), UsbError> {
        self.broken.fetch_and(!(1 << dci), Ordering::AcqRel);
        let mut g = self.eps[usize::from(dci)].lock();
        if arm(g.as_mut().ok_or(UsbError::NoEndpoint)?) {
            self.doorbell(dci);
        }
        Ok(())
    }

    /// Gives up endpoint `dci` if it is an OUT pipe.
    fn close_out(&self, dci: u8) {
        if let Some(Endpoint { kind: Kind::Out(o), .. }) = self.eps[usize::from(dci)].lock().as_mut() {
            o.close();
        }
    }

    /// Turns endpoint `dci` (configured, interrupt OUT, not a pipe yet) into
    /// an OUT pipe of packets of 1 to [`OUT_MAX`] bytes, `len` at most, with
    /// [`OUT_SLOTS`] buffers. A `len` above the endpoint's max packet size is
    /// fine: a longer packet goes out as several transactions.
    pub fn start_out(&self, dci: u8, len: u16) -> Result<(), UsbError> {
        if !is_out(dci) {
            return Err(UsbError::NoEndpoint);
        }
        if len == 0 || len > OUT_MAX {
            return Err(UsbError::TooLong);
        }
        let stride = usize::from(len).next_power_of_two();
        let buf = DmaBuffer::new_below(stride * OUT_SLOTS, self.ctrl.limit).ok_or(UsbError::NoMemory)?;
        let mut g = self.eps[usize::from(dci)].lock();
        let e = g.as_mut().ok_or(UsbError::NoEndpoint)?;
        if !matches!(e.kind, Kind::Sync(None)) || e.cfg.is_none_or(|c| c.kind != EP_INTERRUPT_OUT) {
            return Err(UsbError::NoEndpoint);
        }
        e.kind = Kind::Out(OutPipe {
            buf,
            stride,
            len: usize::from(len),
            slots: [OutSlot { len: 0, latest: false }; OUT_SLOTS],
            head: 0,
            count: 0,
            given: None,
            held: false,
            closed: false,
            errors: 0,
            sent: 0,
            failed: 0,
        });
        Ok(())
    }

    /// Queues packet `data` (may be empty: a zero-length packet) on OUT pipe
    /// `dci`, after those queued before. Never waits or allocates; safe in
    /// interrupt context, also while a report of one of the device's IN
    /// pipes is handled. [`UsbError::Busy`] when every buffer is taken,
    /// [`UsbError::Stall`] once the pipe was given up.
    pub fn send(&self, dci: u8, data: &[u8]) -> Result<(), UsbError> {
        self.send_packet(dci, data, false)
    }

    /// Like [`send`](Self::send), but takes the place of a packet that an
    /// earlier `send_latest` queued and the controller was not given yet: of
    /// a value sent faster than the device takes it, one packet is on its
    /// way and the newest waits.
    pub fn send_latest(&self, dci: u8, data: &[u8]) -> Result<(), UsbError> {
        self.send_packet(dci, data, true)
    }

    fn send_packet(&self, dci: u8, data: &[u8], latest: bool) -> Result<(), UsbError> {
        // An IN endpoint's lock is never taken here: the caller may hold it.
        if !is_out(dci) {
            return Err(UsbError::NoEndpoint);
        }
        if self.gone.load(Ordering::Acquire) {
            return Err(UsbError::Gone);
        }
        let mut g = self.eps[usize::from(dci)].lock();
        let Some(Endpoint { ring, kind: Kind::Out(o), .. }) = g.as_mut() else { return Err(UsbError::NoEndpoint) };
        o.queue(data, latest)?;
        // The doorbell is rung under the lock, so that it never comes after
        // a reset_endpoint on another CPU has begun.
        if o.submit(ring) {
            self.doorbell(dci);
        }
        Ok(())
    }

    /// Of OUT pipe `dci`: packets sent, packets queued now (the one being
    /// sent included), and transfers that failed.
    pub fn out_stats(&self, dci: u8) -> Option<(u64, u32, u32)> {
        let g = self.eps.get(usize::from(dci))?.lock();
        match g.as_ref().map(|e| &e.kind) {
            Some(Kind::Out(o)) => Some((o.sent, o.count as u32, o.failed)),
            _ => None,
        }
    }

    /// Runs `f` on the class driver of pipe `dci` (under the endpoint's
    /// lock, so no report is handled meanwhile).
    pub fn with_driver<R>(&self, dci: u8, f: impl FnOnce(&mut Driver) -> R) -> Option<R> {
        let mut g = self.eps[usize::from(dci)].lock();
        match g.as_mut().map(|e| &mut e.kind) {
            Some(Kind::Pipe { driver, .. }) => Some(f(driver)),
            _ => None,
        }
    }

    /// A transfer event for endpoint `dci` (interrupt context, under the
    /// slot table's lock).
    fn on_transfer(&self, dci: u8, code: u8, residual: u32, trb: u64) {
        if dci == 0 || dci > 31 {
            return;
        }
        let i = usize::from(dci);
        let mut g = self.eps[i].lock();
        let Some(e) = g.as_mut() else { return };
        match &mut e.kind {
            Kind::Sync(pending) => {
                let Some(p) = pending.as_mut() else { return };
                // Only events of this TD's TRBs count (not a late one of a
                // TD that already ended, as a controller may send for the
                // last TRB of a TD cut short by a short packet).
                let Some(k) = p.trbs[..p.count].iter().position(|t| t.0 == trb) else { return };
                let ok = code == CC_SUCCESS || code == CC_SHORT_PACKET;
                let (_, len, data) = p.trbs[k];
                if data && (ok || code == CC_STALL) {
                    let before: u32 = p.trbs[..k].iter().map(|t| t.1).sum();
                    p.moved = before + len - residual.min(len);
                }
                let short_end = code == CC_SHORT_PACKET && p.short_ends;
                if trb == p.last || !ok || short_end {
                    let moved = p.moved;
                    *pending = None;
                    drop(g);
                    let d = &self.done[i];
                    d.moved.store(moved, Ordering::Relaxed);
                    d.code.store(u32::from(code), Ordering::Relaxed);
                    d.done.store(true, Ordering::Release);
                    self.wait.wake_all();
                }
            }
            Kind::Pipe { buf, len, driver, errors, armed, reports } => {
                *armed = false;
                match code {
                    CC_SUCCESS | CC_SHORT_PACKET => {
                        let got = (*len - residual.min(*len)) as usize;
                        *reports += 1;
                        *errors = 0;
                        // SAFETY: the controller wrote `got` bytes and is done
                        // with the buffer until it is queued again.
                        let data = unsafe { core::slice::from_raw_parts(buf.ptr(), got) };
                        super::pipe_report(self, driver, data);
                        arm(e);
                        drop(g);
                        self.doorbell(dci);
                    }
                    CC_STOPPED | CC_STOPPED_LENGTH => {}
                    _ => {
                        // The USB thread resets the endpoint and queues the
                        // buffer again, three times in a row at most.
                        *errors += 1;
                        let retry = *errors <= 3;
                        drop(g);
                        if retry {
                            self.broken.fetch_or(1 << dci, Ordering::AcqRel);
                            super::kick();
                        }
                    }
                }
            }
            Kind::Out(o) => {
                // Not a late event of a transfer abandoned by a reset.
                if o.given != Some(trb) {
                    return;
                }
                match code {
                    CC_SUCCESS | CC_SHORT_PACKET => {
                        o.complete();
                        if o.submit(&mut e.ring) {
                            self.doorbell(dci);
                        }
                    }
                    CC_STOPPED | CC_STOPPED_LENGTH => {}
                    _ => {
                        // The USB thread resets the endpoint (also of a pipe
                        // this closed, so that nothing stays halted) and
                        // queues the packet again.
                        o.fail();
                        drop(g);
                        self.broken.fetch_or(1 << dci, Ordering::AcqRel);
                        super::kick();
                    }
                }
            }
        }
    }
}

/// Queues an IN pipe's buffer (once), or lets an OUT pipe go on with its
/// oldest packet. True if something was queued: the doorbell must be rung.
fn arm(e: &mut Endpoint) -> bool {
    match &mut e.kind {
        Kind::Pipe { buf, len, armed, .. } if !*armed => {
            e.ring.push(Trb { param: buf.phys(), status: *len, control: trb_type(TRB_NORMAL) | TRB_ISP | TRB_IOC });
            *armed = true;
            true
        }
        Kind::Out(o) => {
            o.held = false;
            o.submit(&mut e.ring)
        }
        _ => false,
    }
}

// SAFETY: registers and rings are only touched under the locks above.
unsafe impl Send for Controller {}
unsafe impl Sync for Controller {}
