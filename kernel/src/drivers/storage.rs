//! Finds the storage controllers on the PCI bus and registers their disks.

use super::block::{self, BlockDevice};
use super::{ahci, nvme, pci, virtio_blk};
use alloc::sync::Arc;
use alloc::vec::Vec;

/// Probes every supported controller. Needs interrupts and the scheduler
/// (commands sleep until their interrupt arrives). Returns the disk count.
pub fn init() -> usize {
    let mut found: Vec<Arc<dyn BlockDevice>> = Vec::new();
    for f in pci::functions() {
        match (f.class, f.subclass, f.prog_if, f.vendor, f.device) {
            (0x01, 0x06, 0x01, ..) => match ahci::probe(&f) {
                Ok(disks) => found.extend(disks.into_iter().map(|d| d as Arc<dyn BlockDevice>)),
                Err(e) => kwarn!("AHCI controller {}: {}", f.addr, e),
            },
            (0x01, 0x08, 0x02, ..) => match nvme::probe(&f) {
                Ok(disks) => found.extend(disks.into_iter().map(|d| d as Arc<dyn BlockDevice>)),
                Err(e) => kwarn!("NVMe controller {}: {}", f.addr, e),
            },
            (_, _, _, 0x1AF4, 0x1001 | 0x1042) => match virtio_blk::probe(&f) {
                Ok(d) => found.push(d),
                Err(e) => kwarn!("virtio-blk {}: {}", f.addr, e),
            },
            _ => {}
        }
    }
    for d in &found {
        let i = block::register(d.clone());
        let mib = d.sectors() * u64::from(d.sector_size()) >> 20;
        kprintln!("  disk{i}: {}, {} MiB, {}-byte sectors", d.describe(), mib, d.sector_size());
    }
    found.len()
}
