//! USB mass storage: the bulk-only transport (USB Mass Storage Class
//! Bulk-Only Transport 1.0) carrying SCSI commands ([`scsi`]). Each
//! logical unit that is a disk becomes a block device, and its volumes are
//! mounted as any other disk's are.
//!
//! * **Commands.** Each is three bulk transfers: the 31-byte command block
//!   wrapper (CBW) on the bulk OUT pipe, the data (if any) on the pipe of
//!   its direction, and the 13-byte command status wrapper (CSW) on the
//!   bulk IN pipe. One command runs at a time per device. Data goes
//!   through a bounce buffer below the controller's DMA limit, so one
//!   command moves at most [`MAX_TRANSFER`] bytes.
//! * **Errors**, as the transport prescribes: a data stage the device
//!   stalls is cleared and the CSW read anyway; a stalled CSW is cleared
//!   and read once more. Anything else (a CBW not taken, a CSW that is not
//!   valid or not meaningful, a phase error, a timeout) gets the reset
//!   recovery: the class's Bulk-Only Mass Storage Reset, then both pipes
//!   cleared on both sides. A command that failed (CHECK CONDITION) is
//!   followed by REQUEST SENSE, whose answer decides: UNIT ATTENTION is
//!   tried again, NOT READY while the unit becomes ready waited for, an
//!   address past the end is `OutOfRange`, the rest a device error.
//! * **Units.** GET MAX LUN, then for each unit INQUIRY (direct-access and
//!   RBC units only), TEST UNIT READY until it is ready (10 s at most), and
//!   READ CAPACITY (10), or (16) for units too large for it.
//! * **Unplugging.** A unit's disk fails every request from then on, at
//!   once, and its volumes leave the list (handles still open on them
//!   fail). When the same unit comes back (vendor, product, serial number,
//!   unit number and size) a new disk object takes the old one's number
//!   and its volumes are mounted again; the old object stays dead, so a
//!   handle from before can never write through a file system's stale
//!   state.

use super::scsi::{self, Capacity, Cdb, Inquiry, Sense};
use super::{Device, Info, Interface, Role, Setup, UsbError};
use crate::drivers::block::{self, BlockDevice, IoError};
use crate::drivers::dma::DmaBuffer;
use crate::sched::{self, Mutex};
use crate::sync::SpinLock;
use crate::{arch::cpu, time};
use alloc::format;
use core::mem::ManuallyDrop;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

/// Interface subclass and protocol the driver takes: SCSI commands over
/// the bulk-only transport. (USB Attached SCSI, protocol 62h, is left
/// alone.)
pub const SUBCLASS_SCSI: u8 = 0x06;
pub const PROTOCOL_BULK_ONLY: u8 = 0x50;

// Class requests.
const REQUEST_RESET: u8 = 0xFF;
const REQUEST_GET_MAX_LUN: u8 = 0xFE;

pub const CBW_SIGNATURE: u32 = 0x4342_5355;
pub const CSW_SIGNATURE: u32 = 0x5342_5355;
const CBW_LEN: usize = 31;
const CSW_LEN: usize = 13;
/// Where the CSW lands in the wrapper page.
const CSW_OFFSET: usize = 512;

/// Most data bytes one command moves (the bounce buffer).
pub const MAX_TRANSFER: usize = 128 * 1024;
/// How long the device may take to take a CBW.
const CBW_TIMEOUT_MS: u64 = 5_000;
/// How long a unit may take to become ready when it is found.
const READY_TIMEOUT_MS: u64 = 10_000;

/// The data stage of a command.
pub enum Data<'a> {
    None,
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

impl Data<'_> {
    pub fn len(&self) -> usize {
        match self {
            Data::None => 0,
            Data::In(b) => b.len(),
            Data::Out(b) => b.len(),
        }
    }

    fn reborrow(&mut self) -> Data<'_> {
        match self {
            Data::None => Data::None,
            Data::In(b) => Data::In(&mut **b),
            Data::Out(b) => Data::Out(*b),
        }
    }
}

/// What a command's CSW said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// 0: passed, 1: failed (phase errors are recovered from and returned
    /// as an error).
    pub status: u8,
    /// Data bytes the device did not move (dCSWDataResidue).
    pub residue: u32,
    /// Data bytes that went over the bus.
    pub moved: usize,
}

/// A SCSI command's result: good, or CHECK CONDITION with its sense data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Good { moved: usize, residue: u32 },
    Check(Sense),
}

/// The bulk-only transport of one interface.
pub struct Transport {
    pub dev: Arc<Device>,
    pub interface: u8,
    /// The bulk pipes (DCIs).
    pub bulk_in: u8,
    pub bulk_out: u8,
    pub max_lun: u8,
    /// Never freed when the device is [stuck](Device::stuck): the
    /// controller may still move data into the bounce buffers.
    io: ManuallyDrop<Mutex<Io>>,
    /// Commands sent, and reset recoveries done.
    pub commands: AtomicU64,
    pub recoveries: AtomicUsize,
}

struct Io {
    tag: u32,
    /// The data bounce buffer.
    data: DmaBuffer,
    /// The CBW at 0, the CSW at [`CSW_OFFSET`].
    wrap: DmaBuffer,
}

impl Drop for Transport {
    fn drop(&mut self) {
        if !self.dev.stuck.load(Ordering::Acquire) {
            // SAFETY: dropped once, here; the transport is going away.
            unsafe { ManuallyDrop::drop(&mut self.io) };
        }
    }
}

impl Transport {
    fn new(dev: Arc<Device>, interface: u8, bulk_in: u8, bulk_out: u8, max_lun: u8) -> Result<Transport, UsbError> {
        let limit = dev.ctrl.dma_limit();
        let data = DmaBuffer::new_below(MAX_TRANSFER, limit).ok_or(UsbError::NoMemory)?;
        let wrap = DmaBuffer::new_below(4096, limit).ok_or(UsbError::NoMemory)?;
        Ok(Transport {
            dev,
            interface,
            bulk_in,
            bulk_out,
            max_lun,
            io: ManuallyDrop::new(Mutex::new(Io { tag: 0, data, wrap })),
            commands: AtomicU64::new(0),
            recoveries: AtomicUsize::new(0),
        })
    }

    /// Sends command `cdb` (1-16 bytes) to unit `lun` with its data stage
    /// and returns what the CSW says. Errors of the transport have been
    /// recovered from (reset recovery) when this returns.
    pub fn command(&self, lun: u8, cdb: &[u8], data: Data<'_>) -> Result<Outcome, UsbError> {
        self.command_signed(lun, cdb, data, CBW_SIGNATURE)
    }

    /// [`command`](Self::command) with the CBW's signature given (the
    /// self-test sends one that is not valid).
    pub fn command_signed(&self, lun: u8, cdb: &[u8], mut data: Data<'_>, signature: u32) -> Result<Outcome, UsbError> {
        let len = data.len();
        if cdb.is_empty() || cdb.len() > 16 || len > MAX_TRANSFER || lun > 15 {
            return Err(UsbError::TooLong);
        }
        let input = matches!(data, Data::In(_));
        let mut io = self.io.lock();
        if self.dev.gone.load(Ordering::Acquire) {
            return Err(UsbError::Gone);
        }
        io.tag = io.tag.wrapping_add(1);
        let tag = io.tag;
        let mut cbw = [0u8; CBW_LEN];
        cbw[0..4].copy_from_slice(&signature.to_le_bytes());
        cbw[4..8].copy_from_slice(&tag.to_le_bytes());
        cbw[8..12].copy_from_slice(&(len as u32).to_le_bytes());
        cbw[12] = if input { 0x80 } else { 0 };
        cbw[13] = lun;
        cbw[14] = cdb.len() as u8;
        cbw[15..15 + cdb.len()].copy_from_slice(cdb);
        let w = io.wrap.ptr();
        // SAFETY: both ranges lie in the wrapper page, which only this
        // command uses (the I/O lock) and the controller does not touch
        // between commands.
        unsafe {
            core::ptr::copy_nonoverlapping(cbw.as_ptr(), w, CBW_LEN);
            core::ptr::write_bytes(w.add(CSW_OFFSET), 0, CSW_LEN);
        }
        if let Data::Out(b) = &data {
            // SAFETY: `len` <= MAX_TRANSFER, the bounce buffer's size.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), io.data.ptr(), len) };
        }
        self.commands.fetch_add(1, Ordering::Relaxed);
        match self.exchange(&io, len, input, tag) {
            Ok(o) => {
                if let Data::In(b) = data.reborrow() {
                    let n = o.moved.min(len);
                    // SAFETY: `n` <= len <= the bounce buffer's size; the
                    // controller is done with it.
                    unsafe { core::ptr::copy_nonoverlapping(io.data.ptr(), b.as_mut_ptr(), n) };
                }
                Ok(o)
            }
            Err(e) => {
                if self.dev.gone.load(Ordering::Acquire) {
                    return Err(UsbError::Gone);
                }
                kwarn!("USB slot {}: mass storage command {:#04x}: {e:?}; reset recovery", self.dev.slot, cdb[0]);
                if let Err(r) = self.recover() {
                    kwarn!("USB slot {}: reset recovery failed: {r:?}", self.dev.slot);
                }
                Err(e)
            }
        }
    }

    /// The three stages of one command (the CBW is in place).
    fn exchange(&self, io: &Io, len: usize, input: bool, tag: u32) -> Result<Outcome, UsbError> {
        if self.dev.bulk(self.bulk_out, io.wrap.phys(), CBW_LEN, CBW_TIMEOUT_MS)? != CBW_LEN {
            return Err(UsbError::Protocol);
        }
        let mut moved = 0;
        let mut stalled = None;
        if len > 0 {
            let dci = if input { self.bulk_in } else { self.bulk_out };
            match self.dev.bulk(dci, io.data.phys(), len, block::TIMEOUT_MS) {
                Ok(n) => moved = n,
                // The device ends the data stage early: the CSW follows.
                // What went over the bus before the stall is all that
                // can have moved, whatever the CSW says.
                Err(UsbError::Stall) => {
                    stalled = Some(self.dev.moved(dci));
                    self.dev.clear_halt(dci)?;
                }
                Err(e) => return Err(e),
            }
        }
        let csw_at = io.wrap.phys() + CSW_OFFSET as u64;
        let n = match self.dev.bulk(self.bulk_in, csw_at, CSW_LEN, block::TIMEOUT_MS) {
            Err(UsbError::Stall) => {
                self.dev.clear_halt(self.bulk_in)?;
                self.dev.bulk(self.bulk_in, csw_at, CSW_LEN, block::TIMEOUT_MS)?
            }
            r => r?,
        };
        let csw: [u8; CSW_LEN] = core::array::from_fn(|i| io.wrap.read::<u8>(CSW_OFFSET + i));
        let field = |o: usize| u32::from_le_bytes([csw[o], csw[o + 1], csw[o + 2], csw[o + 3]]);
        // Valid: 13 bytes with the signature and this command's tag.
        // Meaningful: passed or failed, with no more left over than asked
        // for. A phase error (2) needs the reset recovery.
        if n != CSW_LEN || field(0) != CSW_SIGNATURE || field(4) != tag {
            return Err(UsbError::Protocol);
        }
        let (residue, status) = (field(8), csw[12]);
        if status > 1 || residue as usize > len {
            return Err(UsbError::Protocol);
        }
        if let Some(on_bus) = stalled {
            // A CSW that says more moved than did (a residue of 0 after a
            // stall) would hand back what the bounce buffer held before.
            moved = (len - residue as usize).min(on_bus);
        }
        Ok(Outcome { status, residue, moved })
    }

    /// The reset recovery: Bulk-Only Mass Storage Reset, then both pipes
    /// cleared (the controller's side and the device's).
    fn recover(&self) -> Result<(), UsbError> {
        self.recoveries.fetch_add(1, Ordering::Relaxed);
        let reset = Setup { request_type: 0x21, request: REQUEST_RESET, value: 0, index: u16::from(self.interface), length: 0 };
        self.dev.control(reset, &mut [])?;
        self.dev.clear_halt(self.bulk_in)?;
        self.dev.clear_halt(self.bulk_out)?;
        Ok(())
    }

    /// A reset recovery between commands (for the self-test).
    pub fn reset(&self) -> Result<(), UsbError> {
        let _io = self.io.lock();
        self.recover()
    }

    /// Runs SCSI command `cdb` on unit `lun`. A command that fails comes
    /// back with its sense data (REQUEST SENSE).
    pub fn scsi(&self, lun: u8, cdb: &Cdb, data: Data<'_>) -> Result<Answer, UsbError> {
        let o = self.command(lun, cdb.as_slice(), data)?;
        if o.status == 0 {
            return Ok(Answer::Good { moved: o.moved, residue: o.residue });
        }
        let mut s = [0u8; scsi::SENSE_LEN];
        let r = self.command(lun, scsi::request_sense(scsi::SENSE_LEN as u8).as_slice(), Data::In(&mut s))?;
        let sense = if r.status == 0 { Sense::parse(&s[..r.moved.min(s.len())]).unwrap_or_default() } else { Sense::default() };
        Ok(Answer::Check(sense))
    }
}

// ------------------------------------------------------------- disks ----

/// A logical unit as a block device.
pub struct UsbDisk {
    // Who it is, to know it again when it comes back.
    vendor: u16,
    product: u16,
    serial: String,
    pub lun: u8,
    /// INQUIRY's vendor and product, and its revision.
    pub model: String,
    pub revision: String,
    pub removable: bool,
    block_size: u32,
    blocks: u64,
    /// The transport until the device goes away.
    link: SpinLock<Option<Arc<Transport>>>,
    /// The disk's number in the block device list.
    index: AtomicUsize,
    /// SYNCHRONIZE CACHE was refused as not supported: nothing to flush.
    no_flush: AtomicBool,
}

impl UsbDisk {
    pub fn transport(&self) -> Option<Arc<Transport>> {
        self.link.lock().clone()
    }

    pub fn present(&self) -> bool {
        self.link.lock().is_some()
    }

    /// Its number in the block device list (`diskN`).
    pub fn index(&self) -> usize {
        self.index.load(Ordering::Relaxed)
    }

    /// One READ or WRITE of `data` (whole blocks, at most MAX_TRANSFER) at
    /// `lba`.
    fn io(&self, write: bool, lba: u64, mut data: Data<'_>) -> Result<(), IoError> {
        let len = data.len();
        let cdb = scsi::read_write(write, lba, (len / self.block_size as usize) as u32);
        let mut retried = false;
        for _ in 0..8 {
            let t = self.transport().ok_or(IoError::Device)?;
            match t.scsi(self.lun, &cdb, data.reborrow()) {
                Ok(Answer::Good { moved, residue }) => {
                    if moved == len && residue == 0 {
                        return Ok(());
                    }
                    kwarn!("disk{}: {} of {len} bytes at block {lba} moved, {residue} left", self.index(), moved);
                    return Err(IoError::Device);
                }
                Ok(Answer::Check(s)) => match (s.key, s.asc) {
                    // A reset or a medium change, reported once.
                    (scsi::UNIT_ATTENTION, _) => {}
                    (scsi::NOT_READY, scsi::ASC_NOT_READY) => sched::sleep_ms(100),
                    (scsi::ILLEGAL_REQUEST, scsi::ASC_LBA_OUT_OF_RANGE) => return Err(IoError::OutOfRange),
                    _ => {
                        kwarn!("disk{}: {} at block {lba}: {s}", self.index(), if write { "write" } else { "read" });
                        return Err(IoError::Device);
                    }
                },
                Err(UsbError::Timeout) => return Err(IoError::Timeout),
                Err(UsbError::NoMemory) => return Err(IoError::NoMemory),
                Err(UsbError::Gone) => return Err(IoError::Device),
                // The transport was reset: try the command once more.
                Err(_) if !retried => retried = true,
                Err(_) => return Err(IoError::Device),
            }
        }
        Err(IoError::Device)
    }

    /// Splits a request into commands of at most MAX_TRANSFER bytes.
    fn transfer<'a>(&self, write: bool, lba: u64, len: usize, mut each: impl FnMut(usize, usize) -> Data<'a>) -> Result<(), IoError> {
        let bs = self.block_size as usize;
        let chunk = (MAX_TRANSFER / bs).max(1) * bs;
        let mut done = 0;
        while done < len {
            let n = chunk.min(len - done);
            self.io(write, lba + (done / bs) as u64, each(done, n))?;
            done += n;
        }
        Ok(())
    }
}

impl BlockDevice for UsbDisk {
    fn describe(&self) -> String {
        let unit = if self.lun > 0 { format!(" unit {}", self.lun) } else { String::new() };
        let away = if self.present() { "" } else { " (unplugged)" };
        format!("USB {}{unit}{away}", self.model)
    }

    fn sector_size(&self) -> u32 {
        self.block_size
    }

    fn sectors(&self) -> u64 {
        self.blocks
    }

    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        let len = buf.len();
        let p = buf.as_mut_ptr();
        // SAFETY: `each` hands out disjoint pieces of `buf`, one at a time.
        self.transfer(false, lba, len, |at, n| Data::In(unsafe { core::slice::from_raw_parts_mut(p.add(at), n) }))
    }

    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(true, lba, buf.len(), move |at, n| Data::Out(&buf[at..at + n]))
    }

    fn flush(&self) -> Result<(), IoError> {
        if self.no_flush.load(Ordering::Relaxed) {
            return self.transport().map(|_| ()).ok_or(IoError::Device);
        }
        for _ in 0..4 {
            let t = self.transport().ok_or(IoError::Device)?;
            match t.scsi(self.lun, &scsi::synchronize_cache(), Data::None) {
                Ok(Answer::Good { .. }) => return Ok(()),
                Ok(Answer::Check(s)) if s.key == scsi::UNIT_ATTENTION => {}
                // No cache to flush (or no command for it).
                Ok(Answer::Check(s)) if s.key == scsi::ILLEGAL_REQUEST => {
                    self.no_flush.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                Ok(Answer::Check(s)) => {
                    kwarn!("disk{}: flush: {s}", self.index());
                    return Err(IoError::Device);
                }
                Err(UsbError::Timeout) => return Err(IoError::Timeout),
                Err(_) => return Err(IoError::Device),
            }
        }
        Err(IoError::Device)
    }
}

/// The USB disks, each the latest object of its disk number (present or
/// not).
static UNITS: SpinLock<Vec<Arc<UsbDisk>>> = SpinLock::new(Vec::new());

/// Units attached since boot, and those of them that came back to their
/// old disk number.
pub static ATTACHED: AtomicUsize = AtomicUsize::new(0);
pub static CAME_BACK: AtomicUsize = AtomicUsize::new(0);

/// Every USB disk number's latest disk object.
pub fn disks() -> Vec<Arc<UsbDisk>> {
    UNITS.lock().clone()
}

// ------------------------------------------------------- attach, detach ----

/// The class driver of a mass storage interface (USB thread): its bulk
/// pipes, then its units, each a disk whose volumes are mounted.
pub fn attach(dev: &Arc<Device>, iface: &Interface, info: &mut Info) -> Result<(), UsbError> {
    if iface.subclass != SUBCLASS_SCSI || iface.protocol != PROTOCOL_BULK_ONLY {
        return Ok(());
    }
    let bulk = |input: bool| iface.endpoints.iter().find(|e| e.attributes & 3 == 2 && e.is_in() == input).copied().ok_or(UsbError::NoEndpoint);
    let (bin, bout) = (bulk(true)?, bulk(false)?);
    dev.configure(&[bin.config(dev.speed), bout.config(dev.speed)], None)?;
    // GET MAX LUN; a device with one unit may stall it.
    let mut b = [0u8; 1];
    let get = Setup { request_type: 0xA1, request: REQUEST_GET_MAX_LUN, value: 0, index: u16::from(iface.number), length: 1 };
    let max_lun = match dev.control(get, &mut b) {
        Ok(1) => b[0].min(15),
        _ => 0,
    };
    let t = Arc::new(Transport::new(dev.clone(), iface.number, bin.dci(), bout.dci(), max_lun)?);
    info.role = Role::Storage;
    for lun in 0..=max_lun {
        match probe(&t, lun) {
            Ok(Some((inq, cap))) => add(&t, info, lun, inq, cap),
            Ok(None) => {}
            Err(e) => kwarn!("USB slot {}: unit {lun}: {e:?}", dev.slot),
        }
    }
    Ok(())
}

/// What unit `lun` is, if it is a disk that is ready.
fn probe(t: &Transport, lun: u8) -> Result<Option<(Inquiry, Capacity)>, UsbError> {
    let slot = t.dev.slot;
    let mut b = [0u8; scsi::INQUIRY_LEN];
    let inq = match t.scsi(lun, &scsi::inquiry(scsi::INQUIRY_LEN as u8), Data::In(&mut b))? {
        Answer::Good { moved, .. } => Inquiry::parse(&b[..moved.min(b.len())]).ok_or(UsbError::Protocol)?,
        Answer::Check(s) => {
            kwarn!("USB slot {slot}: unit {lun}: INQUIRY: {s}");
            return Ok(None);
        }
    };
    if !inq.is_disk() {
        kprintln!("  usb: slot {slot} unit {lun}: {} {} is not a disk (type {:#x}); left alone", inq.vendor, inq.product, inq.device_type);
        return Ok(None);
    }
    let deadline = cpu::rdtsc() + time::us_to_ticks(READY_TIMEOUT_MS * 1000);
    loop {
        match t.scsi(lun, &scsi::test_unit_ready(), Data::None)? {
            Answer::Good { .. } => break,
            Answer::Check(s) if s.key == scsi::UNIT_ATTENTION => {}
            Answer::Check(s) if s.key == scsi::NOT_READY && s.asc == scsi::ASC_MEDIUM_NOT_PRESENT => {
                kprintln!("  usb: slot {slot} unit {lun}: {} {}: no medium", inq.vendor, inq.product);
                return Ok(None);
            }
            Answer::Check(s) if s.key == scsi::NOT_READY => sched::sleep_ms(100),
            Answer::Check(s) => {
                kwarn!("USB slot {slot}: unit {lun}: TEST UNIT READY: {s}");
                return Ok(None);
            }
        }
        if cpu::rdtsc() > deadline {
            kwarn!("USB slot {slot}: unit {lun} did not become ready");
            return Ok(None);
        }
    }
    let mut c = [0u8; 32];
    let mut cap = None;
    for _ in 0..3 {
        match t.scsi(lun, &scsi::read_capacity_10(), Data::In(&mut c[..8]))? {
            Answer::Good { moved, .. } => {
                cap = Capacity::parse_10(&c[..moved.min(8)]);
                break;
            }
            Answer::Check(s) if s.key == scsi::UNIT_ATTENTION => {}
            Answer::Check(_) => break,
        }
    }
    if cap.is_some_and(|c| c.last_lba == 0xFFFF_FFFF) {
        cap = match t.scsi(lun, &scsi::read_capacity_16(32), Data::In(&mut c))? {
            Answer::Good { moved, .. } => Capacity::parse_16(&c[..moved.min(32)]),
            Answer::Check(_) => None,
        };
    }
    match cap {
        Some(cap) if cap.usable() => Ok(Some((inq, cap))),
        _ => {
            kwarn!("USB slot {slot}: unit {lun}: no usable capacity ({cap:?})");
            Ok(None)
        }
    }
}

/// Makes unit `lun` a disk (with its old number if it was here before)
/// and mounts its volumes.
fn add(t: &Arc<Transport>, info: &Info, lun: u8, inq: Inquiry, cap: Capacity) {
    let model = if inq.vendor.is_empty() { inq.product.clone() } else { format!("{} {}", inq.vendor, inq.product) };
    let disk = Arc::new(UsbDisk {
        vendor: info.vendor,
        product: info.product,
        serial: info.serial.clone(),
        lun,
        model,
        revision: inq.revision.clone(),
        removable: inq.removable,
        block_size: cap.block_size,
        blocks: cap.blocks(),
        link: SpinLock::new(Some(t.clone())),
        index: AtomicUsize::new(0),
        no_flush: AtomicBool::new(false),
    });
    let again = {
        let mut units = UNITS.lock();
        let same = |d: &UsbDisk| {
            !d.present()
                && d.vendor == disk.vendor
                && d.product == disk.product
                && d.serial == disk.serial
                && d.lun == lun
                && d.block_size == disk.block_size
                && d.blocks == disk.blocks
        };
        match units.iter_mut().find(|d| same(d)) {
            Some(old) => {
                let i = old.index();
                disk.index.store(i, Ordering::Relaxed);
                block::replace(i, disk.clone());
                *old = disk.clone();
                true
            }
            None => {
                let i = block::register(disk.clone());
                disk.index.store(i, Ordering::Relaxed);
                units.push(disk.clone());
                false
            }
        }
    };
    ATTACHED.fetch_add(1, Ordering::Relaxed);
    if again {
        CAME_BACK.fetch_add(1, Ordering::Relaxed);
    }
    let i = disk.index();
    let mib = disk.blocks * u64::from(disk.block_size) >> 20;
    kprintln!(
        "  disk{i}: {} (revision {}{}), {} MiB, {}-byte sectors{}",
        disk.describe(),
        disk.revision,
        if disk.removable { ", removable" } else { "" },
        mib,
        disk.block_size,
        if again { ", back" } else { "" }
    );
    if crate::fs::mount_disk(i) > 0 {
        for v in crate::fs::volumes().iter().filter(|v| v.disk == i) {
            kprintln!("  {}", crate::fs::describe(v));
        }
    }
}

/// The device went away: its disks fail from now on, and their volumes
/// leave the list.
pub fn detach(dev: &Arc<Device>) {
    let gone: Vec<Arc<UsbDisk>> = UNITS
        .lock()
        .iter()
        .filter(|d| {
            let mut l = d.link.lock();
            let mine = l.as_ref().is_some_and(|t| Arc::ptr_eq(&t.dev, dev));
            if mine {
                *l = None;
            }
            mine
        })
        .cloned()
        .collect();
    for d in gone {
        let i = d.index();
        let n = crate::fs::forget_disk(i);
        kprintln!("  disk{i}: {} unplugged{}", d.model, if n > 0 { format!(", {n} volume(s) dropped") } else { String::new() });
    }
}
