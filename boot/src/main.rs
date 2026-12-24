//! OpOS UEFI boot loader.
//!
//! Loads `\OPOS\KERNEL.ELF` from the boot volume, builds page tables
//! (identity + higher-half direct map + kernel image), collects the memory
//! map, framebuffer and ACPI RSDP, exits boot services and jumps to the
//! kernel. See `opos_bootinfo` for the hand-off contract.

#![no_std]
#![no_main]

#[macro_use]
mod conout;
mod efi;
mod elf;
mod paging;

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::{self, null, null_mut};
use efi::*;
use opos_bootinfo::{self as bi, BootInfo, MemoryKind, MemoryRegion};
use paging::Mapper;

const KERNEL_PATH: &str = "\\OPOS\\KERNEL.ELF";
const KERNEL_STACK_PAGES: usize = 64; // 256 KiB
const PAGE: u64 = 4096;
const MIB2: u64 = 2 << 20;
const GIB: u64 = 1 << 30;

// OS-defined UEFI memory types, so the final memory map tells the kernel
// which pages the loader allocated and why.
const MEM_KERNEL: u32 = 0x8000_0001;
const MEM_BOOT_RECLAIM: u32 = 0x8000_0002;
const MEM_KERNEL_STACK: u32 = 0x8000_0003;
const MEM_INITRD: u32 = 0x8000_0004;
const INITRD_PATH: &str = "\\OPOS\\INITRD.IMG";
const CMDLINE_PATH: &str = "\\OPOS\\CMDLINE.TXT";
const LOADER_PATH: &str = "\\EFI\\BOOT\\BOOTX64.EFI";

#[unsafe(no_mangle)]
pub extern "efiapi" fn efi_main(image: Handle, system_table: *mut SystemTable) -> Status {
    // SAFETY: rdtsc has no preconditions on x86-64.
    let entry_tsc = unsafe { core::arch::x86_64::_rdtsc() };
    // SAFETY: the firmware passes a valid system table.
    let status = unsafe { boot(image, system_table, entry_tsc) };
    // Only reached on failure, while boot services are still available.
    println!("OpOS: boot failed (status {:#x}). Returning to firmware in 10 s.", status);
    // SAFETY: as above.
    unsafe { ((*(*system_table).boot_services).stall)(10_000_000) };
    status
}

macro_rules! check {
    ($expr:expr, $what:expr) => {
        match $expr {
            Ok(v) => v,
            Err(status) => {
                println!("  error: {} ({:#x})", $what, status);
                return status;
            }
        }
    };
}

unsafe fn boot(image: Handle, st: *mut SystemTable, entry_tsc: u64) -> Status {
    // SAFETY: provided by the firmware.
    let st = unsafe { &*st };
    let bs = unsafe { &*st.boot_services };
    conout::init(st.con_out);
    // Disable the 5-minute boot watchdog.
    unsafe { (bs.set_watchdog_timer)(0, 0, 0, null()) };
    println!("OpOS boot loader {}", env!("CARGO_PKG_VERSION"));

    let fb = unsafe { setup_framebuffer(bs) };
    match &fb {
        Some(f) => println!("  display   {}x{} framebuffer at {:#x}", f.width, f.height, f.phys_base),
        None => println!("  display   none (no linear framebuffer)"),
    }

    let kernel_file = check!(unsafe { read_file(bs, image, KERNEL_PATH) }, "reading \\OPOS\\KERNEL.ELF");
    let elf = match elf::parse(kernel_file) {
        Ok(e) => e,
        Err(msg) => {
            println!("  error: invalid kernel image: {}", msg);
            return LOAD_ERROR;
        }
    };
    let kernel_virt = elf.min_vaddr & !(PAGE - 1);
    let kernel_end = (elf.max_vaddr + PAGE - 1) & !(PAGE - 1);
    let kernel_pages = ((kernel_end - kernel_virt) / PAGE) as usize;
    println!("  kernel    {} KiB, entry {:#x}", kernel_file.len() / 1024, elf.entry);

    // Optional initial RAM disk, copied into pages the kernel keeps.
    let initrd = match unsafe { read_file(bs, image, INITRD_PATH) } {
        Ok(data) => {
            let pages = data.len().div_ceil(PAGE as usize);
            let phys = check!(unsafe { alloc_pages(bs, MEM_INITRD, pages) }, "allocating the initrd");
            // SAFETY: freshly allocated, identity-mapped pages.
            unsafe {
                ptr::copy_nonoverlapping(data.as_ptr(), phys as *mut u8, data.len());
                (bs.free_pool)(data.as_ptr() as *mut u8);
            }
            println!("  initrd    {} KiB", data.len() / 1024);
            Some((phys, data.len() as u64))
        }
        Err(_) => {
            println!("  initrd    none");
            None
        }
    };

    // Copies of the boot files for installing OpOS to a disk.
    let keep = |data: &[u8]| -> Option<(u64, u64)> {
        let pages = data.len().div_ceil(PAGE as usize);
        // SAFETY: allocates and fills fresh pages.
        unsafe {
            let phys = alloc_pages(bs, MEM_INITRD, pages).ok()?;
            ptr::copy_nonoverlapping(data.as_ptr(), phys as *mut u8, data.len());
            Some((phys, data.len() as u64))
        }
    };
    let kernel_copy = keep(kernel_file);
    let loader_copy = unsafe { read_file(bs, image, LOADER_PATH) }.ok().and_then(|d| {
        let k = keep(d);
        // SAFETY: allocated by read_file from the pool.
        unsafe { (bs.free_pool)(d.as_ptr() as *mut u8) };
        k
    });
    let boot_partition = unsafe { boot_partition_guid(bs, image) };
    // Stays in the pool: the kernel copies it before it reuses that memory.
    let cmdline = match unsafe { read_file(bs, image, CMDLINE_PATH) } {
        Err(NOT_FOUND) => None,
        file => {
            let words = file.and_then(|f| bi::words(f).ok_or(LOAD_ERROR));
            Some(check!(words, bi::BAD_WORDS))
        }
    };

    // How much physical memory must the direct map cover?
    let ram_end = check!(unsafe { highest_ram_address(bs) }, "reading the memory map");
    let fb_end = fb.map_or(0, |f| f.phys_base + f.size);
    let hhdm_limit = align_up(ram_end.max(fb_end).max(4 * GIB), GIB);
    if hhdm_limit > 256 * 512 * GIB {
        println!("  error: physical address space too large ({:#x})", hhdm_limit);
        return UNSUPPORTED;
    }

    // Page-table pool: PML4 + PDPTs and PDs for the direct map + tables for
    // the kernel image, plus slack.
    let table_pages = 1
        + (hhdm_limit.div_ceil(512 * GIB) + hhdm_limit / GIB) as usize
        + 2
        + (kernel_pages / 512 + 2)
        + 8;
    let pool = check!(unsafe { alloc_pages(bs, MEM_BOOT_RECLAIM, table_pages) }, "allocating page tables");
    // SAFETY: freshly allocated, identity-mapped pages.
    let mut mapper = unsafe { Mapper::new(pool, table_pages) };

    // Load the kernel segments into one contiguous physical block.
    let kernel_phys = check!(unsafe { alloc_pages(bs, MEM_KERNEL, kernel_pages) }, "allocating kernel memory");
    unsafe {
        ptr::write_bytes(kernel_phys as *mut u8, 0, kernel_pages * PAGE as usize);
        for seg in elf.segments() {
            let dst = (kernel_phys + (seg.vaddr - kernel_virt)) as *mut u8;
            ptr::copy_nonoverlapping(kernel_file.as_ptr().add(seg.offset as usize), dst, seg.filesz as usize);
        }
    }
    for seg in elf.segments() {
        let mut v = seg.vaddr & !(PAGE - 1);
        let end = align_up(seg.vaddr + seg.memsz, PAGE);
        while v < end {
            check!(
                mapper.map_4k(v, kernel_phys + (v - kernel_virt), seg.flags & elf::PF_W != 0),
                "mapping the kernel"
            );
            v += PAGE;
        }
    }

    // Identity map [0, hhdm_limit) with 2 MiB pages, then alias it at the HHDM.
    let mut addr = 0;
    while addr < hhdm_limit {
        check!(mapper.map_2m(addr, addr), "building the direct map");
        addr += MIB2;
    }
    let hhdm_slot = ((bi::HHDM_OFFSET >> 39) & 0x1FF) as usize;
    mapper.alias_pml4(0, hhdm_slot, hhdm_limit.div_ceil(512 * GIB) as usize);

    let stack_phys = check!(unsafe { alloc_pages(bs, MEM_KERNEL_STACK, KERNEL_STACK_PAGES) }, "allocating the kernel stack");
    let info_phys = check!(unsafe { alloc_pages(bs, MEM_BOOT_RECLAIM, 1) }, "allocating boot info");
    unsafe { ptr::write_bytes(info_phys as *mut u8, 0, PAGE as usize) };

    // Final memory-map buffers, sized with slack for the allocations below.
    let (map_size, desc_size) = check!(unsafe { memory_map_size(bs) }, "sizing the memory map");
    let map_capacity = map_size + 32 * desc_size;
    let map_buf = check!(
        unsafe { alloc_pages(bs, MEM_BOOT_RECLAIM, map_capacity.div_ceil(PAGE as usize)) },
        "allocating the memory map"
    );
    let max_regions = map_capacity / desc_size + 1;
    let regions_phys = check!(
        unsafe { alloc_pages(bs, MEM_BOOT_RECLAIM, (max_regions * size_of::<MemoryRegion>()).div_ceil(PAGE as usize)) },
        "allocating the region list"
    );

    // Fill in everything except the memory map.
    // SAFETY: `info_phys` is a zeroed, identity-mapped page.
    let info = unsafe { &mut *(info_phys as *mut BootInfo) };
    info.magic = bi::MAGIC;
    info.version = bi::VERSION;
    info.size = size_of::<BootInfo>() as u32;
    info.hhdm_offset = bi::HHDM_OFFSET;
    info.hhdm_limit = hhdm_limit;
    info.memory_map_phys = regions_phys;
    if let Some(f) = fb {
        info.framebuffer = f;
        info.has_framebuffer = 1;
    }
    info.rsdp_phys = unsafe { find_rsdp(st) };
    info.kernel_phys_base = kernel_phys;
    info.kernel_virt_base = kernel_virt;
    info.kernel_size = kernel_pages as u64 * PAGE;
    info.stack_phys_base = stack_phys;
    info.stack_size = KERNEL_STACK_PAGES as u64 * PAGE;
    info.loader_entry_tsc = entry_tsc;
    info.firmware_revision = st.firmware_revision;
    info.uefi_revision = st.hdr.revision;
    if let Some((phys, size)) = initrd {
        info.initrd_phys = phys;
        info.initrd_size = size;
    }
    if let Some((phys, size)) = kernel_copy {
        info.kernel_file_phys = phys;
        info.kernel_file_size = size;
    }
    if let Some((phys, size)) = loader_copy {
        info.loader_file_phys = phys;
        info.loader_file_size = size;
    }
    info.boot_partition_guid = boot_partition;
    if let Some(text) = cmdline {
        info.cmdline_phys = text.as_ptr() as u64;
        info.cmdline_size = text.len() as u64;
    }
    unsafe { copy_vendor(st.firmware_vendor, &mut info.firmware_vendor) };

    println!(
        "  memory    direct map up to {} GiB, {} page tables",
        hhdm_limit / GIB,
        mapper.tables_used()
    );
    println!("  starting kernel");

    // Exit boot services. A changed memory map key means retry.
    let mut attempts = 0;
    let (final_size, final_desc) = loop {
        let mut size = map_capacity;
        let mut key = 0usize;
        let mut dsize = 0usize;
        let mut dver = 0u32;
        let s = unsafe { (bs.get_memory_map)(&mut size, map_buf as *mut u8, &mut key, &mut dsize, &mut dver) };
        if s != SUCCESS {
            return s;
        }
        let s = unsafe { (bs.exit_boot_services)(image, key) };
        if s == SUCCESS {
            break (size, dsize);
        }
        attempts += 1;
        if attempts == 8 {
            return s;
        }
    };
    conout::disable();

    // --- No firmware services from here on. ---
    // SAFETY: the buffers were allocated above and are identity-mapped.
    let regions = unsafe { core::slice::from_raw_parts_mut(regions_phys as *mut MemoryRegion, max_regions) };
    let count = unsafe { convert_memory_map(map_buf, final_size, final_desc, regions) };
    info.memory_map_len = count as u64;
    // SAFETY: rdtsc has no preconditions.
    info.loader_exit_tsc = unsafe { core::arch::x86_64::_rdtsc() };

    let info_virt = bi::HHDM_OFFSET + info_phys;
    let stack_top = bi::HHDM_OFFSET + stack_phys + KERNEL_STACK_PAGES as u64 * PAGE;
    // SAFETY: the new page tables map this code (identity), the stack and
    // the kernel; the kernel entry never returns.
    unsafe {
        core::arch::asm!(
            "cli",
            "mov cr3, {pml4}",
            "mov rsp, {stack}",
            "xor ebp, ebp",
            "push rbp",
            "jmp {entry}",
            pml4 = in(reg) mapper.pml4,
            stack = in(reg) stack_top,
            entry = in(reg) elf.entry,
            in("rdi") info_virt,
            options(noreturn)
        )
    }
}

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

unsafe fn alloc_pages(bs: &BootServices, mem_type: u32, pages: usize) -> Result<u64, Status> {
    let mut addr = 0u64;
    let s = unsafe { (bs.allocate_pages)(ALLOCATE_ANY_PAGES, mem_type, pages, &mut addr) };
    if s == SUCCESS { Ok(addr) } else { Err(s) }
}

/// Returns (current map size in bytes, descriptor size).
unsafe fn memory_map_size(bs: &BootServices) -> Result<(usize, usize), Status> {
    let mut size = 0usize;
    let mut key = 0usize;
    let mut dsize = 0usize;
    let mut dver = 0u32;
    let s = unsafe { (bs.get_memory_map)(&mut size, null_mut(), &mut key, &mut dsize, &mut dver) };
    if s != BUFFER_TOO_SMALL || dsize < size_of::<MemoryDescriptor>() {
        return Err(if s == SUCCESS { LOAD_ERROR } else { s });
    }
    Ok((size, dsize))
}

fn is_ram_type(ty: u32) -> bool {
    matches!(
        ty,
        LOADER_CODE
            | LOADER_DATA
            | BOOT_SERVICES_CODE
            | BOOT_SERVICES_DATA
            | RUNTIME_SERVICES_CODE
            | RUNTIME_SERVICES_DATA
            | CONVENTIONAL_MEMORY
            | ACPI_RECLAIM_MEMORY
            | ACPI_MEMORY_NVS
            | PERSISTENT_MEMORY
    ) || ty >= 0x8000_0000
}

/// End address of the highest RAM descriptor in the current memory map.
unsafe fn highest_ram_address(bs: &BootServices) -> Result<u64, Status> {
    let (size, dsize) = unsafe { memory_map_size(bs)? };
    let capacity = size + 8 * dsize;
    let mut buf: *mut u8 = null_mut();
    let s = unsafe { (bs.allocate_pool)(LOADER_DATA, capacity, &mut buf) };
    if s != SUCCESS {
        return Err(s);
    }
    let mut size = capacity;
    let mut key = 0usize;
    let mut dsize = 0usize;
    let mut dver = 0u32;
    let s = unsafe { (bs.get_memory_map)(&mut size, buf, &mut key, &mut dsize, &mut dver) };
    let mut highest = 0u64;
    if s == SUCCESS {
        for i in 0..size / dsize {
            // SAFETY: within the buffer filled by the firmware.
            let d = unsafe { ptr::read_unaligned(buf.add(i * dsize) as *const MemoryDescriptor) };
            if is_ram_type(d.ty) {
                highest = highest.max(d.physical_start + d.number_of_pages * PAGE);
            }
        }
    }
    unsafe { (bs.free_pool)(buf) };
    if s == SUCCESS { Ok(highest) } else { Err(s) }
}

fn classify(ty: u32) -> MemoryKind {
    match ty {
        CONVENTIONAL_MEMORY | BOOT_SERVICES_CODE | BOOT_SERVICES_DATA => MemoryKind::USABLE,
        LOADER_CODE | LOADER_DATA | MEM_BOOT_RECLAIM => MemoryKind::BOOT_RECLAIMABLE,
        MEM_KERNEL => MemoryKind::KERNEL_IMAGE,
        MEM_KERNEL_STACK => MemoryKind::KERNEL_STACK,
        MEM_INITRD => MemoryKind::INITRD,
        ACPI_RECLAIM_MEMORY => MemoryKind::ACPI_RECLAIMABLE,
        ACPI_MEMORY_NVS => MemoryKind::ACPI_NVS,
        RUNTIME_SERVICES_CODE | RUNTIME_SERVICES_DATA => MemoryKind::RUNTIME_SERVICES,
        MEMORY_MAPPED_IO | MEMORY_MAPPED_IO_PORT_SPACE => MemoryKind::MMIO,
        UNUSABLE_MEMORY | UNACCEPTED_MEMORY => MemoryKind::UNUSABLE,
        PERSISTENT_MEMORY => MemoryKind::PERSISTENT,
        _ => MemoryKind::RESERVED,
    }
}

/// Converts the UEFI memory map into sorted, merged [`MemoryRegion`]s.
/// Runs after ExitBootServices, so it must not allocate.
unsafe fn convert_memory_map(map: u64, size: usize, dsize: usize, out: &mut [MemoryRegion]) -> usize {
    let mut n = 0;
    for i in 0..size / dsize {
        // SAFETY: within the buffer filled by the firmware.
        let d = unsafe { ptr::read_unaligned((map as usize + i * dsize) as *const MemoryDescriptor) };
        if d.number_of_pages == 0 || n == out.len() {
            continue;
        }
        out[n] = MemoryRegion {
            base: d.physical_start,
            len: d.number_of_pages * PAGE,
            kind: classify(d.ty),
            _reserved: 0,
        };
        n += 1;
    }
    // Insertion sort by base (the firmware usually sorts already).
    for i in 1..n {
        let mut j = i;
        while j > 0 && out[j - 1].base > out[j].base {
            out.swap(j - 1, j);
            j -= 1;
        }
    }
    // Merge adjacent regions of the same kind.
    let mut m = 0;
    for i in 0..n {
        if m > 0 && out[m - 1].kind == out[i].kind && out[m - 1].end() == out[i].base {
            out[m - 1].len += out[i].len;
        } else {
            out[m] = out[i];
            m += 1;
        }
    }
    m
}

unsafe fn find_rsdp(st: &SystemTable) -> u64 {
    // SAFETY: the configuration table is provided by the firmware.
    let tables = unsafe { core::slice::from_raw_parts(st.configuration_table, st.number_of_table_entries) };
    let find = |guid: Guid| tables.iter().find(|t| t.vendor_guid == guid).map(|t| t.vendor_table as u64);
    find(ACPI_20_TABLE_GUID).or_else(|| find(ACPI_10_TABLE_GUID)).unwrap_or(0)
}

unsafe fn copy_vendor(src: *const u16, dst: &mut [u8; 64]) {
    if src.is_null() {
        return;
    }
    let mut n = 0;
    for i in 0..128 {
        // SAFETY: NUL-terminated UCS-2 string from the firmware.
        let c = unsafe { src.add(i).read() };
        if c == 0 {
            break;
        }
        let ch = char::from_u32(u32::from(c)).unwrap_or('?');
        let mut b = [0u8; 4];
        let s = ch.encode_utf8(&mut b);
        if n + s.len() > dst.len() {
            break;
        }
        dst[n..n + s.len()].copy_from_slice(s.as_bytes());
        n += s.len();
    }
}

/// Finds the Graphics Output Protocol and returns its linear framebuffer.
/// Keeps the firmware's mode unless it is smaller than 800x600.
unsafe fn setup_framebuffer(bs: &BootServices) -> Option<bi::Framebuffer> {
    let mut iface: *mut c_void = null_mut();
    let s = unsafe { (bs.locate_protocol)(&GRAPHICS_OUTPUT_GUID, null_mut(), &mut iface) };
    if s != SUCCESS || iface.is_null() {
        return None;
    }
    let gop = iface as *mut GraphicsOutput;
    // SAFETY: valid protocol interface from the firmware.
    unsafe {
        let info = &*(*(*gop).mode).info;
        let usable = info.pixel_format <= 2;
        if !usable || info.horizontal_resolution < 800 || info.vertical_resolution < 600 {
            let mut best: Option<(u32, u64)> = None;
            for m in 0..(*(*gop).mode).max_mode {
                let mut size = 0usize;
                let mut mi: *mut GopModeInfo = null_mut();
                if ((*gop).query_mode)(gop, m, &mut size, &mut mi) != SUCCESS || mi.is_null() {
                    continue;
                }
                let i = &*mi;
                let (w, h) = (u64::from(i.horizontal_resolution), u64::from(i.vertical_resolution));
                if i.pixel_format <= 2 && w <= 1920 && h <= 1200 && best.is_none_or(|(_, a)| w * h > a) {
                    best = Some((m, w * h));
                }
                (bs.free_pool)(mi as *mut u8);
            }
            if let Some((m, _)) = best {
                ((*gop).set_mode)(gop, m);
            }
        }
        let mode = &*(*gop).mode;
        let info = &*mode.info;
        let (red, green, blue) = match info.pixel_format {
            0 => (0x0000_00FF, 0x0000_FF00, 0x00FF_0000),
            1 => (0x00FF_0000, 0x0000_FF00, 0x0000_00FF),
            2 => (info.red_mask, info.green_mask, info.blue_mask),
            _ => return None,
        };
        Some(bi::Framebuffer {
            phys_base: mode.frame_buffer_base,
            size: mode.frame_buffer_size as u64,
            width: info.horizontal_resolution,
            height: info.vertical_resolution,
            stride: info.pixels_per_scan_line,
            format: bi::PixelFormat(info.pixel_format),
            red_mask: red,
            green_mask: green,
            blue_mask: blue,
            _reserved: 0,
        })
    }
}

/// Reads a whole file from the volume the loader was started from.
/// The GPT unique GUID of the partition holding this loader, from the
/// device path of its device (Hard Drive media node), or zeros.
unsafe fn boot_partition_guid(bs: &BootServices, image: Handle) -> [u8; 16] {
    unsafe {
        let mut li: *mut c_void = null_mut();
        if (bs.handle_protocol)(image, &LOADED_IMAGE_GUID, &mut li) != SUCCESS {
            return [0; 16];
        }
        let device = (*(li as *const LoadedImage)).device_handle;
        let mut dp: *mut c_void = null_mut();
        if (bs.handle_protocol)(device, &DEVICE_PATH_GUID, &mut dp) != SUCCESS || dp.is_null() {
            return [0; 16];
        }
        let mut node = dp as *const u8;
        for _ in 0..64 {
            let (ty, sub) = (*node, *node.add(1));
            let len = u16::from_le_bytes([*node.add(2), *node.add(3)]) as usize;
            if ty == 0x7F || len < 4 {
                break;
            }
            // Media / Hard Drive with a GPT signature.
            if ty == 0x04 && sub == 0x01 && len >= 42 && *node.add(41) == 0x02 {
                let mut g = [0u8; 16];
                ptr::copy_nonoverlapping(node.add(24), g.as_mut_ptr(), 16);
                return g;
            }
            node = node.add(len);
        }
        [0; 16]
    }
}

unsafe fn read_file(bs: &BootServices, image: Handle, path: &str) -> Result<&'static [u8], Status> {
    unsafe {
        let mut li: *mut c_void = null_mut();
        let s = (bs.handle_protocol)(image, &LOADED_IMAGE_GUID, &mut li);
        if s != SUCCESS {
            return Err(s);
        }
        let device = (*(li as *const LoadedImage)).device_handle;
        let mut fs: *mut c_void = null_mut();
        let s = (bs.handle_protocol)(device, &SIMPLE_FILE_SYSTEM_GUID, &mut fs);
        if s != SUCCESS {
            return Err(s);
        }
        let fs = fs as *mut SimpleFileSystem;
        let mut root: *mut FileProtocol = null_mut();
        let s = ((*fs).open_volume)(fs, &mut root);
        if s != SUCCESS {
            return Err(s);
        }
        let mut name = [0u16; 128];
        for (i, u) in path.encode_utf16().take(127).enumerate() {
            name[i] = u;
        }
        let mut file: *mut FileProtocol = null_mut();
        let s = ((*root).open)(root, &mut file, name.as_ptr(), FILE_MODE_READ, 0);
        ((*root).close)(root);
        if s != SUCCESS {
            return Err(s);
        }
        let result = read_all(bs, file);
        ((*file).close)(file);
        result
    }
}

unsafe fn read_all(bs: &BootServices, file: *mut FileProtocol) -> Result<&'static [u8], Status> {
    unsafe {
        // Seeking to u64::MAX moves to the end of the file (UEFI spec).
        let mut size = 0u64;
        if ((*file).set_position)(file, u64::MAX) != SUCCESS
            || ((*file).get_position)(file, &mut size) != SUCCESS
            || ((*file).set_position)(file, 0) != SUCCESS
        {
            return Err(LOAD_ERROR);
        }
        if size == 0 || size > (512 << 20) {
            return Err(LOAD_ERROR);
        }
        let size = size as usize;
        let mut buf: *mut u8 = null_mut();
        let s = (bs.allocate_pool)(LOADER_DATA, size, &mut buf);
        if s != SUCCESS {
            return Err(s);
        }
        let mut done = 0;
        while done < size {
            let mut n = size - done;
            let s = ((*file).read)(file, &mut n, buf.add(done) as *mut c_void);
            if s != SUCCESS {
                return Err(s);
            }
            if n == 0 {
                break;
            }
            done += n;
        }
        if done != size {
            return Err(LOAD_ERROR);
        }
        Ok(core::slice::from_raw_parts(buf, size))
    }
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    println!("OpOS loader panic: {}", info);
    loop {
        // SAFETY: halting is always safe.
        unsafe { core::arch::asm!("hlt") };
    }
}
