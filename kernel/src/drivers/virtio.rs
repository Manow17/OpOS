//! The virtio 1.x PCI transport (OASIS virtio 1.x, "Virtio Over PCI Bus"):
//! the vendor capabilities that locate the common, notify and device
//! configuration structures, the device status handshake, feature
//! negotiation, and split virtqueues ("Split Virtqueues").
//!
//! virtio-blk keeps one request in flight on its own queue code; virtio-gpu
//! uses [`SplitQueue`] for batches of descriptor chains.

use super::block;
use super::dma::DmaBuffer;
use super::pci::Function;
use core::sync::atomic::{Ordering, fence};

pub const STATUS_ACKNOWLEDGE: u8 = 1;
pub const STATUS_DRIVER: u8 = 2;
pub const STATUS_DRIVER_OK: u8 = 4;
pub const STATUS_FEATURES_OK: u8 = 8;
pub const STATUS_FAILED: u8 = 128;

/// VIRTIO_F_VERSION_1: the device follows virtio 1.x (no legacy layout).
pub const F_VERSION_1: u64 = 1 << 32;

pub const DESC_NEXT: u16 = 1;
pub const DESC_WRITE: u16 = 2;

/// MSI-X vector number meaning "no interrupt".
pub const NO_VECTOR: u16 = 0xFFFF;

// Common configuration registers ("Common configuration structure layout").
pub const C_DEVICE_FEATURE_SELECT: u64 = 0;
pub const C_DEVICE_FEATURE: u64 = 4;
pub const C_DRIVER_FEATURE_SELECT: u64 = 8;
pub const C_DRIVER_FEATURE: u64 = 12;
pub const C_CONFIG_MSIX: u64 = 16;
pub const C_STATUS: u64 = 20;
pub const C_QUEUE_SELECT: u64 = 22;
pub const C_QUEUE_SIZE: u64 = 24;
pub const C_QUEUE_MSIX: u64 = 26;
pub const C_QUEUE_ENABLE: u64 = 28;
pub const C_QUEUE_NOTIFY_OFF: u64 = 30;
pub const C_QUEUE_DESC: u64 = 32;
pub const C_QUEUE_DRIVER: u64 = 40;
pub const C_QUEUE_DEVICE: u64 = 48;

pub fn mmio_r8(a: u64) -> u8 {
    // SAFETY: a register in a mapped BAR.
    unsafe { (a as *const u8).read_volatile() }
}
pub fn mmio_w8(a: u64, v: u8) {
    // SAFETY: as above.
    unsafe { (a as *mut u8).write_volatile(v) }
}
pub fn mmio_r16(a: u64) -> u16 {
    // SAFETY: as above.
    unsafe { (a as *const u16).read_volatile() }
}
pub fn mmio_w16(a: u64, v: u16) {
    // SAFETY: as above.
    unsafe { (a as *mut u16).write_volatile(v) }
}
pub fn mmio_r32(a: u64) -> u32 {
    // SAFETY: as above.
    unsafe { (a as *const u32).read_volatile() }
}
pub fn mmio_w32(a: u64, v: u32) {
    // SAFETY: as above.
    unsafe { (a as *mut u32).write_volatile(v) }
}
pub fn mmio_w64(a: u64, v: u64) {
    mmio_w32(a, v as u32);
    mmio_w32(a + 4, (v >> 32) as u32);
}

/// Resets the device: it stops using its queues and all their buffers.
/// If it does not finish resetting, bus mastering is turned off so that it
/// cannot reach memory any more.
pub fn reset(common: u64, f: &Function) {
    mmio_w8(common + C_STATUS, 0);
    if !block::poll_until(1000, || mmio_r8(common + C_STATUS) == 0) {
        f.set_bus_master(false);
    }
}

/// Finds the virtio capability of `cfg_type`; returns (BAR virtual address
/// + offset, the capability's config offset).
pub fn cap(f: &Function, cfg_type: u8) -> Option<(u64, u16)> {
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

/// A modern virtio-pci device's configuration structures.
#[derive(Clone, Copy)]
pub struct Transport {
    pub common: u64,
    notify_base: u64,
    notify_mult: u64,
    /// The device-specific configuration.
    pub device: u64,
}

impl Transport {
    /// Finds the structures, resets the device and announces a driver
    /// (ACKNOWLEDGE | DRIVER). Bus mastering is on afterwards.
    pub fn start(f: &Function) -> Result<Transport, &'static str> {
        f.enable_decode();
        let (common, _) = cap(f, 1).ok_or("no common configuration capability (legacy-only device)")?;
        let (notify_base, notify_cap) = cap(f, 2).ok_or("no notify capability")?;
        let (device, _) = cap(f, 4).ok_or("no device configuration capability")?;
        let notify_mult = u64::from(f.read32(notify_cap + 16));
        mmio_w8(common + C_STATUS, 0);
        if !block::poll_until(1000, || mmio_r8(common + C_STATUS) == 0) {
            return Err("device did not reset");
        }
        // Reset: nothing is in flight, so the device may master the bus now.
        f.set_bus_master(true);
        mmio_w8(common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER);
        Ok(Transport { common, notify_base, notify_mult, device })
    }

    /// Marks the device FAILED (the driver gave up on it).
    pub fn fail(&self) {
        mmio_w8(self.common + C_STATUS, STATUS_FAILED);
    }

    pub fn device_features(&self) -> u64 {
        mmio_w32(self.common + C_DEVICE_FEATURE_SELECT, 0);
        let lo = u64::from(mmio_r32(self.common + C_DEVICE_FEATURE));
        mmio_w32(self.common + C_DEVICE_FEATURE_SELECT, 1);
        lo | (u64::from(mmio_r32(self.common + C_DEVICE_FEATURE)) << 32)
    }

    /// Writes the driver's features and sets FEATURES_OK; false if the
    /// device does not accept them.
    pub fn set_features(&self, wanted: u64) -> bool {
        mmio_w32(self.common + C_DRIVER_FEATURE_SELECT, 0);
        mmio_w32(self.common + C_DRIVER_FEATURE, wanted as u32);
        mmio_w32(self.common + C_DRIVER_FEATURE_SELECT, 1);
        mmio_w32(self.common + C_DRIVER_FEATURE, (wanted >> 32) as u32);
        mmio_w8(self.common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK);
        mmio_r8(self.common + C_STATUS) & STATUS_FEATURES_OK != 0
    }

    /// The largest size queue `index` may have (0: no such queue).
    pub fn queue_max(&self, index: u16) -> u16 {
        mmio_w16(self.common + C_QUEUE_SELECT, index);
        mmio_r16(self.common + C_QUEUE_SIZE)
    }

    /// Routes configuration changes to MSI-X entry `vector`; false if the
    /// device refused it.
    pub fn set_config_vector(&self, vector: u16) -> bool {
        mmio_w16(self.common + C_CONFIG_MSIX, vector);
        mmio_r16(self.common + C_CONFIG_MSIX) == vector
    }

    /// Gives queue `q` to the device and enables it, with its interrupts on
    /// MSI-X entry `vector` (or [`NO_VECTOR`]). False if the device refused
    /// the vector.
    pub fn enable_queue(&self, q: &SplitQueue, vector: u16) -> bool {
        let c = self.common;
        mmio_w16(c + C_QUEUE_SELECT, q.index);
        mmio_w16(c + C_QUEUE_SIZE, q.size);
        mmio_w64(c + C_QUEUE_DESC, q.mem.phys() + DESC_OFF as u64);
        mmio_w64(c + C_QUEUE_DRIVER, q.mem.phys() + AVAIL_OFF as u64);
        mmio_w64(c + C_QUEUE_DEVICE, q.mem.phys() + USED_OFF as u64);
        mmio_w16(c + C_QUEUE_MSIX, vector);
        if mmio_r16(c + C_QUEUE_MSIX) != vector {
            return false;
        }
        mmio_w16(c + C_QUEUE_ENABLE, 1);
        true
    }

    /// Where the driver notifies queue `index`.
    pub fn notify_address(&self, index: u16) -> u64 {
        mmio_w16(self.common + C_QUEUE_SELECT, index);
        self.notify_base + u64::from(mmio_r16(self.common + C_QUEUE_NOTIFY_OFF)) * self.notify_mult
    }

    /// Sets DRIVER_OK: the device is live.
    pub fn driver_ok(&self) {
        mmio_w8(self.common + C_STATUS, STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK);
    }

}

// Layout of a split queue's memory (one DMA buffer of three pages): the
// descriptor table (16 bytes each), the driver ("available") ring and the
// device ("used") ring, each on its own page (alignment 16, 2 and 4 are
// all met).
const DESC_OFF: usize = 0;
const AVAIL_OFF: usize = 4096;
const USED_OFF: usize = 8192;
/// Largest queue that fits that layout.
pub const MAX_QUEUE: u16 = 256;

/// A split virtqueue whose descriptors the driver lays out itself (chains
/// of fixed places): it pushes chain heads, notifies, and reads back how
/// far the device has come.
pub struct SplitQueue {
    pub index: u16,
    /// The size agreed with the device.
    pub size: u16,
    mem: DmaBuffer,
    /// Next driver ring index (free-running).
    avail_idx: u16,
    /// Device ring index consumed up to.
    used_idx: u16,
    notify: u64,
}

impl SplitQueue {
    /// Queue `index` of at most `want` entries (the device's limit and
    /// [`MAX_QUEUE`] also apply). Not yet given to the device.
    pub fn new(t: &Transport, index: u16, want: u16) -> Result<SplitQueue, &'static str> {
        let max = t.queue_max(index);
        if max == 0 {
            return Err("a queue is missing");
        }
        let size = max.min(want).min(MAX_QUEUE);
        let mem = DmaBuffer::new(3 * 4096).ok_or("out of memory")?;
        Ok(SplitQueue { index, size, mem, avail_idx: 0, used_idx: 0, notify: t.notify_address(index) })
    }

    /// Writes descriptor `i`.
    pub fn set_desc(&self, i: u16, addr: u64, len: u32, flags: u16, next: u16) {
        let o = DESC_OFF + usize::from(i) * 16;
        self.mem.write::<u64>(o, addr);
        self.mem.write::<u32>(o + 8, len);
        self.mem.write::<u16>(o + 12, flags);
        self.mem.write::<u16>(o + 14, next);
    }

    /// Offers the chain starting at descriptor `head` (the device sees it
    /// once the ring index is published by [`notify`](Self::notify)).
    pub fn push(&mut self, head: u16) {
        let slot = usize::from(self.avail_idx % self.size);
        self.mem.write::<u16>(AVAIL_OFF + 4 + slot * 2, head);
        self.avail_idx = self.avail_idx.wrapping_add(1);
    }

    /// Publishes the pushed chains and tells the device.
    pub fn notify(&self) {
        fence(Ordering::SeqCst);
        self.mem.write::<u16>(AVAIL_OFF + 2, self.avail_idx);
        fence(Ordering::SeqCst);
        mmio_w16(self.notify, self.index);
    }

    /// How many chains the device has given back since the last call
    /// (they are taken).
    pub fn take_used(&mut self) -> u16 {
        let device = self.mem.read::<u16>(USED_OFF + 2);
        fence(Ordering::SeqCst);
        let n = device.wrapping_sub(self.used_idx);
        self.used_idx = device;
        n
    }

    /// Whether the device has given back every chain offered.
    pub fn all_used(&self) -> bool {
        self.mem.read::<u16>(USED_OFF + 2) == self.avail_idx
    }
}
