//! Differential test against the host's `RtlVirtualUnwind`: random
//! functions of real Windows DLLs, random instruction pointers inside them
//! (prologues, bodies and epilogues), random registers pointing into a
//! random stack. Both unwinders must produce the same caller context,
//! handler, handler data, establisher frame and save locations.

use super::*;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlVirtualUnwind(kind: u32, base: u64, pc: u64, f: *const Function, ctx: *mut Ctx, data: *mut u64, establisher: *mut u64, ptrs: *mut Locations) -> u64;
}

#[repr(C, align(16))]
struct Ctx([u8; 0x4D0]);

impl Ctx {
    fn from(r: &Regs) -> Self {
        let mut c = Ctx([0; 0x4D0]);
        c.0[0x30..0x34].copy_from_slice(&0x0010_000Fu32.to_le_bytes()); // CONTEXT_FULL | SEGMENTS
        for (i, v) in r.gpr.iter().enumerate() {
            c.0[0x78 + 8 * i..0x80 + 8 * i].copy_from_slice(&v.to_le_bytes());
        }
        c.0[0xF8..0x100].copy_from_slice(&r.rip.to_le_bytes());
        for (i, v) in r.xmm.iter().enumerate() {
            c.0[0x1A0 + 16 * i..0x1B0 + 16 * i].copy_from_slice(&v.to_le_bytes());
        }
        c
    }

    fn regs(&self) -> Regs {
        let mut r = Regs::default();
        for i in 0..16 {
            r.gpr[i] = u64::from_le_bytes(self.0[0x78 + 8 * i..0x80 + 8 * i].try_into().unwrap());
            r.xmm[i] = u128::from_le_bytes(self.0[0x1A0 + 16 * i..0x1B0 + 16 * i].try_into().unwrap());
        }
        r.rip = u64::from_le_bytes(self.0[0xF8..0x100].try_into().unwrap());
        r
    }
}

/// Reads this process's memory directly (the test keeps every address the
/// unwinders touch inside the fake stack or a loaded DLL).
struct Raw;

impl Memory for Raw {
    fn read(&self, addr: u64, buf: &mut [u8]) -> Option<()> {
        // SAFETY: see above.
        unsafe { core::ptr::copy_nonoverlapping(addr as *const u8, buf.as_mut_ptr(), buf.len()) };
        Some(())
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Instruction boundaries of `f` where unwinding really starts: the
/// function start and the prologue's instruction ends (the unwind codes
/// record them), return addresses (after a `call rel32` to a function
/// start of the image), and every instruction of an `add rsp / pop / ret`
/// epilogue.
fn boundaries(base: u64, size: u32, table: u64, count: u32, f: Function) -> Vec<u64> {
    let start = base + u64::from(f.begin);
    let len = (f.end - f.begin) as usize;
    let mut code = vec![0u8; len];
    Raw.read(start, &mut code);
    let mut out = vec![start];
    // Prologue boundaries from the primary entry's unwind codes.
    if f.unwind & 1 == 0 {
        let info = base + u64::from(f.unwind);
        let version = Raw.u8(info).unwrap() & 7;
        let n = u64::from(Raw.u8(info + 2).unwrap());
        let mut i = 0;
        while i < n {
            let off = u64::from(Raw.u8(info + 4 + 2 * i).unwrap());
            let op = Raw.u8(info + 5 + 2 * i).unwrap();
            // Version 2 epilogue descriptors carry no prologue offset.
            if !(version == 2 && op & 0xF == 6) && off > 0 && off < len as u64 {
                out.push(start + off);
            }
            i += slots(op & 0xF, op >> 4).unwrap_or(1);
        }
    }
    // Return addresses.
    for i in 0..len.saturating_sub(4) {
        if code[i] == 0xE8 {
            let d = i32::from_le_bytes([code[i + 1], code[i + 2], code[i + 3], code[i + 4]]);
            let after = start + i as u64 + 5;
            let target = after.wrapping_add(d as i64 as u64);
            let rva = target.wrapping_sub(base);
            if rva < u64::from(size) && lookup(&Raw, table, count, rva as u32).is_some_and(|g| u64::from(g.begin) == rva) && i + 5 < len {
                out.push(after);
            }
        }
    }
    // Epilogues: walk back from each `ret` over pops and an `add rsp`.
    for j in 0..len {
        if code[j] != 0xC3 {
            continue;
        }
        let mut seq = vec![j];
        let mut k = j;
        loop {
            if k >= 2 && code[k - 2] == 0x41 && (0x58..=0x5F).contains(&code[k - 1]) {
                k -= 2;
            } else if k >= 1 && (0x58..=0x5F).contains(&code[k - 1]) && code[k - 1] != 0x5C {
                k -= 1;
            } else {
                break;
            }
            seq.push(k);
        }
        if k >= 4 && code[k - 4] == 0x48 && code[k - 3] == 0x83 && code[k - 2] == 0xC4 {
            seq.push(k - 4);
        } else if k >= 7 && code[k - 7] == 0x48 && code[k - 6] == 0x81 && code[k - 5] == 0xC4 {
            seq.push(k - 7);
        }
        // Only sequences that start right after a recognisable boundary.
        if seq.len() > 1 {
            out.extend(seq.iter().map(|&o| start + o as u64));
        }
    }
    out
}

#[test]
fn matches_windows_on_random_points_of_real_functions() {
    const STACK: usize = 1 << 20;
    let mut stack = vec![0u64; STACK / 8];
    let mut rng = Rng(0xDEAD_BEEF_1234_5678);
    let mut checked = 0;
    for dll in ["ntdll.dll", "kernel32.dll", "kernelbase.dll", "msvcrt.dll", "ucrtbase.dll"] {
        let base = crate::host::module(dll) as u64;
        // SAFETY: the loaded DLL's headers.
        let h = crate::pe::parse_headers(unsafe { core::slice::from_raw_parts(base as *const u8, 4096) }).unwrap();
        let (rva, size) = h.dir(crate::pe::DIR_EXCEPTION);
        let count = size / 12;
        for _ in 0..8000 {
            let idx = rng.next() % u64::from(count);
            let f = function_at(&Raw, base + u64::from(rva) + 12 * idx).unwrap();
            if f.end <= f.begin {
                continue;
            }
            let candidates = boundaries(base, h.size_of_image, base + u64::from(rva), count, f);
            if candidates.is_empty() {
                continue;
            }
            let pc = candidates[(rng.next() % candidates.len() as u64) as usize];
            // Every stack word is an address inside the stack, so whatever
            // an unwinder loads and then uses as a stack pointer (a machine
            // frame's rsp, a frame register) stays readable.
            let lo = stack.as_ptr() as u64;
            for w in stack.iter_mut() {
                *w = lo + 4096 + (rng.next() % (STACK as u64 / 2)) & !7;
            }
            let mut regs = Regs::default();
            for g in regs.gpr.iter_mut() {
                // Somewhere in the first half of the stack, 8-byte aligned.
                *g = lo + 4096 + (rng.next() % (STACK as u64 / 2)) & !7;
            }
            regs.rip = pc;
            for x in regs.xmm.iter_mut() {
                *x = u128::from(rng.next()) << 64 | u128::from(rng.next());
            }
            let kind = [UNW_FLAG_NHANDLER, UNW_FLAG_EHANDLER, UNW_FLAG_UHANDLER, 3][(rng.next() % 4) as usize];
            let mut theirs = Ctx::from(&regs);
            let (mut data, mut est) = (0u64, 0u64);
            let mut their_loc = Locations::default();
            // SAFETY: a real function of a loaded DLL; every register points
            // into the fake stack.
            let handler = unsafe { RtlVirtualUnwind(kind, base, pc, &f, &mut theirs, &mut data, &mut est, &mut their_loc) };
            let mut ours = regs;
            let mut our_loc = Locations::default();
            let image = Image { base, size: h.size_of_image, table: base + u64::from(rva), count };
            let step = virtual_unwind(kind, &image, pc, f, &mut ours, Some(&mut our_loc), &Raw).unwrap_or_else(|e| panic!("{dll}+{:#x}: {e:?}", pc - base));
            let t = theirs.regs();
            let at = format!("{dll}+{:#x} (function {:#x}-{:#x}, kind {kind})", pc - base, f.begin, f.end);
            assert_eq!(ours.rip, t.rip, "rip at {at}");
            assert_eq!(ours.gpr, t.gpr, "registers at {at}");
            assert_eq!(ours.xmm[6..], t.xmm[6..], "xmm6-15 at {at}");
            assert_eq!(step.establisher, est, "establisher frame at {at}; rsp {:#x} rbp {:#x}", regs.gpr[RSP], regs.gpr[5]);
            assert_eq!(step.handler.unwrap_or(0), handler, "handler at {at}");
            if handler != 0 {
                assert_eq!(step.handler_data, data, "handler data at {at}");
            }
            assert_eq!(our_loc.gpr, their_loc.gpr, "save locations at {at}");
            checked += 1;
        }
    }
    assert!(checked > 30_000, "only {checked} points checked");
}

#[test]
fn lookup_finds_the_containing_function() {
    let base = crate::host::module("kernel32.dll") as u64;
    // SAFETY: the loaded DLL's headers.
    let h = crate::pe::parse_headers(unsafe { core::slice::from_raw_parts(base as *const u8, 4096) }).unwrap();
    let (rva, size) = h.dir(crate::pe::DIR_EXCEPTION);
    let count = size / 12;
    for i in (0..count).step_by(7) {
        let f = function_at(&Raw, base + u64::from(rva) + 12 * u64::from(i)).unwrap();
        for r in [f.begin, f.end - 1, (f.begin + f.end) / 2] {
            assert_eq!(lookup(&Raw, base + u64::from(rva), count, r), Some(f));
        }
    }
    assert_eq!(lookup(&Raw, base + u64::from(rva), count, 0), None);
}

