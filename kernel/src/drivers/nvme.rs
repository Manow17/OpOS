//! NVM Express controllers: the admin queue (polled, used during set-up),
//! one I/O queue pair with completion by MSI-X, and every active namespace
//! as a disk.
//!
//! A command that times out resets the controller (which ends every
//! outstanding command) and turns its bus mastering off before the caller
//! gets its buffer back; the controller's disks are offline from then on.

use super::block::{self, BlockDevice, Completion, IoError};
use super::dma::DmaBuffer;
use super::pci::Function;
use crate::irq;
use crate::mm::{PAGE_SIZE, vmm};
use crate::sched::Mutex;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};

const REG_CAP: u64 = 0x00;
const REG_VS: u64 = 0x08;
const REG_CC: u64 = 0x14;
const REG_CSTS: u64 = 0x1C;
const REG_AQA: u64 = 0x24;
const REG_ASQ: u64 = 0x28;
const REG_ACQ: u64 = 0x30;

const ADMIN_CREATE_SQ: u8 = 0x01;
const ADMIN_CREATE_CQ: u8 = 0x05;
const ADMIN_IDENTIFY: u8 = 0x06;
const IO_FLUSH: u8 = 0x00;
const IO_WRITE: u8 = 0x01;
const IO_READ: u8 = 0x02;

const ADMIN_ENTRIES: u16 = 16;
const IO_ENTRIES: u16 = 64;
/// Largest transfer per command: the PRP list page holds 512 entries.
const MAX_BYTES: usize = 256 * 1024;

fn r32(a: u64) -> u32 {
    // SAFETY: a register in the mapped BAR.
    unsafe { (a as *const u32).read_volatile() }
}
fn w32(a: u64, v: u32) {
    unsafe { (a as *mut u32).write_volatile(v) }
}
fn r64(a: u64) -> u64 {
    u64::from(r32(a)) | (u64::from(r32(a + 4)) << 32)
}
fn w64(a: u64, v: u64) {
    w32(a, v as u32);
    w32(a + 4, (v >> 32) as u32);
}

/// A submission/completion queue pair.
struct QueuePair {
    sq: DmaBuffer,
    cq: DmaBuffer,
    entries: u16,
    sq_tail: u16,
    cq_head: u16,
    phase: bool,
    sq_doorbell: u64,
    cq_doorbell: u64,
    next_cid: u16,
}

impl QueuePair {
    fn new(regs: u64, qid: u16, entries: u16, stride: u64) -> Option<Self> {
        Some(Self {
            sq: DmaBuffer::new(usize::from(entries) * 64)?,
            cq: DmaBuffer::new(usize::from(entries) * 16)?,
            entries,
            sq_tail: 0,
            cq_head: 0,
            phase: true,
            sq_doorbell: regs + 0x1000 + u64::from(2 * qid) * stride,
            cq_doorbell: regs + 0x1000 + u64::from(2 * qid + 1) * stride,
            next_cid: 0,
        })
    }

    /// Queues a 64-byte command (CID filled in) and rings the doorbell.
    fn submit(&mut self, mut cmd: [u32; 16]) -> u16 {
        let cid = self.next_cid;
        self.next_cid = self.next_cid.wrapping_add(1);
        cmd[0] = (cmd[0] & 0xFFFF) | (u32::from(cid) << 16);
        let o = usize::from(self.sq_tail) * 64;
        for (i, w) in cmd.iter().enumerate() {
            self.sq.write::<u32>(o + i * 4, *w);
        }
        self.sq_tail = (self.sq_tail + 1) % self.entries;
        fence(Ordering::SeqCst);
        w32(self.sq_doorbell, u32::from(self.sq_tail));
        cid
    }

    /// Takes the next completion if there is one: (CID, status).
    fn reap(&mut self) -> Option<(u16, u16)> {
        let o = usize::from(self.cq_head) * 16;
        let dw3 = self.cq.read::<u32>(o + 12);
        if (dw3 >> 16) & 1 != u32::from(self.phase) {
            return None;
        }
        fence(Ordering::SeqCst);
        self.cq_head += 1;
        if self.cq_head == self.entries {
            self.cq_head = 0;
            self.phase = !self.phase;
        }
        w32(self.cq_doorbell, u32::from(self.cq_head));
        Some((dw3 as u16, (dw3 >> 17) as u16))
    }
}

struct Controller {
    regs: u64,
    function: Function,
    timeout_ms: u64,
    /// Largest transfer per command (MDTS, at most MAX_BYTES).
    max_bytes: AtomicUsize,
    admin: Mutex<QueuePair>,
    io: Mutex<(QueuePair, DmaBuffer)>,
    done: Completion,
    /// Set after a timeout: the controller was reset and is not used again.
    dead: AtomicBool,
}

#[derive(Debug)]
enum AdminError {
    Failed,
    TimedOut,
}

pub struct NvmeDisk {
    ctrl: &'static Controller,
    nsid: u32,
    sectors: u64,
    sector_size: u32,
    model: String,
}

fn on_interrupt(ctx: usize) {
    // SAFETY: controllers are leaked at probe time and live forever.
    let c = unsafe { &*(ctx as *const Controller) };
    c.done.complete(0);
}

fn command(opcode: u8, nsid: u32, prp1: u64, prp2: u64, cdw10: u32, cdw11: u32, cdw12: u32) -> [u32; 16] {
    let mut c = [0u32; 16];
    c[0] = u32::from(opcode);
    c[1] = nsid;
    c[6] = prp1 as u32;
    c[7] = (prp1 >> 32) as u32;
    c[8] = prp2 as u32;
    c[9] = (prp2 >> 32) as u32;
    c[10] = cdw10;
    c[11] = cdw11;
    c[12] = cdw12;
    c
}

/// Disables the controller (ending all its commands) and stops its DMA.
fn shut_down(regs: u64, f: &Function, timeout_ms: u64) {
    w32(regs + REG_CC, r32(regs + REG_CC) & !1);
    block::poll_until(timeout_ms, || r32(regs + REG_CSTS) & 1 == 0);
    f.set_bus_master(false);
}

impl Controller {
    /// Runs an admin command, polling for its completion. On a timeout the
    /// controller is shut down, so the command's buffers may be freed.
    fn admin(&self, cmd: [u32; 16]) -> Result<(), AdminError> {
        let mut q = self.admin.lock();
        let cid = q.submit(cmd);
        let mut result = Err(AdminError::TimedOut);
        block::poll_until(5000, || match q.reap() {
            Some((c, status)) if c == cid => {
                result = if status & 0x7FFF == 0 { Ok(()) } else { Err(AdminError::Failed) };
                true
            }
            _ => false,
        });
        if matches!(result, Err(AdminError::TimedOut)) {
            shut_down(self.regs, &self.function, self.timeout_ms);
            self.dead.store(true, Ordering::Release);
        }
        result
    }
}

/// Sets up NVMe controller `f`; returns its namespaces as disks.
pub fn probe(f: &Function) -> Result<Vec<Arc<NvmeDisk>>, &'static str> {
    f.enable_decode();
    let (regs, _) = f.map_bar(0).ok_or("no BAR 0")?;
    let cap = r64(regs + REG_CAP);
    let stride = 4u64 << ((cap >> 32) & 0xF);
    let timeout_ms = ((cap >> 24) & 0xFF).max(1) * 500;
    if (cap >> 48) & 0xF > 0 {
        return Err("controller does not support 4 KiB pages");
    }

    // Disable, set up the admin queues, enable.
    w32(regs + REG_CC, r32(regs + REG_CC) & !1);
    if !block::poll_until(timeout_ms, || r32(regs + REG_CSTS) & 1 == 0) {
        return Err("controller did not stop");
    }
    // Disabled now: nothing the firmware started can still run.
    f.set_bus_master(true);
    let admin = QueuePair::new(regs, 0, ADMIN_ENTRIES, stride).ok_or("out of memory")?;
    w32(regs + REG_AQA, (u32::from(ADMIN_ENTRIES - 1) << 16) | u32::from(ADMIN_ENTRIES - 1));
    w64(regs + REG_ASQ, admin.sq.phys());
    w64(regs + REG_ACQ, admin.cq.phys());
    // NVM command set, 4 KiB pages, round robin, 64-byte SQ and 16-byte CQ entries.
    w32(regs + REG_CC, (6 << 16) | (4 << 20) | 1);
    if !block::poll_until(timeout_ms, || r32(regs + REG_CSTS) & 3 != 0) || r32(regs + REG_CSTS) & 2 != 0 {
        shut_down(regs, f, timeout_ms);
        return Err("controller did not become ready");
    }

    let depth = ((cap & 0xFFFF) + 1).clamp(2, u64::from(IO_ENTRIES)) as u16;
    let io = QueuePair::new(regs, 1, depth, stride).ok_or("out of memory")?;
    let prp_list = DmaBuffer::new(PAGE_SIZE as usize).ok_or("out of memory")?;
    let ctrl: &'static Controller = alloc::boxed::Box::leak(alloc::boxed::Box::new(Controller {
        regs,
        function: *f,
        timeout_ms,
        max_bytes: AtomicUsize::new(MAX_BYTES),
        admin: Mutex::new(admin),
        io: Mutex::new((io, prp_list)),
        done: Completion::new(),
        dead: AtomicBool::new(false),
    }));
    let admin_err = |e: AdminError| match e {
        AdminError::Failed => "an admin command failed",
        AdminError::TimedOut => "an admin command timed out (controller shut down)",
    };

    // Identify the controller: model, transfer limit, namespace count.
    let id = DmaBuffer::new(4096).ok_or("out of memory")?;
    ctrl.admin(command(ADMIN_IDENTIFY, 0, id.phys(), 0, 1, 0, 0)).map_err(admin_err)?;
    let model = String::from(core::str::from_utf8(&id.as_slice()[24..64]).unwrap_or("?").trim());
    let mdts = u32::from(id.read::<u8>(77));
    let max_bytes = if mdts == 0 { MAX_BYTES } else { (PAGE_SIZE as usize).checked_shl(mdts).unwrap_or(usize::MAX).min(MAX_BYTES) };
    ctrl.max_bytes.store(max_bytes, Ordering::Relaxed);
    let nn = id.read::<u32>(516);

    // Interrupts for the I/O completion queue: MSI-X entry 1 (entry 0 if the
    // table has only one; the admin queue is polled).
    let msix = f.msix().ok_or("no MSI-X")?;
    let msg = irq::allocate(on_interrupt, ctrl as *const Controller as usize).ok_or("no free interrupt vector")?;
    let iv: u16 = if msix.entries > 1 { 1 } else { 0 };
    msix.set(usize::from(iv), msg);
    msix.enable();
    {
        let io = ctrl.io.lock();
        let q = &io.0;
        let size = u32::from(q.entries - 1) << 16;
        // Completion queue 1: physically contiguous, interrupts on, vector iv.
        ctrl.admin(command(ADMIN_CREATE_CQ, 0, q.cq.phys(), 0, size | 1, (u32::from(iv) << 16) | 0b11, 0)).map_err(admin_err)?;
        // Submission queue 1 on completion queue 1.
        ctrl.admin(command(ADMIN_CREATE_SQ, 0, q.sq.phys(), 0, size | 1, (1 << 16) | 1, 0)).map_err(admin_err)?;
    }

    // Active namespaces: the CNS 02h list (NVMe 1.1+), else 1..=NN.
    let list = DmaBuffer::new(4096).ok_or("out of memory")?;
    let mut nsids = Vec::new();
    let has_list = r32(regs + REG_VS) >= 0x0001_0100;
    match if has_list { ctrl.admin(command(ADMIN_IDENTIFY, 0, list.phys(), 0, 2, 0, 0)) } else { Err(AdminError::Failed) } {
        Ok(()) => nsids.extend((0..1024).map(|i| list.read::<u32>(i * 4)).take_while(|&n| n != 0)),
        Err(AdminError::TimedOut) => return Err(admin_err(AdminError::TimedOut)),
        Err(AdminError::Failed) => nsids.extend(1..=nn.min(1024)),
    }
    let mut disks = Vec::new();
    for nsid in nsids {
        let ns = DmaBuffer::new(4096).ok_or("out of memory")?;
        match ctrl.admin(command(ADMIN_IDENTIFY, nsid, ns.phys(), 0, 0, 0, 0)) {
            Ok(()) => {}
            Err(AdminError::Failed) => continue,
            Err(e) => return Err(admin_err(e)),
        }
        let size = ns.read::<u64>(0);
        let flbas = ns.read::<u8>(26);
        let nlbaf = ns.read::<u8>(25);
        let mut format = usize::from(flbas & 0xF);
        if nlbaf >= 16 {
            format |= usize::from((flbas >> 5) & 0x3) << 4;
        }
        if format > usize::from(nlbaf) {
            continue;
        }
        let lbaf = ns.read::<u32>(128 + format * 4);
        let (ms, lbads) = (lbaf & 0xFFFF, (lbaf >> 16) & 0xFF);
        if ms != 0 {
            kwarn!("NVMe namespace {nsid}: formats with {ms}-byte metadata are not supported; skipped");
            continue;
        }
        if size == 0 || !(9..=12).contains(&lbads) {
            continue;
        }
        disks.push(Arc::new(NvmeDisk { ctrl, nsid, sectors: size, sector_size: 1 << lbads, model: model.clone() }));
    }
    Ok(disks)
}

impl NvmeDisk {
    fn io(&self, opcode: u8, lba: u64, data: Option<(u64, usize)>) -> Result<(), IoError> {
        if self.ctrl.dead.load(Ordering::Acquire) {
            return Err(IoError::Device);
        }
        let mut guard = self.ctrl.io.lock();
        let (q, prp_list) = &mut *guard;
        let (mut prp1, mut prp2, mut blocks) = (0, 0, 0u32);
        if let Some((virt, len)) = data {
            if virt % 4 != 0 {
                return Err(IoError::Unaligned);
            }
            let page = |v: u64| vmm::translate(v).map(|t| t.phys).ok_or(IoError::Unaligned);
            prp1 = page(virt)?;
            let first = (PAGE_SIZE - virt % PAGE_SIZE) as usize;
            if len > first {
                let rest = (len - first).div_ceil(PAGE_SIZE as usize);
                let second = virt - virt % PAGE_SIZE + PAGE_SIZE;
                if rest == 1 {
                    prp2 = page(second)?;
                } else {
                    for i in 0..rest {
                        prp_list.write::<u64>(i * 8, page(second + i as u64 * PAGE_SIZE)?);
                    }
                    prp2 = prp_list.phys();
                }
            }
            blocks = (len / self.sector_size as usize) as u32 - 1;
        }
        self.ctrl.done.reset();
        let cid = q.submit(command(opcode, self.nsid, prp1, prp2, lba as u32, (lba >> 32) as u32, blocks));
        loop {
            match q.reap() {
                Some((c, status)) if c == cid => {
                    return if status & 0x7FFF == 0 { Ok(()) } else { Err(IoError::Device) };
                }
                Some(_) => continue, // a stale completion
                None => {
                    if self.ctrl.done.wait().is_err() {
                        if let Some((c, status)) = q.reap().filter(|&(c, _)| c == cid) {
                            let _ = c;
                            return if status & 0x7FFF == 0 { Ok(()) } else { Err(IoError::Device) };
                        }
                        // Reset the controller before the buffer can be reused.
                        shut_down(self.ctrl.regs, &self.ctrl.function, self.ctrl.timeout_ms);
                        self.ctrl.dead.store(true, Ordering::Release);
                        kwarn!("NVMe controller reset after a timed-out command; its disks are offline");
                        return Err(IoError::Timeout);
                    }
                    self.ctrl.done.reset();
                }
            }
        }
    }

    fn transfer(&self, opcode: u8, lba: u64, virt: u64, len: usize) -> Result<(), IoError> {
        let ss = self.sector_size as usize;
        let mut done = 0;
        while done < len {
            let n = (len - done).min(self.ctrl.max_bytes.load(Ordering::Relaxed));
            self.io(opcode, lba + (done / ss) as u64, Some((virt + done as u64, n)))?;
            done += n;
        }
        Ok(())
    }
}

impl BlockDevice for NvmeDisk {
    fn describe(&self) -> String {
        format!("NVMe {} namespace {}", self.model, self.nsid)
    }

    fn sector_size(&self) -> u32 {
        self.sector_size
    }

    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(IO_READ, lba, buf.as_mut_ptr() as u64, buf.len())
    }

    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(IO_WRITE, lba, buf.as_ptr() as u64, buf.len())
    }

    fn flush(&self) -> Result<(), IoError> {
        self.io(IO_FLUSH, 0, None)
    }
}

// SAFETY: the registers and queues are only touched under the mutexes.
unsafe impl Send for Controller {}
unsafe impl Sync for Controller {}
