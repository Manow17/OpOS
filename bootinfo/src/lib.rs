//! The OpOS boot protocol.
//!
//! The UEFI loader fills a [`BootInfo`] and jumps to the kernel entry point
//! with a pointer to it in `rdi` (System V ABI). At that moment:
//!
//! * interrupts are disabled and boot services have been exited;
//! * all physical RAM below [`BootInfo::hhdm_limit`] is mapped twice: identity
//!   and at [`HHDM_OFFSET`] (the "higher-half direct map");
//! * the kernel ELF segments are mapped at their linked virtual addresses;
//! * `rsp` points to the top of a [`BootInfo::stack_size`]-byte stack.
//!
//! All addresses stored in [`BootInfo`] are physical unless noted otherwise.

#![no_std]

/// `b"OpOSBoot"` as a little-endian u64.
pub const MAGIC: u64 = u64::from_le_bytes(*b"OpOSBoot");
/// Bumped whenever the layout of [`BootInfo`] changes.
pub const VERSION: u32 = 4;
/// Virtual address at which physical address 0 is mapped.
pub const HHDM_OFFSET: u64 = 0xFFFF_8000_0000_0000;

/// The longest `\OPOS\CMDLINE.TXT`.
pub const WORDS_MAX: usize = 1024;
/// What loader and kernel say of one that is there and cannot be used. They
/// do not start OpOS then: `opos.probe`, which keeps it from the PC's disks,
/// may be what it says.
pub const BAD_WORDS: &str = "\\OPOS\\CMDLINE.TXT is damaged or not plain text";

/// The words of such a file: some printable ASCII, or `None`.
pub fn words(file: &[u8]) -> Option<&str> {
    let plain = file.len() <= WORDS_MAX && file.iter().all(|b| b.is_ascii_graphic() || b.is_ascii_whitespace());
    let text = core::str::from_utf8(file).ok().filter(|_| plain)?.trim();
    (!text.is_empty()).then_some(text)
}

/// What a physical memory region is used for.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MemoryKind(pub u32);

impl MemoryKind {
    /// Free RAM.
    pub const USABLE: Self = Self(1);
    /// RAM used by the loader (page tables, this structure, the memory map).
    /// The kernel may reuse it once it has copied what it needs.
    pub const BOOT_RECLAIMABLE: Self = Self(2);
    /// The loaded kernel image.
    pub const KERNEL_IMAGE: Self = Self(3);
    /// The initial kernel stack.
    pub const KERNEL_STACK: Self = Self(4);
    pub const ACPI_RECLAIMABLE: Self = Self(5);
    pub const ACPI_NVS: Self = Self(6);
    pub const RUNTIME_SERVICES: Self = Self(7);
    pub const MMIO: Self = Self(8);
    pub const RESERVED: Self = Self(9);
    pub const UNUSABLE: Self = Self(10);
    pub const PERSISTENT: Self = Self(11);
    /// The initial RAM disk (boot programs); kept for the kernel's lifetime.
    pub const INITRD: Self = Self(12);

    pub fn name(self) -> &'static str {
        match self {
            Self::USABLE => "usable",
            Self::BOOT_RECLAIMABLE => "boot-reclaimable",
            Self::KERNEL_IMAGE => "kernel",
            Self::KERNEL_STACK => "kernel-stack",
            Self::ACPI_RECLAIMABLE => "acpi-reclaimable",
            Self::ACPI_NVS => "acpi-nvs",
            Self::RUNTIME_SERVICES => "uefi-runtime",
            Self::MMIO => "mmio",
            Self::RESERVED => "reserved",
            Self::UNUSABLE => "unusable",
            Self::PERSISTENT => "persistent",
            Self::INITRD => "initrd",
            _ => "unknown",
        }
    }

    /// True for regions backed by ordinary RAM that belong in the direct map.
    pub fn is_ram(self) -> bool {
        matches!(
            self,
            Self::USABLE
                | Self::BOOT_RECLAIMABLE
                | Self::KERNEL_IMAGE
                | Self::KERNEL_STACK
                | Self::ACPI_RECLAIMABLE
                | Self::ACPI_NVS
                | Self::RUNTIME_SERVICES
                | Self::PERSISTENT
                | Self::INITRD
        )
    }
}

/// One entry of the physical memory map. Entries are sorted by `base`,
/// do not overlap, and adjacent entries of the same kind are merged.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MemoryRegion {
    pub base: u64,
    pub len: u64,
    pub kind: MemoryKind,
    pub _reserved: u32,
}

impl MemoryRegion {
    pub const EMPTY: Self = Self { base: 0, len: 0, kind: MemoryKind(0), _reserved: 0 };

    pub fn end(&self) -> u64 {
        self.base + self.len
    }
}

/// Layout of a framebuffer pixel. Pixels are always 32 bits wide.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PixelFormat(pub u32);

impl PixelFormat {
    /// Byte 0 = red, 1 = green, 2 = blue.
    pub const RGBX: Self = Self(0);
    /// Byte 0 = blue, 1 = green, 2 = red.
    pub const BGRX: Self = Self(1);
    /// Channel positions given by the masks in [`Framebuffer`].
    pub const BITMASK: Self = Self(2);
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Framebuffer {
    pub phys_base: u64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    /// Pixels (not bytes) per scan line.
    pub stride: u32,
    pub format: PixelFormat,
    pub red_mask: u32,
    pub green_mask: u32,
    pub blue_mask: u32,
    pub _reserved: u32,
}

#[repr(C)]
pub struct BootInfo {
    pub magic: u64,
    pub version: u32,
    /// `size_of::<BootInfo>()` as seen by the loader.
    pub size: u32,
    pub hhdm_offset: u64,
    /// Physical memory in `[0, hhdm_limit)` is direct-mapped by the loader.
    pub hhdm_limit: u64,
    /// Physical address of `memory_map_len` [`MemoryRegion`]s.
    pub memory_map_phys: u64,
    pub memory_map_len: u64,
    pub framebuffer: Framebuffer,
    /// Non-zero if `framebuffer` is valid.
    pub has_framebuffer: u32,
    pub _pad0: u32,
    /// Physical address of the ACPI RSDP, or 0.
    pub rsdp_phys: u64,
    pub kernel_phys_base: u64,
    pub kernel_virt_base: u64,
    pub kernel_size: u64,
    pub stack_phys_base: u64,
    pub stack_size: u64,
    /// TSC when the loader's entry point ran.
    pub loader_entry_tsc: u64,
    /// TSC right before the loader jumped to the kernel.
    pub loader_exit_tsc: u64,
    /// Firmware vendor as UTF-8 (truncated), NUL-padded.
    pub firmware_vendor: [u8; 64],
    pub firmware_revision: u32,
    pub uefi_revision: u32,
    /// Physical address and size of `\OPOS\INITRD.IMG`, or 0 if absent.
    pub initrd_phys: u64,
    pub initrd_size: u64,
    /// The unmodified boot files, kept for installing to a disk (0 if the
    /// loader could not read them): `\EFI\BOOT\BOOTX64.EFI` and
    /// `\OPOS\KERNEL.ELF`. They live in INITRD memory.
    pub loader_file_phys: u64,
    pub loader_file_size: u64,
    pub kernel_file_phys: u64,
    pub kernel_file_size: u64,
    /// GPT unique GUID of the partition the loader was started from, or
    /// all zeros (e.g. a CD).
    pub boot_partition_guid: [u8; 16],
    /// `\OPOS\CMDLINE.TXT`, words for the kernel's command line, or 0 if
    /// absent. In boot-reclaimable memory.
    pub cmdline_phys: u64,
    pub cmdline_size: u64,
}
