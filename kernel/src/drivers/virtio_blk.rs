//! virtio-blk over modern virtio-pci (virtio 1.x), one split virtqueue,
//! completion by MSI-X.
//!
//! A request that times out resets the device, which makes it drop the
//! queue and every buffer in it, before the caller gets its buffer back;
//! the disk is offline from then on.

use super::block::{self, BlockDevice, Completion, IoError};
use super::dma::{self, DmaBuffer};
use super::pci::{Bar, Function};
use crate::irq;
use crate::sched::Mutex;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering, fence};

const STATUS_ACKNOWLEDGE: u8 = 1;
const STATUS_DRIVER: u8 = 2;
const STATUS_DRIVER_OK: u8 = 4;
const STATUS_FEATURES_OK: u8 = 8;
const STATUS_FAILED: u8 = 128;

const F_SIZE_MAX: u64 = 1 << 1;
const F_SEG_MAX: u64 = 1 << 2;
const F_BLK_SIZE: u64 = 1 << 6;
const F_FLUSH: u64 = 1 << 9;
const F_VERSION_1: u64 = 1 << 32;

const T_IN: u32 = 0;
const T_OUT: u32 = 1;
const T_FLUSH: u32 = 4;

const DESC_NEXT: u16 = 1;
const DESC_WRITE: u16 = 2;

const NO_VECTOR: u16 = 0xFFFF;
const QUEUE_SIZE: u16 = 64;
/// Bytes per request (the data part may need one descriptor per page).
const MAX_BYTES: usize = 128 * 1024;

// Common configuration registers.
const C_DEVICE_FEATURE_SELECT: u64 = 0;
const C_DEVICE_FEATURE: u64 = 4;
const C_DRIVER_FEATURE_SELECT: u64 = 8;
const C_DRIVER_FEATURE: u64 = 12;
const C_CONFIG_MSIX: u64 = 16;
const C_STATUS: u64 = 20;
const C_QUEUE_SELECT: u64 = 22;
const C_QUEUE_SIZE: u64 = 24;
const C_QUEUE_MSIX: u64 = 26;
const C_QUEUE_ENABLE: u64 = 28;
const C_QUEUE_NOTIFY_OFF: u64 = 30;
const C_QUEUE_DESC: u64 = 32;
const C_QUEUE_DRIVER: u64 = 40;
const C_QUEUE_DEVICE: u64 = 48;

// Layout of the queue memory (one DMA buffer).
const DESC_OFF: usize = 0;
const AVAIL_OFF: usize = 4096;
const USED_OFF: usize = 8192;
const HDR_OFF: usize = 12288; // request header (16 bytes) and status byte
const STATUS_OFF: usize = HDR_OFF + 16;

fn mmio_r8(a: u64) -> u8 {
    // SAFETY: a register in a mapped BAR.
    unsafe { (a as *const u8).read_volatile() }
}
fn mmio_w8(a: u64, v: u8) {
    unsafe { (a as *mut u8).write_volatile(v) }
}
fn mmio_r16(a: u64) -> u16 {
    unsafe { (a as *const u16).read_volatile() }
}
fn mmio_w16(a: u64, v: u16) {
    unsafe { (a as *mut u16).write_volatile(v) }
}
fn mmio_r32(a: u64) -> u32 {
    unsafe { (a as *const u32).read_volatile() }
}
fn mmio_w32(a: u64, v: u32) {
    unsafe { (a as *mut u32).write_volatile(v) }
}
fn mmio_w64(a: u64, v: u64) {
    mmio_w32(a, v as u32);
    mmio_w32(a + 4, (v >> 32) as u32);
}

struct Queue {
    mem: DmaBuffer,
    /// The queue size agreed with the device.
    size: u16,
    /// Index of the next avail ring slot we fill (free-running).
    avail_idx: u16,
    /// Used ring index we have consumed up to.
    used_idx: u16,
}

pub struct VirtioBlk {
    common: u64,
    notify: u64,
    sectors: u64,
    sector_size: u32,
    flush: bool,
    /// Data descriptors per request, and bytes per descriptor.
    max_segments: usize,
    max_segment: usize,
    /// Bytes per request that always fit those limits.
    max_bytes: usize,
    function: Function,
    queue: Mutex<Queue>,
    done: Completion,
    dead: AtomicBool,
}

/// Resets the device: it stops using the queue and all its buffers.
fn reset(common: u64, f: &Function) {
    mmio_w8(common + C_STATUS, 0);
    if !block::poll_until(1000, || mmio_r8(common + C_STATUS) == 0) {
        f.set_bus_master(false);
    }
}

/// Finds the virtio capability of `cfg_type`; returns (BAR virtual address
/// + offset, the capability's config offset).
fn cap(f: &Function, cfg_type: u8) -> Option<(u64, u16)> {
    for c in f.capabilities(0x09) {
        if f.read8(c + 3) == cfg_type {
            let bar = usize::from(f.read8(c + 4));
            let offset = u64::from(f.read32(c + 8));
            let (base, size) = f.map_bar(bar)?;
            if offset >= size {
                return None;
            }
            return Some((base + offset, c));
        }
    }
    None
}

fn on_interrupt(ctx: usize) {
    // SAFETY: `ctx` is the address of a VirtioBlk that lives forever (it is
    // registered as a disk and never removed).
    let dev = unsafe { &*(ctx as *const VirtioBlk) };
    dev.done.complete(0);
}

/// Sets up virtio-blk function `f`; returns the disk, or why not.
pub fn probe(f: &Function) -> Result<Arc<VirtioBlk>, &'static str> {
    if !f.bars.iter().any(|b| matches!(b, Bar::Memory { .. })) {
        return Err("no memory BAR");
    }
    f.enable_decode();
    let (common, _) = cap(f, 1).ok_or("no common configuration capability (legacy-only device)")?;
    let (notify_base, notify_cap) = cap(f, 2).ok_or("no notify capability")?;
    let (device, _) = cap(f, 4).ok_or("no device configuration capability")?;
    let notify_mult = u64::from(f.read32(notify_cap + 16));

    // Reset, then announce ourselves.
    mmio_w8(common + C_STATUS, 0);
    if !block::poll_until(1000, || mmio_r8(common + C_STATUS) == 0) {
        return Err("device did not reset");
    }
    // Reset: nothing is in flight, so the device may master the bus now.
    f.set_bus_master(true);
    let failed = |why: &'static str| {
        mmio_w8(common + C_STATUS, STATUS_FAILED);
        Err(why)
    };
    mmio_w8(common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);

    let features = {
        mmio_w32(common + C_DEVICE_FEATURE_SELECT, 0);
        let lo = u64::from(mmio_r32(common + C_DEVICE_FEATURE));
        mmio_w32(common + C_DEVICE_FEATURE_SELECT, 1);
        lo | (u64::from(mmio_r32(common + C_DEVICE_FEATURE)) << 32)
    };
    if features & F_VERSION_1 == 0 {
        mmio_w8(common + C_STATUS, STATUS_FAILED);
        return Err("device does not offer VIRTIO_F_VERSION_1");
    }
    let wanted = features & (F_VERSION_1 | F_FLUSH | F_BLK_SIZE | F_SIZE_MAX | F_SEG_MAX);
    mmio_w32(common + C_DRIVER_FEATURE_SELECT, 0);
    mmio_w32(common + C_DRIVER_FEATURE, wanted as u32);
    mmio_w32(common + C_DRIVER_FEATURE_SELECT, 1);
    mmio_w32(common + C_DRIVER_FEATURE, (wanted >> 32) as u32);
    mmio_w8(common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK);
    if mmio_r8(common + C_STATUS) & STATUS_FEATURES_OK == 0 {
        return failed("device rejected the feature set");
    }

    // Capacity is always in 512-byte units; blk_size is the logical block.
    let capacity = u64::from(mmio_r32(device)) | (u64::from(mmio_r32(device + 4)) << 32);
    let blk_size = if wanted & F_BLK_SIZE != 0 { mmio_r32(device + 20) } else { 512 };
    let sector_size = if blk_size.is_power_of_two() && (512..=4096).contains(&blk_size) { blk_size } else { 512 };

    // Queue 0.
    mmio_w16(common + C_QUEUE_SELECT, 0);
    let max = mmio_r16(common + C_QUEUE_SIZE);
    if max < 3 {
        return failed("queue 0 is missing or too small");
    }
    let size = max.min(QUEUE_SIZE);
    mmio_w16(common + C_QUEUE_SIZE, size);
    let Some(mem) = DmaBuffer::new(4 * 4096) else { return failed("out of memory") };
    // Request limits: descriptors (header and status take two) and bytes.
    let seg_max = if wanted & F_SEG_MAX != 0 { mmio_r32(device + 12) as usize } else { 0 };
    let size_max = if wanted & F_SIZE_MAX != 0 { mmio_r32(device + 8) as usize } else { 0 };
    let max_segments = if seg_max == 0 { usize::from(size) - 2 } else { seg_max.min(usize::from(size) - 2) };
    let max_segment = if size_max == 0 { usize::MAX } else { size_max };
    // Worst case a buffer starts mid-page: every page may be its own piece.
    let per_desc = max_segment.min(4096);
    let max_bytes = ((max_segments.saturating_sub(1)) * per_desc).min(MAX_BYTES) / sector_size as usize * sector_size as usize;
    if max_bytes < sector_size as usize {
        return failed("request limits too small");
    }
    mmio_w64(common + C_QUEUE_DESC, mem.phys() + DESC_OFF as u64);
    mmio_w64(common + C_QUEUE_DRIVER, mem.phys() + AVAIL_OFF as u64);
    mmio_w64(common + C_QUEUE_DEVICE, mem.phys() + USED_OFF as u64);
    let notify = notify_base + u64::from(mmio_r16(common + C_QUEUE_NOTIFY_OFF)) * notify_mult;

    let dev = Arc::new(VirtioBlk {
        common,
        notify,
        sectors: capacity / u64::from(sector_size / 512),
        sector_size,
        flush: wanted & F_FLUSH != 0,
        max_segments,
        max_segment,
        max_bytes,
        function: *f,
        queue: Mutex::new(Queue { mem, size, avail_idx: 0, used_idx: 0 }),
        done: Completion::new(),
        dead: AtomicBool::new(false),
    });

    let Some(msix) = f.msix() else { return failed("no MSI-X") };
    // The interrupt context must outlive every path below: it is never freed.
    let ctx = Arc::into_raw(dev.clone()) as usize;
    let Some(msg) = irq::allocate(on_interrupt, ctx) else { return failed("no free interrupt vector") };
    msix.set(0, msg);
    msix.enable();
    mmio_w16(common + C_CONFIG_MSIX, NO_VECTOR);
    mmio_w16(common + C_QUEUE_MSIX, 0);
    if mmio_r16(common + C_QUEUE_MSIX) == NO_VECTOR {
        msix.disable();
        return failed("device refused the MSI-X vector");
    }
    mmio_w16(common + C_QUEUE_ENABLE, 1);
    mmio_w8(common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK);
    Ok(dev)
}

impl VirtioBlk {
    /// Runs one request: `kind`, starting `sector`, data at `data` (a kernel
    /// buffer of `len` bytes, or none for a flush).
    fn request(&self, kind: u32, sector: u64, data: Option<(u64, usize)>) -> Result<(), IoError> {
        if self.dead.load(Ordering::Acquire) {
            return Err(IoError::Device);
        }
        let mut q = self.queue.lock();
        let qsize = q.size;
        let mem = &q.mem;
        mem.write::<u32>(HDR_OFF, kind);
        mem.write::<u32>(HDR_OFF + 4, 0);
        mem.write::<u64>(HDR_OFF + 8, sector);
        mem.write::<u8>(STATUS_OFF, 0xFF);
        let desc = |i: usize, addr: u64, len: u32, flags: u16, next: u16| {
            let o = DESC_OFF + i * 16;
            mem.write::<u64>(o, addr);
            mem.write::<u32>(o + 8, len);
            mem.write::<u16>(o + 12, flags);
            mem.write::<u16>(o + 14, next);
        };
        let mut n = 0usize;
        desc(n, mem.phys() + HDR_OFF as u64, 16, DESC_NEXT, 1);
        n += 1;
        if let Some((virt, len)) = data {
            let device_writes = if kind == T_IN { DESC_WRITE } else { 0 };
            let mut ok = true;
            let limit = self.max_segments;
            let piece = self.max_segment;
            let mapped = dma::segments(virt, len, |s| {
                // Pieces of at most size_max bytes, at most seg_max of them.
                let mut off = 0;
                while off < s.len {
                    let l = (s.len - off).min(piece);
                    if n > limit || n + 1 >= usize::from(qsize) {
                        ok = false;
                        return;
                    }
                    desc(n, s.phys + off as u64, l as u32, DESC_NEXT | device_writes, (n + 1) as u16);
                    n += 1;
                    off += l;
                }
            });
            if !mapped || !ok {
                return Err(IoError::Unaligned);
            }
        }
        desc(n, mem.phys() + STATUS_OFF as u64, 1, DESC_WRITE, 0);

        self.done.reset();
        let slot = usize::from(q.avail_idx % qsize);
        q.mem.write::<u16>(AVAIL_OFF + 4 + slot * 2, 0); // chain head: descriptor 0
        fence(Ordering::SeqCst);
        q.avail_idx = q.avail_idx.wrapping_add(1);
        q.mem.write::<u16>(AVAIL_OFF + 2, q.avail_idx);
        fence(Ordering::SeqCst);
        mmio_w16(self.notify, 0);

        // The interrupt only says "something happened": wait until the used
        // ring really has our request.
        loop {
            let used = q.mem.read::<u16>(USED_OFF + 2);
            if used != q.used_idx {
                q.used_idx = used;
                break;
            }
            if self.done.wait().is_err() && q.mem.read::<u16>(USED_OFF + 2) == q.used_idx {
                // The device must let go of the buffers before we return.
                reset(self.common, &self.function);
                self.dead.store(true, Ordering::Release);
                kwarn!("virtio-blk reset after a timed-out request; the disk is offline");
                return Err(IoError::Timeout);
            }
            self.done.reset();
        }
        fence(Ordering::SeqCst);
        match q.mem.read::<u8>(STATUS_OFF) {
            0 => Ok(()),
            _ => Err(IoError::Device),
        }
    }

    fn transfer(&self, kind: u32, lba: u64, virt: u64, len: usize) -> Result<(), IoError> {
        let ss = self.sector_size as usize;
        let mut done = 0;
        while done < len {
            let n = (len - done).min(self.max_bytes);
            let sector = (lba + (done / ss) as u64) * (ss as u64 / 512);
            self.request(kind, sector, Some((virt + done as u64, n)))?;
            done += n;
        }
        Ok(())
    }
}

impl BlockDevice for VirtioBlk {
    fn describe(&self) -> String {
        format!("virtio-blk{}", if self.flush { "" } else { " (no flush)" })
    }

    fn sector_size(&self) -> u32 {
        self.sector_size
    }

    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&self, lba: u64, buf: &mut [u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(T_IN, lba, buf.as_mut_ptr() as u64, buf.len())
    }

    fn write(&self, lba: u64, buf: &[u8]) -> Result<(), IoError> {
        block::check(self, lba, buf.len())?;
        self.transfer(T_OUT, lba, buf.as_ptr() as u64, buf.len())
    }

    fn flush(&self) -> Result<(), IoError> {
        if self.flush { self.request(T_FLUSH, 0, None) } else { Ok(()) }
    }
}

// SAFETY: the MMIO addresses are only touched under the queue mutex or
// during probe.
unsafe impl Send for VirtioBlk {}
unsafe impl Sync for VirtioBlk {}
