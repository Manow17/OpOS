//! Fibers: stacks that a thread switches between by itself.
//!
//! A fiber is what its handle points to. Its first word is its parameter, as
//! GetFiberData (compiled into programs) reads it there, and the TEB's
//! FiberData is the running fiber. A switch exchanges what belongs to the
//! stack in the TEB, the fiber-local storage, and the registers a function
//! must keep.
//!
//! Measured on Windows 11 (k32fiber.c): MXCSR and the x87 control word are
//! exchanged with or without FIBER_FLAG_FLOAT_SWITCH; the last error is the
//! thread's; a fiber that returns ends its thread with code 0, one that deletes
//! itself with 1; CreateFiber works on a thread that is no fiber.

use crate::error::{ERROR_INVALID_PARAMETER, SetLastError, fail};
use crate::nt::{self, peb, teb};
use crate::remote::CURRENT_PROCESS;
use alloc::boxed::Box;
use core::arch::naked_asm;
use core::mem::offset_of;
use opos_winabi::sys::MEM_STACK;
use opos_winabi::teb as T;

const ERROR_ALREADY_FIBER: u32 = 1280;
const ERROR_ALREADY_THREAD: u32 = 1281;

const FIBER_FLAG_FLOAT_SWITCH: u32 = 1;

/// TEB.SameTebFlags: HasFiberData.
const HAS_FIBER_DATA: u16 = 1 << 2;

const MEM_RESERVE: u32 = 0x2000;
const MEM_RELEASE: u32 = 0x8000;
const PAGE_READWRITE: u32 = 4;
const PAGE: usize = 4096;
/// What a stack that has more committed than reserved is rounded up to.
const MEGABYTE: usize = 1 << 20;

type StartRoutine = unsafe extern "system" fn(usize);

/// The registers a function keeps for its caller.
#[repr(C)]
#[derive(Default)]
struct Registers {
    /// Where the return address is.
    rsp: usize,
    general: [usize; 8],
    vector: [[u64; 2]; 10],
    mxcsr: u32,
    x87_control: u32,
}

/// What a fiber has of its own in the TEB.
#[derive(Default)]
struct ThreadPart {
    exception_list: usize,
    stack_base: usize,
    stack_limit: usize,
    deallocation_stack: usize,
    guaranteed_stack: u32,
    fls: usize,
}

#[repr(C)]
struct Fiber {
    parameter: usize,
    registers: Registers,
    thread: ThreadPart,
    /// The reservation CreateFiber made; 0 for a converted thread's stack.
    stack: usize,
    start: Option<StartRoutine>,
}

/// The TEB field at `offset`.
fn field<V>(offset: usize) -> *mut V {
    // SAFETY: an offset inside the TEB.
    unsafe { teb().add(offset) }.cast()
}

impl ThreadPart {
    fn save(&mut self) {
        // SAFETY: fields of this thread's TEB.
        unsafe {
            self.exception_list = field::<usize>(T::EXCEPTION_LIST).read();
            self.stack_base = field::<usize>(T::STACK_BASE).read();
            self.stack_limit = field::<usize>(T::STACK_LIMIT).read();
            self.deallocation_stack = field::<usize>(T::DEALLOCATION_STACK).read();
            self.guaranteed_stack = field::<u32>(T::GUARANTEED_STACK_BYTES).read();
            self.fls = field::<usize>(T::FLS_DATA).read();
        }
    }

    /// # Safety
    /// The thread is about to run on this stack.
    unsafe fn load(&self) {
        // SAFETY: fields of this thread's TEB.
        unsafe {
            field::<usize>(T::EXCEPTION_LIST).write(self.exception_list);
            field::<usize>(T::STACK_BASE).write(self.stack_base);
            field::<usize>(T::STACK_LIMIT).write(self.stack_limit);
            field::<usize>(T::DEALLOCATION_STACK).write(self.deallocation_stack);
            field::<u32>(T::GUARANTEED_STACK_BYTES).write(self.guaranteed_stack);
            field::<usize>(T::FLS_DATA).write(self.fls);
        }
    }
}

/// Keeps the registers in `from`, takes those in `to` and returns on that
/// stack. It moves nothing on either stack, so an unwinder that finds the
/// thread in here takes it for a leaf function, which is right at every
/// instruction, before and after the stacks change.
///
/// # Safety
/// `from` is writable; `to` was filled by a switch, or by [`prepare`].
#[unsafe(naked)]
unsafe extern "system" fn switch(from: *mut Registers, to: *const Registers) {
    naked_asm!(
        "mov [rcx + {rsp}], rsp",
        "mov [rcx + {general} + 0x00], rbx",
        "mov [rcx + {general} + 0x08], rbp",
        "mov [rcx + {general} + 0x10], rsi",
        "mov [rcx + {general} + 0x18], rdi",
        "mov [rcx + {general} + 0x20], r12",
        "mov [rcx + {general} + 0x28], r13",
        "mov [rcx + {general} + 0x30], r14",
        "mov [rcx + {general} + 0x38], r15",
        "movups [rcx + {vector} + 0x00], xmm6",
        "movups [rcx + {vector} + 0x10], xmm7",
        "movups [rcx + {vector} + 0x20], xmm8",
        "movups [rcx + {vector} + 0x30], xmm9",
        "movups [rcx + {vector} + 0x40], xmm10",
        "movups [rcx + {vector} + 0x50], xmm11",
        "movups [rcx + {vector} + 0x60], xmm12",
        "movups [rcx + {vector} + 0x70], xmm13",
        "movups [rcx + {vector} + 0x80], xmm14",
        "movups [rcx + {vector} + 0x90], xmm15",
        "stmxcsr [rcx + {mxcsr}]",
        "fnstcw [rcx + {x87}]",
        "mov rbx, [rdx + {general} + 0x00]",
        "mov rbp, [rdx + {general} + 0x08]",
        "mov rsi, [rdx + {general} + 0x10]",
        "mov rdi, [rdx + {general} + 0x18]",
        "mov r12, [rdx + {general} + 0x20]",
        "mov r13, [rdx + {general} + 0x28]",
        "mov r14, [rdx + {general} + 0x30]",
        "mov r15, [rdx + {general} + 0x38]",
        "movups xmm6, [rdx + {vector} + 0x00]",
        "movups xmm7, [rdx + {vector} + 0x10]",
        "movups xmm8, [rdx + {vector} + 0x20]",
        "movups xmm9, [rdx + {vector} + 0x30]",
        "movups xmm10, [rdx + {vector} + 0x40]",
        "movups xmm11, [rdx + {vector} + 0x50]",
        "movups xmm12, [rdx + {vector} + 0x60]",
        "movups xmm13, [rdx + {vector} + 0x70]",
        "movups xmm14, [rdx + {vector} + 0x80]",
        "movups xmm15, [rdx + {vector} + 0x90]",
        "ldmxcsr [rdx + {mxcsr}]",
        "fldcw [rdx + {x87}]",
        "mov rsp, [rdx + {rsp}]",
        "ret",
        rsp = const offset_of!(Registers, rsp),
        general = const offset_of!(Registers, general),
        vector = const offset_of!(Registers, vector),
        mxcsr = const offset_of!(Registers, mxcsr),
        x87 = const offset_of!(Registers, x87_control),
    )
}

/// Where a new fiber begins, on its own stack.
extern "system" fn begin() -> ! {
    let fiber = running() as *const Fiber;
    // SAFETY: the running fiber, which CreateFiberEx gave a routine.
    unsafe {
        if let Some(start) = (*fiber).start {
            start((*fiber).parameter);
        }
    }
    crate::thread::ExitThread(0)
}

/// The registers with which [`switch`] enters [`begin`] at the top of a stack.
///
/// # Safety
/// `top` is the end of a new stack.
unsafe fn prepare(top: usize) -> Registers {
    // As a thread begins: the return address, 0 (which ends a stack walk),
    // eight bytes below a multiple of 16, and the room for the registers above
    // it. The address of `begin` is what the switch returns to.
    let rsp = top - 0x30;
    // SAFETY: the caller's contract.
    unsafe {
        (rsp as *mut usize).write(begin as *const () as usize);
        ((rsp + 8) as *mut usize).write(0);
    }
    // Both control words as a thread begins with them.
    Registers { rsp, mxcsr: 0x1F80, x87_control: 0x27F, ..Registers::default() }
}

/// The running fiber (GetCurrentFiber, which programs have compiled in);
/// without meaning on a thread that is none.
fn running() -> usize {
    // SAFETY: a TEB field.
    unsafe { field::<usize>(T::FIBER_DATA).read() }
}

fn set_fiber(fiber: usize, is_fiber: bool) {
    let flags = field::<u16>(T::SAME_TEB_FLAGS);
    // SAFETY: fields of this thread's TEB.
    unsafe {
        field::<usize>(T::FIBER_DATA).write(fiber);
        flags.write(flags.read() & !HAS_FIBER_DATA | if is_fiber { HAS_FIBER_DATA } else { 0 });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsThreadAFiber() -> i32 {
    // SAFETY: a TEB field.
    i32::from(unsafe { field::<u16>(T::SAME_TEB_FLAGS).read() } & HAS_FIBER_DATA != 0)
}

fn known(flags: u32) -> bool {
    let ok = flags & !FIBER_FLAG_FLOAT_SWITCH == 0;
    if !ok {
        SetLastError(ERROR_INVALID_PARAMETER);
    }
    ok
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiber(parameter: usize) -> usize {
    ConvertThreadToFiberEx(parameter, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertThreadToFiberEx(parameter: usize, flags: u32) -> usize {
    if !known(flags) {
        return 0;
    }
    if IsThreadAFiber() != 0 {
        SetLastError(ERROR_ALREADY_FIBER);
        return 0;
    }
    // What the thread has now is kept when it first switches away.
    let fiber = Box::new(Fiber { parameter, registers: Registers::default(), thread: ThreadPart::default(), stack: 0, start: None });
    let fiber = Box::into_raw(fiber) as usize;
    set_fiber(fiber, true);
    fiber
}

#[unsafe(no_mangle)]
pub extern "system" fn ConvertFiberToThread() -> i32 {
    if IsThreadAFiber() == 0 {
        SetLastError(ERROR_ALREADY_THREAD);
        return 0;
    }
    let fiber = running() as *mut Fiber;
    set_fiber(0, false);
    // SAFETY: the box of the running fiber, which is none from here on. Its
    // stack stays: the thread runs on it.
    drop(unsafe { Box::from_raw(fiber) });
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateFiber(commit: usize, start: Option<StartRoutine>, parameter: usize) -> usize {
    CreateFiberEx(commit, 0, 0, start, parameter)
}

/// Every page of the stack is committed when it is touched, so `commit` only
/// says how large the stack is at least.
#[unsafe(no_mangle)]
pub extern "system" fn CreateFiberEx(commit: usize, reserve: usize, flags: u32, start: Option<StartRoutine>, parameter: usize) -> usize {
    if !known(flags) {
        return 0;
    }
    let mut size = if reserve == 0 { program_stack() } else { reserve };
    if commit >= size {
        size = commit.checked_next_multiple_of(MEGABYTE).unwrap_or(usize::MAX);
    }
    let mut stack = 0;
    // SAFETY: valid out pointers.
    let s = unsafe { nt::NtAllocateVirtualMemory(CURRENT_PROCESS, &mut stack, 0, &mut size, MEM_RESERVE | MEM_STACK, PAGE_READWRITE) };
    if s < 0 {
        fail(s);
        return 0;
    }
    let top = stack + size;
    // SAFETY: the new stack.
    let registers = unsafe { prepare(top) };
    // The lowest page is the guard.
    let thread = ThreadPart { stack_base: top, stack_limit: stack + PAGE, deallocation_stack: stack, ..ThreadPart::default() };
    Box::into_raw(Box::new(Fiber { parameter, registers, thread, stack, start })) as usize
}

/// The stack's size in the program's header.
fn program_stack() -> usize {
    const DEFAULT: usize = MEGABYTE;
    // SAFETY: the program's headers: e_lfanew, and in the optional header of a
    // PE32+ SizeOfStackReserve at 72 (24 after the signature).
    let size = unsafe {
        let base = (peb().add(opos_winabi::peb::IMAGE_BASE_ADDRESS) as *const usize).read();
        let header = base + ((base + 0x3C) as *const u32).read() as usize;
        ((header + 24 + 72) as *const usize).read_unaligned()
    };
    if size == 0 { DEFAULT } else { size }
}

/// Runs `fiber` on, from where it left off. The thread must be a fiber, and
/// `fiber` must not run in another thread.
///
/// # Safety
/// `fiber` is a fiber that was not deleted.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SwitchToFiber(fiber: usize) {
    let (from, to) = (running() as *mut Fiber, fiber as *mut Fiber);
    // SAFETY: the caller's contract; the fields of this thread's TEB belong to
    // `to` from the switch on, just after them.
    unsafe {
        (*from).thread.save();
        (*to).thread.load();
        set_fiber(fiber, true);
        switch(&raw mut (*from).registers, &raw const (*to).registers);
    }
}

/// Ends the thread if `fiber` is the one that runs.
///
/// # Safety
/// `fiber` is a fiber that was not deleted, and runs in no other thread.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeleteFiber(fiber: usize) {
    if IsThreadAFiber() != 0 && fiber == running() {
        crate::thread::ExitThread(1);
    }
    // SAFETY: the caller's contract: nothing uses the box, the storage and the
    // stack any more.
    unsafe {
        let mut fiber = Box::from_raw(fiber as *mut Fiber);
        crate::tls::end_fls(fiber.thread.fls as *mut usize);
        if fiber.stack != 0 {
            let mut size = 0;
            nt::NtFreeVirtualMemory(CURRENT_PROCESS, &mut fiber.stack, &mut size, MEM_RELEASE);
        }
    }
}

/// Frees what is left of the exiting thread's running fiber: all but a stack
/// that CreateFiber made, which the thread still runs on.
pub fn thread_detach() {
    if IsThreadAFiber() != 0 {
        ConvertFiberToThread();
    }
}
