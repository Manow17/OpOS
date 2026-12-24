//! A kernel-owned copy of the loader's boot information.
//!
//! The loader's copy lives in boot-reclaimable memory, so everything is
//! copied here before that memory is handed to the frame allocator.

use crate::sync::RacyCell;
use core::mem::size_of;
use opos_bootinfo::{BootInfo, Framebuffer, BAD_WORDS, HHDM_OFFSET, MAGIC, MemoryRegion, VERSION, WORDS_MAX};

pub const MAX_REGIONS: usize = 512;

pub struct BootData {
    regions: [MemoryRegion; MAX_REGIONS],
    region_count: usize,
    pub regions_truncated: bool,
    pub framebuffer: Option<Framebuffer>,
    pub rsdp: u64,
    pub hhdm_limit: u64,
    pub kernel_phys: u64,
    pub kernel_virt: u64,
    pub kernel_size: u64,
    pub stack_phys: u64,
    pub stack_size: u64,
    pub loader_entry_tsc: u64,
    pub loader_exit_tsc: u64,
    pub kernel_entry_tsc: u64,
    firmware_vendor: [u8; 64],
    pub firmware_revision: u32,
    pub uefi_revision: u32,
    pub initrd_phys: u64,
    pub initrd_size: u64,
    pub loader_file: (u64, u64),
    pub kernel_file: (u64, u64),
    pub boot_partition_guid: [u8; 16],
    cmdline: ([u8; WORDS_MAX], usize),
}

impl BootData {
    const EMPTY: Self = Self {
        regions: [MemoryRegion::EMPTY; MAX_REGIONS],
        region_count: 0,
        regions_truncated: false,
        framebuffer: None,
        rsdp: 0,
        hhdm_limit: 0,
        kernel_phys: 0,
        kernel_virt: 0,
        kernel_size: 0,
        stack_phys: 0,
        stack_size: 0,
        loader_entry_tsc: 0,
        loader_exit_tsc: 0,
        kernel_entry_tsc: 0,
        firmware_vendor: [0; 64],
        firmware_revision: 0,
        uefi_revision: 0,
        initrd_phys: 0,
        initrd_size: 0,
        loader_file: (0, 0),
        kernel_file: (0, 0),
        boot_partition_guid: [0; 16],
        cmdline: ([0; WORDS_MAX], 0),
    };

    pub fn regions(&self) -> &[MemoryRegion] {
        &self.regions[..self.region_count]
    }

    /// The words of `\OPOS\CMDLINE.TXT` of the volume the loader came from.
    pub fn cmdline(&self) -> &str {
        core::str::from_utf8(&self.cmdline.0[..self.cmdline.1]).unwrap_or("")
    }

    pub fn firmware_vendor(&self) -> &str {
        let end = self.firmware_vendor.iter().position(|&b| b == 0).unwrap_or(64);
        core::str::from_utf8(&self.firmware_vendor[..end]).unwrap_or("?")
    }
}

static DATA: RacyCell<BootData> = RacyCell::new(BootData::EMPTY);

/// Validates and copies the loader's [`BootInfo`].
///
/// # Safety
/// `info` must be the pointer passed by the loader, and this must run once,
/// before [`data`] is used.
pub unsafe fn capture(info: *const BootInfo, kernel_entry_tsc: u64) -> Result<(), &'static str> {
    if info.is_null() || (info as u64) < HHDM_OFFSET {
        return Err("boot info pointer is not in the direct map");
    }
    // SAFETY: guaranteed by the caller.
    let info = unsafe { &*info };
    if info.magic != MAGIC {
        return Err("bad magic");
    }
    if info.version != VERSION || info.size as usize != size_of::<BootInfo>() {
        return Err("loader and kernel use different boot protocol versions");
    }
    // SAFETY: single-threaded early boot.
    let d = unsafe { &mut *DATA.get() };
    let count = info.memory_map_len as usize;
    // SAFETY: the loader stores the region array in the direct map.
    let src = unsafe {
        core::slice::from_raw_parts((HHDM_OFFSET + info.memory_map_phys) as *const MemoryRegion, count)
    };
    let n = count.min(MAX_REGIONS);
    d.regions[..n].copy_from_slice(&src[..n]);
    d.region_count = n;
    d.regions_truncated = count > MAX_REGIONS;
    d.framebuffer = (info.has_framebuffer != 0).then_some(info.framebuffer);
    d.rsdp = info.rsdp_phys;
    d.hhdm_limit = info.hhdm_limit;
    d.kernel_phys = info.kernel_phys_base;
    d.kernel_virt = info.kernel_virt_base;
    d.kernel_size = info.kernel_size;
    d.stack_phys = info.stack_phys_base;
    d.stack_size = info.stack_size;
    d.loader_entry_tsc = info.loader_entry_tsc;
    d.loader_exit_tsc = info.loader_exit_tsc;
    d.kernel_entry_tsc = kernel_entry_tsc;
    d.firmware_vendor = info.firmware_vendor;
    d.firmware_revision = info.firmware_revision;
    d.uefi_revision = info.uefi_revision;
    d.initrd_phys = info.initrd_phys;
    d.initrd_size = info.initrd_size;
    d.loader_file = (info.loader_file_phys, info.loader_file_size);
    d.kernel_file = (info.kernel_file_phys, info.kernel_file_size);
    d.boot_partition_guid = info.boot_partition_guid;
    let size = info.cmdline_size as usize;
    if info.cmdline_phys != 0 {
        // SAFETY: the loader stores the file in the direct map.
        let text = unsafe { core::slice::from_raw_parts((HHDM_OFFSET + info.cmdline_phys) as *const u8, size) };
        let words = opos_bootinfo::words(text).ok_or(BAD_WORDS)?.as_bytes();
        d.cmdline.0[..words.len()].copy_from_slice(words);
        d.cmdline.1 = words.len();
    }
    Ok(())
}

pub fn data() -> &'static BootData {
    // SAFETY: written once by `capture` during early boot.
    unsafe { &*DATA.get() }
}
