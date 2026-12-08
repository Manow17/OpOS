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

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    #[link_name = "RtlLookupFunctionEntry"]
    fn windows_lookup(pc: u64, base: *mut u64, history: *mut u8) -> u64;
    #[link_name = "RtlCaptureContext"]
    fn windows_capture(ctx: *mut Ctx);
    #[link_name = "RtlPcToFileHeader"]
    fn windows_image_base(pc: u64, base: *mut u64) -> u64;
}

/// The host image containing `pc`, as the unwinder sees it.
fn host_image(pc: u64) -> Option<Image> {
    let mut base = 0;
    // SAFETY: an out pointer.
    if unsafe { windows_image_base(pc, &mut base) } == 0 {
        return None;
    }
    // SAFETY: a loaded image's headers.
    let h = crate::pe::parse_headers(unsafe { core::slice::from_raw_parts(base as *const u8, 4096) }).ok()?;
    let (rva, size) = h.dir(crate::pe::DIR_EXCEPTION);
    Some(Image { base, size: h.size_of_image, table: base + u64::from(rva), count: if rva == 0 { 0 } else { size / 12 } })
}

/// `lookup_entry` returns the table entry Windows' RtlLookupFunctionEntry
/// returns, for function starts, ends and middles, and for random points
/// of the whole image (headers, gaps between functions, data), where
/// Windows still reports the image base.
#[test]
fn lookup_entry_matches_windows() {
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    let mut found = 0;
    for dll in ["ntdll.dll", "kernel32.dll", "kernelbase.dll", "msvcrt.dll", "ucrtbase.dll"] {
        let base = crate::host::module(dll) as u64;
        let image = host_image(base).unwrap();
        assert_eq!(image.base, base);
        let mut pcs = Vec::new();
        for i in (0..image.count).step_by(3) {
            let f = function_at(&Raw, image.table + 12 * u64::from(i)).unwrap();
            pcs.extend([f.begin, f.end - 1, f.end, (f.begin + f.end) / 2, f.begin.wrapping_sub(1)].map(|r| base + u64::from(r)));
        }
        pcs.extend((0..20_000).map(|_| base + rng.next() % u64::from(image.size)));
        pcs.extend([base, base + 0x10, base + u64::from(image.size) - 1]);
        for pc in pcs {
            let mut their_base = 0xAAAA;
            // SAFETY: an out pointer; no history table.
            let theirs = unsafe { windows_lookup(pc, &mut their_base, core::ptr::null_mut()) };
            assert_eq!(their_base, base, "{dll}+{:#x}: image base", pc - base);
            let ours = lookup_entry(&Raw, &image, pc);
            assert_eq!(ours.unwrap_or(0), theirs, "{dll}+{:#x}: entry", pc - base);
            found += usize::from(ours.is_some());
        }
        // Outside the image.
        assert_eq!(lookup_entry(&Raw, &image, base - 1), None);
        assert_eq!(lookup_entry(&Raw, &image, base + u64::from(image.size)), None);
    }
    assert!(found > 10_000, "only {found} entries found");
}

/// Captures a real stack with Windows' RtlCaptureContext and walks it to
/// the end with `lookup_entry` and `virtual_unwind_context`, next to
/// Windows' RtlLookupFunctionEntry and RtlVirtualUnwind: after every frame
/// the whole CONTEXT record, the handler, its data, the establisher frame
/// and the save locations must be the same.
#[test]
fn walks_a_real_stack_like_windows() {
    #[inline(never)]
    fn descend(n: u32) -> u32 {
        if n == 0 {
            let mut ctx = Ctx([0; 0x4D0]);
            // SAFETY: a CONTEXT-sized, 16-byte aligned record.
            unsafe { windows_capture(&mut ctx) };
            // The walk runs below this frame, which stays live: work after
            // the call keeps it from becoming a tail call.
            return core::hint::black_box(walk(ctx, descend as *const () as u64));
        }
        core::hint::black_box(descend(n - 1))
    }

    #[inline(never)]
    fn walk(mut ctx: Ctx, descend: u64) -> u32 {
        let (mut frames, mut in_descend, mut handlers) = (0u32, 0u32, 0u32);
        loop {
            let pc = Regs::from_context(&ctx.0).rip;
            if pc == 0 {
                break;
            }
            assert!(frames < 256, "no end to the stack");
            frames += 1;
            let image = host_image(pc).unwrap_or_else(|| panic!("frame {frames}: {pc:#x} is in no image"));
            let mut their_base = 0;
            // SAFETY: an out pointer; no history table.
            let theirs = unsafe { windows_lookup(pc, &mut their_base, core::ptr::null_mut()) };
            let ours = lookup_entry(&Raw, &image, pc);
            assert_eq!(ours.unwrap_or(0), theirs, "frame {frames}: entry of {pc:#x}");
            assert_eq!(their_base, image.base);
            let Some(entry) = ours else {
                // A leaf: the return address is on top of the stack.
                let mut r = Regs::from_context(&ctx.0);
                r.rip = Raw.u64(r.gpr[RSP]).unwrap();
                r.gpr[RSP] += 8;
                r.store(&mut ctx.0);
                continue;
            };
            let f = function_at(&Raw, entry).unwrap();
            if image.base + u64::from(f.begin) == descend {
                in_descend += 1;
            }
            let mut next = None;
            for kind in [UNW_FLAG_NHANDLER, UNW_FLAG_EHANDLER | UNW_FLAG_UHANDLER] {
                let mut their_ctx = Ctx(ctx.0);
                let (mut data, mut est) = (0u64, 0u64);
                let mut their_loc = Locations::default();
                // SAFETY: the function entry of `pc` and a context of this
                // thread's live stack.
                let handler = unsafe { RtlVirtualUnwind(kind, image.base, pc, entry as *const Function, &mut their_ctx, &mut data, &mut est, &mut their_loc) };
                let mut our_ctx = Ctx(ctx.0);
                let mut our_loc = Locations::default();
                let step = virtual_unwind_context(kind, &image, pc, f, &mut our_ctx.0, Some(&mut our_loc), &Raw).unwrap_or_else(|e| panic!("frame {frames} at {pc:#x}: {e:?}"));
                assert!(our_ctx.0 == their_ctx.0, "frame {frames} at {pc:#x}: context differs");
                assert_eq!(step.handler.unwrap_or(0), handler, "frame {frames}: handler");
                if handler != 0 {
                    assert_eq!(step.handler_data, data, "frame {frames}: handler data");
                    handlers += 1;
                }
                assert_eq!(step.establisher, est, "frame {frames}: establisher frame");
                assert_eq!(our_loc, their_loc, "frame {frames}: save locations");
                next = Some(our_ctx);
            }
            ctx = next.unwrap();
        }
        assert_eq!(in_descend, 6, "frames of descend");
        assert!(handlers > 0, "no frame with a handler");
        frames
    }

    assert!(descend(5) > 8);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut u8, size: usize, kind: u32, protect: u32) -> *mut u8;
    fn VirtualFree(at: *mut u8, size: usize, kind: u32) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAddFunctionTable(table: *const Function, count: u32, base: u64) -> u8;
    fn RtlDeleteFunctionTable(table: *const Function) -> u8;
}

/// Which jumps end an epilogue: synthetic functions in executable memory,
/// their table registered with Windows (so that its jump-target lookups
/// see the same functions), unwound by both unwinders at every
/// instruction of an `add rsp, 20h; pop rbx; <jump>` epilogue.
///
/// The image: A at 0x1000 (`push rbx; sub rsp, 20h`), B at 0x1100, a
/// fragment of A (chained information), C at 0x1200, another function
/// like A, and code no entry covers at 0x1800.
#[test]
fn epilogue_jumps_match_windows() {
    const A: u32 = 0x1000;
    const B: u32 = 0x1100;
    const C: u32 = 0x1200;
    const LEAF: u32 = 0x1800;
    const LEN: u32 = 0x40;
    // A jump at the end of the epilogue: its bytes, a short jump to the
    // start of the entry it is in, or a near jump to an RVA.
    enum Jump {
        Bytes(&'static [u8]),
        Rel8Start,
        Rel32(u32),
    }
    let cases: &[(&str, Jump)] = &[
        ("rex.w jmp rax", Jump::Bytes(&[0x48, 0xFF, 0xE0])),
        ("rex.w jmp [rax+10h]", Jump::Bytes(&[0x48, 0xFF, 0x60, 0x10])),
        ("rex.w jmp [rax]", Jump::Bytes(&[0x48, 0xFF, 0x20])),
        ("rex.wr jmp rax", Jump::Bytes(&[0x4C, 0xFF, 0xE0])),
        ("rex.wb jmp r11", Jump::Bytes(&[0x49, 0xFF, 0xE3])),
        ("rex.w jmp [rip+x]", Jump::Bytes(&[0x48, 0xFF, 0x25, 0, 0, 0, 0])),
        ("jmp [rip+x]", Jump::Bytes(&[0xFF, 0x25, 0, 0, 0, 0])),
        ("jmp rax", Jump::Bytes(&[0xFF, 0xE0])),
        ("rex.b jmp r11", Jump::Bytes(&[0x41, 0xFF, 0xE3])),
        ("jmp [rax+10h]", Jump::Bytes(&[0xFF, 0x60, 0x10])),
        ("rex.w call rax", Jump::Bytes(&[0x48, 0xFF, 0xD0])),
        ("rex.w jmp far [rax]", Jump::Bytes(&[0x48, 0xFF, 0x28])),
        ("ret", Jump::Bytes(&[0xC3])),
        ("int3", Jump::Bytes(&[0xCC])),
        ("jmp rel32 A", Jump::Rel32(A)),
        ("jmp rel8 own start", Jump::Rel8Start),
        ("jmp rel32 A+5", Jump::Rel32(A + 5)),
        ("jmp rel32 B", Jump::Rel32(B)),
        ("jmp rel32 B+4", Jump::Rel32(B + 4)),
        ("jmp rel32 C", Jump::Rel32(C)),
        ("jmp rel32 C+5", Jump::Rel32(C + 5)),
        ("jmp rel32 leaf", Jump::Rel32(LEAF)),
    ];
    // SAFETY: a fresh read-write-execute allocation.
    let mem = unsafe { VirtualAlloc(core::ptr::null_mut(), 0x10000, 0x3000, 0x40) };
    assert!(!mem.is_null());
    let base = mem as u64;
    // SAFETY: the allocation, 0x10000 bytes, used only through this slice
    // (and by the unwinders, which only read it).
    let image_bytes = unsafe { core::slice::from_raw_parts_mut(mem, 0x10000) };
    // Unwind information: A and C `push rbx; sub rsp, 20h` (version 1,
    // prologue 5 bytes, two codes); B chained to A.
    let ui_a = 0x2000usize;
    image_bytes[ui_a..ui_a + 8].copy_from_slice(&[1, 5, 2, 0, 5, 0x32, 1, 0x30]);
    let ui_b = 0x2040usize;
    image_bytes[ui_b..ui_b + 4].copy_from_slice(&[1 | (UNW_FLAG_CHAININFO as u8) << 3, 0, 0, 0]);
    for (i, v) in [A, A + LEN, ui_a as u32].iter().enumerate() {
        image_bytes[ui_b + 4 + 4 * i..ui_b + 8 + 4 * i].copy_from_slice(&v.to_le_bytes());
    }
    let table = [
        Function { begin: A, end: A + LEN, unwind: ui_a as u32 },
        Function { begin: B, end: B + LEN, unwind: ui_b as u32 },
        Function { begin: C, end: C + LEN, unwind: ui_a as u32 },
    ];
    for (i, f) in table.iter().enumerate() {
        for (j, v) in [f.begin, f.end, f.unwind].iter().enumerate() {
            let at = 0x3000 + 12 * i + 4 * j;
            image_bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    let table_ptr = (base + 0x3000) as *const Function;
    // SAFETY: a sorted table inside the allocation, removed below.
    assert!(unsafe { RtlAddFunctionTable(table_ptr, 3, base) } != 0);
    let image = Image { base, size: 0x10000, table: base + 0x3000, count: 3 };
    let prologue: &[u8] = &[0x53, 0x48, 0x83, 0xEC, 0x20];
    let epilogue: &[u8] = &[0x48, 0x83, 0xC4, 0x20, 0x5B];
    let mut stack = vec![0u64; 256];
    let (mut epilogues, mut bodies) = (0, 0);
    for (name, jump) in cases {
        // The epilogue in A (after its prologue) and in B (fragment code).
        for (fi, start) in [(0usize, A), (1, B)] {
            let code = &mut image_bytes[start as usize..(start + LEN) as usize];
            code.fill(0xCC);
            let mut len = 0;
            if fi == 0 {
                code[..prologue.len()].copy_from_slice(prologue);
                len = prologue.len();
            }
            code[len..len + 4].fill(0x90);
            len += 4;
            let epi_at = len;
            code[len..len + epilogue.len()].copy_from_slice(epilogue);
            len += epilogue.len();
            let jump_at = len;
            match jump {
                Jump::Bytes(b) => code[len..len + b.len()].copy_from_slice(b),
                Jump::Rel8Start => {
                    code[len] = 0xEB;
                    code[len + 1] = (-(len as i8 + 2)) as u8;
                }
                Jump::Rel32(t) => {
                    let d = (i64::from(*t) - i64::from(start + len as u32 + 5)) as i32;
                    code[len] = 0xE9;
                    code[len + 1..len + 5].copy_from_slice(&d.to_le_bytes());
                }
            }
            let f = table[fi];
            // At each instruction of the epilogue: add, pop, jump.
            for (k, off) in [epi_at, epi_at + 4, jump_at].into_iter().enumerate() {
                let pc = base + u64::from(start) + off as u64;
                let lo = stack.as_ptr() as u64;
                for (i, w) in stack.iter_mut().enumerate() {
                    *w = 0x5000_0000 + i as u64;
                }
                let mut regs = Regs::default();
                for (i, g) in regs.gpr.iter_mut().enumerate() {
                    *g = 0x7000_0000 + i as u64;
                }
                // Before the add, after it, after the pop.
                regs.gpr[RSP] = lo + 64 * 8 + [0, 0x20, 0x28][k];
                regs.rip = pc;
                let at = format!("{name} in {} at +{off:#x}", ["A", "B"][fi]);
                let mut theirs = Ctx::from(&regs);
                let (mut data, mut est) = (0u64, 0u64);
                let mut their_loc = Locations::default();
                // SAFETY: a registered function; the registers point into
                // the fake stack.
                let handler = unsafe { RtlVirtualUnwind(UNW_FLAG_EHANDLER, base, pc, &f, &mut theirs, &mut data, &mut est, &mut their_loc) };
                let mut ours = regs;
                let mut our_loc = Locations::default();
                let step = virtual_unwind(UNW_FLAG_EHANDLER, &image, pc, f, &mut ours, Some(&mut our_loc), &Raw).unwrap_or_else(|e| panic!("{at}: {e:?}"));
                let t = theirs.regs();
                assert_eq!(ours.rip, t.rip, "rip, {at}");
                assert_eq!(ours.gpr, t.gpr, "registers, {at}");
                assert_eq!(step.establisher, est, "establisher frame, {at}");
                assert_eq!(step.handler.unwrap_or(0), handler, "handler, {at}");
                assert_eq!(our_loc.gpr, their_loc.gpr, "save locations, {at}");
                if k == 2 {
                    // At the jump an epilogue returns to [rsp] (word 69);
                    // the body's unwind codes release the frame again.
                    if t.rip == 0x5000_0000 + 69 {
                        epilogues += 1;
                    } else {
                        bodies += 1;
                    }
                }
            }
        }
    }
    // SAFETY: registered above.
    unsafe { RtlDeleteFunctionTable(table_ptr) };
    // SAFETY: allocated above; nothing refers to it any more.
    unsafe { VirtualFree(mem, 0, 0x8000) };
    assert!(epilogues > 10 && bodies > 10, "{epilogues} epilogues, {bodies} bodies");
}

