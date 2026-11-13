//! Global descriptor table and task state segment.
//!
//! Selector layout (chosen for `syscall`/`sysret`):
//! 0x08 kernel code, 0x10 kernel data, 0x18 null (see below),
//! 0x20 user data, 0x28 user code (64-bit), 0x30 TSS.
//!
//! SYSRET derives the user selectors from STAR (base 0x18: SS = 0x20,
//! CS = 0x28) without reading those descriptors, so slot 0x18 can stay null.
//! It must: a 32-bit user code segment would let ring 3 switch to
//! compatibility mode with a far return, where `syscall` enters the kernel
//! through CSTAR with the user's stack and GS base. With no such segment
//! (and no LDT or call gates) user code can only ever run in 64-bit mode.

use crate::sync::RacyCell;
use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;

pub const KERNEL_CS: u16 = 0x08;
pub const KERNEL_DS: u16 = 0x10;
/// SYSRET base selector. The descriptor itself is null: no 32-bit user code.
pub const USER_CS32: u16 = 0x18 | 3;
pub const USER_DS: u16 = 0x20 | 3;
pub const USER_CS: u16 = 0x28 | 3;
pub const TSS_SELECTOR: u16 = 0x30;

/// Interrupt stack table slots (1-based, as stored in IDT entries).
pub const IST_DOUBLE_FAULT: u8 = 1;
pub const IST_NMI: u8 = 2;
pub const IST_MACHINE_CHECK: u8 = 3;

const IST_STACK_SIZE: usize = 16 * 1024;

#[repr(C, packed)]
pub struct Tss {
    reserved0: u32,
    pub rsp: [u64; 3],
    reserved1: u64,
    pub ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    pub iomap_base: u16,
}

#[repr(C, align(16))]
struct Gdt([u64; 8]);

/// One CPU's GDT and TSS. Every CPU needs its own TSS.
pub struct CpuTables {
    gdt: Gdt,
    tss: Tss,
}

impl CpuTables {
    pub const fn new() -> Self {
        Self {
            gdt: Gdt([0; 8]),
            tss: Tss { reserved0: 0, rsp: [0; 3], reserved1: 0, ist: [0; 7], reserved2: 0, reserved3: 0, iomap_base: 0 },
        }
    }
}

#[repr(C, packed)]
pub struct DescriptorPointer {
    pub limit: u16,
    pub base: u64,
}

#[repr(C, align(16))]
pub struct Stack<const N: usize>(UnsafeCell<[u8; N]>);

// SAFETY: a stack is only used by the CPU it is assigned to.
unsafe impl<const N: usize> Sync for Stack<N> {}

impl<const N: usize> Stack<N> {
    pub const fn new() -> Self {
        Self(UnsafeCell::new([0; N]))
    }

    pub fn top(&self) -> u64 {
        self.0.get() as u64 + N as u64
    }
}

static BSP_TABLES: RacyCell<CpuTables> = RacyCell::new(CpuTables::new());
static BSP_DOUBLE_FAULT_STACK: Stack<IST_STACK_SIZE> = Stack::new();
static BSP_NMI_STACK: Stack<IST_STACK_SIZE> = Stack::new();
static BSP_MACHINE_CHECK_STACK: Stack<IST_STACK_SIZE> = Stack::new();

pub fn init_bsp() {
    // SAFETY: single-threaded early boot; the tables live forever.
    unsafe {
        let t = BSP_TABLES.get();
        (*t).tss.ist[usize::from(IST_DOUBLE_FAULT - 1)] = BSP_DOUBLE_FAULT_STACK.top();
        (*t).tss.ist[usize::from(IST_NMI - 1)] = BSP_NMI_STACK.top();
        (*t).tss.ist[usize::from(IST_MACHINE_CHECK - 1)] = BSP_MACHINE_CHECK_STACK.top();
        load(t);
    }
}

/// The boot processor's tables.
pub fn bsp_tables() -> *mut CpuTables {
    BSP_TABLES.get()
}

/// Sets the stack the CPU switches to on an interrupt from user mode.
///
/// # Safety
/// `tables` must be the current CPU's tables.
pub unsafe fn set_rsp0(tables: *mut CpuTables, rsp0: u64) {
    unsafe { (*tables).tss.rsp[0] = rsp0 };
}

/// Loads `tables` on the current (application) processor. `ist` holds the
/// tops of the double-fault, NMI and machine-check stacks.
///
/// # Safety
/// `tables` must be used by this CPU only and live forever.
pub unsafe fn init_ap(tables: *mut CpuTables, ist: [u64; 3]) {
    unsafe {
        (*tables).tss.ist[usize::from(IST_DOUBLE_FAULT - 1)] = ist[0];
        (*tables).tss.ist[usize::from(IST_NMI - 1)] = ist[1];
        (*tables).tss.ist[usize::from(IST_MACHINE_CHECK - 1)] = ist[2];
        load(tables);
    }
}

/// Loads the GDT and TSS. Note: this reloads FS and GS with the null
/// selector, which clears their base addresses; set the GS base afterwards.
unsafe fn load(t: *mut CpuTables) {
    unsafe {
        (*t).tss.iomap_base = size_of::<Tss>() as u16;
        let tss = &raw const (*t).tss as u64;
        let limit = (size_of::<Tss>() - 1) as u64;
        let g = &mut (*t).gdt.0;
        g[0] = 0;
        g[1] = 0x00AF_9A00_0000_FFFF; // kernel code: 64-bit, DPL 0
        g[2] = 0x00CF_9200_0000_FFFF; // kernel data
        g[3] = 0; // no 32-bit user code segment (see the module comment)
        g[4] = 0x00CF_F200_0000_FFFF; // user data, DPL 3
        g[5] = 0x00AF_FA00_0000_FFFF; // user code: 64-bit, DPL 3
        g[6] = (limit & 0xFFFF)
            | ((tss & 0xFF_FFFF) << 16)
            | (0x89 << 40) // present, 64-bit available TSS
            | (((limit >> 16) & 0xF) << 48)
            | (((tss >> 24) & 0xFF) << 56);
        g[7] = tss >> 32;

        let ptr = DescriptorPointer { limit: (size_of::<Gdt>() - 1) as u16, base: g.as_ptr() as u64 };
        asm!("lgdt [{}]", in(reg) &raw const ptr, options(readonly, nostack, preserves_flags));
        // Reload CS with a far return, then the data segments.
        asm!(
            "push {cs}",
            "lea {tmp}, [rip + 2f]",
            "push {tmp}",
            "retfq",
            "2:",
            "mov ds, {ds:x}",
            "mov es, {ds:x}",
            "mov ss, {ds:x}",
            "mov fs, {zero:x}",
            "mov gs, {zero:x}",
            cs = in(reg) u64::from(KERNEL_CS),
            ds = in(reg) u64::from(KERNEL_DS),
            zero = in(reg) 0u64,
            tmp = out(reg) _,
            options(preserves_flags),
        );
        asm!("ltr {:x}", in(reg) u64::from(TSS_SELECTOR), options(nostack, preserves_flags));
        // No LDT: whatever the firmware (or the reset state of an AP) left
        // in LDTR is dropped, so a selector that names the LDT always faults.
        asm!("lldt {:x}", in(reg) 0u64, options(nostack, preserves_flags));
    }
}

/// The LDT selector loaded on this CPU (0 = none).
pub fn ldtr() -> u16 {
    let s: u16;
    // SAFETY: `sldt` only reads LDTR.
    unsafe { asm!("sldt {:x}", out(reg) s, options(nomem, nostack, preserves_flags)) };
    s
}

/// The descriptors of the GDT loaded on this CPU (read back with `sgdt`).
pub fn loaded_descriptors() -> &'static [u64] {
    let mut ptr = DescriptorPointer { limit: 0, base: 0 };
    // SAFETY: `sgdt` only stores the GDTR into `ptr`.
    unsafe { asm!("sgdt [{}]", in(reg) &raw mut ptr, options(nostack, preserves_flags)) };
    let (base, limit) = (ptr.base, ptr.limit);
    // SAFETY: the loaded GDT is a live `Gdt` that is never freed.
    unsafe { core::slice::from_raw_parts(base as *const u64, (usize::from(limit) + 1) / 8) }
}
