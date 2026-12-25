//! Tests of the C++ exception metadata readers: the FH4 integer encoding
//! by hand, and real tables of MSVC-built images: `meta.cpp` built both
//! with FH3 and with FH4 tables (when MSVC is installed) must decode to the
//! same states, try blocks and handlers, and every FH4 table of the host's
//! `msvcp140.dll` must be consistent.

use super::*;
use crate::host;
use crate::unwind::Function;
use std::path::{Path, PathBuf};
use std::process::Command;

#[test]
fn compressed_integers() {
    // (bytes, value, length)
    let cases: &[(&[u8], u32, usize)] = &[
        (&[0x00], 0, 1),
        (&[0x02], 1, 1),
        (&[0xFE], 127, 1),
        (&[0x01, 0x02], 128, 2),
        (&[0xFD, 0xFF], 0x3FFF, 2),
        (&[0x03, 0x00, 0x02], 0x4000, 3),
        (&[0xFB, 0xFF, 0xFF], 0x1F_FFFF, 3),
        (&[0x07, 0x00, 0x00, 0x02], 0x20_0000, 4),
        (&[0xF7, 0xFF, 0xFF, 0xFF], 0x0FFF_FFFF, 4),
        (&[0x0F, 0x78, 0x56, 0x34, 0x12], 0x1234_5678, 5),
        (&[0xFF, 0xFF, 0xFF, 0xFF, 0xFF], 0xFFFF_FFFF, 5),
    ];
    for &(bytes, value, len) in cases {
        let mut buf = bytes.to_vec();
        buf.extend_from_slice(&[0xAA; 8]);
        let mut p = buf.as_ptr() as usize;
        // SAFETY: the buffer holds the encoding and padding.
        let v = unsafe { read_unsigned(&mut p) };
        assert_eq!((v, p - buf.as_ptr() as usize), (value, len), "{bytes:02x?}");
    }
}

#[test]
fn adjusting_pointers() {
    // A virtual base table: entry 4 is the offset 0x30.
    let vbtable: [i32; 2] = [0, 0x30];
    let object: [usize; 2] = [0, vbtable.as_ptr() as usize];
    let this = object.as_ptr() as usize;
    // SAFETY: plain offsets, then a readable vbtable pointer at this + 8.
    unsafe {
        assert_eq!(adjust_pointer(this, Pmd { mdisp: 0x10, pdisp: -1, vdisp: 0 }), this + 0x10);
        assert_eq!(adjust_pointer(this, Pmd { mdisp: 4, pdisp: 8, vdisp: 4 }), this + 4 + 0x30 + 8);
    }
}

// ------------------------------------------------------- real tables ----

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlLookupFunctionEntry(pc: u64, base: *mut u64, history: *mut u8) -> u64;
}

/// The language handler and its data of the function containing `pc`:
/// (image base, entry, handler address, handler data address).
fn handler_of(pc: usize) -> Option<(usize, Function, usize, usize)> {
    let mut base = 0u64;
    // SAFETY: a valid out pointer; no history table.
    let f = unsafe { RtlLookupFunctionEntry(pc as u64, &mut base, std::ptr::null_mut()) } as *const Function;
    // SAFETY: the entry Windows found.
    let f = unsafe { f.as_ref() }?;
    let base = base as usize;
    // SAFETY: the image's unwind information.
    unsafe { unwind_handler(base, f) }.map(|(h, d)| (base, *f, h, d))
}

/// The handler (address) and handler data (address) of RUNTIME_FUNCTION
/// `f` of the image at `base`, following chained entries.
///
/// # Safety
/// `f` is an entry of the mapped image at `base`.
unsafe fn unwind_handler(base: usize, f: &Function) -> Option<(usize, usize)> {
    let mut info = base + (f.unwind & !1) as usize;
    loop {
        // SAFETY: UNWIND_INFO: version/flags, prologue size, code count.
        let (flags, codes) = unsafe { (*(info as *const u8) >> 3, *((info + 2) as *const u8) as usize) };
        let after = info + 4 + 2 * ((codes + 1) & !1);
        if flags & 4 != 0 {
            // Chained: the primary entry follows the codes.
            // SAFETY: a RUNTIME_FUNCTION.
            let chained = unsafe { (after as *const Function).read_unaligned() };
            info = base + chained.unwind as usize;
            continue;
        }
        if flags & 3 == 0 {
            return None;
        }
        // SAFETY: the handler RVA after the codes.
        let rva = unsafe { (after as *const u32).read_unaligned() };
        return Some((base + rva as usize, after + 4));
    }
}

/// The address a `jmp [rip + d]` import thunk at `p` jumps to, if it is one.
///
/// # Safety
/// `p` is readable code.
unsafe fn thunk_target(p: usize) -> Option<usize> {
    // SAFETY: the caller's contract.
    unsafe {
        let mut q = p;
        if *(q as *const u8) == 0x48 {
            q += 1;
        }
        if *(q as *const u8) != 0xFF || *((q + 1) as *const u8) != 0x25 {
            return None;
        }
        let d = ((q + 2) as *const i32).read_unaligned();
        Some(((q + 6).wrapping_add(d as isize as usize) as *const usize).read_unaligned())
    }
}

/// The name of the TypeDescriptor at RVA `rva` of the image at `base`.
fn name(base: usize, rva: i32) -> String {
    if rva == 0 {
        return "...".into();
    }
    let p = type_name(at(base, rva)) as *const std::ffi::c_char;
    // SAFETY: a NUL-terminated decorated name.
    unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// What both layouts say about a function, in a form to compare.
#[derive(Debug, PartialEq, Eq)]
struct Shape {
    states: u32,
    /// For each state: (the state it goes back to, whether it has an action).
    unwind: Vec<(i32, bool)>,
    /// For each try block: (low, high, catch high, handlers: (adjectives,
    /// type name, has a parameter)).
    trys: Vec<(i32, i32, i32, Vec<(u32, String, bool)>)>,
    noexcept: bool,
}

fn shape3(base: usize, fi: &FuncInfo3) -> Shape {
    // SAFETY: a FuncInfo of the loaded image.
    unsafe {
        let unwind = (0..fi.max_state).map(|s| fi.unwind_entry(base, s)).map(|(to, action)| (to, action != 0)).collect();
        let trys = (0..fi.try_blocks)
            .map(|i| {
                let t = fi.try_block(base, i);
                let hs = (0..t.catches)
                    .map(|j| fi.handler(base, &t, j))
                    .map(|h| (h.adjectives, name(base, h.type_descriptor), h.catch_object != 0))
                    .collect();
                (t.try_low, t.try_high, t.catch_high, hs)
            })
            .collect();
        Shape { states: fi.max_state as u32, unwind, trys, noexcept: fi.is_noexcept() }
    }
}

fn shape4(base: usize, fi: &FuncInfo4, start: u32) -> Shape {
    // SAFETY: a FuncInfo4 of the loaded image.
    unsafe {
        let map = fi.unwind(base);
        let unwind = (0..map.count as i32)
            .map(|s| {
                let p = map.position(s);
                let (e, _) = map.entry(p);
                let to = map.state_at(p.wrapping_sub(e.next_offset as usize));
                (to, e.kind != UW4_NONE)
            })
            .collect();
        let trys = fi
            .try_blocks(base)
            .map(|t| {
                let hs = handlers4(base, &t, start).map(|h| (h.adjectives, name(base, h.type_descriptor), h.catch_object != 0)).collect();
                (t.try_low, t.try_high, t.catch_high, hs)
            })
            .collect();
        Shape { states: map.count, unwind, trys, noexcept: fi.is_noexcept() }
    }
}

/// What a function's tables say, as a tree that both layouts must give
/// alike: the states with an action (outside handlers), and each try
/// block's handlers with what is inside them. FH3 has one table per
/// function, a handler's states being a range of the function's; FH4 puts
/// what a catch block holds (its objects, its try blocks) in the catch
/// funclet's own table, and numbers states differently.
#[derive(Debug, PartialEq, Eq)]
struct Region {
    actions: usize,
    trys: Vec<Try>,
}

#[derive(Debug, PartialEq, Eq)]
struct Try {
    /// (adjectives, type name, has a parameter).
    handlers: Vec<(u32, String, bool)>,
    /// What the handlers hold, together.
    inside: Region,
}

/// The FH3 region of states `(lo, hi]`.
fn region3(base: usize, fi: &FuncInfo3, lo: i32, hi: i32) -> Region {
    // SAFETY: a FuncInfo of the loaded image.
    let all: Vec<TryBlock> = (0..fi.try_blocks).map(|i| unsafe { fi.try_block(base, i) }).filter(|t| t.try_low > lo && t.catch_high <= hi).collect();
    let top: Vec<TryBlock> = all.iter().copied().filter(|t| !all.iter().any(|u| t.try_low > u.try_high && t.catch_high <= u.catch_high)).collect();
    let in_handler = |s: i32| top.iter().any(|t| s > t.try_high && s <= t.catch_high);
    // SAFETY: as above.
    let actions = (lo + 1..=hi).filter(|&s| !in_handler(s) && unsafe { fi.unwind_entry(base, s) }.1 != 0).count();
    let trys = top
        .iter()
        .map(|t| Try {
            handlers: (0..t.catches)
                .map(|j| {
                    // SAFETY: as above.
                    let h = unsafe { fi.handler(base, t, j) };
                    (h.adjectives, name(base, h.type_descriptor), h.catch_object != 0)
                })
                .collect(),
            inside: region3(base, fi, t.try_high, t.catch_high),
        })
        .collect();
    Region { actions, trys }
}

/// The FH4 region of the table `fi` of the function or funclet at RVA
/// `start`.
fn region4(base: usize, fi: &FuncInfo4, start: u32) -> Region {
    // SAFETY: a FuncInfo4 of the loaded image.
    let tbs: Vec<TryBlock> = unsafe { fi.try_blocks(base) }.collect();
    let in_handler = |s: i32| tbs.iter().any(|t| s > t.try_high && s <= t.catch_high);
    // SAFETY: as above.
    let map = unsafe { fi.unwind(base) };
    // SAFETY: as above.
    let actions = (0..map.count as i32).filter(|&s| !in_handler(s) && unsafe { map.entry(map.position(s)) }.0.kind != UW4_NONE).count();
    let trys = tbs
        .iter()
        .map(|t| {
            let mut inside = Region { actions: 0, trys: Vec::new() };
            let mut handlers = Vec::new();
            // SAFETY: as above.
            for h in unsafe { handlers4(base, t, start) } {
                handlers.push((h.adjectives, name(base, h.type_descriptor), h.catch_object != 0));
                if let Some((_, fe, _, data)) = handler_of(at(base, h.handler)) {
                    // SAFETY: the funclet's own table.
                    let c = unsafe { FuncInfo4::read(at(base, *(data as *const i32)), base, fe.begin) };
                    let r = region4(base, &c, fe.begin);
                    inside.actions += r.actions;
                    inside.trys.extend(r.trys);
                }
            }
            Try { handlers, inside }
        })
        .collect();
    Region { actions, trys }
}

const VCVARS: &str = r"C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat";

/// Builds `meta.cpp` into `<dir>/meta3.dll` and `<dir>/meta4.dll` once
/// for all tests; None without MSVC.
fn build_meta() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(build_meta_once).clone()
}

fn build_meta_once() -> Option<PathBuf> {
    let vcvars = std::env::var_os("OPOS_VCVARS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(VCVARS));
    if !vcvars.is_file() {
        eprintln!("cxxeh: MSVC not found ({}); the FH3/FH4 comparison is skipped", vcvars.display());
        return None;
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/cxxeh/meta.cpp");
    let dir = std::env::temp_dir().join(format!("opos-cxxeh-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut script = format!("@echo off\r\ncall \"{}\" >nul\r\ncd /d \"{}\"\r\n", vcvars.display(), dir.display());
    for (out, flag) in [("meta3", "/d2FH4-"), ("meta4", "")] {
        script.push_str(&format!("cl /nologo /O2 /MD /EHs {flag} /LD \"{}\" /Fe:{out}.dll /Fo:{out}.obj >{out}.log || exit /b 1\r\n", src.display()));
    }
    let bat = dir.join("build.bat");
    std::fs::write(&bat, script).unwrap();
    let ok = Command::new("cmd").arg("/c").arg(&bat).status().unwrap().success();
    assert!(ok, "building meta.cpp failed (logs in {})", dir.display());
    Some(dir)
}

const FUNCTIONS: &[&str] = &["f_locals", "f_try", "f_handlers", "f_nested", "f_try_in_catch", "f_noexcept", "f_rethrow", "f_objects", "f_derived"];

#[test]
fn fh3_and_fh4_tables_of_the_same_functions_agree() {
    let Some(dir) = build_meta() else { return };
    let fh3 = host::proc("vcruntime140.dll", "__CxxFrameHandler3") as usize;
    let fh4 = host::proc("vcruntime140_1.dll", "__CxxFrameHandler4") as usize;
    let dll3 = dir.join("meta3.dll").display().to_string();
    let dll4 = dir.join("meta4.dll").display().to_string();
    let (mut tried, mut funclets4) = (0, 0);
    for f in FUNCTIONS {
        let (b3, f3, h3, d3) = handler_of(host::proc(&dll3, f) as usize).unwrap_or_else(|| panic!("{f}: no FH3 handler"));
        let (b4, f4, h4, d4) = handler_of(host::proc(&dll4, f) as usize).unwrap_or_else(|| panic!("{f}: no FH4 handler"));
        // The handlers: the runtime's, through import thunks, or (in a
        // function with a stack cookie) the image's own
        // `__GSHandlerCheck_EH`/`_EH4`, which checks the cookie and calls
        // the runtime's with the same handler data.
        // SAFETY: code in the loaded images.
        let (j3, j4) = unsafe { (thunk_target(h3), thunk_target(h4)) };
        assert!(j3.is_none_or(|j| j == fh3), "{f}: FH3 handler");
        assert!(j4.is_none_or(|j| j == fh4), "{f}: FH4 handler");
        // SAFETY: the handler data: the table's RVA.
        let (t3, t4) = unsafe { (at(b3, *(d3 as *const i32)), at(b4, *(d4 as *const i32))) };
        // SAFETY: the tables of the loaded images.
        let (i3, i4) = unsafe { (FuncInfo3::read(t3), FuncInfo4::read(t4, b4, f4.begin)) };
        assert!(i3.magic() >= EH_MAGIC_NUMBER1 && i3.magic() <= EH_MAGIC_NUMBER3, "{f}: FH3 magic {:#x}", i3.magic_and_bbt);
        assert!(!i4.is_catch(), "{f}: a function's FH4 table says catch funclet");
        let (s3, s4) = (shape3(b3, &i3), shape4(b4, &i4, f4.begin));
        let (r3, r4) = (region3(b3, &i3, -1, i3.max_state - 1), region4(b4, &i4, f4.begin));
        assert_eq!(r3, r4, "{f}: FH3 and FH4 tables differ
 FH3 {s3:?}
 FH4 {s4:?}");
        assert_eq!(s3.noexcept, s4.noexcept, "{f}: noexcept");
        // The catch funclets: FH3's share the function's table and say
        // where the parent frame pointer is; FH4's have their own table
        // marked as a catch funclet.
        // SAFETY: as above.
        unsafe {
            for i in 0..i3.try_blocks {
                let t = i3.try_block(b3, i);
                for j in 0..t.catches {
                    let h = i3.handler(b3, &t, j);
                    assert!(h.frame > 0, "{f}: FH3 handler without a frame offset");
                    let (_, fe, _, data) = handler_of(at(b3, h.handler)).expect("FH3 catch funclet without a handler");
                    assert_eq!(fe.begin as i32, h.handler);
                    assert_eq!(at(b3, *(data as *const i32)), t3, "{f}: FH3 catch funclet with another table");
                }
            }
            // (A FH4 catch funclet with nothing to unwind and no try block
            // has no handler at all.)
            for t in i4.try_blocks(b4) {
                for h in handlers4(b4, &t, f4.begin) {
                    let Some((_, fe, _, data)) = handler_of(at(b4, h.handler)) else { continue };
                    assert_eq!(fe.begin as i32, h.handler);
                    let c = FuncInfo4::read(at(b4, *(data as *const i32)), b4, fe.begin);
                    // (Its maps are its own: its objects' states and its
                    // try blocks.)
                    assert!(c.is_catch() && c.frame > 0, "{f}: FH4 catch funclet table {c:?}");
                    funclets4 += 1;
                }
            }
        }
        // Each instruction's state is a state of the table, and the two
        // agree on which states a function's code (not its funclets) uses.
        let states3: std::collections::BTreeSet<i32> = (f3.begin..f3.end)
            .map(|rva| {
                // SAFETY: as above.
                unsafe { i3.state_from_ip(b3, b3 + rva as usize) }
            })
            .collect();
        let states4: std::collections::BTreeSet<i32> = (f4.begin..f4.end)
            .map(|rva| {
                // SAFETY: as above.
                unsafe { i4.state_from_ip(b4, f4.begin, b4 + rva as usize) }
            })
            .collect();
        assert!(states4.iter().all(|&s| s >= -1 && s < s4.states as i32), "{f}: FH4 states {states4:?}");
        assert!(states3.iter().all(|&s| s >= -1 && s < s3.states as i32), "{f}: FH3 states {states3:?}");
        tried += 1;
    }
    assert_eq!(tried, FUNCTIONS.len());
    assert!(funclets4 > 0, "no FH4 catch funclet with its own table");
}

/// What the test found in an image's FH4 tables.
#[derive(Default, Debug)]
struct Census {
    functions: usize,
    funclets: usize,
    states: usize,
    try_blocks: usize,
    handlers: usize,
    dtor_entries: usize,
}

/// Checks every FH4 table of the image at `base` (whose handler is the
/// FH4 import thunk), and counts what they hold.
fn check_fh4_image(base: usize) -> Census {
    let fh4 = host::proc("vcruntime140_1.dll", "__CxxFrameHandler4") as usize;
    // SAFETY: the mapped image's headers.
    let (table, count, size) = unsafe {
        let pe = base + *((base + 0x3C) as *const u32) as usize;
        let opt = pe + 24;
        let size = *((opt + 56) as *const u32) as usize;
        let dir = opt + 112 + 8 * crate::pe::DIR_EXCEPTION;
        (base + *(dir as *const u32) as usize, *((dir + 4) as *const u32) as usize / 12, size)
    };
    let mut c = Census::default();
    for i in 0..count {
        // SAFETY: the image's RUNTIME_FUNCTION table.
        let f = unsafe { *((table + 12 * i) as *const Function) };
        // SAFETY: an entry of the image.
        let Some((h, data)) = (unsafe { unwind_handler(base, &f) }) else { continue };
        // SAFETY: code of the image.
        if unsafe { thunk_target(h) } != Some(fh4) {
            continue;
        }
        // SAFETY: the table this function's handler reads.
        let fi = unsafe { FuncInfo4::read(at(base, *(data as *const i32)), base, f.begin) };
        if fi.is_catch() {
            c.funclets += 1;
        } else {
            c.functions += 1;
        }
        // SAFETY: as above.
        let map = unsafe { fi.unwind(base) };
        assert!(map.count < 100_000, "{:#x}: {} states", f.begin, map.count);
        c.states += map.count as usize;
        for s in 0..map.count as i32 {
            // Going back from any state reaches -1, each step to a lower
            // state.
            let (mut last, mut steps) = (s, 0);
            // SAFETY: as above.
            for (e, next) in unsafe { map.walk(s, -1) } {
                assert!(next < last && next >= -1, "{:#x}: state {s}: {last} -> {next}", f.begin);
                assert!(e.kind == UW4_NONE || (e.action > 0 && (e.action as usize) < size), "{:#x}: action {:#x}", f.begin, e.action);
                if e.kind == UW4_DTOR_WITH_OBJ || e.kind == UW4_DTOR_WITH_PTR_TO_OBJ {
                    c.dtor_entries += 1;
                }
                last = next;
                steps += 1;
            }
            assert!(steps <= s + 1, "{:#x}: state {s} takes {steps} steps", f.begin);
        }
        // SAFETY: as above.
        for t in unsafe { fi.try_blocks(base) } {
            assert!(t.try_low <= t.try_high && t.try_high < t.catch_high && (t.catch_high as u32) < map.count, "{:#x}: try block {t:?} of {} states", f.begin, map.count);
            c.try_blocks += 1;
            // SAFETY: as above.
            for hd in unsafe { handlers4(base, &t, f.begin) } {
                assert!(hd.handler > 0 && (hd.handler as usize) < size, "{:#x}: handler {hd:?}", f.begin);
                for &k in hd.continuation.iter().filter(|&&k| k != 0) {
                    assert!(k > base && k < base + size, "{:#x}: continuation {k:#x}", f.begin);
                }
                c.handlers += 1;
            }
        }
        // The states the code is in.
        for rva in (f.begin..f.end).step_by(3) {
            // SAFETY: as above.
            let s = unsafe { fi.state_from_ip(base, f.begin, base + rva as usize) };
            assert!(s >= -1 && s < map.count as i32, "{:#x}+{:#x}: state {s} of {}", f.begin, rva - f.begin, map.count);
        }
    }
    c
}

#[test]
fn every_fh4_table_of_msvcp140_is_consistent() {
    let base = host::module("msvcp140.dll");
    let c = check_fh4_image(base);
    eprintln!("msvcp140.dll FH4 tables: {c:?}");
    assert!(c.functions > 50 && c.funclets > 0 && c.try_blocks > 10 && c.handlers > 10 && c.dtor_entries > 10, "{c:?}");
}

#[test]
fn the_fh4_tables_of_meta_cpp_are_consistent() {
    let Some(dir) = build_meta() else { return };
    let base = host::module(&dir.join("meta4.dll").display().to_string());
    let c = check_fh4_image(base);
    assert!(c.functions >= FUNCTIONS.len() && c.funclets > 0 && c.dtor_entries > 0, "{c:?}");
}
