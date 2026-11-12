//! CPU control registers, MSRs, CPUID and interrupt-flag helpers.

use crate::sync::RacyCell;
use core::arch::asm;
use core::arch::x86_64::CpuidResult;

pub const MSR_EFER: u32 = 0xC000_0080;
pub const MSR_PAT: u32 = 0x277;
pub const EFER_NXE: u64 = 1 << 11;
pub const CR0_WP: u64 = 1 << 16;
pub const CR4_PGE: u64 = 1 << 7;

/// PAT layout used by OpOS: entries 0-6 keep their reset defaults
/// (WB, WT, UC-, UC, WB, WT, UC-) and entry 7 becomes write-combining.
pub const PAT_VALUE: u64 = 0x0107_0406_0007_0406;

#[inline]
pub fn interrupts_enabled() -> bool {
    let flags: u64;
    // SAFETY: reads RFLAGS via the stack.
    unsafe { asm!("pushfq", "pop {}", out(reg) flags, options(preserves_flags)) };
    flags & (1 << 9) != 0
}

#[inline]
pub fn disable_interrupts() {
    // SAFETY: masking interrupts is always memory-safe.
    unsafe { asm!("cli", options(nostack)) };
}

#[inline]
pub fn enable_interrupts() {
    // SAFETY: an IDT is installed before interrupts are first enabled.
    unsafe { asm!("sti", options(nostack)) };
}

/// Enables interrupts and halts until the next one. `sti` takes effect after
/// the following instruction, so no wake-up can be lost in between.
#[inline]
pub fn enable_interrupts_and_halt() {
    // SAFETY: as for `enable_interrupts`.
    unsafe { asm!("sti", "hlt", options(nostack)) };
}

pub fn halt_forever() -> ! {
    loop {
        disable_interrupts();
        // SAFETY: halting is always safe.
        unsafe { asm!("hlt", options(nostack)) };
    }
}

#[inline]
#[allow(unused_unsafe)]
pub fn rdtsc() -> u64 {
    // SAFETY: rdtsc has no preconditions on x86-64.
    unsafe { core::arch::x86_64::_rdtsc() }
}

#[inline]
#[allow(unused_unsafe)]
pub fn cpuid(leaf: u32, subleaf: u32) -> CpuidResult {
    // SAFETY: cpuid exists on every x86-64 CPU.
    unsafe { core::arch::x86_64::__cpuid_count(leaf, subleaf) }
}

/// # Safety
/// The MSR must exist on this CPU.
#[inline]
pub unsafe fn rdmsr(msr: u32) -> u64 {
    let (lo, hi): (u32, u32);
    unsafe { asm!("rdmsr", in("ecx") msr, out("eax") lo, out("edx") hi, options(nomem, nostack, preserves_flags)) };
    (u64::from(hi) << 32) | u64::from(lo)
}

/// # Safety
/// The MSR must exist and the value must be valid for it.
#[inline]
pub unsafe fn wrmsr(msr: u32, value: u64) {
    unsafe {
        asm!("wrmsr", in("ecx") msr, in("eax") value as u32, in("edx") (value >> 32) as u32,
             options(nostack, preserves_flags))
    };
}

macro_rules! read_cr {
    ($name:ident, $reg:literal) => {
        #[inline]
        pub fn $name() -> u64 {
            let v: u64;
            // SAFETY: reading a control register has no side effects.
            unsafe { asm!(concat!("mov {}, ", $reg), out(reg) v, options(nomem, nostack, preserves_flags)) };
            v
        }
    };
}
read_cr!(read_cr0, "cr0");
read_cr!(read_cr2, "cr2");
read_cr!(read_cr3, "cr3");
read_cr!(read_cr4, "cr4");

/// # Safety
/// Changing CR0 can disable paging or protection.
#[inline]
pub unsafe fn write_cr0(v: u64) {
    unsafe { asm!("mov cr0, {}", in(reg) v, options(nostack, preserves_flags)) };
}

/// # Safety
/// `pml4` must be a valid top-level page table that maps the running code.
#[inline]
pub unsafe fn write_cr3(pml4: u64) {
    unsafe { asm!("mov cr3, {}", in(reg) pml4, options(nostack, preserves_flags)) };
}

/// # Safety
/// Changing CR4 alters paging and feature behaviour.
#[inline]
pub unsafe fn write_cr4(v: u64) {
    unsafe { asm!("mov cr4, {}", in(reg) v, options(nostack, preserves_flags)) };
}

/// Flushes one page from the TLB.
#[inline]
pub fn invlpg(addr: u64) {
    // SAFETY: invalidating a TLB entry is always safe.
    unsafe { asm!("invlpg [{}]", in(reg) addr, options(nostack, preserves_flags)) };
}

#[derive(Clone, Copy)]
pub struct Features {
    pub vendor: [u8; 12],
    pub brand: [u8; 48],
    pub max_leaf: u32,
    pub max_ext_leaf: u32,
    pub nx: bool,
    pub pages_1g: bool,
    pub pat: bool,
    pub apic: bool,
    pub x2apic: bool,
    pub tsc_deadline: bool,
    pub invariant_tsc: bool,
    pub hypervisor: bool,
}

impl Features {
    pub fn vendor(&self) -> &str {
        core::str::from_utf8(&self.vendor).unwrap_or("?")
    }

    pub fn brand(&self) -> &str {
        let end = self.brand.iter().position(|&b| b == 0).unwrap_or(48);
        core::str::from_utf8(&self.brand[..end]).unwrap_or("?").trim()
    }
}

static FEATURES: RacyCell<Features> = RacyCell::new(Features {
    vendor: [0; 12],
    brand: [0; 48],
    max_leaf: 0,
    max_ext_leaf: 0,
    nx: false,
    pages_1g: false,
    pat: false,
    apic: false,
    x2apic: false,
    tsc_deadline: false,
    invariant_tsc: false,
    hypervisor: false,
});

/// Fills [`features`]. Called once on the BSP before anything reads them.
pub fn detect_features() {
    let mut f = *features();
    let r0 = cpuid(0, 0);
    f.max_leaf = r0.eax;
    f.vendor[0..4].copy_from_slice(&r0.ebx.to_le_bytes());
    f.vendor[4..8].copy_from_slice(&r0.edx.to_le_bytes());
    f.vendor[8..12].copy_from_slice(&r0.ecx.to_le_bytes());
    if f.max_leaf >= 1 {
        let r1 = cpuid(1, 0);
        f.x2apic = r1.ecx & (1 << 21) != 0;
        f.tsc_deadline = r1.ecx & (1 << 24) != 0;
        f.hypervisor = r1.ecx & (1 << 31) != 0;
        f.apic = r1.edx & (1 << 9) != 0;
        f.pat = r1.edx & (1 << 16) != 0;
    }
    f.max_ext_leaf = cpuid(0x8000_0000, 0).eax;
    if f.max_ext_leaf >= 0x8000_0001 {
        let r = cpuid(0x8000_0001, 0);
        f.nx = r.edx & (1 << 20) != 0;
        f.pages_1g = r.edx & (1 << 26) != 0;
    }
    if f.max_ext_leaf >= 0x8000_0004 {
        for (i, leaf) in (0x8000_0002u32..=0x8000_0004).enumerate() {
            let r = cpuid(leaf, 0);
            for (j, reg) in [r.eax, r.ebx, r.ecx, r.edx].iter().enumerate() {
                let o = i * 16 + j * 4;
                f.brand[o..o + 4].copy_from_slice(&reg.to_le_bytes());
            }
        }
    }
    if f.max_ext_leaf >= 0x8000_0007 {
        f.invariant_tsc = cpuid(0x8000_0007, 0).edx & (1 << 8) != 0;
    }
    // SAFETY: single-threaded early boot; nothing holds a reference yet.
    unsafe { *FEATURES.get() = f };
}

pub fn features() -> &'static Features {
    // SAFETY: written once by `detect_features` during early boot.
    unsafe { &*FEATURES.get() }
}

/// Turns on no-execute pages, supervisor write protection, global pages and
/// the OpOS PAT layout.
///
/// # Safety
/// Must run once per CPU during early boot.
pub unsafe fn enable_protection_features() {
    let f = features();
    unsafe {
        if f.nx {
            wrmsr(MSR_EFER, rdmsr(MSR_EFER) | EFER_NXE);
        }
        write_cr0(read_cr0() | CR0_WP);
        write_cr4(read_cr4() | CR4_PGE);
        if f.pat {
            wrmsr(MSR_PAT, PAT_VALUE);
        }
    }
}
