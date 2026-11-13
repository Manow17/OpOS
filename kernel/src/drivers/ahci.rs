//! AHCI (SATA) host controllers: ATA disks with 48-bit LBA DMA commands,
//! one command slot per port, completion by MSI. ATAPI drives (CD/DVD) are
//! detected but not driven yet.
//!
//! Before bus mastering is turned on, every implemented port is stopped (or
//! the whole controller reset), so nothing the firmware left running can
//! write into memory the kernel now owns. A command that fails or times
//! out always leaves the port stopped before the caller gets its buffer
//! back; a port that cannot be stopped is taken offline for good.

use super::block::{self, BlockDevice, Completion, IoError};
use super::dma::{self, DmaBuffer};
use super::pci::Function;
use crate::irq;
use crate::sched::Mutex;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// HBA registers.
const CAP: u64 = 0x00;
const GHC: u64 = 0x04;
const IS: u64 = 0x08;
const PI: u64 = 0x0C;
const CAP2: u64 = 0x24;
const BOHC: u64 = 0x28;
const GHC_HR: u32 = 1 << 0;
const GHC_IE: u32 = 1 << 1;
const GHC_AE: u32 = 1 << 31;
const CAP_S64A: u32 = 1 << 31;
const CAP_SSS: u32 = 1 << 27;
const CAP_SCLO: u32 = 1 << 24;
const BOHC_BOS: u32 = 1 << 0;
const BOHC_OOS: u32 = 1 << 1;
const BOHC_OOC: u32 = 1 << 3;
const BOHC_BB: u32 = 1 << 4;

// Port registers (offsets from the port base).
const P_CLB: u64 = 0x00;
const P_FB: u64 = 0x08;
const P_IS: u64 = 0x10;
const P_IE: u64 = 0x14;
const P_CMD: u64 = 0x18;
const P_TFD: u64 = 0x20;
const P_SIG: u64 = 0x24;
const P_SSTS: u64 = 0x28;
const P_SCTL: u64 = 0x2C;
const P_SERR: u64 = 0x30;
const P_CI: u64 = 0x38;

const CMD_ST: u32 = 1 << 0;
const CMD_SUD: u32 = 1 << 1;
const CMD_CLO: u32 = 1 << 3;
const CMD_FRE: u32 = 1 << 4;
const CMD_FR: u32 = 1 << 14;
const CMD_CR: u32 = 1 << 15;
const TFD_ERR: u32 = 1 << 0;
const TFD_DRQ: u32 = 1 << 3;
const TFD_BSY: u32 = 1 << 7;
/// Errors that end a command: task file, host bus fatal and data, interface
/// fatal, overflow.
const IS_ERR: u32 = (1 << 30) | (1 << 29) | (1 << 28) | (1 << 27) | (1 << 24);
/// Interrupts we take: D2H register FIS, PIO setup FIS (PIO commands such as
/// IDENTIFY end with one), and every error.
const IE_MASK: u32 = (1 << 0) | (1 << 1) | IS_ERR | (1 << 26) | (1 << 23);

const SIG_ATA: u32 = 0x0000_0101;
const SIG_ATAPI: u32 = 0xEB14_0101;

const ATA_IDENTIFY: u8 = 0xEC;
const ATA_READ_DMA_EXT: u8 = 0x25;
const ATA_WRITE_DMA_EXT: u8 = 0x35;
const ATA_FLUSH_CACHE_EXT: u8 = 0xEA;

// Per-port DMA memory: command list (1 KiB), received FISes (256 B), one
// command table with its PRDT.
const CL_OFF: usize = 0;
const FIS_OFF: usize = 1024;
const CT_OFF: usize = 4096;
const PRDT_OFF: usize = CT_OFF + 0x80;
const PRDT_MAX: usize = 64;
const MAX_BYTES: usize = 128 * 1024;
const LOW_4G: u64 = 1 << 32;

fn r32(a: u64) -> u32 {
    // SAFETY: a register in the mapped ABAR.
    unsafe { (a as *const u32).read_volatile() }
}
fn w32(a: u64, v: u32) {
    unsafe { (a as *mut u32).write_volatile(v) }
}

struct Controller {
    abar: u64,
    function: Function,
    /// The `Port` of each port number that has a disk (for the interrupt
    /// handler), or 0.
    ports: [AtomicUsize; 32],
}

struct PortMem {
    mem: DmaBuffer,
    /// Below 4 GiB, for 32-bit-only controllers (None otherwise).
    bounce: Option<DmaBuffer>,
}

/// One port with a disk: its registers, DMA memory and completion.
struct Port {
    ctrl: &'static Controller,
    regs: u64,
    index: u32,
    sclo: bool,
    dma32: bool,
    mem: Mutex<PortMem>,
    done: Completion,
    /// Set when the port could not be stopped after an error: it is never
    /// used again.
    dead: AtomicBool,
}

pub struct AhciDisk {
    port: &'static Port,
    sectors: u64,
    sector_size: u32,
    model: String,
}

fn on_interrupt(ctx: usize) {
    // SAFETY: the controller is leaked at probe time and lives forever.
    let c = unsafe { &*(ctx as *const Controller) };
    let pending = r32(c.abar + IS);
    for p in 0..32 {
        if pending & (1 << p) == 0 {
            continue;
        }
        let port = c.abar + 0x100 + p as u64 * 0x80;
        let is = r32(port + P_IS);
        w32(port + P_IS, is);
        let ptr = c.ports[p].load(Ordering::Acquire);
        if ptr != 0 {
            // SAFETY: ports are leaked when registered and never freed.
            unsafe { &*(ptr as *const Port) }.done.complete(is);
        }
    }
    w32(c.abar + IS, pending);
}

/// Stops a port's command and FIS engines (AHCI 10.1.2). True if both
/// stopped.
fn stop_port(port: u64) -> bool {
    w32(port + P_CMD, r32(port + P_CMD) & !CMD_ST);
    if !block::poll_until(500, || r32(port + P_CMD) & CMD_CR == 0) {
        return false;
    }
    w32(port + P_CMD, r32(port + P_CMD) & !CMD_FRE);
    block::poll_until(500, || r32(port + P_CMD) & CMD_FR == 0)
}

/// COMRESET: re-establishes the link (AHCI 10.4.2). True if a device is
/// back and not busy.
fn comreset(port: u64) -> bool {
    let sctl = r32(port + P_SCTL) & !0xF;
    w32(port + P_SCTL, sctl | 1);
    crate::time::busy_wait_us(2000);
    w32(port + P_SCTL, sctl);
    let linked = block::poll_until(1000, || r32(port + P_SSTS) & 0xF == 3);
    w32(port + P_SERR, u32::MAX);
    linked && block::poll_until(5000, || r32(port + P_TFD) & (TFD_BSY | TFD_DRQ) == 0)
}

/// Starts a stopped port: FIS reception first, then commands (10.3.1).
fn start_port(port: u64) -> bool {
    w32(port + P_CMD, r32(port + P_CMD) | CMD_FRE);
    if !block::poll_until(500, || r32(port + P_CMD) & CMD_FR != 0) {
        return false;
    }
    if !block::poll_until(1000, || r32(port + P_TFD) & (TFD_BSY | TFD_DRQ) == 0) {
        return false;
    }
    w32(port + P_CMD, r32(port + P_CMD) | CMD_ST);
    true
}

/// Takes the controller from the firmware (AHCI 10.6).
fn bios_handoff(abar: u64) {
    if r32(abar + CAP2) & 1 == 0 {
        return;
    }
    w32(abar + BOHC, (r32(abar + BOHC) & !BOHC_OOC) | BOHC_OOS);
    if !block::poll_until(25, || r32(abar + BOHC) & BOHC_BOS == 0)
        && !block::poll_until(2000, || r32(abar + BOHC) & (BOHC_BOS | BOHC_BB) == 0)
    {
        kwarn!("AHCI: the firmware did not release the controller; continuing");
    }
}

/// Sets up AHCI controller `f` and returns its disks.
pub fn probe(f: &Function) -> Result<Vec<Arc<AhciDisk>>, &'static str> {
    f.enable_decode();
    let (abar, _) = f.map_bar(5).ok_or("no ABAR (BAR 5)")?;
    bios_handoff(abar);
    w32(abar + GHC, r32(abar + GHC) | GHC_AE);
    let cap = r32(abar + CAP);
    let implemented = r32(abar + PI);

    // Quiesce: stop every implemented port, or reset the controller if a
    // port will not stop. Only then may the controller master the bus.
    let mut stopped = true;
    for p in (0..32).filter(|p| implemented & (1 << p) != 0) {
        let port = abar + 0x100 + p as u64 * 0x80;
        stopped &= stop_port(port);
        w32(port + P_IE, 0);
        w32(port + P_IS, u32::MAX);
        w32(port + P_SERR, u32::MAX);
    }
    if !stopped {
        w32(abar + GHC, r32(abar + GHC) | GHC_HR);
        if !block::poll_until(1000, || r32(abar + GHC) & GHC_HR == 0) {
            return Err("controller reset did not finish");
        }
        w32(abar + GHC, r32(abar + GHC) | GHC_AE);
        // CAP and PI are preserved over a reset on compliant controllers.
    }

    let ctrl: &'static Controller =
        alloc::boxed::Box::leak(alloc::boxed::Box::new(Controller { abar, function: *f, ports: [const { AtomicUsize::new(0) }; 32] }));
    let msg = irq::allocate(on_interrupt, ctrl as *const Controller as usize).ok_or("no free interrupt vector")?;
    if !f.enable_msi(msg) {
        return Err("no MSI capability");
    }
    f.set_bus_master(true);
    // Interrupts on before the first command (IDENTIFY needs them).
    w32(abar + IS, u32::MAX);
    w32(abar + GHC, r32(abar + GHC) | GHC_IE);

    let dma32 = cap & CAP_S64A == 0;
    let mut disks = Vec::new();
    for p in 0..32u32 {
        if implemented & (1 << p) == 0 {
            continue;
        }
        let port = abar + 0x100 + u64::from(p) * 0x80;
        if cap & CAP_SSS != 0 {
            // Staggered spin-up: spin this port's device up and wait for it.
            w32(port + P_CMD, r32(port + P_CMD) | CMD_SUD);
            block::poll_until(1000, || r32(port + P_SSTS) & 0xF == 3);
        }
        let ssts = r32(port + P_SSTS);
        // A device is present with an established link; any power state.
        if ssts & 0xF != 3 {
            continue;
        }
        let sig = r32(port + P_SIG);
        if sig == SIG_ATAPI {
            kprintln!("  ahci {} port {p}: ATAPI drive (not used yet)", f.addr);
            continue;
        }
        if sig != SIG_ATA {
            continue;
        }
        let mem = match init_port(port, dma32) {
            Ok(m) => m,
            Err(e) => {
                kprintln!("  ahci {} port {p}: {e}", f.addr);
                continue;
            }
        };
        let port: &'static Port = alloc::boxed::Box::leak(alloc::boxed::Box::new(Port {
            ctrl,
            regs: port,
            index: p,
            sclo: cap & CAP_SCLO != 0,
            dma32,
            mem: Mutex::new(mem),
            done: Completion::new(),
            dead: AtomicBool::new(false),
        }));
        ctrl.ports[p as usize].store(port as *const Port as usize, Ordering::Release);
        match port.identify() {
            Ok((sectors, sector_size, model)) => disks.push(Arc::new(AhciDisk { port, sectors, sector_size, model })),
            Err(e) => kprintln!("  ahci {} port {p}: IDENTIFY failed: {e:?}", f.addr),
        }
    }
    Ok(disks)
}

/// Gives a stopped port its memory and starts it.
fn init_port(port: u64, dma32: bool) -> Result<PortMem, &'static str> {
    let limit = if dma32 { LOW_4G } else { u64::MAX };
    let mem = DmaBuffer::new_below(8192, limit).ok_or("out of memory")?;
    let bounce = if dma32 { Some(DmaBuffer::new_below(MAX_BYTES, limit).ok_or("out of memory")?) } else { None };
    w32(port + P_CLB, mem.phys() as u32);
    w32(port + P_CLB + 4, (mem.phys() >> 32) as u32);
    w32(port + P_FB, (mem.phys() + FIS_OFF as u64) as u32);
    w32(port + P_FB + 4, ((mem.phys() + FIS_OFF as u64) >> 32) as u32);
    // Command header 0 points at the command table.
    let ct = mem.phys() + CT_OFF as u64;
    mem.write::<u32>(CL_OFF + 8, ct as u32);
    mem.write::<u32>(CL_OFF + 12, (ct >> 32) as u32);
    w32(port + P_SERR, u32::MAX);
    w32(port + P_IS, u32::MAX);
    w32(port + P_IE, IE_MASK);
    if !start_port(port) {
        // Do not leave the FIS engine pointing at memory we free.
        if stop_port(port) {
            w32(port + P_CLB, 0);
            w32(port + P_CLB + 4, 0);
            w32(port + P_FB, 0);
            w32(port + P_FB + 4, 0);
        } else {
            core::mem::forget(mem);
        }
        return Err("device stays busy");
    }
    Ok(PortMem { mem, bounce })
}

fn ata_string(words: &[u16]) -> String {
    let mut s = String::new();
    for w in words {
        for b in [(w >> 8) as u8, *w as u8] {
            s.push(if (0x20..0x7F).contains(&b) { b as char } else { ' ' });
        }
    }
    String::from(s.trim())
}

impl Port {
    /// Puts the port back into a usable state after an error (AHCI
    /// 6.2.2.1/6.2.2.2). On return the port's DMA has stopped either way;
    /// false means it could not be restarted.
    fn recover(&self) -> bool {
        let port = self.regs;
        w32(port + P_CMD, r32(port + P_CMD) & !CMD_ST);
        let mut ok = block::poll_until(500, || r32(port + P_CMD) & CMD_CR == 0);
        w32(port + P_SERR, u32::MAX);
        w32(port + P_IS, u32::MAX);
        w32(self.ctrl.abar + IS, 1 << self.index);
        if ok && r32(port + P_TFD) & (TFD_BSY | TFD_DRQ) != 0 {
            ok = if self.sclo {
                w32(port + P_CMD, r32(port + P_CMD) | CMD_CLO);
                block::poll_until(500, || r32(port + P_CMD) & CMD_CLO == 0) && r32(port + P_TFD) & (TFD_BSY | TFD_DRQ) == 0
            } else {
                false
            };
            if !ok {
                ok = comreset(port);
            }
        } else if !ok {
            // The command engine did not stop: reset the link.
            ok = comreset(port) && block::poll_until(500, || r32(port + P_CMD) & CMD_CR == 0);
        }
        ok && start_port(port)
    }

    /// Takes the port offline after a failure it could not recover from.
    /// If its DMA engine might still run, the whole controller loses bus
    /// mastering, so no buffer can be touched after we return.
    fn kill(&self) {
        self.dead.store(true, Ordering::Release);
        w32(self.regs + P_CMD, r32(self.regs + P_CMD) & !(CMD_ST | CMD_FRE));
        if !block::poll_until(500, || r32(self.regs + P_CMD) & (CMD_CR | CMD_FR) == 0) {
            self.ctrl.function.set_bus_master(false);
        }
        kwarn!("AHCI port {} taken offline after an unrecoverable error", self.index);
    }

    /// Issues one command in slot 0 and waits for it. `data` is (kernel
    /// address, bytes) for DMA, `write` gives its direction.
    fn command(&self, cmd: u8, lba: u64, count: u16, data: Option<(u64, usize)>, write: bool) -> Result<(), IoError> {
        if self.dead.load(Ordering::Acquire) {
            return Err(IoError::Device);
        }
        let mem = self.mem.lock();
        let port = self.regs;
        // The previous command must be over before its table is rewritten.
        if r32(port + P_CI) & 1 != 0 || !block::poll_until(1000, || r32(port + P_TFD) & (TFD_BSY | TFD_DRQ) == 0) {
            if !self.recover() {
                self.kill();
                return Err(IoError::Device);
            }
        }
        // 32-bit controllers get buffers above 4 GiB through the bounce buffer.
        let bounce = match (data, &mem.bounce) {
            (Some((virt, len)), Some(b)) => {
                let mut high = false;
                dma::segments(virt, len, |s| high |= s.phys + s.len as u64 > LOW_4G);
                if high {
                    if write {
                        // SAFETY: `len` <= MAX_BYTES bytes of the caller's buffer.
                        unsafe { core::ptr::copy_nonoverlapping(virt as *const u8, b.ptr(), len) };
                    }
                    Some((virt, len, b.ptr() as u64))
                } else {
                    None
                }
            }
            _ => None,
        };
        let target = bounce.map(|(_, len, b)| (b, len)).or(data);
        let mut prdt = 0usize;
        let mut ok = true;
        if let Some((virt, len)) = target {
            let mapped = dma::segments(virt, len, |s| {
                // PRD entries hold at most 4 MiB and an even byte count.
                if prdt >= PRDT_MAX || s.len % 2 != 0 || s.phys % 2 != 0 || (self.dma32 && s.phys + s.len as u64 > LOW_4G) {
                    ok = false;
                    return;
                }
                let o = PRDT_OFF + prdt * 16;
                mem.mem.write::<u32>(o, s.phys as u32);
                mem.mem.write::<u32>(o + 4, (s.phys >> 32) as u32);
                mem.mem.write::<u32>(o + 8, 0);
                mem.mem.write::<u32>(o + 12, (s.len as u32 - 1) | (1 << 31));
                prdt += 1;
            });
            if !mapped || !ok {
                return Err(IoError::Unaligned);
            }
        }
        // Register host-to-device FIS.
        let fis = [
            0x27u8,
            0x80,
            cmd,
            0,
            lba as u8,
            (lba >> 8) as u8,
            (lba >> 16) as u8,
            0x40, // LBA mode
            (lba >> 24) as u8,
            (lba >> 32) as u8,
            (lba >> 40) as u8,
            0,
            count as u8,
            (count >> 8) as u8,
            0,
            0,
        ];
        for (i, chunk) in fis.chunks(4).enumerate() {
            mem.mem.write::<u32>(CT_OFF + i * 4, u32::from_le_bytes(chunk.try_into().unwrap()));
        }
        // Header: FIS length 5 dwords, W for writes, PRDT length.
        let flags = 5 | if write { 1 << 6 } else { 0 } | ((prdt as u32) << 16);
        mem.mem.write::<u32>(CL_OFF, flags);
        mem.mem.write::<u32>(CL_OFF + 4, 0);

        self.done.reset();
        w32(port + P_CI, 1);
        let mut timed_out = false;
        let mut failed = false;
        while r32(port + P_CI) & 1 != 0 {
            match self.done.wait() {
                Ok(is) if is & IS_ERR != 0 => {
                    failed = true;
                    break;
                }
                Ok(_) => self.done.reset(),
                Err(_) => {
                    timed_out = r32(port + P_CI) & 1 != 0;
                    break;
                }
            }
        }
        if failed || timed_out || r32(port + P_TFD) & TFD_ERR != 0 || r32(port + P_CI) & 1 != 0 {
            // The port is stopped (and restarted if possible) before the
            // caller's buffer can be reused.
            if !self.recover() {
                self.kill();
            }
            return Err(if timed_out { IoError::Timeout } else { IoError::Device });
        }
        if let (Some((virt, len, b)), false) = (bounce, write) {
            // SAFETY: the bounce buffer holds `len` bytes read for the caller.
            unsafe { core::ptr::copy_nonoverlapping(b as *const u8, virt as *mut u8, len) };
        }
        Ok(())
    }

    fn identify(&self) -> Result<(u64, u32, String), IoError> {
        let limit = if self.dma32 { LOW_4G } else { u64::MAX };
        let buf = DmaBuffer::new_below(512, limit).ok_or(IoError::NoMemory)?;
        self.command(ATA_IDENTIFY, 0, 0, Some((buf.ptr() as u64, 512)), false)?;
        let w = |i: usize| buf.read::<u16>(i * 2);
        let words: Vec<u16> = (0..256).map(w).collect();
        if words[83] & (1 << 10) == 0 {
            return Err(IoError::Device); // no 48-bit LBA
        }
        let sectors = (0..4).fold(0u64, |a, i| a | (u64::from(words[100 + i]) << (16 * i)));
        let mut ss = 512u32;
        if words[106] & 0xC000 == 0x4000 && words[106] & (1 << 12) != 0 {
            ss = (u32::from(words[117]) | (u32::from(words[118]) << 16)).saturating_mul(2);
        }
        if !ss.is_power_of_two() || !(512..=4096).contains(&ss) || sectors == 0 {
            return Err(IoError::Device);
        }
        Ok((sectors, ss, ata_string(&words[27..47])))
    }
}

impl AhciDisk {
    fn transfer(&self, lba: u64, virt: u64, len: usize, write: bool) -> Result<(), IoError> {
        let ss = self.sector_size as usize;
        let mut done = 0;
        while done < len {
            let n = (len - done).min(MAX_BYTES);
            let cmd = if write { ATA_WRITE_DMA_EXT } else { ATA_READ_DMA_EXT };
            self.port.command(cmd, lba + (done / ss) as u64, (n / ss) as u16, Some((virt + done as u64, n)), write)?;
            done += n;
        }
        Ok(())
    }
}

impl BlockDevice for AhciDisk {
    fn describe(&self) -> String {
        format!("SATA (AHCI) {}", self.model)
    }

    fn sector_size(&self) -> u32 {
        self.sector_size
    }

    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(lba, buf.as_mut_ptr() as u64, buf.len(), false)
    }

    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(lba, buf.as_ptr() as u64, buf.len(), true)
    }

    fn flush(&self) -> Result<(), IoError> {
        self.port.command(ATA_FLUSH_CACHE_EXT, 0, 0, None, false)
    }
}

// SAFETY: the port registers are only touched under the port's mutex.
unsafe impl Send for Port {}
unsafe impl Sync for Port {}
