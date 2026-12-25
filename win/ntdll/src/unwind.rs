//! Stack walking: `RtlCaptureContext`, `RtlLookupFunctionEntry`,
//! `RtlVirtualUnwind` and `RtlCaptureStackBackTrace`. The unwinding itself
//! is `opos_rtl::unwind` (tested against Windows' own on the host); this is
//! the glue to the loader's image table and to the CONTEXT record.

use crate::{dyntable, except, ldr};
use core::arch::naked_asm;
use opos_rtl::unwind::{self, Context, Function, Image, Locations, Memory, RSP, UNW_FLAG_NHANDLER};
use opos_winabi::context as cx;

const STATUS_BAD_FUNCTION_TABLE: i32 = 0xC000_00FFu32 as i32;

/// The unwinder reads the stack and the images directly, as Windows' does:
/// a bad address faults.
struct Direct;

impl Memory for Direct {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Option<()> {
        // SAFETY: see above.
        unsafe { core::ptr::copy_nonoverlapping(addr as *const u8, buf.as_mut_ptr(), buf.len()) };
        Some(())
    }
}

/// Stores the caller's registers in `context` as they are at the call:
/// rip is the return address and rsp the stack pointer after the return;
/// the integer, segment and flags registers, MXCSR and the FXSAVE area
/// (x87, XMM0-15). ContextFlags becomes CONTEXT_FULL | CONTEXT_SEGMENTS.
/// The bytes written are those Windows' writes (0x30-0x48, 0x78-0x2A0).
/// Changes rax, rdx and the flags. `context` must be 16-byte aligned (as
/// CONTEXT is).
///
/// # Safety
/// `context` points to a writable CONTEXT record.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCaptureContext(context: *mut Context) {
    naked_asm!(
        "pushfq",
        "mov [rcx + {rax}], rax",
        "pop rax",
        "mov [rcx + {eflags}], eax",
        "mov [rcx + {rcx}], rcx",
        "mov [rcx + {rdx}], rdx",
        "mov [rcx + {rbx}], rbx",
        "mov [rcx + {rbp}], rbp",
        "mov [rcx + {rsi}], rsi",
        "mov [rcx + {rdi}], rdi",
        "mov [rcx + {r8}], r8",
        "mov [rcx + {r9}], r9",
        "mov [rcx + {r10}], r10",
        "mov [rcx + {r11}], r11",
        "mov [rcx + {r12}], r12",
        "mov [rcx + {r13}], r13",
        "mov [rcx + {r14}], r14",
        "mov [rcx + {r15}], r15",
        // The caller's view: the return address and the stack above it.
        "lea rax, [rsp + 8]",
        "mov [rcx + {rsp}], rax",
        "mov rax, [rsp]",
        "mov [rcx + {rip}], rax",
        "mov word ptr [rcx + {cs}], cs",
        "mov word ptr [rcx + {ds}], ds",
        "mov word ptr [rcx + {es}], es",
        "mov word ptr [rcx + {fs}], fs",
        "mov word ptr [rcx + {gs}], gs",
        "mov word ptr [rcx + {ss}], ss",
        "stmxcsr dword ptr [rcx + {mxcsr}]",
        // A processor's FXSAVE writes all of the x87 part; an emulated one
        // (QEMU) leaves the last opcode and the reserved top of each x87
        // register alone. Cleared first, they read as zero either way.
        "xor eax, eax",
        "mov edx, {x87_qwords}",
        "3:",
        "mov [rcx + rdx * 8 + {flt} - 8], rax",
        "dec edx",
        "jnz 3b",
        "fxsave [rcx + {flt}]",
        "mov dword ptr [rcx + {flags}], {full}",
        "ret",
        rax = const cx::RAX,
        rcx = const cx::RCX,
        rdx = const cx::RDX,
        rbx = const cx::RBX,
        rsp = const cx::RSP,
        rbp = const cx::RBP,
        rsi = const cx::RSI,
        rdi = const cx::RDI,
        r8 = const cx::R8,
        r9 = const cx::R9,
        r10 = const cx::R10,
        r11 = const cx::R11,
        r12 = const cx::R12,
        r13 = const cx::R13,
        r14 = const cx::R14,
        r15 = const cx::R15,
        rip = const cx::RIP,
        eflags = const cx::EFLAGS,
        cs = const cx::SEG_CS,
        ds = const cx::SEG_DS,
        es = const cx::SEG_ES,
        fs = const cx::SEG_FS,
        gs = const cx::SEG_GS,
        ss = const cx::SEG_SS,
        mxcsr = const cx::MX_CSR,
        flt = const cx::FLT_SAVE,
        x87_qwords = const (cx::XMM0 - cx::FLT_SAVE) / 8,
        flags = const cx::CONTEXT_FLAGS,
        full = const cx::CONTEXT_FULL | cx::CONTEXT_SEGMENTS,
    )
}

/// The RUNTIME_FUNCTION entry covering `pc` (null for code without one:
/// leaf functions, and code in no loaded image). `*image_base` receives
/// the base of the image containing `pc`, even when no entry covers it;
/// it is left alone for a `pc` in no image (both as on Windows), unless a
/// table that the program added has an entry (see [`dyntable`]). Uses the
/// loader's lock-free image table, so it may run while any thread holds
/// the loader lock. The history table is only a cache: unused.
///
/// # Safety
/// `image_base` is writable or null.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlLookupFunctionEntry(pc: u64, image_base: *mut u64, _history: usize) -> usize {
    let (entry, base) = match ldr::image_of(pc) {
        Some(image) => (unwind::lookup_entry(&Direct, &image, pc).unwrap_or(0), image.base),
        None => match dyntable::lookup(&Direct, pc) {
            Some(found) => found,
            None => return 0,
        },
    };
    if !image_base.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { image_base.write(base) };
    }
    entry as usize
}

/// Undoes one frame: `context`, the context at `pc` in the function of
/// `entry` (in the image at `image_base`), becomes its caller's. Returns
/// the frame's language handler of `handler_type` (UNW_FLAG_EHANDLER,
/// UNW_FLAG_UHANDLER), if any, with its data in `*handler_data`;
/// `*establisher` receives the establisher frame and, if given,
/// `pointers` (KNONVOLATILE_CONTEXT_POINTERS) where each register restored
/// from the stack was found. Malformed unwind information raises
/// STATUS_BAD_FUNCTION_TABLE.
///
/// # Safety
/// `entry` and `context` are valid; `handler_data`, `establisher` and
/// `pointers` are writable or null.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "system" fn RtlVirtualUnwind(
    handler_type: u32,
    image_base: u64,
    pc: u64,
    entry: *const Function,
    context: *mut Context,
    handler_data: *mut usize,
    establisher: *mut u64,
    pointers: *mut Locations,
) -> usize {
    // Without the image's table (code the loader did not map), a relative
    // jump at the end of the function counts as a tail call only if it
    // leaves the function or goes to its start.
    let image = ldr::image_of(image_base).filter(|i| i.base == image_base).unwrap_or(Image { base: image_base, size: 0, table: 0, count: 0 });
    // SAFETY: the caller's entry, context and optional save locations.
    let (f, context, pointers) = unsafe { (entry.read_unaligned(), &mut *context, pointers.as_mut()) };
    let Ok(step) = unwind::virtual_unwind_context(handler_type, &image, pc, f, context, pointers, &Direct) else {
        except::raise_status(STATUS_BAD_FUNCTION_TABLE)
    };
    if !establisher.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { establisher.write(step.establisher) };
    }
    let Some(handler) = step.handler else { return 0 };
    if !handler_data.is_null() {
        // SAFETY: as above.
        unsafe { handler_data.write(step.handler_data as usize) };
    }
    handler as usize
}

/// What a stack walk that must not fault reads: the thread's stack, the
/// loaded images, and what a table of the program's own refers to. Anything
/// else is refused (the walk ends there).
struct Bounded {
    low: u64,
    high: u64,
    /// The base of the program's table in use; its numbers have 32 bits.
    made: Option<u64>,
}

impl Memory for Bounded {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Option<()> {
        let end = addr.checked_add(buf.len() as u64)?;
        let in_stack = addr >= self.low && end <= self.high;
        let in_made = self.made.is_some_and(|base| addr >= base && end - base <= 1 << 32);
        if !in_stack && !in_made && !ldr::image_of(addr).is_some_and(|i| end <= i.base + u64::from(i.size)) {
            return None;
        }
        Direct.read(addr, buf)
    }
}

/// The return addresses on the stack, from the caller's outwards
/// (`frames[0]` is in the function that called this one): the first `skip`
/// are left out, at most `count` are stored in `frames`, and their number
/// is returned. `*hash`, if given, receives the sum of their low 32 bits,
/// when any were stored. The walk ends at the thread's first frame (whose
/// return address is 0), where the stack pointer leaves the thread's
/// stack, or at a frame that cannot be undone; it reads only the stack and
/// the loaded images (and tables of the program's own), so it never faults. As measured on Windows: no limit
/// on `skip + count` but the stack's depth, and the hash is left alone
/// when nothing is stored.
///
/// # Safety
/// `frames` has room for `count` addresses; `hash` is writable or null.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut usize, hash: *mut u32) -> u16 {
    let mut ctx = except::AlignedContext([0; cx::SIZE]);
    // SAFETY: a 16-byte aligned CONTEXT.
    unsafe { RtlCaptureContext(&mut ctx.0) };
    // This function's registers at the return from the capture: undoing
    // its frame gives the caller's.
    let mut regs = unwind::Regs::from_context(&ctx.0);
    let (low, high) = except::stack_limits();
    let mut mem = Bounded { low, high, made: None };
    let limit = count.min(u32::from(u16::MAX));
    let (mut index, mut stored, mut sum) = (0u32, 0u32, 0u32);
    while stored < limit {
        let pc = regs.rip;
        let image = ldr::image_of(pc);
        let made = if image.is_none() { dyntable::lookup(&Direct, pc) } else { None };
        mem.made = made.map(|(_, base)| base);
        let entry = match made {
            Some((entry, base)) => Some((Image { base, size: 0, table: 0, count: 0 }, entry)),
            None => image.and_then(|image| Some((image, unwind::lookup_entry(&mem, &image, pc)?))),
        };
        if let Some((image, at)) = entry {
            let Some(f) = unwind::function_at(&mem, at) else { break };
            if unwind::virtual_unwind(UNW_FLAG_NHANDLER, &image, pc, f, &mut regs, None, &mem).is_err() {
                break;
            }
        } else {
            // A leaf function: the return address is on top of the stack.
            let sp = regs.gpr[RSP];
            let Some(ret) = mem.u64(sp) else { break };
            regs.rip = ret;
            regs.gpr[RSP] = sp + 8;
        }
        let sp = regs.gpr[RSP];
        if regs.rip == 0 || sp < low || sp >= high {
            break;
        }
        if index >= skip {
            // SAFETY: the caller's array, `count` long.
            unsafe { frames.add(stored as usize).write(regs.rip as usize) };
            sum = sum.wrapping_add(regs.rip as u32);
            stored += 1;
        }
        index += 1;
    }
    if stored > 0 && !hash.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { hash.write(sum) };
    }
    stored as u16
}
