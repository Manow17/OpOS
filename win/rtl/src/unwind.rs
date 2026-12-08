//! x64 stack unwinding (`RtlVirtualUnwind`).
//!
//! Every non-leaf x64 function has a RUNTIME_FUNCTION entry in its image's
//! `.pdata` pointing at UNWIND_INFO: the prologue's operations in reverse,
//! a frame register, and optionally a language handler. Undoing those
//! operations on a register context gives the caller's context. When the
//! instruction pointer is inside an epilogue (the operations are being
//! undone already), the remaining epilogue instructions are emulated
//! instead, as the x64 calling convention requires epilogues to have a
//! fixed form.
//!
//! The format is Microsoft's published x64 exception-handling ABI;
//! version 1 and 2 unwind information are both read.

use opos_winabi::context as cx;

/// Unwind register numbers 0-15: RAX RCX RDX RBX RSP RBP RSI RDI R8-R15.
pub const RSP: usize = 4;

pub const UNW_FLAG_NHANDLER: u32 = 0;
pub const UNW_FLAG_EHANDLER: u32 = 1;
pub const UNW_FLAG_UHANDLER: u32 = 2;
pub const UNW_FLAG_CHAININFO: u32 = 4;

/// Memory the unwinder reads (the stack and the image).
pub trait Memory {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Option<()>;
    fn u64(&self, addr: u64) -> Option<u64> {
        let mut b = [0; 8];
        self.read(addr, &mut b)?;
        Some(u64::from_le_bytes(b))
    }
    fn u32(&self, addr: u64) -> Option<u32> {
        let mut b = [0; 4];
        self.read(addr, &mut b)?;
        Some(u32::from_le_bytes(b))
    }
    fn u8(&self, addr: u64) -> Option<u8> {
        let mut b = [0; 1];
        self.read(addr, &mut b)?;
        Some(b[0])
    }
}

/// The registers unwinding changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Regs {
    /// By unwind register number.
    pub gpr: [u64; 16],
    pub rip: u64,
    pub xmm: [u128; 16],
}

/// Where each register was restored from (KNONVOLATILE_CONTEXT_POINTERS):
/// 0 = not restored from memory by this unwind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct Locations {
    pub xmm: [u64; 16],
    pub gpr: [u64; 16],
}

/// A RUNTIME_FUNCTION entry (RVAs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct Function {
    pub begin: u32,
    pub end: u32,
    pub unwind: u32,
}

/// An image as the unwinder sees it: its base and size and its
/// RUNTIME_FUNCTION table (`count` entries at absolute address `table`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub base: u64,
    pub size: u32,
    pub table: u64,
    pub count: u32,
}

/// What one unwind step found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    /// The language handler (absolute address) for the requested type, if
    /// the frame has one and the instruction pointer is past the prologue.
    pub handler: Option<u64>,
    /// Address of the handler's data (after the handler RVA).
    pub handler_data: u64,
    /// The frame's establisher frame (the function's stack pointer after
    /// its fixed allocation, or the frame register's base).
    pub establisher: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnwindError {
    /// Memory could not be read.
    Fault,
    /// The unwind data is malformed.
    Bad,
}

fn get<T>(v: Option<T>) -> Result<T, UnwindError> {
    v.ok_or(UnwindError::Fault)
}

/// Reads the RUNTIME_FUNCTION at `addr`.
pub fn function_at(m: &dyn Memory, addr: u64) -> Option<Function> {
    Some(Function { begin: m.u32(addr)?, end: m.u32(addr + 4)?, unwind: m.u32(addr + 8)? })
}

/// Binary search of a sorted RUNTIME_FUNCTION table (`count` entries at
/// `table`) for the entry containing RVA `rva`: its index and contents.
fn search(m: &dyn Memory, table: u64, count: u32, rva: u32) -> Option<(u32, Function)> {
    let (mut lo, mut hi) = (0u32, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let f = function_at(m, table + 12 * u64::from(mid))?;
        if rva < f.begin {
            hi = mid;
        } else if rva >= f.end {
            lo = mid + 1;
        } else {
            return Some((mid, f));
        }
    }
    None
}

/// Binary search of a sorted RUNTIME_FUNCTION table (`count` entries at
/// `table`) for the entry containing RVA `rva`.
pub fn lookup(m: &dyn Memory, table: u64, count: u32, rva: u32) -> Option<Function> {
    search(m, table, count, rva).map(|(_, f)| f)
}

/// `RtlLookupFunctionEntry` within one image: the address of the table
/// entry covering `pc`, or None for code no entry covers (leaf functions,
/// gaps, headers) and for a `pc` outside the image. The entry is returned
/// as the table has it (an indirect entry is not followed here; unwinding
/// follows it).
pub fn lookup_entry(m: &dyn Memory, image: &Image, pc: u64) -> Option<u64> {
    let rva = pc.checked_sub(image.base).filter(|&r| r < u64::from(image.size))?;
    let (i, _) = search(m, image.table, image.count, rva as u32)?;
    Some(image.table + 12 * u64::from(i))
}

/// An x64 CONTEXT record as bytes (layout: `opos_winabi::context`).
pub type Context = [u8; cx::SIZE];

// The integer registers are stored in unwind register order, the XMM
// registers one after the other.
const _: () = assert!(cx::RCX == cx::RAX + 8 && cx::RSP == cx::RAX + 8 * RSP && cx::R15 == cx::RAX + 8 * 15);

impl Regs {
    /// The registers of a CONTEXT record that unwinding reads and changes.
    pub fn from_context(c: &Context) -> Regs {
        let u64_at = |at: usize| u64::from_le_bytes(c[at..at + 8].try_into().unwrap_or_default());
        let mut r = Regs { rip: u64_at(cx::RIP), ..Regs::default() };
        for (i, g) in r.gpr.iter_mut().enumerate() {
            *g = u64_at(cx::RAX + 8 * i);
        }
        for (i, x) in r.xmm.iter_mut().enumerate() {
            let at = cx::XMM0 + 16 * i;
            *x = u128::from_le_bytes(c[at..at + 16].try_into().unwrap_or_default());
        }
        r
    }

    /// Stores the registers into a CONTEXT record; its other fields are
    /// left as they are.
    pub fn store(&self, c: &mut Context) {
        c[cx::RIP..cx::RIP + 8].copy_from_slice(&self.rip.to_le_bytes());
        for (i, g) in self.gpr.iter().enumerate() {
            c[cx::RAX + 8 * i..cx::RAX + 8 * i + 8].copy_from_slice(&g.to_le_bytes());
        }
        for (i, x) in self.xmm.iter().enumerate() {
            let at = cx::XMM0 + 16 * i;
            c[at..at + 16].copy_from_slice(&x.to_le_bytes());
        }
    }
}

/// [`virtual_unwind`] on a CONTEXT record (what `RtlVirtualUnwind` does):
/// on success the record holds the caller's context. On failure it is
/// left unchanged.
pub fn virtual_unwind_context(
    handler_type: u32,
    image: &Image,
    pc: u64,
    f: Function,
    context: &mut Context,
    locations: Option<&mut Locations>,
    m: &dyn Memory,
) -> Result<Step, UnwindError> {
    let mut regs = Regs::from_context(context);
    let step = virtual_unwind(handler_type, image, pc, f, &mut regs, locations, m)?;
    regs.store(context);
    Ok(step)
}

/// Undoes one frame: `regs` (with `rip` = `pc`) becomes the caller's
/// context. `f` is the function containing `pc` in the image at `base`.
pub fn virtual_unwind(
    handler_type: u32,
    image: &Image,
    pc: u64,
    f: Function,
    regs: &mut Regs,
    locations: Option<&mut Locations>,
    m: &dyn Memory,
) -> Result<Step, UnwindError> {
    let base = image.base;
    let mut dummy = Locations::default();
    let loc = locations.unwrap_or(&mut dummy);
    // Chained entries (unwind RVA with bit 0 set) point at another
    // RUNTIME_FUNCTION.
    let mut f = f;
    let mut hops = 0;
    while f.unwind & 1 != 0 {
        f = get(function_at(m, base + u64::from(f.unwind & !1)))?;
        hops += 1;
        if hops > 32 {
            return Err(UnwindError::Bad);
        }
    }
    let info = base + u64::from(f.unwind);
    let vf = get(m.u8(info))?;
    let (version, flags) = (vf & 7, u32::from(vf >> 3));
    if version != 1 && version != 2 {
        return Err(UnwindError::Bad);
    }
    let prolog = u64::from(get(m.u8(info + 1))?);
    let fr = get(m.u8(info + 3))?;
    let (frame_reg, frame_off) = (usize::from(fr & 0xF), u64::from(fr >> 4) * 16);
    let offset = pc.wrapping_sub(base + u64::from(f.begin));

    // The establisher frame: the frame register's base once it is set up
    // (always past the prologue; a chained fragment inherits it from the
    // primary function), else the stack pointer.
    let establisher = if frame_reg != 0 && (offset >= prolog || sets_frame_before(m, info, offset)?) {
        regs.gpr[frame_reg].wrapping_sub(frame_off)
    } else {
        regs.gpr[RSP]
    };

    // Inside an epilogue (never inside the prologue): emulate the rest. The
    // frame register may already be restored there; the establisher frame
    // is the stack pointer at the epilogue's final `ret` (or `jmp`), that
    // is, just below the return address.
    // (Without a frame register it is simply the stack pointer.)
    let sp = regs.gpr[RSP];
    // Version 2 information lists where the epilogues are; version 1
    // epilogues are recognised by their instructions.
    // A function without unwind codes (and not a fragment of one that has
    // some) saved nothing, so its epilogue is a bare `ret`, which unwinds
    // the same either way: it is not checked.
    let codes = get(m.u8(info + 2))?;
    let saves = codes != 0 || flags & UNW_FLAG_CHAININFO != 0;
    let possible = saves && (version == 1 || in_described_epilog(m, info, base + u64::from(f.end), pc)?);
    // The check is made in the prologue range too: a compiler may move a
    // register save to the end, so that an early return's epilogue lies
    // before the recorded end of the prologue (prologue instructions never
    // look like an epilogue).
    if possible && in_epilog(m, pc, image, f, flags & UNW_FLAG_CHAININFO != 0, version, info, frame_reg, regs, loc)? {
        let establisher = if frame_reg != 0 { regs.gpr[RSP].wrapping_sub(8) } else { sp };
        return Ok(Step { handler: None, handler_data: 0, establisher });
    }

    let machine = apply_codes(m, establisher, info, offset, regs, loc, frame_reg, frame_off)?;
    // Follow chained unwind information (its codes always fully apply).
    let mut cflags = flags;
    let mut cinfo = info;
    let mut hops = 0;
    let mut machine_frame = machine;
    while cflags & UNW_FLAG_CHAININFO != 0 {
        let count = u64::from(get(m.u8(cinfo + 2))?);
        let chained = cinfo + 4 + 2 * ((count + 1) & !1);
        let cf = get(function_at(m, chained))?;
        let mut cf2 = cf;
        while cf2.unwind & 1 != 0 {
            cf2 = get(function_at(m, base + u64::from(cf2.unwind & !1)))?;
        }
        cinfo = base + u64::from(cf2.unwind);
        let fr = get(m.u8(cinfo + 3))?;
        machine_frame |= apply_codes(m, establisher, cinfo, u64::MAX, regs, loc, usize::from(fr & 0xF), u64::from(fr >> 4) * 16)?;
        cflags = u32::from(get(m.u8(cinfo))? >> 3);
        hops += 1;
        if hops > 32 {
            return Err(UnwindError::Bad);
        }
    }
    if !machine_frame {
        // Return address.
        let sp = regs.gpr[RSP];
        regs.rip = get(m.u64(sp))?;
        regs.gpr[RSP] = sp.wrapping_add(8);
    }
    // The handler comes from the end of the chain (the primary function's
    // information), once the primary function's prologue has run. A
    // chained fragment's own "prologue" only continues that one, so it
    // never hides the handler.
    let mut step = Step { handler: None, handler_data: 0, establisher };
    let wants = cflags & handler_type & (UNW_FLAG_EHANDLER | UNW_FLAG_UHANDLER) != 0;
    if wants && (offset >= prolog || flags & UNW_FLAG_CHAININFO != 0) {
        let count = u64::from(get(m.u8(cinfo + 2))?);
        let at = cinfo + 4 + 2 * ((count + 1) & !1);
        step.handler = Some(base + u64::from(get(m.u32(at))?));
        step.handler_data = at + 4;
    }
    Ok(step)
}

/// True if the UWOP_SET_FPREG of the unwind codes at `info` has executed
/// at function offset `offset`.
fn sets_frame_before(m: &dyn Memory, info: u64, offset: u64) -> Result<bool, UnwindError> {
    let count = u64::from(get(m.u8(info + 2))?);
    let mut i = 0;
    while i < count {
        let at = info + 4 + 2 * i;
        let code_off = u64::from(get(m.u8(at))?);
        let op = get(m.u8(at + 1))?;
        if op & 0xF == 3 {
            return Ok(offset >= code_off);
        }
        i += slots(op & 0xF, op >> 4)?;
    }
    Ok(false)
}

/// True if `pc` lies in one of the epilogues that version 2 unwind
/// information at `info` describes. Its UWOP_EPILOG codes come first: the
/// first gives the epilogues' size (its offset byte) and whether one ends
/// the function (bit 0 of its information); each further one gives an
/// epilogue's distance from the function's end (12 bits), 0 ending the
/// list.
fn in_described_epilog(m: &dyn Memory, info: u64, end: u64, pc: u64) -> Result<bool, UnwindError> {
    let count = u64::from(get(m.u8(info + 2))?);
    let code = |i: u64| -> Result<(u8, u8, u8), UnwindError> {
        let off = get(m.u8(info + 4 + 2 * i))?;
        let op = get(m.u8(info + 5 + 2 * i))?;
        Ok((off, op & 0xF, op >> 4))
    };
    if count == 0 {
        return Ok(false);
    }
    let (size, op, flag) = code(0)?;
    if op != 6 {
        return Ok(false);
    }
    let size = u64::from(size);
    if flag & 1 != 0 && pc >= end.wrapping_sub(size) && pc < end {
        return Ok(true);
    }
    for i in 1..count {
        let (lo, op, hi) = code(i)?;
        if op != 6 {
            break;
        }
        let distance = u64::from(lo) | u64::from(hi) << 8;
        if distance == 0 {
            break;
        }
        let start = end.wrapping_sub(distance);
        if pc >= start && pc < start + size {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Applies only the register-save codes (UWOP_SAVE_NONVOL, _FAR,
/// UWOP_SAVE_XMM128, _FAR) of the unwind codes at `info`, from `frame`.
fn apply_saves(m: &dyn Memory, frame: u64, info: u64, regs: &mut Regs, loc: &mut Locations) -> Result<(), UnwindError> {
    let count = u64::from(get(m.u8(info + 2))?);
    let slot = |i: u64| -> Result<u16, UnwindError> {
        let mut b = [0u8; 2];
        get(m.read(info + 4 + 2 * i, &mut b))?;
        Ok(u16::from_le_bytes(b))
    };
    let mut i = 0;
    while i < count {
        let code = slot(i)?;
        let op = ((code >> 8) & 0xF) as u8;
        let opinfo = (code >> 12) as u8;
        let n = slots(op, opinfo)?;
        if i + n > count {
            return Err(UnwindError::Bad);
        }
        let r = usize::from(opinfo);
        match op {
            4 | 5 => {
                let off = if op == 4 { u64::from(slot(i + 1)?) * 8 } else { u64::from(slot(i + 1)?) | u64::from(slot(i + 2)?) << 16 };
                regs.gpr[r] = get(m.u64(frame.wrapping_add(off)))?;
                loc.gpr[r] = frame.wrapping_add(off);
            }
            8 | 9 => {
                let off = if op == 8 { u64::from(slot(i + 1)?) * 16 } else { u64::from(slot(i + 1)?) | u64::from(slot(i + 2)?) << 16 };
                let mut b = [0u8; 16];
                get(m.read(frame.wrapping_add(off), &mut b))?;
                regs.xmm[r] = u128::from_le_bytes(b);
                loc.xmm[r] = frame.wrapping_add(off);
            }
            _ => {}
        }
        i += n;
    }
    Ok(())
}

/// The primary function a (possibly chained) entry belongs to.
fn primary(m: &dyn Memory, base: u64, f: Function) -> Option<Function> {
    let mut f = f;
    for _ in 0..32 {
        if f.unwind & 1 != 0 {
            f = function_at(m, base + u64::from(f.unwind & !1))?;
            continue;
        }
        let info = base + u64::from(f.unwind);
        if u32::from(m.u8(info)? >> 3) & UNW_FLAG_CHAININFO == 0 {
            return Some(f);
        }
        let count = u64::from(m.u8(info + 2)?);
        f = function_at(m, info + 4 + 2 * ((count + 1) & !1))?;
    }
    None
}

/// Slots an unwind code takes.
fn slots(op: u8, info: u8) -> Result<u64, UnwindError> {
    Ok(match op {
        0 | 2 | 3 | 10 => 1,
        1 => {
            if info == 0 {
                2
            } else {
                3
            }
        }
        4 | 8 | 6 => 2,
        5 | 9 | 7 => 3,
        _ => return Err(UnwindError::Bad),
    })
}

/// Applies the unwind codes at `info` whose prologue offset is at most
/// `offset`. Register saves (UWOP_SAVE_*) are found from `frame`, the
/// establisher frame. Returns true if a machine frame was popped (then rip
/// and rsp are already set).
#[allow(clippy::too_many_arguments)]
fn apply_codes(m: &dyn Memory, frame: u64, info: u64, offset: u64, regs: &mut Regs, loc: &mut Locations, frame_reg: usize, frame_off: u64) -> Result<bool, UnwindError> {
    let version = get(m.u8(info))? & 7;
    let count = u64::from(get(m.u8(info + 2))?);
    let slot = |i: u64| -> Result<u16, UnwindError> {
        let mut b = [0u8; 2];
        get(m.read(info + 4 + 2 * i, &mut b))?;
        Ok(u16::from_le_bytes(b))
    };
    let mut i = 0;
    while i < count {
        let code = slot(i)?;
        let code_off = u64::from(code & 0xFF);
        let op = ((code >> 8) & 0xF) as u8;
        let opinfo = (code >> 12) as u8;
        let n = slots(op, opinfo)?;
        if i + n > count {
            return Err(UnwindError::Bad);
        }
        // Version 2's epilogue descriptors (UWOP_EPILOG) carry no prologue
        // operation; in version 1, codes 6 and 7 are obsolete XMM saves.
        if version == 2 && op == 6 || op == 7 && version == 2 {
            i += n;
            continue;
        }
        if code_off > offset {
            // Not yet executed at this point of the prologue.
            i += n;
            continue;
        }
        let sp = regs.gpr[RSP];
        match op {
            0 => {
                let r = usize::from(opinfo);
                regs.gpr[r] = get(m.u64(sp))?;
                loc.gpr[r] = sp;
                regs.gpr[RSP] = sp.wrapping_add(8);
            }
            1 => {
                let size = if opinfo == 0 { u64::from(slot(i + 1)?) * 8 } else { u64::from(slot(i + 1)?) | u64::from(slot(i + 2)?) << 16 };
                regs.gpr[RSP] = sp.wrapping_add(size);
            }
            2 => regs.gpr[RSP] = sp.wrapping_add(u64::from(opinfo) * 8 + 8),
            3 => {
                if frame_reg == 0 {
                    return Err(UnwindError::Bad);
                }
                regs.gpr[RSP] = regs.gpr[frame_reg].wrapping_sub(frame_off);
            }
            4 | 5 => {
                let off = if op == 4 { u64::from(slot(i + 1)?) * 8 } else { u64::from(slot(i + 1)?) | u64::from(slot(i + 2)?) << 16 };
                let r = usize::from(opinfo);
                regs.gpr[r] = get(m.u64(frame.wrapping_add(off)))?;
                loc.gpr[r] = frame.wrapping_add(off);
            }
            8 | 9 => {
                let off = if op == 8 { u64::from(slot(i + 1)?) * 16 } else { u64::from(slot(i + 1)?) | u64::from(slot(i + 2)?) << 16 };
                let mut b = [0u8; 16];
                get(m.read(frame.wrapping_add(off), &mut b))?;
                let r = usize::from(opinfo);
                regs.xmm[r] = u128::from_le_bytes(b);
                loc.xmm[r] = frame.wrapping_add(off);
            }
            10 => {
                // Machine frame: [rsp] is rip (after an error code if
                // opinfo is 1), then cs, rflags, rsp.
                let at = sp.wrapping_add(if opinfo == 1 { 8 } else { 0 });
                regs.rip = get(m.u64(at))?;
                regs.gpr[RSP] = get(m.u64(at.wrapping_add(24)))?;
                return Ok(true);
            }
            _ => return Err(UnwindError::Bad),
        }
        i += n;
    }
    Ok(false)
}

/// If `pc` is at an epilogue of `f`, emulates the rest of it on `regs` and
/// returns true. An epilogue is: an optional `add rsp, imm` or `lea rsp,
/// [frame + disp]`, pops of non-volatile registers, then `ret` or a jump
/// that is a tail call (out of the function, to its own start, or an
/// indirect jump marked with REX.W).
#[allow(clippy::too_many_arguments)]
fn in_epilog(m: &dyn Memory, pc: u64, image: &Image, f: Function, chained: bool, version: u8, info: u64, frame_reg: usize, regs: &mut Regs, loc: &mut Locations) -> Result<bool, UnwindError> {
    let base = image.base;
    let mut code = [0u8; 64];
    let begin = base + u64::from(f.begin);
    let end = base + u64::from(f.end);
    // Read what we can (an epilogue never spans much code).
    let n = (end.saturating_sub(pc)).min(64) as usize;
    if n == 0 || m.read(pc, &mut code[..n]).is_none() {
        return Ok(false);
    }
    // Interpret on a copy; commit only if the sequence ends correctly.
    let mut r = *regs;
    let mut l = *loc;
    let mut i = 0usize;
    let at = |i: usize| code.get(i).copied().unwrap_or(0);
    // Version 2 information re-applies the register saves (UWOP_SAVE_*)
    // while the epilogue has not yet released the fixed allocation: the
    // saved values are still in their slots then.
    let releases = (at(0) == 0x48 && (at(1) == 0x83 || at(1) == 0x81) && at(2) == 0xC4) || ((at(0) & 0xF8) == 0x48 && at(1) == 0x8D);
    if releases && version == 2 {
        apply_saves(m, r.gpr[RSP], info, &mut r, &mut l)?;
    }
    // add rsp, imm8 / imm32: 48 83 C4 ib, 48 81 C4 id.
    if at(i) == 0x48 && at(i + 1) == 0x83 && at(i + 2) == 0xC4 {
        r.gpr[RSP] = r.gpr[RSP].wrapping_add(u64::from(at(i + 3)));
        i += 4;
    } else if at(i) == 0x48 && at(i + 1) == 0x81 && at(i + 2) == 0xC4 {
        let v = u32::from_le_bytes([at(i + 3), at(i + 4), at(i + 5), at(i + 6)]);
        r.gpr[RSP] = r.gpr[RSP].wrapping_add(u64::from(v));
        i += 7;
    } else if (at(i) & 0xF8) == 0x48 && at(i + 1) == 0x8D {
        // lea rsp, [frame + disp8/disp32]: REX.W (+B), 8D, modrm with reg=rsp.
        let modrm = at(i + 2);
        let base_reg = usize::from(modrm & 7) | if at(i) & 1 != 0 { 8 } else { 0 };
        if (modrm >> 3) & 7 != 4 || base_reg != frame_reg || frame_reg == 0 {
            return Ok(false);
        }
        match modrm >> 6 {
            1 => {
                r.gpr[RSP] = r.gpr[base_reg].wrapping_add(at(i + 3) as i8 as u64);
                i += 4;
            }
            2 => {
                let v = i32::from_le_bytes([at(i + 3), at(i + 4), at(i + 5), at(i + 6)]);
                r.gpr[RSP] = r.gpr[base_reg].wrapping_add(v as i64 as u64);
                i += 7;
            }
            _ => return Ok(false),
        }
    }
    // pop r64 (with an optional REX.B prefix).
    loop {
        let (rex, op) = if at(i) & 0xF0 == 0x40 { (at(i), at(i + 1)) } else { (0, at(i)) };
        if !(0x58..=0x5F).contains(&op) || (rex != 0 && rex & !1 != 0x40) {
            break;
        }
        let reg = usize::from(op - 0x58) | if rex & 1 != 0 { 8 } else { 0 };
        // The register is loaded, then the stack pointer advances; for
        // `pop rsp` that advances the loaded value (as Windows emulates it).
        let sp = r.gpr[RSP];
        r.gpr[reg] = get(m.u64(sp))?;
        l.gpr[reg] = sp;
        r.gpr[RSP] = r.gpr[RSP].wrapping_add(8);
        i += if rex != 0 { 2 } else { 1 };
    }
    // A relative jump ends an epilogue (as a tail call) when it leaves the
    // function: its target is outside this entry and not in another part
    // (a split-off fragment) of the same function. Code no table entry
    // covers counts as another (leaf) function. A jump to the start of the
    // function itself is a recursive tail call: to the primary entry's
    // start from a fragment, or to this entry's own start when it is the
    // primary one (a fragment's start is only a continuation).
    let primary_begin = primary(m, base, f).map(|p| base + u64::from(p.begin));
    let leaves = |target: u64| {
        if target >= begin && target < end {
            return target == begin && !chained;
        }
        let rva = target.wrapping_sub(base);
        if rva >= u64::from(image.size) {
            return true;
        }
        match lookup(m, image.table, image.count, rva as u32) {
            None => true,
            Some(g) => {
                let theirs = primary(m, base, g).map(|p| base + u64::from(p.begin));
                theirs != primary_begin || Some(target) == primary_begin
            }
        }
    };
    // ret, ret imm16, rep ret, or such a jump.
    let tail = match at(i) {
        0xC3 | 0xC2 => true,
        0xF3 if at(i + 1) == 0xC3 => true,
        0xE9 => {
            let d = i32::from_le_bytes([at(i + 1), at(i + 2), at(i + 3), at(i + 4)]);
            leaves(pc.wrapping_add(i as u64 + 5).wrapping_add(d as i64 as u64))
        }
        0xEB => leaves(pc.wrapping_add(i as u64 + 2).wrapping_add(at(i + 1) as i8 as u64)),
        // jmp [rip+disp32] (an import's tail call).
        0xFF if at(i + 1) == 0x25 => true,
        // Any indirect jump (FF /4) with REX.W: the prefix does nothing for
        // a jump, so compilers emit it to mark a tail call out of the
        // function.
        b if b & 0xF8 == 0x48 && at(i + 1) == 0xFF && (at(i + 2) >> 3) & 7 == 4 => true,
        _ => false,
    };
    if !tail {
        return Ok(false);
    }
    let sp = r.gpr[RSP];
    r.rip = get(m.u64(sp))?;
    r.gpr[RSP] = sp.wrapping_add(8);
    *regs = r;
    *loc = l;
    Ok(true)
}

#[cfg(test)]
mod tests;
