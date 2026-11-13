//! Deliberately breaks the rules in one of several ways (`arg` picks which).
//! The kernel test suite checks that each one only kills this process, with
//! the NTSTATUS Windows would report.
#![no_std]
#![no_main]

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};
use opos_rt::{status, vm};

opos_rt::entry!(main);

static READ_ONLY: [u8; 16] = [7; 16];

#[inline(never)]
#[allow(unconditional_recursion)] // the stack overflow is the point
fn recurse(depth: u64) -> u64 {
    let pad = [depth as u8; 512];
    core::hint::black_box(&pad);
    recurse(depth + 1) + u64::from(pad[0])
}

/// Far-returns to `selector`:`ud2` with the `ud2` placed below 4 GiB, where
/// 32-bit code could reach it. If the selector were usable, the CPU would
/// run the `ud2` (same encoding in 32-bit code): ILLEGAL_INSTRUCTION. The
/// far return itself must fault instead: ACCESS_VIOLATION.
fn far_return(selector: u64) -> u32 {
    let Ok(code) = opos_rt::alloc(4096, vm::PAGE_EXECUTE_READWRITE) else { return 3 };
    if code as usize >= 1 << 32 {
        return 5;
    }
    // SAFETY: committed, writable memory; then a deliberate far return.
    unsafe {
        write_volatile(code, 0x0F);
        write_volatile(code.add(1), 0x0B);
        asm!("push {sel}", "push {ip}", "retfq", sel = in(reg) selector, ip = in(reg) code as u64, options(noreturn));
    }
}

/// Commits memory 16 MiB at a time and touches every page, until the
/// kernel refuses to commit more (the status is returned) or has no frame
/// left for us (the process is killed with STATUS_NO_MEMORY).
fn exhaust_memory() -> u32 {
    const CHUNK: usize = 16 << 20;
    loop {
        match opos_rt::alloc(CHUNK, vm::PAGE_READWRITE) {
            Ok(p) => {
                for off in (0..CHUNK).step_by(4096) {
                    // SAFETY: committed read-write memory.
                    unsafe { write_volatile(p.add(off), 1) };
                }
            }
            Err(s) if s == status::COMMITMENT_LIMIT || s == status::NO_MEMORY => return s as u32,
            Err(_) => return 3,
        }
    }
}

fn main(kind: u64) -> u32 {
    // SAFETY: none of this is safe; that is the point.
    unsafe {
        match kind {
            1 => drop(read_volatile(core::ptr::null::<u8>())),
            2 => write_volatile(READ_ONLY.as_ptr() as *mut u8, 1),
            3 => {
                let code = [0xC3u8; 16]; // `ret` on the (no-execute) stack
                let f: extern "C" fn() = core::mem::transmute(code.as_ptr());
                f();
            }
            4 => drop(read_volatile(0xFFFF_8000_0000_0000usize as *const u8)),
            5 => asm!("cli"),
            6 => asm!("ud2"),
            7 => {
                let zero = core::hint::black_box(0u64);
                asm!("div {0}", in(reg) zero, inout("rax") 1u64 => _, inout("rdx") 0u64 => _);
            }
            8 => asm!("int3"),
            9 => drop(core::hint::black_box(recurse(0))),
            10 => {
                let f: extern "C" fn() = core::mem::transmute(0xFFFF_FFFF_8000_0000usize);
                f();
            }
            11 => drop(read_volatile(0x8000_0000_0000_0000usize as *const u8)),
            12 => asm!("in al, dx", out("al") _, in("dx") 0x60u16),
            13 => write_volatile(main as *const () as *mut u8, 0x90),
            // Far return to selector 0x1B, the slot a 32-bit user code
            // segment would use, then the same through the (empty) LDT.
            14 => return far_return(0x1B),
            15 => return far_return(0x07),
            16 => return exhaust_memory(),
            _ => return 2,
        }
    }
    1 // only reached if the fault did not happen
}
