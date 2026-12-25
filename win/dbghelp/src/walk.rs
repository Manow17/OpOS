//! A thread's frames, one after the other, from the registers it had.
//!
//! Measured on Windows: the first call describes the frame of the registers
//! themselves and changes nothing in them; each further call first goes one
//! frame up. `AddrStack` is the frame's stack pointer, `AddrFrame` lies 16
//! below the caller's, `Params` are the four words the caller left for the
//! arguments. The outermost frame has no return address, and the call after
//! it fails without an error.

use crate::session::{SymGetModuleBase64, with};
use crate::sys::{self, ERROR_INVALID_ADDRESS, THIS_PROCESS};
use opos_rtl::pe::DIR_EXCEPTION;
use opos_rtl::unwind::{self, Context, Function, Image, Memory};
use opos_winabi::context as cx;

/// ADDRESS64 in the flat mode.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Address {
    offset: u64,
    segment: u16,
    mode: u32,
}

const FLAT: u32 = 3;

fn flat(offset: u64) -> Address {
    Address { offset, segment: 0, mode: FLAT }
}

/// STACKFRAME64, and the beginning of STACKFRAME_EX.
#[repr(C)]
pub struct Frame {
    pc: Address,
    back: Address,
    frame: Address,
    stack: Address,
    backing: Address,
    entry: usize,
    params: [u64; 4],
    far: i32,
    /// Set by the first call: there is a frame to go up from.
    walked: i32,
    reserved: [u64; 3],
    help: [u64; 14],
}

const _: () = assert!(size_of::<Frame>() == 264);

type ReadMemory = unsafe extern "system" fn(usize, u64, *mut u8, u32, *mut u32) -> i32;
type FindFunction = unsafe extern "system" fn(usize, u64) -> *const Function;
type FindBase = unsafe extern "system" fn(usize, u64) -> u64;

const AMD64: u32 = 0x8664;
/// A frame register's place and the return address, below the caller's stack.
const LINK: u64 = 16;

/// The process as the caller lets us see it.
struct Walk {
    process: usize,
    read: Option<ReadMemory>,
    function: Option<FindFunction>,
    base: Option<FindBase>,
}

impl Memory for Walk {
    fn read(&self, at: u64, to: &mut [u8]) -> Option<()> {
        let Some(read) = self.read else { return sys::read(self.process, at, to) };
        let mut n = 0;
        // SAFETY: the caller's function; `to` has its length.
        let ok = unsafe { read(self.process, at, to.as_mut_ptr(), to.len() as u32, &mut n) };
        (ok != 0 && n as usize == to.len()).then_some(())
    }
}

fn register(context: &Context, at: usize) -> u64 {
    u64::from_le_bytes(context[at..at + 8].try_into().unwrap_or_default())
}

impl Walk {
    /// Where the image with the address begins.
    fn base_of(&self, pc: u64) -> u64 {
        // SAFETY: the caller's function.
        let base = self.base.map_or(0, |f| unsafe { f(self.process, pc) });
        if base == 0 && self.process == THIS_PROCESS {
            let mut own = 0;
            // SAFETY: a plain call with a writable place.
            unsafe { sys::RtlLookupFunctionEntry(pc, &mut own, 0) };
            return own;
        }
        if base == 0 { SymGetModuleBase64(self.process, pc) } else { base }
    }

    /// The registers of the caller of the function `context` is in; none at
    /// the end or where the stack cannot be read.
    fn up(&self, context: &Context) -> Option<Context> {
        let (pc, stack) = (register(context, cx::RIP), register(context, cx::RSP));
        let mut above = *context;
        // SAFETY: the caller's function, or our own.
        let entry = unsafe { self.function.unwrap_or(SymFunctionTableAccess64)(self.process, pc) };
        if entry.is_null() {
            // A function that moves nothing: the return address is on top.
            let back = self.u64(stack)?;
            above[cx::RIP..cx::RIP + 8].copy_from_slice(&back.to_le_bytes());
            above[cx::RSP..cx::RSP + 8].copy_from_slice(&stack.wrapping_add(8).to_le_bytes());
        } else {
            // SAFETY: what was found is an entry in this process's memory.
            let entry = unsafe { entry.read_unaligned() };
            let image = Image { base: self.base_of(pc), size: 0, table: 0, count: 0 };
            unwind::virtual_unwind_context(0, &image, pc, entry, &mut above, None, self).ok()?;
        }
        (register(&above, cx::RIP) != 0 && register(&above, cx::RSP) > stack).then_some(above)
    }

    /// Goes up one frame, unless this is the first, and describes it.
    fn step(&self, frame: &mut Frame, context: &mut Context) -> bool {
        if frame.walked != 0 {
            let above = if frame.back.offset == 0 { None } else { self.up(context) };
            let Some(above) = above else { return false };
            *context = above;
        }
        let stack = register(context, cx::RSP);
        let above = self.up(context);
        let end = above.as_ref().map(|above| register(above, cx::RSP));
        frame.pc = flat(register(context, cx::RIP));
        frame.back = flat(above.as_ref().map_or(0, |above| register(above, cx::RIP)));
        frame.stack = flat(stack);
        frame.frame = flat(end.map_or(stack, |end| end - LINK));
        frame.backing = Address::default();
        frame.entry = 0;
        for (i, param) in frame.params.iter_mut().enumerate() {
            *param = end.and_then(|end| self.u64(end + 8 * i as u64)).unwrap_or(0);
        }
        (frame.far, frame.walked) = (0, 1);
        true
    }
}

/// The caller's walk; the thread itself is never looked at, nor are
/// addresses of other modes translated.
///
/// # Safety
/// `frame` is a STACKFRAME64 that was zero before the first call; `context`
/// is an x64 CONTEXT; the functions are what they are for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StackWalk64(
    machine: u32,
    process: usize,
    _thread: usize,
    frame: *mut Frame,
    context: *mut Context,
    read: Option<ReadMemory>,
    function: Option<FindFunction>,
    base: Option<FindBase>,
    _translate: usize,
) -> i32 {
    if machine != AMD64 || context.is_null() || frame.is_null() {
        return 0;
    }
    // SAFETY: the caller's word.
    let (frame, context) = unsafe { (&mut *frame, &mut *context) };
    i32::from(Walk { process, read, function, base }.step(frame, context))
}

/// OpOS knows of no inlined functions: the frames are StackWalk64's.
///
/// # Safety
/// As [`StackWalk64`]; `frame` is a STACKFRAME_EX.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn StackWalkEx(
    machine: u32,
    process: usize,
    thread: usize,
    frame: *mut Frame,
    context: *mut Context,
    read: Option<ReadMemory>,
    function: Option<FindFunction>,
    base: Option<FindBase>,
    translate: usize,
    _flags: u32,
) -> i32 {
    // SAFETY: the caller's word.
    unsafe { StackWalk64(machine, process, thread, frame, context, read, function, base, translate) }
}

/// The unwinding entry of the function at an address, null for none. Of
/// another process it is a copy that lives until the next call.
#[unsafe(no_mangle)]
pub extern "system" fn SymFunctionTableAccess64(process: usize, address: u64) -> *const Function {
    if process == THIS_PROCESS {
        let mut base = 0;
        // SAFETY: a plain call with a writable place.
        let entry = unsafe { sys::RtlLookupFunctionEntry(address, &mut base, 0) };
        if entry != 0 {
            return entry as *const Function;
        }
    } else if let Ok(entry) = with(process, |s| {
        let module = s.module_of(address)?;
        let base = module.base;
        let (table, size) = module.image(process).ok_or(ERROR_INVALID_ADDRESS)?.headers.dir(DIR_EXCEPTION);
        let count = size / size_of::<Function>() as u32;
        let memory = Walk { process, read: None, function: None, base: None };
        let found = unwind::lookup(&memory, base + u64::from(table), count, (address - base) as u32);
        *s.entry = found.ok_or(ERROR_INVALID_ADDRESS)?;
        Ok(&raw const *s.entry)
    }) {
        return entry;
    }
    if let Ok(Some((callback, value))) = with(process, |s| Ok(s.entries)) {
        // SAFETY: the program's own function; no lock is held.
        let entry = unsafe { callback(process, address, value) };
        if entry != 0 {
            return entry as *const Function;
        }
    }
    sys::set_error(ERROR_INVALID_ADDRESS);
    core::ptr::null()
}
