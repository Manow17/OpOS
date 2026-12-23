//! Intel High Definition Audio controllers, written from the High
//! Definition Audio Specification 1.0a (section numbers below are its).
//! What a codec is made of, and the verbs that open a path through it, are
//! `opos-hda`'s; this file is the controller: PCI, registers, rings, DMA.
//!
//! * **Set-up** (4.2, 4.3): every engine stopped, the link reset through
//!   GCTL.CRST, the codecs that answered read from STATESTS, the command
//!   rings started, each codec's graph read.
//! * **Verbs** (4.4): one at a time through the CORB; the answer comes back
//!   through the RIRB, which the interrupt handler and the asking thread
//!   both empty, so an answer is taken at once and an unsolicited response
//!   is never missed. If the rings do not work at all the immediate command
//!   registers (3.4) serve instead; there are no unsolicited responses then,
//!   and the jacks are asked once a second.
//! * **Playing** (4.5): one output stream descriptor with stream tag 1. The
//!   cyclic buffer is the caller's pages, one buffer descriptor for each
//!   piece of a page, with an interrupt at the end of every period. `start`
//!   resets the engine and writes a list that begins where `stop` left it,
//!   at the next block of 128 bytes (descriptors start on one, 3.6.3): up to
//!   31 frames are passed over. Setting RUN again would go on in place on
//!   hardware (4.5.5), but QEMU then begins the list anew.
//! * **Positions:** the DMA position buffer (3.6.1), which the device keeps
//!   in memory (reading it costs nothing), or the link position register
//!   if the device turns out not to write it. Either moves in lumps, of
//!   milliseconds on QEMU, so `opos-hda`'s `Clock` lets the position run
//!   evenly between two readings.
//! * **Interrupts:** MSI. The handler acknowledges, stamps the time and
//!   tells `audio` once, also if several periods ended on a host that stood
//!   still; a jack's unsolicited response wakes the card's thread, which asks
//!   the pin. A jack that can tell but not report is asked once a second.
//!
//! A card's rings are never freed: cards are found at boot and live as long
//! as the system.

use super::dma::DmaBuffer;
use super::pci::{Bar, Function};
use crate::arch::cpu::rdtsc;
use crate::audio::{self, Card};
use crate::mm::PAGE_SIZE;
use crate::ntstatus::{self, NtStatus};
use crate::sched::{self, Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use crate::{irq, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use alloc::format;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering, fence};
use opos_hda::{Clock, Codec, Format, Jacks, Kind, Link, Output, Verb, rings_are_dead};
use opos_winabi::audio as abi;

// Registers (byte offsets in BAR 0; 3.3).
const GCAP: u64 = 0x00;
const VMAJ: u64 = 0x03;
const GCTL: u64 = 0x08;
const WAKEEN: u64 = 0x0C;
const STATESTS: u64 = 0x0E;
const INTCTL: u64 = 0x20;
const INTSTS: u64 = 0x24;
const WALCLK: u64 = 0x30;
const SSYNC: u64 = 0x38;
const CORBLBASE: u64 = 0x40;
const CORBUBASE: u64 = 0x44;
const CORBWP: u64 = 0x48;
const CORBRP: u64 = 0x4A;
const CORBCTL: u64 = 0x4C;
const CORBSIZE: u64 = 0x4E;
const RIRBLBASE: u64 = 0x50;
const RIRBUBASE: u64 = 0x54;
const RIRBWP: u64 = 0x58;
const RINTCNT: u64 = 0x5A;
const RIRBCTL: u64 = 0x5C;
const RIRBSTS: u64 = 0x5D;
const RIRBSIZE: u64 = 0x5E;
const ICW: u64 = 0x60;
const IRR: u64 = 0x64;
const ICS: u64 = 0x68;
const DPLBASE: u64 = 0x70;
const DPUBASE: u64 = 0x74;
/// Stream descriptor 0; each takes 0x20 bytes.
const SD: u64 = 0x80;
const SD_CTL: u64 = 0x00;
const SD_CTL_HIGH: u64 = 0x02;
const SD_STS: u64 = 0x03;
const SD_LPIB: u64 = 0x04;
const SD_CBL: u64 = 0x08;
const SD_LVI: u64 = 0x0C;
const SD_FIFOS: u64 = 0x10;
const SD_FMT: u64 = 0x12;
const SD_BDPL: u64 = 0x18;
const SD_BDPU: u64 = 0x1C;

const GCAP_64OK: u16 = 1;
const GCTL_CRST: u32 = 1;
const GCTL_UNSOL: u32 = 1 << 8;
const INT_GLOBAL: u32 = 1 << 31;
const INT_CONTROLLER: u32 = 1 << 30;
const CORBRP_RST: u16 = 1 << 15;
const RIRBWP_RST: u16 = 1 << 15;
const RING_RUN: u8 = 1 << 1;
const RIRB_IRQ: u8 = 1;
const RIRB_STATUS: u8 = 1 | 1 << 2;
const ICS_BUSY: u16 = 1;
const ICS_VALID: u16 = 1 << 1;
const DPL_ENABLE: u32 = 1;
const SD_SRST: u8 = 1;
const SD_RUN: u8 = 1 << 1;
/// Interrupts on completion, FIFO errors and descriptor errors.
const SD_IRQS: u8 = 1 << 2 | 1 << 3 | 1 << 4;
const SD_BCIS: u8 = 1 << 2;
const SD_FIFOE: u8 = 1 << 3;
const SD_DESE: u8 = 1 << 4;
/// Bit 19 of SDnCTL, in its third byte: a bidirectional engine plays.
const SD_DIR_OUT: u8 = 1 << 3;

/// The stream tag of what this driver plays (0 means "unused").
const STREAM: u8 = 1;
/// Entries of a buffer descriptor list (3.6.2).
const MAX_PIECES: usize = 256;
/// What a descriptor's address must be a multiple of (3.6.3).
const BLOCK: u64 = 128;
/// Where things lie in the page the rings share.
const CORB: usize = 0;
const POSITIONS: usize = 1024;
const RIRB: usize = 2048;
/// How long a codec may take to answer. It answers in the next link frame
/// (21 us); the rest is for a host that is busy elsewhere.
const ANSWER_MS: u64 = 200;
/// The first part of that wait is spent looking, not sleeping.
const ANSWER_SPIN_US: u64 = 200;
/// How often jacks are asked that cannot report.
const JACKS_MS: u64 = 1000;

/// BAR 0's registers.
#[derive(Clone, Copy)]
struct Regs(u64);

impl Regs {
    fn read<T: Copy>(self, r: u64) -> T {
        // SAFETY: a register inside the mapped BAR 0 (its size is checked
        // when the card is set up).
        unsafe { ((self.0 + r) as *const T).read_volatile() }
    }

    fn write<T: Copy>(self, r: u64, v: T) {
        // SAFETY: as above.
        unsafe { ((self.0 + r) as *mut T).write_volatile(v) }
    }
}

/// Waits up to `ms` milliseconds for `cond`: looks for a while, then sleeps
/// between looks.
fn wait_ms(ms: u64, mut cond: impl FnMut() -> bool) -> bool {
    let start = rdtsc();
    let spin = start.saturating_add(time::us_to_ticks(ANSWER_SPIN_US));
    let end = start.saturating_add(time::us_to_ticks(ms * 1000));
    loop {
        if cond() {
            return true;
        }
        let now = rdtsc();
        if now > end {
            return cond();
        }
        if now > spin { sched::sleep_ms(1) } else { core::hint::spin_loop() }
    }
}

/// The command rings' software side.
struct Rings {
    /// The last response taken from the RIRB.
    read: u16,
    entries: u16,
    /// The answer to the verb in flight: the codec asked, and what it said.
    asked: Option<u8>,
    answer: Option<u32>,
    /// A verb was answered through the rings, at any time.
    heard: bool,
    /// Unsolicited responses not looked at: (codec, response).
    events: Vec<(u8, u32)>,
}

/// What is open.
struct Playing {
    /// Index of the output.
    output: usize,
    format: Format,
    /// Bytes of a frame, of a period and of the ring.
    frame: u64,
    period: u64,
    ring: u64,
    /// The ring's pages.
    pages: Arc<[u64]>,
    /// Where in the ring (bytes) the descriptor list begins, from which the
    /// device counts.
    base: u64,
    clock: Clock,
    /// The device writes the DMA position buffer: None until it is known.
    in_memory: Option<bool>,
}

/// One output of one of the codecs.
struct Port {
    codec: u8,
    output: Output,
    name: [u16; 64],
    plugged: AtomicBool,
}

/// Counters for the self-tests and the log.
#[derive(Default)]
pub struct Counters {
    pub interrupts: AtomicU64,
    pub periods: AtomicU64,
    pub fifo_errors: AtomicU64,
    pub descriptor_errors: AtomicU64,
    pub unsolicited: AtomicU64,
}

pub struct Hda {
    function: Function,
    regs: Regs,
    wide: bool,
    /// The output stream descriptor used: its registers, its number.
    sd: u64,
    stream: u32,
    bidirectional: bool,
    /// CORB, RIRB and the DMA positions.
    rings_page: DmaBuffer,
    /// The buffer descriptor list.
    pieces: DmaBuffer,
    rings: SpinLock<Rings>,
    /// The rings did not work: verbs go through the immediate registers.
    immediate: AtomicBool,
    /// Held while something is said to a codec, and by whoever opens,
    /// starts, stops or closes.
    control: Mutex<()>,
    playing: SpinLock<Option<Playing>>,
    ports: Vec<Port>,
    wake: WaitQueue,
    vector: AtomicU8,
    pub counters: Counters,
    /// When periods ended, for the self-tests; full unless they asked.
    times: SpinLock<Vec<u64>>,
}

static CARDS: SpinLock<Vec<Arc<Hda>>> = SpinLock::new(Vec::new());

/// The cards found, in the order they were registered with `audio`.
pub fn cards() -> Vec<Arc<Hda>> {
    CARDS.lock().clone()
}

/// Sets up every HD Audio controller and registers those with an output.
/// Returns how many.
pub fn init() -> usize {
    let mut n = 0;
    for f in super::pci::find_class(0x04, 0x03) {
        match probe(&f) {
            Ok(card) => {
                kok!("Sound: HD Audio {} ({:04x}:{:04x}), {}", f.addr, f.vendor, f.device, card.describe());
                CARDS.lock().push(card.clone());
                audio::register(card.clone());
                card.watch_jacks();
                n += 1;
            }
            Err(e) => kwarn!("HD Audio {} ({:04x}:{:04x}): {}", f.addr, f.vendor, f.device, e),
        }
    }
    n
}

fn probe(f: &Function) -> Result<Arc<Hda>, &'static str> {
    if !matches!(f.bars[0], Bar::Memory { .. }) {
        return Err("BAR 0 is not memory");
    }
    if f.capability(0x05).is_none() {
        return Err("no MSI");
    }
    f.enable_decode();
    let (base, size) = f.map_bar(0).ok_or("BAR 0 cannot be mapped")?;
    if size < SD {
        return Err("BAR 0 is too small");
    }
    let regs = Regs(base);
    if regs.read::<u8>(VMAJ) != 1 {
        return Err("not an HD Audio 1.x register set");
    }
    let gcap: u16 = regs.read(GCAP);
    let (outputs, inputs, both) = (u64::from(gcap >> 12), u64::from(gcap >> 8 & 15), u64::from(gcap >> 3 & 31));
    if outputs + both == 0 {
        return Err("no output stream");
    }
    // Output engines follow the input ones, bidirectional ones come last;
    // so this is the first output engine, or else the first that can be one.
    let all = inputs + outputs + both;
    if all > 30 || SD + all * 0x20 > size {
        return Err("more streams than registers");
    }
    reset(regs, all)?;
    // The device is idle, so it may master the bus now.
    f.set_bus_master(true);

    let wide = gcap & GCAP_64OK != 0;
    let limit = if wide { u64::MAX } else { 1 << 32 };
    let (Some(rings_page), Some(pieces)) =
        (DmaBuffer::new_below(PAGE_SIZE as usize, limit), DmaBuffer::new_below(MAX_PIECES * 16, limit))
    else {
        return Err("out of memory");
    };
    let mut card = Hda {
        function: *f,
        regs,
        wide,
        sd: SD + inputs * 0x20,
        stream: inputs as u32,
        bidirectional: outputs == 0,
        rings_page,
        pieces,
        rings: SpinLock::new(Rings { read: 0, entries: 0, asked: None, answer: None, heard: false, events: Vec::with_capacity(64) }),
        immediate: AtomicBool::new(false),
        control: Mutex::new(()),
        playing: SpinLock::new(None),
        ports: Vec::new(),
        wake: WaitQueue::new(),
        vector: AtomicU8::new(0),
        counters: Counters::default(),
        times: SpinLock::new(Vec::new()),
    };
    card.start_rings(regs.read(CORBSIZE), regs.read(RIRBSIZE));
    let positions = card.rings_page.phys() + POSITIONS as u64;
    regs.write(DPUBASE, (positions >> 32) as u32);
    regs.write(DPLBASE, positions as u32 | DPL_ENABLE);

    let found: u16 = regs.read(STATESTS);
    regs.write(STATESTS, found);
    let failed = card.read_codecs(found & 0x7FFF).err();
    if card.ports.is_empty() || failed.is_some() {
        halt(regs, all);
        f.set_bus_master(false);
        return Err(failed.unwrap_or("no output that this driver can use"));
    }

    // Interrupts last: from here on the card may not move, so its Arc is
    // leaked for the handler, which outlives everything.
    let card = Arc::new(card);
    let Some(message) = irq::allocate(on_interrupt, Arc::into_raw(card.clone()) as usize) else {
        halt(regs, all);
        f.set_bus_master(false);
        return Err("no free interrupt vector");
    };
    card.vector.store(message.vector, Ordering::Relaxed);
    f.enable_msi(message);
    regs.write(INTCTL, INT_GLOBAL | INT_CONTROLLER | 1 << card.stream);
    Ok(card)
}

/// Stops every engine (4.2.2: all RUN bits must read 0 before a reset).
fn halt(regs: Regs, streams: u64) {
    regs.write(INTCTL, 0u32);
    for i in 0..streams {
        let ctl = SD + i * 0x20 + SD_CTL;
        regs.write(ctl, regs.read::<u8>(ctl) & !(SD_RUN | SD_IRQS));
    }
    regs.write(CORBCTL, 0u8);
    regs.write(RIRBCTL, 0u8);
    wait_ms(10, || {
        (0..streams).all(|i| regs.read::<u8>(SD + i * 0x20 + SD_CTL) & SD_RUN == 0)
            && (regs.read::<u8>(CORBCTL) | regs.read::<u8>(RIRBCTL)) & RING_RUN == 0
    });
}

/// Resets the controller and the link (4.2.2, 4.3, 5.5.1).
fn reset(regs: Regs, streams: u64) -> Result<(), &'static str> {
    if regs.read::<u32>(GCTL) & GCTL_CRST != 0 {
        halt(regs, streams);
        regs.write(DPLBASE, 0u32);
    }
    // The state changes noted so far are cleared, so that STATESTS shows the
    // codecs of this reset. Before it, not during it: QEMU's codecs report
    // as soon as the reset begins.
    regs.write(WAKEEN, 0u16);
    regs.write(STATESTS, 0x7FFFu16);
    regs.write(GCTL, regs.read::<u32>(GCTL) & !(GCTL_CRST | GCTL_UNSOL));
    if !wait_ms(100, || regs.read::<u32>(GCTL) & GCTL_CRST == 0) {
        return Err("the controller did not enter its reset");
    }
    // RESET# must stay asserted for at least 100 us (5.5.1.2).
    sched::sleep_ms(1);
    regs.write(GCTL, regs.read::<u32>(GCTL) | GCTL_CRST);
    if !wait_ms(100, || regs.read::<u32>(GCTL) & GCTL_CRST != 0) {
        return Err("the controller did not leave its reset");
    }
    // Codecs ask for their address within 25 frames (521 us).
    sched::sleep_ms(2);
    if regs.read::<u16>(STATESTS) & 0x7FFF == 0 {
        return Err("no codec");
    }
    regs.write(INTCTL, 0u32);
    regs.write(SSYNC, 0u32);
    Ok(())
}

/// The ring size to ask for (a value of the size field) and its entries,
/// from the capability bits of CORBSIZE or RIRBSIZE.
fn ring_size(register: u8) -> (u8, u16) {
    match register >> 4 {
        c if c & 4 != 0 => (2, 256),
        c if c & 2 != 0 => (1, 16),
        c if c & 1 != 0 => (0, 2),
        // No capability given: whatever the register says it is set to.
        _ => (register & 3, [2, 16, 256, 256][usize::from(register & 3)]),
    }
}

/// What the owner of a card can be told in an interrupt.
fn on_interrupt(ctx: usize) {
    // SAFETY: a card whose Arc was leaked for this context.
    let card = unsafe { &*(ctx as *const Hda) };
    card.interrupt();
}

/// The verbs' way to one codec, for whoever holds `control`.
struct Wire<'a> {
    card: &'a Hda,
    codec: u8,
}

impl Link for Wire<'_> {
    fn ask(&mut self, verb: Verb) -> Option<u32> {
        let command = u32::from(self.codec) << 28 | verb.bits();
        if self.card.immediate.load(Ordering::Relaxed) { self.card.ask_directly(command) } else { self.card.ask(self.codec, command) }
    }

    fn pause(&mut self, us: u32) {
        if us >= 1000 { sched::sleep_us(u64::from(us)) } else { time::busy_wait_us(u64::from(us)) }
    }
}

impl Hda {
    /// Programs and starts the CORB and the RIRB (4.4.1.3, 4.4.2.2), whose
    /// size registers say `corb` and `rirb`. If they cannot be used they are
    /// left stopped: an immediate command must not meet them running (3.4.3).
    fn start_rings(&self, corb: u8, rirb: u8) {
        let ((corb_size, entries), (rirb_size, rirb_entries)) = (ring_size(corb), ring_size(rirb));
        // Of different sizes they would need a pointer each: that has no
        // use, one verb is in flight at a time.
        if entries != rirb_entries {
            self.stop_rings();
            return;
        }
        let (r, page) = (self.regs, self.rings_page.phys());
        let (corb, rirb) = (page + CORB as u64, page + RIRB as u64);
        r.write(CORBLBASE, corb as u32);
        r.write(CORBUBASE, (corb >> 32) as u32);
        r.write(RIRBLBASE, rirb as u32);
        r.write(RIRBUBASE, (rirb >> 32) as u32);
        r.write(CORBSIZE, r.read::<u8>(CORBSIZE) & !3 | corb_size);
        r.write(RIRBSIZE, r.read::<u8>(RIRBSIZE) & !3 | rirb_size);
        r.write(CORBWP, 0u16);
        r.write(CORBRP, CORBRP_RST);
        wait_ms(5, || r.read::<u16>(CORBRP) & CORBRP_RST != 0);
        r.write(CORBRP, 0u16);
        wait_ms(5, || r.read::<u16>(CORBRP) & CORBRP_RST == 0);
        r.write(RIRBWP, RIRBWP_RST);
        // An interrupt for each response: they are rare.
        r.write(RINTCNT, 1u16);
        {
            let mut rings = self.rings.lock();
            rings.read = 0;
            rings.entries = entries;
        }
        r.write(RIRBSTS, RIRB_STATUS);
        r.write(RIRBCTL, RING_RUN | RIRB_IRQ);
        r.write(CORBCTL, RING_RUN);
        if !wait_ms(5, || r.read::<u8>(RIRBCTL) & r.read::<u8>(CORBCTL) & RING_RUN != 0) {
            self.stop_rings();
        }
    }

    /// Stops the rings; from here on verbs go through the immediate registers.
    fn stop_rings(&self) {
        self.regs.write(CORBCTL, 0u8);
        self.regs.write(RIRBCTL, 0u8);
        wait_ms(5, || (self.regs.read::<u8>(CORBCTL) | self.regs.read::<u8>(RIRBCTL)) & RING_RUN == 0);
        self.immediate.store(true, Ordering::Relaxed);
    }

    /// Takes every response out of the RIRB. True if one was unsolicited:
    /// the caller then wakes `wake`, once it has let go of the rings. Nobody
    /// else will, as the interrupt finds nothing left to do.
    #[must_use]
    fn drain(&self, rings: &mut Rings) -> bool {
        // The status first: a response that comes after this look at the
        // write pointer sets it again. (QEMU also sends no further verb
        // before it is cleared.)
        self.regs.write(RIRBSTS, RIRB_STATUS);
        let written = self.regs.read::<u16>(RIRBWP) & 0xFF;
        let mut unsolicited = false;
        for _ in 0..rings.entries {
            if rings.read == written {
                break;
            }
            rings.read = (rings.read + 1) % rings.entries;
            let entry: u64 = self.rings_page.read(RIRB + usize::from(rings.read) * 8);
            let (response, from) = (entry as u32, (entry >> 32) as u32);
            let codec = (from & 15) as u8;
            if from & 1 << 4 != 0 {
                self.counters.unsolicited.fetch_add(1, Ordering::Relaxed);
                // Never more than was reserved: no allocation in here.
                if rings.events.len() < rings.events.capacity() {
                    rings.events.push((codec, response));
                }
                unsolicited = true;
            } else if rings.asked == Some(codec) {
                rings.asked = None;
                rings.answer = Some(response);
                rings.heard = true;
            }
        }
        unsolicited
    }

    /// Sends a command through the CORB and waits for the codec's answer.
    fn ask(&self, codec: u8, command: u32) -> Option<u32> {
        let unsolicited = {
            let mut rings = self.rings.lock();
            // An answer that came too late for the last question goes now.
            let unsolicited = self.drain(&mut rings);
            rings.answer = None;
            rings.asked = Some(codec);
            let at = (self.regs.read::<u16>(CORBWP) + 1) % rings.entries;
            self.rings_page.write(CORB + usize::from(at) * 4, command);
            fence(Ordering::SeqCst);
            self.regs.write(CORBWP, at);
            unsolicited
        };
        if unsolicited {
            self.wake.wake_all();
        }
        let mut answer = None;
        wait_ms(ANSWER_MS, || {
            let mut rings = self.rings.lock();
            let unsolicited = rings.answer.is_none() && self.drain(&mut rings);
            answer = rings.answer.take();
            drop(rings);
            if unsolicited {
                self.wake.wake_all();
            }
            answer.is_some()
        });
        if answer.is_none() {
            self.rings.lock().asked = None;
        }
        answer
    }

    /// The same through the immediate command registers (3.4.3).
    fn ask_directly(&self, command: u32) -> Option<u32> {
        let r = self.regs;
        if !wait_ms(10, || r.read::<u16>(ICS) & ICS_BUSY == 0) {
            r.write(ICS, 0u16);
            return None;
        }
        r.write(ICS, ICS_VALID);
        r.write(ICW, command);
        r.write(ICS, ICS_BUSY);
        if !wait_ms(ANSWER_MS, || r.read::<u16>(ICS) & ICS_VALID != 0) {
            r.write(ICS, 0u16);
            return None;
        }
        let answer = r.read(IRR);
        r.write(ICS, ICS_VALID);
        Some(answer)
    }

    /// Reads the graph of every codec of the mask `found` and lists their
    /// outputs.
    fn read_codecs(&mut self, found: u16) -> Result<(), &'static str> {
        let mut answered = false;
        for codec in (0..15u8).filter(|c| found & 1 << c != 0) {
            let mut read = Codec::read(&mut Wire { card: self, codec });
            let heard = self.rings.lock().heard;
            if !self.immediate.load(Ordering::Relaxed) && read.as_ref().is_err_and(|&e| rings_are_dead(e, heard)) {
                self.stop_rings();
                read = Codec::read(&mut Wire { card: self, codec });
            }
            let graph = match read {
                Ok(graph) => graph,
                Err(e) => {
                    kwarn!("HD Audio {}: codec {codec}: {e:?}", self.function.addr);
                    continue;
                }
            };
            answered = true;
            let outputs = graph.outputs();
            for output in outputs {
                let index = self.ports.len();
                if index == abi::MAX_OUTPUTS {
                    break;
                }
                let plugged = output.plugged(&mut Wire { card: self, codec }).unwrap_or(true);
                let same = self.ports.iter().filter(|p| p.output.kind == output.kind).count();
                self.ports.push(Port { codec, name: name(output.kind, same), output, plugged: AtomicBool::new(plugged) });
            }
        }
        if answered { Ok(()) } else { Err("no codec answers") }
    }

    /// Asks the jacks to report changes and starts the thread that follows
    /// them, if there is one that can tell.
    fn watch_jacks(self: &Arc<Self>) {
        // Without the rings no report arrives.
        let rings = self.uses_rings();
        let jacks = {
            let _control = self.control.lock();
            Jacks::of(self.ports.iter().enumerate().map(|(i, p)| (p.output.senses(), rings && p.output.watch(&mut self.wire(p), i as u8))))
        };
        if jacks == Jacks::Silent {
            return;
        }
        if rings {
            self.regs.write(GCTL, self.regs.read::<u32>(GCTL) | GCTL_UNSOL);
        }
        let card = self.clone();
        sched::spawn_with("hda", sched::SERVICE_PRIORITY, None, move || card.listen((jacks == Jacks::Ask).then_some(JACKS_MS)));
    }

    /// The jacks' thread, which looks at them after every report and, if
    /// that is given, every `ms` milliseconds.
    fn listen(&self, ms: Option<u64>) {
        // What changed before the reports were on.
        self.look_at_jacks();
        loop {
            self.await_report(ms);
            self.look_at_jacks();
        }
    }

    /// Waits until a jack has reported a change and its plug sits still, for
    /// `ms` at most if that is given.
    pub fn await_report(&self, ms: Option<u64>) {
        let deadline = ms.map(|ms| rdtsc().saturating_add(time::us_to_ticks(ms * 1000)));
        let reported = self.wake.wait_timeout(|| !self.rings.lock().events.is_empty(), deadline, || false);
        if reported == WaitResult::Satisfied {
            // A plug makes contact several times on its way in.
            sched::sleep_ms(50);
            self.rings.lock().events.clear();
        }
    }

    /// Asks every jack that can tell, not only one that reported: which pin
    /// it was does not matter, and a report lost in a full list does no harm.
    fn look_at_jacks(&self) {
        let mut changed = false;
        {
            let _control = self.control.lock();
            for p in self.ports.iter().filter(|p| p.output.senses()) {
                if let Some(now) = p.output.plugged(&mut self.wire(p)) {
                    changed |= p.plugged.swap(now, Ordering::Relaxed) != now;
                }
            }
        }
        if changed {
            audio::plugged(self);
        }
    }

    fn wire(&self, port: &Port) -> Wire<'_> {
        Wire { card: self, codec: port.codec }
    }

    fn interrupt(&self) {
        self.counters.interrupts.fetch_add(1, Ordering::Relaxed);
        let mut ended = 0;
        let mut at = 0;
        // A message is sent when the status rises from nothing, so nothing
        // may be left of it; the bound is for a device that never lets go.
        for _ in 0..16 {
            let status = self.regs.read::<u32>(INTSTS);
            if status & (INT_CONTROLLER | 1 << self.stream) == 0 {
                break;
            }
            if status & INT_CONTROLLER != 0 {
                let changes: u16 = self.regs.read(STATESTS);
                if changes != 0 {
                    self.regs.write(STATESTS, changes);
                }
                let unsolicited = self.drain(&mut self.rings.lock());
                if unsolicited {
                    self.wake.wake_all();
                }
            }
            if status & 1 << self.stream != 0 {
                let sts: u8 = self.regs.read(self.sd + SD_STS);
                self.regs.write(self.sd + SD_STS, sts & (SD_BCIS | SD_FIFOE | SD_DESE));
                if sts & SD_FIFOE != 0 {
                    self.counters.fifo_errors.fetch_add(1, Ordering::Relaxed);
                }
                if sts & SD_DESE != 0 {
                    self.counters.descriptor_errors.fetch_add(1, Ordering::Relaxed);
                }
                if sts & SD_BCIS != 0 {
                    at = time::now_100ns();
                    if let Some(p) = &mut *self.playing.lock() {
                        if p.clock.running() {
                            self.read_position(p);
                        }
                        ended += p.clock.ended();
                    }
                }
            }
        }
        self.counters.periods.fetch_add(ended, Ordering::Relaxed);
        if ended == 0 {
            return;
        }
        {
            let mut times = self.times.lock();
            for _ in 0..ended.min((times.capacity() - times.len()) as u64) {
                times.push(at);
            }
        }
        // Once, however many ended: `audio` asks for the position, so no
        // lock is held here.
        audio::period(self, at);
    }

    /// Reads where the device is into the clock; the time it did (ns).
    fn read_position(&self, p: &mut Playing) -> u64 {
        let in_memory = || self.rings_page.read::<u32>(POSITIONS + self.stream as usize * 8);
        let bytes = match p.in_memory {
            Some(true) => in_memory(),
            Some(false) => self.regs.read(self.sd + SD_LPIB),
            None => {
                // The register moves and the memory does not: a device that
                // has no position buffer.
                let (memory, register): (u32, u32) = (in_memory(), self.regs.read(self.sd + SD_LPIB));
                if memory != 0 {
                    p.in_memory = Some(true);
                } else if u64::from(register) >= p.period {
                    p.in_memory = Some(false);
                }
                if p.in_memory == Some(true) { memory } else { register }
            }
        };
        let now = time::ticks_to_ns(rdtsc());
        p.clock.read((p.base + u64::from(bytes)) / p.frame);
        now
    }

    /// Takes the stream descriptor through its reset (3.3.35).
    fn reset_stream(&self) -> bool {
        let ctl = self.sd + SD_CTL;
        self.regs.write(ctl, 0u8);
        wait_ms(10, || self.regs.read::<u8>(ctl) & SD_RUN == 0);
        self.regs.write(ctl, SD_SRST);
        let entered = wait_ms(10, || self.regs.read::<u8>(ctl) & SD_SRST != 0);
        self.regs.write(ctl, 0u8);
        wait_ms(10, || self.regs.read::<u8>(ctl) & SD_SRST == 0) && entered
    }

    /// Writes the buffer descriptor list for the ring of `ring` bytes in
    /// `pages`, once around from byte `base`, with an interrupt at the end
    /// of each period. Returns the number of entries.
    fn describe_buffer(&self, base: u64, period: u64, ring: u64, pages: &[u64]) -> Option<usize> {
        let limit = if self.wide { u64::MAX } else { 1 << 32 };
        let (mut done, mut n) = (0, 0);
        while done < ring {
            let at = (base + done) % ring;
            let phys = *pages.get((at / PAGE_SIZE) as usize)? + at % PAGE_SIZE;
            let to_end = period - at % period;
            let len = (PAGE_SIZE - at % PAGE_SIZE).min(to_end).min(ring - done);
            if n == MAX_PIECES || phys + len > limit {
                return None;
            }
            self.pieces.write(n * 16, phys);
            self.pieces.write(n * 16 + 8, len as u32);
            self.pieces.write(n * 16 + 12, u32::from(len == to_end));
            done += len;
            n += 1;
        }
        Some(n)
    }

    /// Resets the engine and sets it up to play the ring from byte `base`
    /// (4.5.3).
    fn set_up_stream(&self, base: u64, format: Format, period: u64, ring: u64, pages: &[u64]) -> Result<(), NtStatus> {
        if !self.reset_stream() {
            return Err(ntstatus::UNSUCCESSFUL);
        }
        let pieces = self.describe_buffer(base, period, ring, pages).ok_or(ntstatus::INVALID_PARAMETER)?;
        let (r, sd) = (self.regs, self.sd);
        // The direction comes before every other register of a bidirectional
        // engine; the tag is the high half of the same byte.
        r.write(sd + SD_CTL_HIGH, STREAM << 4 | if self.bidirectional { SD_DIR_OUT } else { 0 });
        r.write(sd + SD_STS, SD_BCIS | SD_FIFOE | SD_DESE);
        r.write(sd + SD_CBL, ring as u32);
        r.write(sd + SD_LVI, (pieces - 1) as u16);
        r.write(sd + SD_FMT, format.word());
        let list = self.pieces.phys();
        r.write(sd + SD_BDPL, list as u32);
        r.write(sd + SD_BDPU, (list >> 32) as u32);
        self.rings_page.write(POSITIONS + self.stream as usize * 8, 0u32);
        fence(Ordering::SeqCst);
        Ok(())
    }

    /// Clears or sets RUN; true once the device agrees (4.5.4).
    fn run(&self, on: bool) -> bool {
        let ctl = self.sd + SD_CTL;
        self.regs.write(ctl, if on { SD_RUN | SD_IRQS } else { SD_IRQS });
        wait_ms(10, || (self.regs.read::<u8>(ctl) & SD_RUN != 0) == on)
    }

    /// Notes when the next `room` periods end; gives what was noted before.
    pub fn record_periods(&self, room: usize) -> Vec<u64> {
        let new = Vec::with_capacity(room);
        core::mem::replace(&mut *self.times.lock(), new)
    }

    /// For the self-tests, as QEMU's codecs never report anything: an
    /// unsolicited response that nobody has taken out of the RIRB yet. The
    /// write pointer is the device's, so the reading goes back by one entry.
    pub fn pretend_report(&self) {
        const UNSOLICITED: u64 = 1 << (32 + 4);
        let mut rings = self.rings.lock();
        self.rings_page.write(RIRB + usize::from(rings.read) * 8, UNSOLICITED);
        rings.read = (rings.read + rings.entries - 1) % rings.entries;
    }

    /// Asks each output's codec who made it, for the self-tests: a verb
    /// whose answer is always the same and never 0.
    pub fn vendors(&self) -> Vec<Option<u32>> {
        let _control = self.control.lock();
        let vendor = Verb::parameter(0, opos_hda::verb::parameter::VENDOR);
        self.ports.iter().map(|p| self.wire(p).ask(vendor)).collect()
    }

    /// Whether verbs go through the rings.
    pub fn uses_rings(&self) -> bool {
        !self.immediate.load(Ordering::Relaxed)
    }

    /// For the self-tests: starts the rings again, with the sizes this
    /// controller has or, for `differ`, two that do not go together.
    pub fn restart_rings(&self, differ: bool) {
        let _control = self.control.lock();
        self.stop_rings();
        self.immediate.store(false, Ordering::Relaxed);
        let (corb, rirb) = if differ { (4 << 4, 2 << 4) } else { (self.regs.read(CORBSIZE), self.regs.read(RIRBSIZE)) };
        self.start_rings(corb, rirb);
    }

    /// Whether one of the rings' engines runs, for the self-tests.
    pub fn rings_run(&self) -> bool {
        (self.regs.read::<u8>(CORBCTL) | self.regs.read::<u8>(RIRBCTL)) & RING_RUN != 0
    }

    /// The link's own clock, which the streams run on: 24 MHz, 32 bits
    /// (3.3.16).
    pub fn link_clock(&self) -> u32 {
        self.regs.read(WALCLK)
    }

    /// `stop`, for whoever holds `control`.
    fn halt_stream(&self) {
        self.run(false);
        if let Some(p) = &mut *self.playing.lock() {
            if p.clock.running() {
                self.read_position(p);
                p.clock.stop();
            }
        }
    }

    fn describe(&self) -> String {
        let mut s = format!("vector {:#x}, {} output(s):", self.vector.load(Ordering::Relaxed), self.ports.len());
        for p in &self.ports {
            let text = p.name.iter().take_while(|&&c| c != 0).map(|&c| c as u8 as char);
            s.push(' ');
            s.extend(text);
            s.push_str(if p.plugged.load(Ordering::Relaxed) { ";" } else { " (nothing plugged in);" });
        }
        s.pop();
        s
    }
}

/// "Speakers (HD Audio)", "Line out 2 (HD Audio)".
fn name(kind: Kind, same: usize) -> [u16; 64] {
    let what = match kind {
        Kind::Speaker => "Speakers",
        Kind::Headphones => "Headphones",
        Kind::Line => "Line out",
        Kind::Digital => "Digital output",
    };
    let text = if same == 0 { format!("{what} (HD Audio)") } else { format!("{what} {} (HD Audio)", same + 1) };
    let mut name = [0; 64];
    for (to, from) in name.iter_mut().zip(text.encode_utf16().take(63)) {
        *to = from;
    }
    name
}

/// The sample size of one BITS_* value.
fn sample_bits(bits: u32) -> Option<u32> {
    match bits {
        abi::BITS_16 => Some(16),
        abi::BITS_24 => Some(24),
        abi::BITS_32 => Some(32),
        _ => None,
    }
}

impl Card for Hda {
    fn outputs(&self) -> Vec<abi::Output> {
        let output = |(i, p): (usize, &Port)| {
            let mut rates = 0;
            let mut bits = 0;
            for (r, &rate) in abi::RATES.iter().enumerate() {
                for b in [abi::BITS_16, abi::BITS_24, abi::BITS_32] {
                    if sample_bits(b).is_some_and(|size| p.output.plays(rate, size)) {
                        rates |= 1 << r;
                        bits |= b;
                    }
                }
            }
            abi::Output {
                id: i as u32,
                kind: match p.output.kind {
                    Kind::Speaker => abi::KIND_SPEAKER,
                    Kind::Headphones => abi::KIND_HEADPHONES,
                    Kind::Line => abi::KIND_LINE,
                    Kind::Digital => abi::KIND_DIGITAL,
                },
                plugged: u32::from(p.plugged.load(Ordering::Relaxed)),
                rates,
                bits,
                quietest: p.output.volume.quietest,
                loudest: p.output.volume.loudest,
                reserved: 0,
                name: p.name,
            }
        };
        self.ports.iter().enumerate().map(output).collect()
    }

    fn low_memory(&self) -> bool {
        !self.wide
    }

    fn open(&self, how: &abi::OpenOutput, frames: &[u64]) -> Result<(), NtStatus> {
        let _control = self.control.lock();
        if self.playing.lock().is_some() {
            return Err(ntstatus::INVALID_DEVICE_STATE);
        }
        let index = how.output as usize;
        let port = self.ports.get(index).ok_or(ntstatus::INVALID_PARAMETER)?;
        let bits = sample_bits(how.bits).ok_or(ntstatus::INVALID_PARAMETER)?;
        let format = Format::new(how.rate, bits, 2).ok_or(ntstatus::INVALID_PARAMETER)?;
        let frame = u64::from(format.frame_bytes());
        let bytes = u64::from(how.period) * frame;
        // Every descriptor must start on a whole block.
        if !port.output.plays(how.rate, bits)
            || !(2..=16).contains(&how.periods)
            || bytes == 0
            || bytes % BLOCK != 0
            || bytes * u64::from(how.periods) > u64::from(u32::MAX)
        {
            return Err(ntstatus::INVALID_PARAMETER);
        }
        let ring = bytes * u64::from(how.periods);
        // Set up here too, for what is wrong with the pages to come out now.
        self.set_up_stream(0, format, bytes, ring, frames)?;
        let fifo = u32::from(self.regs.read::<u16>(self.sd + SD_FIFOS)) / frame as u32;
        if let Err(e) = port.output.open(&mut self.wire(port), format, STREAM) {
            kwarn!("HD Audio {}: output {index} does not open: {e:?}", self.function.addr);
            self.reset_stream();
            return Err(ntstatus::UNSUCCESSFUL);
        }
        let clock = Clock::new(how.rate, how.period, how.periods, fifo);
        *self.playing.lock() = Some(Playing { output: index, format, frame, period: bytes, ring, pages: frames.into(), base: 0, clock, in_memory: None });
        Ok(())
    }

    fn start(&self) -> Result<(), NtStatus> {
        let _control = self.control.lock();
        let (from, format, period, ring, pages) = {
            let playing = self.playing.lock();
            let p = playing.as_ref().ok_or(ntstatus::INVALID_DEVICE_STATE)?;
            if p.clock.running() {
                return Ok(());
            }
            (p.clock.place() * p.frame, p.format, p.period, p.ring, p.pages.clone())
        };
        let mut base = from.next_multiple_of(BLOCK) % ring;
        // Begun inside a page, the list has one entry more: with a ring of
        // as many pages as it has room for, the next page it is.
        if self.set_up_stream(base, format, period, ring, &pages).is_err() {
            base = from.next_multiple_of(PAGE_SIZE) % ring;
            self.set_up_stream(base, format, period, ring, &pages)?;
        }
        if !self.run(true) {
            self.run(false);
            return Err(ntstatus::UNSUCCESSFUL);
        }
        // From here on the device counts from `base`.
        if let Some(p) = &mut *self.playing.lock() {
            p.base = base;
            p.clock.read(base / p.frame);
            p.clock.start(time::ticks_to_ns(rdtsc()));
        }
        Ok(())
    }

    fn stop(&self) {
        let _control = self.control.lock();
        self.halt_stream();
    }

    fn close(&self) {
        let _control = self.control.lock();
        self.halt_stream();
        let Some(p) = self.playing.lock().take() else { return };
        let port = &self.ports[p.output];
        port.output.close(&mut self.wire(port));
        self.reset_stream();
    }

    fn position(&self) -> (u64, u64) {
        let mut playing = self.playing.lock();
        let Some(p) = playing.as_mut() else { return (0, time::now_100ns()) };
        let now = if p.clock.running() { self.read_position(p) } else { time::ticks_to_ns(rdtsc()) };
        (p.clock.position(now), now / 100)
    }

    fn amplifier(&self, value: i32) -> i32 {
        let _control = self.control.lock();
        let Some(output) = self.playing.lock().as_ref().map(|p| p.output) else { return 0 };
        let port = &self.ports[output];
        port.output.set_volume(&mut self.wire(port), value)
    }
}
