//! PCI and PCI Express: configuration space, enumeration, BARs, MSI and
//! MSI-X.
//!
//! Configuration space is reached through ECAM (the memory-mapped window
//! the ACPI MCFG table describes) when there is one, and through the legacy
//! 0xCF8/0xCFC ports otherwise. Enumeration starts at bus 0 and follows
//! PCI-to-PCI bridges; it only reads. The firmware has already assigned BARs;
//! OpOS keeps its assignments, and learns their sizes in a step of its own,
//! which has to write.

use crate::arch::port;
use core::arch::asm;
use crate::irq;
use crate::mm::device::Mapping;
use crate::mm::vmm::{self, Cache};
use crate::sync::{RacyCell, SpinLock};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Address {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl core::fmt::Display for Address {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:02x}:{:02x}.{}", self.bus, self.device, self.function)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    None,
    Memory { base: u64, size: u64, prefetchable: bool },
    Io { port: u16, size: u32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Function {
    pub addr: Address,
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub subclass: u8,
    pub prog_if: u8,
    pub revision: u8,
    pub header: u8,
    /// None of them before [`size_bars`].
    pub bars: [Bar; 6],
}

// ------------------------------------------------------- config access ----

struct Ecam {
    phys: u64,
    start_bus: u8,
    end_bus: u8,
}

static ECAM: RacyCell<Option<Ecam>> = RacyCell::new(None);
/// Virtual address of each bus's 1 MiB ECAM window, mapped on first use.
static BUS_WINDOWS: [AtomicU64; 256] = [const { AtomicU64::new(0) }; 256];
static LEGACY: SpinLock<()> = SpinLock::new(());
static MAP_LOCK: SpinLock<()> = SpinLock::new(());

fn ecam() -> Option<&'static Ecam> {
    // SAFETY: written once during single-threaded boot.
    unsafe { (*ECAM.get()).as_ref() }
}

/// Pointer to config register `off` of `a` through ECAM, if available.
fn ecam_ptr(a: Address, off: u16) -> Option<*mut u8> {
    let e = ecam()?;
    if a.bus < e.start_bus || a.bus > e.end_bus {
        return None;
    }
    let slot = &BUS_WINDOWS[usize::from(a.bus)];
    let mut base = slot.load(Ordering::Acquire);
    if base == 0 {
        let _g = MAP_LOCK.lock();
        base = slot.load(Ordering::Acquire);
        if base == 0 {
            // The MCFG base address is that of bus 0, even when the
            // entry starts at a later bus.
            let phys = e.phys + (u64::from(a.bus) << 20);
            base = vmm::map_mmio(phys, 1 << 20, Cache::Uncached);
            slot.store(base, Ordering::Release);
        }
    }
    let o = (u64::from(a.device) << 15) | (u64::from(a.function) << 12) | u64::from(off & 0xFFF);
    Some((base + o) as *mut u8)
}

fn legacy_addr(a: Address, off: u16) -> u32 {
    0x8000_0000 | (u32::from(a.bus) << 16) | (u32::from(a.device) << 11) | (u32::from(a.function) << 8) | u32::from(off & 0xFC)
}

// ECAM accesses go through EAX/AX: some AMD processors (family 10h)
// only handle configuration MMIO done with that register.
fn ecam_read32(p: *mut u8) -> u32 {
    let v: u32;
    // SAFETY: an aligned register in the mapped ECAM window.
    unsafe { asm!("mov eax, dword ptr [{p}]", p = in(reg) p, out("eax") v, options(nostack, preserves_flags)) };
    v
}

fn ecam_write32(p: *mut u8, v: u32) {
    // SAFETY: as above.
    unsafe { asm!("mov dword ptr [{p}], eax", p = in(reg) p, in("eax") v, options(nostack, preserves_flags)) };
}

fn ecam_write16(p: *mut u8, v: u16) {
    // SAFETY: as above.
    unsafe { asm!("mov word ptr [{p}], ax", p = in(reg) p, in("ax") v, options(nostack, preserves_flags)) };
}

pub fn read32(a: Address, off: u16) -> u32 {
    if let Some(p) = ecam_ptr(a, off & !3) {
        return ecam_read32(p);
    }
    if off >= 256 {
        return u32::MAX;
    }
    let _g = LEGACY.lock();
    // SAFETY: the PCI configuration ports.
    unsafe {
        port::outl(0xCF8, legacy_addr(a, off));
        port::inl(0xCFC)
    }
}

pub fn read16(a: Address, off: u16) -> u16 {
    (read32(a, off & !3) >> ((off & 2) * 8)) as u16
}

pub fn read8(a: Address, off: u16) -> u8 {
    (read32(a, off & !3) >> ((off & 3) * 8)) as u8
}

pub fn write32(a: Address, off: u16, v: u32) {
    if let Some(p) = ecam_ptr(a, off & !3) {
        ecam_write32(p, v);
        return;
    }
    if off >= 256 {
        return;
    }
    let _g = LEGACY.lock();
    // SAFETY: the PCI configuration ports.
    unsafe {
        port::outl(0xCF8, legacy_addr(a, off));
        port::outl(0xCFC, v);
    }
}

/// A 16-bit write that leaves the neighbouring register alone (the status
/// register next to the command register clears bits written as 1).
pub fn write16(a: Address, off: u16, v: u16) {
    if let Some(p) = ecam_ptr(a, off & !1) {
        ecam_write16(p, v);
        return;
    }
    if off >= 256 {
        return;
    }
    let _g = LEGACY.lock();
    // SAFETY: the PCI configuration ports.
    unsafe {
        port::outl(0xCF8, legacy_addr(a, off));
        port::outw(0xCFC + (off & 2), v);
    }
}

// --------------------------------------------------------- enumeration ----

const CMD_IO: u16 = 1 << 0;
const CMD_MEMORY: u16 = 1 << 1;
const CMD_BUS_MASTER: u16 = 1 << 2;
const CMD_INTX_DISABLE: u16 = 1 << 10;

static FUNCTIONS: SpinLock<Vec<Function>> = SpinLock::new(Vec::new());

/// Finds the configuration mechanism and enumerates every function.
/// Returns how many were found; writes to none. Call once, during boot.
pub fn init() -> usize {
    if let Some(t) = crate::acpi::info().and_then(|i| i.find(b"MCFG")).filter(|t| t.checksum_ok) {
        let b = crate::acpi::table_bytes(t);
        // Header (36) + 8 reserved, then 16-byte entries; segment 0 only.
        let mut o = 44;
        while o + 16 <= b.len() {
            let base = u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            let segment = u16::from_le_bytes([b[o + 8], b[o + 9]]);
            if segment == 0 && base != 0 {
                // SAFETY: single-threaded boot.
                unsafe { *ECAM.get() = Some(Ecam { phys: base, start_bus: b[o + 10], end_bus: b[o + 11] }) };
                break;
            }
            o += 16;
        }
    }
    let mut found = Vec::new();
    scan_bus(0, &mut found, 0);
    let n = found.len();
    *FUNCTIONS.lock() = found;
    n
}

/// True if configuration space is reached through ECAM.
pub fn uses_ecam() -> bool {
    ecam().is_some()
}

fn scan_bus(bus: u8, out: &mut Vec<Function>, depth: u32) {
    if depth > 32 {
        return;
    }
    for device in 0..32 {
        let a0 = Address { bus, device, function: 0 };
        if read16(a0, 0) == 0xFFFF {
            continue;
        }
        let multi = read8(a0, 0x0E) & 0x80 != 0;
        for function in 0..if multi { 8 } else { 1 } {
            let a = Address { bus, device, function };
            if read16(a, 0) == 0xFFFF {
                continue;
            }
            let f = identify(a);
            out.push(f);
            if f.header & 0x7F == 1 {
                let secondary = read8(a, 0x19);
                if secondary > bus {
                    scan_bus(secondary, out, depth + 1);
                }
            }
        }
    }
}

fn identify(a: Address) -> Function {
    let id = read32(a, 0);
    let class = read32(a, 8);
    Function {
        addr: a,
        vendor: id as u16,
        device: (id >> 16) as u16,
        class: (class >> 24) as u8,
        subclass: (class >> 16) as u8,
        prog_if: (class >> 8) as u8,
        revision: class as u8,
        header: read8(a, 0x0E),
        bars: [Bar::None; 6],
    }
}

/// Finds the BARs of every function `which` wants, for [`functions`]. This
/// writes to their configuration space, and to no other's.
pub fn size_bars(which: impl Fn(&Function) -> bool) {
    let sized: Vec<Function> = functions().into_iter().filter(which).map(|f| Function { bars: bars(&f), ..f }).collect();
    for f in FUNCTIONS.lock().iter_mut() {
        if let Some(s) = sized.iter().find(|s| s.addr == f.addr) {
            *f = *s;
        }
    }
}

fn bars(f: &Function) -> [Bar; 6] {
    let (a, mut bars) = (f.addr, [Bar::None; 6]);
    let count = match f.header & 0x7F {
        0 => 6,
        1 => 2,
        _ => 0,
    };
    // Size the BARs with decoding off, so the all-ones probe value is never
    // decoded as an address. Host bridges keep decoding (some stop routing
    // memory otherwise), and the window is kept short: interrupts are off
    // and no CPU can print to the framebuffer meanwhile (the print lock).
    let host_bridge = f.class == 0x06 && f.subclass == 0x00;
    let _quiet = crate::log::lock();
    let cmd = read16(a, 4);
    if !host_bridge {
        write16(a, 4, cmd & !(CMD_IO | CMD_MEMORY));
    }
    let mut i = 0;
    while i < count {
        let off = 0x10 + 4 * i as u16;
        let v = read32(a, off);
        if v & 1 == 1 {
            write32(a, off, u32::MAX);
            let mask = read32(a, off) & !3;
            write32(a, off, v);
            let size = (!mask).wrapping_add(1) & 0xFFFF;
            if mask != 0 && v & !3 != 0 {
                bars[i] = Bar::Io { port: (v & !3) as u16, size };
            }
            i += 1;
        } else {
            let wide = (v >> 1) & 3 == 2;
            write32(a, off, u32::MAX);
            let lo = read32(a, off) & !0xF;
            write32(a, off, v);
            // The size is the lowest bit that sticks. From 4 GiB on that bit
            // is in the upper half, and nothing of the lower half sticks.
            let (base, mask) = if wide && i + 1 < count {
                let hi = read32(a, off + 4);
                write32(a, off + 4, u32::MAX);
                let mhi = read32(a, off + 4);
                write32(a, off + 4, hi);
                ((u64::from(hi) << 32) | u64::from(v & !0xF), (u64::from(mhi) << 32) | u64::from(lo))
            } else {
                (u64::from(v & !0xF), if lo == 0 { 0 } else { u64::from(lo) | 0xFFFF_FFFF_0000_0000 })
            };
            let size = (!mask).wrapping_add(1);
            if mask != 0 && base != 0 {
                bars[i] = Bar::Memory { base, size, prefetchable: v & 8 != 0 };
            }
            i += if wide { 2 } else { 1 };
        }
    }
    if !host_bridge {
        write16(a, 4, cmd);
    }
    bars
}

/// Every function found by [`init`].
pub fn functions() -> Vec<Function> {
    FUNCTIONS.lock().clone()
}

/// Functions of the given class and subclass.
pub fn find_class(class: u8, subclass: u8) -> Vec<Function> {
    FUNCTIONS.lock().iter().filter(|f| f.class == class && f.subclass == subclass).copied().collect()
}

// ------------------------------------------------------------ function ----

impl Function {
    pub fn read32(&self, off: u16) -> u32 {
        read32(self.addr, off)
    }

    pub fn read16(&self, off: u16) -> u16 {
        read16(self.addr, off)
    }

    pub fn read8(&self, off: u16) -> u8 {
        read8(self.addr, off)
    }

    pub fn write32(&self, off: u16, v: u32) {
        write32(self.addr, off, v)
    }

    pub fn write16(&self, off: u16, v: u16) {
        write16(self.addr, off, v)
    }

    /// Turns on memory (and I/O) decoding and turns off the legacy INTx
    /// line (OpOS uses MSI or MSI-X). Bus mastering stays as it is: drivers
    /// turn it on with [`set_bus_master`](Self::set_bus_master) once the
    /// device has been stopped or reset.
    pub fn enable_decode(&self) {
        let cmd = self.read16(4);
        let io = if self.bars.iter().any(|b| matches!(b, Bar::Io { .. })) { CMD_IO } else { 0 };
        self.write16(4, cmd | CMD_MEMORY | CMD_INTX_DISABLE | io);
    }

    /// Allows (or forbids) the device to do DMA.
    pub fn set_bus_master(&self, on: bool) {
        let cmd = self.read16(4);
        self.write16(4, if on { cmd | CMD_BUS_MASTER } else { cmd & !CMD_BUS_MASTER });
        // Read back so the write has reached the device.
        let _ = self.read16(4);
    }

    /// Offsets of the capabilities with `id` in the standard list.
    pub fn capabilities(&self, id: u8) -> Vec<u16> {
        let mut out = Vec::new();
        if self.read16(6) & (1 << 4) == 0 {
            return out;
        }
        let mut off = u16::from(self.read8(0x34) & !3);
        let mut guard = 0;
        while off >= 0x40 && guard < 48 {
            if self.read8(off) == id {
                out.push(off);
            }
            off = u16::from(self.read8(off + 1) & !3);
            guard += 1;
        }
        out
    }

    pub fn capability(&self, id: u8) -> Option<u16> {
        self.capabilities(id).first().copied()
    }

    /// Maps memory BAR `i` (uncached) for good and returns its virtual
    /// address and size.
    pub fn map_bar(&self, i: usize) -> Option<(u64, u64)> {
        match *self.bars.get(i)? {
            // In small pages this one would take megabytes of page tables.
            Bar::Memory { base, size, .. } if size >= 1 << 30 => Some((Mapping::new(base, size, Cache::Uncached)?.keep(), size)),
            Bar::Memory { base, size, .. } => Some((vmm::map_mmio(base, size, Cache::Uncached), size)),
            _ => None,
        }
    }

    /// Maps `len` bytes of memory BAR `i` from `offset` on, until the
    /// mapping is dropped. None if they are not all in the BAR, or memory for
    /// page tables is short. Only memory without side effects may be anything
    /// but uncached.
    pub fn map_bar_part(&self, i: usize, offset: u64, len: u64, cache: Cache) -> Option<Mapping> {
        match *self.bars.get(i)? {
            Bar::Memory { base, size, .. } if offset.checked_add(len).is_some_and(|end| end <= size) => Mapping::new(base + offset, len, cache),
            _ => None,
        }
    }

    /// Routes the function's interrupt to `msg` through MSI (one vector).
    pub fn enable_msi(&self, msg: irq::Message) -> bool {
        let Some(c) = self.capability(0x05) else { return false };
        let ctrl = self.read16(c + 2);
        self.write32(c + 4, msg.address as u32);
        if ctrl & (1 << 7) != 0 {
            self.write32(c + 8, (msg.address >> 32) as u32);
            self.write16(c + 12, msg.data as u16);
        } else {
            self.write16(c + 8, msg.data as u16);
        }
        // One message (MME = 0), enabled.
        self.write16(c + 2, (ctrl & !(7 << 4)) | 1);
        true
    }

    /// The function's MSI-X table, if it has one, with every entry masked
    /// (and MSI turned off: the two must never be on together).
    pub fn msix(&self) -> Option<MsiX> {
        let c = self.capability(0x11)?;
        let ctrl = self.read16(c + 2);
        let table = self.read32(c + 4);
        let bir = (table & 7) as usize;
        let (base, size) = self.map_bar(bir)?;
        let entries = usize::from(ctrl & 0x7FF) + 1;
        let offset = u64::from(table & !7);
        if offset + entries as u64 * 16 > size {
            return None;
        }
        if let Some(m) = self.capability(0x05) {
            let mc = self.read16(m + 2);
            self.write16(m + 2, mc & !1);
        }
        self.write16(c + 2, (ctrl & !(1 << 15)) | (1 << 14)); // function mask
        let t = MsiX { function: *self, cap: c, table: base + offset, entries };
        for i in 0..entries {
            // SAFETY: vector control of entry `i` in the mapped table.
            unsafe { ((t.table + i as u64 * 16 + 12) as *mut u32).write_volatile(1) };
        }
        Some(t)
    }
}

/// An MSI-X table.
pub struct MsiX {
    function: Function,
    cap: u16,
    table: u64,
    pub entries: usize,
}

impl MsiX {
    /// Points entry `i` at `msg` and unmasks it. False if there is no
    /// entry `i`.
    pub fn set(&self, i: usize, msg: irq::Message) -> bool {
        if i >= self.entries {
            return false;
        }
        let e = (self.table + i as u64 * 16) as *mut u32;
        // SAFETY: entry `i` of the mapped table.
        unsafe {
            e.add(3).write_volatile(1); // masked while it changes
            e.write_volatile(msg.address as u32);
            e.add(1).write_volatile((msg.address >> 32) as u32);
            e.add(2).write_volatile(msg.data);
            e.add(3).write_volatile(0);
        }
        true
    }

    /// Enables MSI-X: first with the function masked, then unmasked, so only
    /// entries programmed with [`set`](Self::set) ever fire.
    pub fn enable(&self) {
        let ctrl = self.function.read16(self.cap + 2);
        self.function.write16(self.cap + 2, ctrl | (1 << 15) | (1 << 14));
        self.function.write16(self.cap + 2, (ctrl | (1 << 15)) & !(1 << 14));
    }

    /// Turns MSI-X off again (after a failed set-up).
    pub fn disable(&self) {
        let ctrl = self.function.read16(self.cap + 2);
        self.function.write16(self.cap + 2, (ctrl & !(1 << 15)) | (1 << 14));
    }
}

/// A short name for a class/subclass, for logs.
pub fn class_name(class: u8, subclass: u8) -> &'static str {
    match (class, subclass) {
        (0x01, 0x00) => "SCSI storage",
        (0x01, 0x01) => "IDE controller",
        (0x01, 0x06) => "SATA controller",
        (0x01, 0x08) => "NVM Express",
        (0x01, _) => "storage controller",
        (0x02, _) => "network controller",
        (0x03, _) => "display controller",
        (0x04, _) => "multimedia controller",
        (0x06, 0x00) => "host bridge",
        (0x06, 0x01) => "ISA bridge",
        (0x06, 0x04) => "PCI bridge",
        (0x06, _) => "bridge",
        (0x0C, 0x03) => "USB controller",
        (0x0C, 0x05) => "SMBus controller",
        (0x0C, _) => "serial bus controller",
        _ => "device",
    }
}
