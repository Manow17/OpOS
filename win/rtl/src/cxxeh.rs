//! MSVC C++ exception metadata (x64), and the parts of C++ exception
//! handling that are plain computation over it.
//!
//! The compiler describes each function that has `try` blocks or objects
//! with destructors in a table its frame handler reads. Two layouts exist:
//!
//! * FH3 (`__CxxFrameHandler3`, the older one, `/d2FH4-`): a FuncInfo of
//!   fixed-size arrays: the unwind map (for each state, the state it goes
//!   back to and the unwind funclet that destroys what that state built),
//!   the try-block map with each try block's handlers, and the
//!   instruction-to-state map. A function's catch funclets share its table.
//! * FH4 (`__CxxFrameHandler4`, what current MSVC emits): the same
//!   information compressed: integers in a variable-length encoding,
//!   optional fields flagged in header bytes, unwind entries that may name
//!   a destructor and an object directly, and a table per funclet (a catch
//!   funclet's says so and where its parent's frame pointer is kept).
//!
//! A thrown object is described by its ThrowInfo: its destructor and the
//! list of types a handler may catch it as (CatchableType: the type, how to
//! copy the object, and how to adjust its address to that base class).
//! Run-time type information (`dynamic_cast`, `typeid`) is a separate set
//! of tables hanging off each virtual table.
//!
//! Every offset in these tables is image-relative (an RVA) or relative to
//! a function's frame. The functions here read the tables from memory: an
//! image mapped at `base`. The layouts are those of Microsoft's runtime
//! headers (`ehdata.h`, `ehdata4.h`, `rttidata.h`); where the behaviour
//! has a choice (which handler takes an exception, which state a frame is
//! in), it follows what the runtime's own handlers do.

use core::ptr::read_unaligned;

/// The exception code of a C++ `throw`.
pub const EH_EXCEPTION_NUMBER: u32 = 0xE06D_7363;
/// ExceptionInformation[0] of a C++ exception, and the FH3 table versions.
pub const EH_MAGIC_NUMBER1: u32 = 0x1993_0520;
/// FH3 table version with an exception specification list.
pub const EH_MAGIC_NUMBER2: u32 = 0x1993_0521;
/// FH3 table version with flags (`/EHs`, `noexcept`).
pub const EH_MAGIC_NUMBER3: u32 = 0x1993_0522;
/// ExceptionInformation[0] of a throw from code compiled `/clr:pure`.
pub const EH_PURE_MAGIC_NUMBER1: u32 = 0x0199_4000;

/// The empty state: before any object is built.
pub const EMPTY_STATE: i32 = -1;

// ------------------------------------------------------------- reading ----

/// # Safety
/// `a` is readable.
unsafe fn u8_at(a: usize) -> u8 {
    // SAFETY: the caller's contract.
    unsafe { *(a as *const u8) }
}

/// # Safety
/// `a..a + 4` is readable.
unsafe fn u32_at(a: usize) -> u32 {
    // SAFETY: the caller's contract.
    unsafe { read_unaligned(a as *const u32) }
}

/// # Safety
/// `a..a + 4` is readable.
unsafe fn i32_at(a: usize) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { read_unaligned(a as *const i32) }
}

/// # Safety
/// `a..a + 8` is readable.
unsafe fn usize_at(a: usize) -> usize {
    // SAFETY: the caller's contract.
    unsafe { read_unaligned(a as *const usize) }
}

/// `base + rva` (RVAs are signed in these tables).
pub fn at(base: usize, rva: i32) -> usize {
    base.wrapping_add(rva as isize as usize)
}

/// A FH4 compressed unsigned integer at `*p`, advancing `*p`. The low bits
/// of the first byte give the length: `xxxxxxx0` one byte, `xxxxxx01` two,
/// `xxxxx011` three, `xxxx0111` four (the value is the bytes, little
/// endian, shifted right by the length), `xxxx1111` five (the value is the
/// next four bytes).
///
/// # Safety
/// The encoded integer is readable.
pub unsafe fn read_unsigned(p: &mut usize) -> u32 {
    // SAFETY: the caller's contract.
    let first = unsafe { u8_at(*p) };
    let len = match first & 0x0F {
        0xF => 5,
        n if n & 1 == 0 => 1,
        n if n & 3 == 1 => 2,
        n if n & 7 == 3 => 3,
        _ => 4,
    };
    let v = if len == 5 {
        // SAFETY: as above.
        unsafe { u32_at(*p + 1) }
    } else {
        let mut v = 0u32;
        for i in 0..len {
            // SAFETY: as above.
            v |= u32::from(unsafe { u8_at(*p + i) }) << (8 * i);
        }
        v >> len
    };
    *p += len;
    v
}

/// A FH4 four-byte signed integer (an RVA) at `*p`, advancing `*p`.
///
/// # Safety
/// `*p..*p + 4` is readable.
pub unsafe fn read_int(p: &mut usize) -> i32 {
    // SAFETY: the caller's contract.
    let v = unsafe { i32_at(*p) };
    *p += 4;
    v
}

/// `strcmp(a, b) == 0` for two NUL-terminated strings.
///
/// # Safety
/// Both are readable NUL-terminated strings.
pub unsafe fn c_str_eq(a: usize, b: usize) -> bool {
    let mut i = 0;
    loop {
        // SAFETY: the caller's contract; stops at the first NUL.
        let (x, y) = unsafe { (u8_at(a + i), u8_at(b + i)) };
        if x != y {
            return false;
        }
        if x == 0 {
            return true;
        }
        i += 1;
    }
}

// ------------------------------------------------- thrown objects ----

/// ThrowInfo attributes.
pub const TI_IS_CONST: u32 = 0x01;
pub const TI_IS_VOLATILE: u32 = 0x02;
pub const TI_IS_UNALIGNED: u32 = 0x04;
pub const TI_IS_PURE: u32 = 0x08;
pub const TI_IS_WINRT: u32 = 0x10;

/// What a `throw` says about its object (`_ThrowInfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThrowInfo {
    pub attributes: u32,
    /// RVA of the object's destructor, or 0.
    pub unwind: i32,
    /// RVA of a frame handler for objects from newer compilers, or 0.
    pub forward_compat: i32,
    /// RVA of the CatchableTypeArray.
    pub catchable_types: i32,
}

impl ThrowInfo {
    /// # Safety
    /// `a` is a ThrowInfo.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe { ThrowInfo { attributes: u32_at(a), unwind: i32_at(a + 4), forward_compat: i32_at(a + 8), catchable_types: i32_at(a + 12) } }
    }

    /// The addresses of the object's CatchableTypes, in the order the
    /// handlers try them (the type itself first, then its bases).
    ///
    /// # Safety
    /// `self` was read from the image at `throw_base`.
    pub unsafe fn catchable(&self, throw_base: usize) -> impl Iterator<Item = usize> {
        let array = at(throw_base, self.catchable_types);
        // SAFETY: the caller's contract: a CatchableTypeArray.
        let n = unsafe { i32_at(array) }.max(0) as usize;
        // SAFETY: as above, `n` RVAs after the count.
        (0..n).map(move |i| at(throw_base, unsafe { i32_at(array + 4 + 4 * i) }))
    }
}

/// How to get from an object's address to one of its base classes
/// (`PMD`): `mdisp` added, and when `pdisp` is not negative, the offset
/// found through the virtual base table at `pdisp` (entry `vdisp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pmd {
    pub mdisp: i32,
    pub pdisp: i32,
    pub vdisp: i32,
}

impl Pmd {
    /// # Safety
    /// `a..a + 12` is readable.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe { Pmd { mdisp: i32_at(a), pdisp: i32_at(a + 4), vdisp: i32_at(a + 8) } }
    }
}

/// `__AdjustPointer`: the address of the base-class part of `this`.
///
/// # Safety
/// When `pmd.pdisp` is not negative, `this + pdisp` holds a pointer to a
/// readable virtual base table.
pub unsafe fn adjust_pointer(this: usize, pmd: Pmd) -> usize {
    let mut r = this.wrapping_add(pmd.mdisp as isize as usize);
    if pmd.pdisp >= 0 {
        let pdisp = pmd.pdisp as isize as usize;
        // SAFETY: the caller's contract.
        let vbtable = unsafe { usize_at(this.wrapping_add(pdisp)) };
        // SAFETY: as above.
        let off = unsafe { i32_at(vbtable.wrapping_add(pmd.vdisp as isize as usize)) };
        r = r.wrapping_add(off as isize as usize).wrapping_add(pdisp);
    }
    r
}

/// The offset of a base class within an object (RTTI's `PMDtoOffset`).
///
/// # Safety
/// As for [`adjust_pointer`].
pub unsafe fn pmd_to_offset(this: usize, pmd: Pmd) -> isize {
    // SAFETY: the caller's contract.
    unsafe { adjust_pointer(this, pmd) }.wrapping_sub(this) as isize
}

/// CatchableType properties.
pub const CT_IS_SIMPLE_TYPE: u32 = 0x01;
pub const CT_BY_REFERENCE_ONLY: u32 = 0x02;
pub const CT_HAS_VIRTUAL_BASE: u32 = 0x04;
pub const CT_IS_WINRT_HANDLE: u32 = 0x08;
pub const CT_IS_STD_BAD_ALLOC: u32 = 0x10;

/// One type a thrown object can be caught as (`_CatchableType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatchableType {
    pub properties: u32,
    /// RVA of the TypeDescriptor.
    pub type_descriptor: i32,
    /// From the thrown object to this type's part of it.
    pub this_displacement: Pmd,
    /// The size of the object (of this type).
    pub size: i32,
    /// RVA of the copy constructor, or 0 (a bitwise copy).
    pub copy_function: i32,
}

impl CatchableType {
    /// # Safety
    /// `a` is a CatchableType.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe {
            CatchableType {
                properties: u32_at(a),
                type_descriptor: i32_at(a + 4),
                this_displacement: Pmd::read(a + 8),
                size: i32_at(a + 20),
                copy_function: i32_at(a + 24),
            }
        }
    }
}

/// The decorated name of a TypeDescriptor (after its virtual table pointer
/// and a spare pointer): `.H` for `int`, `.?AVBase@@` for `class Base`.
pub fn type_name(type_descriptor: usize) -> usize {
    type_descriptor + 16
}

/// Whether two TypeDescriptors describe the same type: the same one, or
/// one of another image with the same name.
///
/// # Safety
/// Both are TypeDescriptors.
pub unsafe fn same_type(a: usize, b: usize) -> bool {
    // SAFETY: the caller's contract.
    a == b || unsafe { c_str_eq(type_name(a), type_name(b)) }
}

// ------------------------------------------------------------ handlers ----

/// Handler adjectives (HandlerType::adjectives).
pub const HT_IS_CONST: u32 = 0x01;
pub const HT_IS_VOLATILE: u32 = 0x02;
pub const HT_IS_UNALIGNED: u32 = 0x04;
pub const HT_IS_REFERENCE: u32 = 0x08;
pub const HT_IS_RESUMABLE: u32 = 0x10;
pub const HT_IS_STD_DOTDOT: u32 = 0x40;
pub const HT_IS_BAD_ALLOC_COMPAT: u32 = 0x80;
pub const HT_IS_COMPLUS_EH: u32 = 0x8000_0000;

/// One `catch` of a try block, in either layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Handler {
    pub adjectives: u32,
    /// RVA of the caught type's TypeDescriptor; 0 for `catch (...)`.
    pub type_descriptor: i32,
    /// Where the catch parameter lives, relative to the function's frame;
    /// 0 when the handler has none (`catch (T)` without a name, `...`).
    pub catch_object: i32,
    /// RVA of the catch funclet.
    pub handler: i32,
    /// FH3: where the catch funclet keeps its parent's frame pointer,
    /// relative to its own frame.
    pub frame: i32,
    /// FH4: the addresses the catch funclet may continue at, chosen by an
    /// index (0 or 1) it returns; 0 when absent.
    pub continuation: [usize; 2],
}

/// `TypeMatch`: whether the handler takes an object thrown as `ti` in its
/// catchable type `ct` (from the image at `throw_base`), the handler being
/// in the image at `base`.
///
/// # Safety
/// The handler, `ct` and `ti` were read from those images.
pub unsafe fn type_match(h: &Handler, ct: &CatchableType, ti: &ThrowInfo, base: usize, throw_base: usize) -> bool {
    // `catch (...)`.
    if h.type_descriptor == 0 {
        return true;
    }
    let handler_type = at(base, h.type_descriptor);
    // SAFETY: a TypeDescriptor: an empty name also matches everything.
    if unsafe { u8_at(type_name(handler_type)) } == 0 {
        return true;
    }
    // `catch (std::bad_alloc)` compatibility for WinRT.
    if h.adjectives & HT_IS_BAD_ALLOC_COMPAT != 0 && ct.properties & CT_IS_STD_BAD_ALLOC != 0 {
        return true;
    }
    // SAFETY: both TypeDescriptors.
    if !unsafe { same_type(handler_type, at(throw_base, ct.type_descriptor)) } {
        return false;
    }
    // A type that may only be caught by reference, and the qualifiers the
    // thrown object has that the handler must have too.
    if ct.properties & CT_BY_REFERENCE_ONLY != 0 && h.adjectives & HT_IS_REFERENCE == 0 {
        return false;
    }
    let need = [(TI_IS_CONST, HT_IS_CONST), (TI_IS_UNALIGNED, HT_IS_UNALIGNED), (TI_IS_VOLATILE, HT_IS_VOLATILE)];
    need.iter().all(|&(t, a)| ti.attributes & t == 0 || h.adjectives & a != 0)
}

/// How a catch parameter is initialised from the thrown object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatchCopy {
    /// Nothing to do (no parameter), or done by [`catch_copy`] itself.
    Done,
    /// Call the copy constructor `ctor(dest, source)`.
    Ctor { dest: usize, ctor: usize, source: usize },
    /// Call the copy constructor of a class with virtual bases:
    /// `ctor(dest, source, 1)`.
    CtorVirtualBase { dest: usize, ctor: usize, source: usize },
}

/// Why a catch parameter cannot be built (the runtime ends the process).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadCatch;

/// `BuildCatchObjectHelper`: initialises the parameter of handler `h` from
/// `object`, the thrown object, caught as `ct`; `frame` is the parent
/// function's frame (the parameter is at `frame + catch_object`). A
/// reference gets the (adjusted) address, a scalar or pointer is copied
/// (a pointer adjusted to the base), a class without a copy constructor
/// is copied bitwise; a class with one is left to the caller.
///
/// # Safety
/// The arguments come from a matching handler and thrown object;
/// `frame + catch_object` is the parameter's storage.
pub unsafe fn catch_copy(h: &Handler, ct: &CatchableType, object: usize, frame: usize, base: usize, throw_base: usize) -> Result<CatchCopy, BadCatch> {
    if h.type_descriptor == 0 {
        return Ok(CatchCopy::Done);
    }
    // SAFETY: a TypeDescriptor.
    if unsafe { u8_at(type_name(at(base, h.type_descriptor))) } == 0 {
        return Ok(CatchCopy::Done);
    }
    let complus = h.adjectives & HT_IS_COMPLUS_EH != 0;
    if h.catch_object == 0 && !complus {
        return Ok(CatchCopy::Done);
    }
    let dest = if complus { frame } else { frame.wrapping_add(h.catch_object as isize as usize) };
    if object == 0 || dest == 0 {
        return Err(BadCatch);
    }
    let adjust = |p: usize| {
        // SAFETY: the thrown object's layout, as its type describes.
        unsafe { adjust_pointer(p, ct.this_displacement) }
    };
    if h.adjectives & HT_IS_REFERENCE != 0 {
        // SAFETY: the parameter's storage.
        unsafe { (dest as *mut usize).write_unaligned(adjust(object)) };
        return Ok(CatchCopy::Done);
    }
    if ct.properties & CT_IS_SIMPLE_TYPE != 0 {
        let size = ct.size.max(0) as usize;
        // SAFETY: the object and the parameter both have `size` bytes.
        unsafe { core::ptr::copy(object as *const u8, dest as *mut u8, size) };
        if size == size_of::<usize>() {
            // A pointer: to the base the handler wants.
            // SAFETY: as above.
            let p = unsafe { usize_at(dest) };
            if p != 0 {
                // SAFETY: as above.
                unsafe { (dest as *mut usize).write_unaligned(adjust(p)) };
            }
        }
        return Ok(CatchCopy::Done);
    }
    if ct.copy_function == 0 {
        // SAFETY: as above.
        unsafe { core::ptr::copy(adjust(object) as *const u8, dest as *mut u8, ct.size.max(0) as usize) };
        return Ok(CatchCopy::Done);
    }
    let ctor = at(throw_base, ct.copy_function);
    if ctor == 0 {
        return Err(BadCatch);
    }
    let source = adjust(object);
    Ok(if ct.properties & CT_HAS_VIRTUAL_BASE != 0 { CatchCopy::CtorVirtualBase { dest, ctor, source } } else { CatchCopy::Ctor { dest, ctor, source } })
}

// ----------------------------------------------------------------- FH3 ----

/// FH3 EHFlags.
pub const FI_EHS_FLAG: i32 = 0x01;
pub const FI_DYNSTKALIGN_FLAG: i32 = 0x02;
pub const FI_EHNOEXCEPT_FLAG: i32 = 0x04;

/// A FH3 function table (`FuncInfo`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuncInfo3 {
    /// The version (low 29 bits) and BBT flags (top 3).
    pub magic_and_bbt: u32,
    /// The number of states (unwind map entries).
    pub max_state: i32,
    pub unwind_map: i32,
    pub try_blocks: u32,
    pub try_block_map: i32,
    pub ip_map_entries: u32,
    pub ip_map: i32,
    /// Frame offset of the function's 8-byte "unwind help" slot: the state
    /// a handler recorded (low half; -2 = none) and the highest state seen
    /// in a catch block (high half).
    pub unwind_help: i32,
    /// Version 2 and later: RVA of the exception specification list.
    pub es_type_list: i32,
    /// Version 3: `FI_*` flags.
    pub eh_flags: i32,
}

/// A try block (both layouts): its states `try_low..=try_high`, its
/// handlers' states up to `catch_high`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TryBlock {
    pub try_low: i32,
    pub try_high: i32,
    pub catch_high: i32,
    /// FH3: the number of handlers (FH4: unused, the handler map counts).
    pub catches: u32,
    /// RVA of the handler array (FH3) or map (FH4).
    pub handlers: i32,
}

impl FuncInfo3 {
    /// # Safety
    /// `a` is a FuncInfo.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract; the later fields exist from the
        // version that has them.
        unsafe {
            let magic_and_bbt = u32_at(a);
            let magic = magic_and_bbt & 0x1FFF_FFFF;
            FuncInfo3 {
                magic_and_bbt,
                max_state: i32_at(a + 4),
                unwind_map: i32_at(a + 8),
                try_blocks: u32_at(a + 12),
                try_block_map: i32_at(a + 16),
                ip_map_entries: u32_at(a + 20),
                ip_map: i32_at(a + 24),
                unwind_help: i32_at(a + 28),
                es_type_list: if magic >= EH_MAGIC_NUMBER2 { i32_at(a + 32) } else { 0 },
                eh_flags: if magic >= EH_MAGIC_NUMBER3 { i32_at(a + 36) } else { 0 },
            }
        }
    }

    pub fn magic(&self) -> u32 {
        self.magic_and_bbt & 0x1FFF_FFFF
    }

    /// Compiled `/EHs`: only C++ exceptions are its business.
    pub fn is_ehs(&self) -> bool {
        self.magic() >= EH_MAGIC_NUMBER3 && self.eh_flags & FI_EHS_FLAG != 0
    }

    pub fn is_noexcept(&self) -> bool {
        self.magic() >= EH_MAGIC_NUMBER3 && self.eh_flags & FI_EHNOEXCEPT_FLAG != 0
    }

    /// The exception specification list's address, if it has one.
    pub fn es_types(&self, base: usize) -> Option<usize> {
        (self.magic() >= EH_MAGIC_NUMBER2 && self.es_type_list != 0).then(|| at(base, self.es_type_list))
    }

    /// `StateFromIp`: the state at instruction `ip` (the last map entry at
    /// or before it), -1 before the first.
    ///
    /// # Safety
    /// `self` was read from the image at `base`.
    pub unsafe fn state_from_ip(&self, base: usize, ip: usize) -> i32 {
        let map = at(base, self.ip_map);
        let mut state = EMPTY_STATE;
        for i in 0..self.ip_map_entries as usize {
            // SAFETY: the caller's contract: {Ip, State} pairs.
            let (entry_ip, entry_state) = unsafe { (i32_at(map + 8 * i), i32_at(map + 8 * i + 4)) };
            if ip < at(base, entry_ip) {
                break;
            }
            state = entry_state;
        }
        state
    }

    /// The unwind map entry of `state`: (the state it goes back to, RVA
    /// of its unwind funclet or 0).
    ///
    /// # Safety
    /// As for [`FuncInfo3::state_from_ip`]; `0 <= state < max_state`.
    pub unsafe fn unwind_entry(&self, base: usize, state: i32) -> (i32, i32) {
        let e = at(base, self.unwind_map) + 8 * state as usize;
        // SAFETY: the caller's contract.
        unsafe { (i32_at(e), i32_at(e + 4)) }
    }

    /// Try block `i` (`0 <= i < try_blocks`).
    ///
    /// # Safety
    /// As for [`FuncInfo3::state_from_ip`].
    pub unsafe fn try_block(&self, base: usize, i: u32) -> TryBlock {
        let e = at(base, self.try_block_map) + 20 * i as usize;
        // SAFETY: the caller's contract.
        unsafe { TryBlock { try_low: i32_at(e), try_high: i32_at(e + 4), catch_high: i32_at(e + 8), catches: u32_at(e + 12), handlers: i32_at(e + 16) } }
    }

    /// Handler `i` of try block `t`.
    ///
    /// # Safety
    /// As for [`FuncInfo3::state_from_ip`]; `i < t.catches`.
    pub unsafe fn handler(&self, base: usize, t: &TryBlock, i: u32) -> Handler {
        let e = at(base, t.handlers) + 20 * i as usize;
        // SAFETY: the caller's contract.
        unsafe {
            Handler {
                adjectives: u32_at(e),
                type_descriptor: i32_at(e + 4),
                catch_object: i32_at(e + 8),
                handler: i32_at(e + 12),
                frame: i32_at(e + 16),
                continuation: [0; 2],
            }
        }
    }

    /// `CatchTryBlock`: the innermost try block whose handlers' states
    /// contain `state` (searching from the last), if any.
    ///
    /// # Safety
    /// As for [`FuncInfo3::state_from_ip`].
    pub unsafe fn catch_try_block(&self, base: usize, state: i32) -> Option<TryBlock> {
        (0..self.try_blocks).rev().map(|i| {
            // SAFETY: the caller's contract.
            unsafe { self.try_block(base, i) }
        }).find(|t| state > t.try_high && state <= t.catch_high)
    }

    /// `GetRangeOfTrysToCheck`: the try blocks (indexes `start..end`) a
    /// search at `state` looks at: those whose try states contain it, and
    /// when the frame is a catch funclet (`control_state` is in a
    /// handler's states) only those inside that handler.
    ///
    /// # Safety
    /// As for [`FuncInfo3::state_from_ip`].
    pub unsafe fn trys_to_check(&self, base: usize, state: i32, control_state: i32) -> (u32, u32) {
        // SAFETY: the caller's contract.
        let in_catch = unsafe { self.catch_try_block(base, control_state) };
        let (mut start, mut end) = (None, 0);
        for i in 0..self.try_blocks {
            // SAFETY: as above.
            let t = unsafe { self.try_block(base, i) };
            if let Some(c) = in_catch
                && !(t.try_low > c.try_high && t.try_high <= c.catch_high)
            {
                continue;
            }
            if state >= t.try_low && state <= t.try_high {
                start.get_or_insert(i);
                end = i + 1;
            }
        }
        match start {
            Some(s) => (s, end),
            None => (0, 0),
        }
    }
}

// ----------------------------------------------------------------- FH4 ----

/// FH4 FuncInfo header bits.
pub const FH4_IS_CATCH: u8 = 0x01;
pub const FH4_IS_SEPARATED: u8 = 0x02;
pub const FH4_BBT: u8 = 0x04;
pub const FH4_UNWIND_MAP: u8 = 0x08;
pub const FH4_TRY_BLOCK_MAP: u8 = 0x10;
pub const FH4_EHS: u8 = 0x20;
pub const FH4_NO_EXCEPT: u8 = 0x40;

/// A FH4 function table (`FuncInfo4`), decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct FuncInfo4 {
    pub header: u8,
    pub bbt_flags: u32,
    /// RVA of the unwind map (0: none).
    pub unwind_map: i32,
    /// RVA of the try-block map (0: none).
    pub try_block_map: i32,
    /// RVA of the instruction-to-state map of this function or funclet (0:
    /// none).
    pub ip_map: i32,
    /// A catch funclet: where it keeps its parent's frame pointer, relative
    /// to its own frame.
    pub frame: u32,
}

impl FuncInfo4 {
    /// `DecompFuncInfo`: decodes the table at `a` for the function (or
    /// funclet, or separated code segment) starting at RVA `function_start`.
    ///
    /// # Safety
    /// `a` is a FuncInfo4 of the image at `base`.
    pub unsafe fn read(a: usize, base: usize, function_start: u32) -> Self {
        let mut p = a;
        // SAFETY: the caller's contract, field by field as the header
        // says they are there.
        unsafe {
            let header = u8_at(p);
            p += 1;
            let mut f = FuncInfo4 { header, ..Default::default() };
            if header & FH4_BBT != 0 {
                f.bbt_flags = read_unsigned(&mut p);
            }
            if header & FH4_UNWIND_MAP != 0 {
                f.unwind_map = read_int(&mut p);
            }
            if header & FH4_TRY_BLOCK_MAP != 0 {
                f.try_block_map = read_int(&mut p);
            }
            if header & FH4_IS_SEPARATED != 0 {
                // A table of (segment start, map) pairs; a segment not in
                // it has no states.
                let mut seg = at(base, read_int(&mut p));
                let count = read_unsigned(&mut seg);
                for _ in 0..count {
                    let start = read_int(&mut seg);
                    let map = read_int(&mut seg);
                    if start as u32 == function_start {
                        f.ip_map = map;
                        break;
                    }
                }
            } else {
                f.ip_map = read_int(&mut p);
            }
            if header & FH4_IS_CATCH != 0 {
                f.frame = read_unsigned(&mut p);
            }
            f
        }
    }

    pub fn is_catch(&self) -> bool {
        self.header & FH4_IS_CATCH != 0
    }

    pub fn is_ehs(&self) -> bool {
        self.header & FH4_EHS != 0
    }

    pub fn is_noexcept(&self) -> bool {
        self.header & FH4_NO_EXCEPT != 0
    }

    /// The unwind map, if any.
    ///
    /// # Safety
    /// `self` was read from the image at `base`.
    pub unsafe fn unwind(&self, base: usize) -> UnwindMap4 {
        if self.unwind_map == 0 {
            return UnwindMap4 { start: 0, count: 0 };
        }
        let mut p = at(base, self.unwind_map);
        // SAFETY: the caller's contract.
        let count = unsafe { read_unsigned(&mut p) };
        UnwindMap4 { start: p, count }
    }

    /// The number of states (unwind map entries).
    ///
    /// # Safety
    /// As for [`FuncInfo4::unwind`].
    pub unsafe fn states(&self, base: usize) -> u32 {
        // SAFETY: the caller's contract.
        unsafe { self.unwind(base) }.count
    }

    /// The try blocks.
    ///
    /// # Safety
    /// As for [`FuncInfo4::unwind`].
    pub unsafe fn try_blocks(&self, base: usize) -> TryBlocks4 {
        if self.try_block_map == 0 {
            return TryBlocks4 { p: 0, left: 0 };
        }
        let mut p = at(base, self.try_block_map);
        // SAFETY: the caller's contract.
        let left = unsafe { read_unsigned(&mut p) };
        TryBlocks4 { p, left }
    }

    /// The number of try blocks.
    ///
    /// # Safety
    /// As for [`FuncInfo4::unwind`].
    pub unsafe fn try_block_count(&self, base: usize) -> u32 {
        // SAFETY: the caller's contract.
        unsafe { self.try_blocks(base) }.left
    }

    /// `StateFromIp` for the function or funclet starting at RVA
    /// `function_start`: the state at `ip` (the last map entry at or
    /// before it), -1 before the first or without a map.
    ///
    /// # Safety
    /// As for [`FuncInfo4::unwind`].
    pub unsafe fn state_from_ip(&self, base: usize, function_start: u32, ip: usize) -> i32 {
        if self.ip_map == 0 {
            return EMPTY_STATE;
        }
        let mut p = at(base, self.ip_map);
        // SAFETY: the caller's contract: a count, then (ip delta, state + 1)
        // pairs, the first delta from the function's start.
        unsafe {
            let count = read_unsigned(&mut p);
            let mut rva = function_start;
            let mut state = EMPTY_STATE;
            for i in 0..count {
                rva = rva.wrapping_add(read_unsigned(&mut p));
                if ip < base + rva as usize {
                    return if i == 0 { EMPTY_STATE } else { state };
                }
                state = read_unsigned(&mut p) as i32 - 1;
            }
            if count == 0 { EMPTY_STATE } else { state }
        }
    }
}

/// A FH4 try-block map being read.
#[derive(Clone, Copy, Debug)]
pub struct TryBlocks4 {
    p: usize,
    left: u32,
}

impl Iterator for TryBlocks4 {
    type Item = TryBlock;
    fn next(&mut self) -> Option<TryBlock> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        // SAFETY: the map's entries, as FuncInfo4::try_blocks's caller
        // promised.
        unsafe {
            let try_low = read_unsigned(&mut self.p) as i32;
            let try_high = read_unsigned(&mut self.p) as i32;
            let catch_high = read_unsigned(&mut self.p) as i32;
            let handlers = read_int(&mut self.p);
            Some(TryBlock { try_low, try_high, catch_high, catches: 0, handlers })
        }
    }
}

/// FH4 handler header bits.
const HANDLER4_ADJECTIVES: u8 = 0x01;
const HANDLER4_TYPE: u8 = 0x02;
const HANDLER4_CATCH_OBJECT: u8 = 0x04;
const HANDLER4_CONT_IS_RVA: u8 = 0x08;
const HANDLER4_CONT_MASK: u8 = 0x30;

/// The handlers of a FH4 try block.
///
/// # Safety
/// `t` was read from the image at `base`; `function_start` is the RVA of
/// the function (or funclet) whose table it is.
pub unsafe fn handlers4(base: usize, t: &TryBlock, function_start: u32) -> Handlers4 {
    let mut p = at(base, t.handlers);
    // SAFETY: the caller's contract.
    let left = if t.handlers == 0 { 0 } else { unsafe { read_unsigned(&mut p) } };
    Handlers4 { p, left, base, function_start }
}

/// A FH4 handler map being read.
#[derive(Clone, Copy, Debug)]
pub struct Handlers4 {
    p: usize,
    left: u32,
    base: usize,
    function_start: u32,
}

impl Iterator for Handlers4 {
    type Item = Handler;
    fn next(&mut self) -> Option<Handler> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        let mut h = Handler::default();
        // SAFETY: the map's entries, as handlers4's caller promised.
        unsafe {
            let header = u8_at(self.p);
            self.p += 1;
            if header & HANDLER4_ADJECTIVES != 0 {
                h.adjectives = read_unsigned(&mut self.p);
            }
            if header & HANDLER4_TYPE != 0 {
                h.type_descriptor = read_int(&mut self.p);
            }
            if header & HANDLER4_CATCH_OBJECT != 0 {
                h.catch_object = read_unsigned(&mut self.p) as i32;
            }
            h.handler = read_int(&mut self.p);
            let count = match header & HANDLER4_CONT_MASK {
                0x10 => 1,
                0x20 => 2,
                _ => 0,
            };
            for c in h.continuation.iter_mut().take(count) {
                *c = if header & HANDLER4_CONT_IS_RVA != 0 {
                    at(self.base, read_int(&mut self.p))
                } else {
                    self.base + self.function_start.wrapping_add(read_unsigned(&mut self.p)) as usize
                };
            }
        }
        Some(h)
    }
}

/// FH4 unwind entry kinds.
pub const UW4_NONE: u8 = 0;
/// Call a destructor on the object at `frame + object`.
pub const UW4_DTOR_WITH_OBJ: u8 = 1;
/// Call a destructor on the object whose address is at `frame + object`.
pub const UW4_DTOR_WITH_PTR_TO_OBJ: u8 = 2;
/// Call the unwind funclet at `action` with the frame.
pub const UW4_RVA: u8 = 3;

/// One FH4 unwind map entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnwindEntry4 {
    /// How far back (in bytes, from this entry's start) the entry of the
    /// state this one goes back to starts; before the map's start is -1.
    pub next_offset: u32,
    pub kind: u8,
    /// RVA of the destructor or funclet.
    pub action: i32,
    /// Frame offset of the object (or of its address).
    pub object: u32,
}

/// A FH4 unwind map: `count` entries from `start`, state `i` being the
/// `i`-th.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnwindMap4 {
    pub start: usize,
    pub count: u32,
}

impl UnwindMap4 {
    /// The entry at `p`, and the address after it.
    ///
    /// # Safety
    /// `p` is the start of an entry of this map.
    pub unsafe fn entry(&self, p: usize) -> (UnwindEntry4, usize) {
        let mut q = p;
        // SAFETY: the caller's contract.
        unsafe {
            let v = read_unsigned(&mut q);
            let kind = (v & 3) as u8;
            let mut e = UnwindEntry4 { next_offset: v >> 2, kind, action: 0, object: 0 };
            match kind {
                UW4_DTOR_WITH_OBJ | UW4_DTOR_WITH_PTR_TO_OBJ => {
                    e.action = read_int(&mut q);
                    e.object = read_unsigned(&mut q);
                }
                UW4_RVA => e.action = read_int(&mut q),
                _ => {}
            }
            (e, q)
        }
    }

    /// Where state `state`'s entry starts (`start - 1` for -1, as the
    /// runtime's iterators have it).
    ///
    /// # Safety
    /// The map is readable; `-1 <= state < count`.
    pub unsafe fn position(&self, state: i32) -> usize {
        let mut p = self.start;
        if state < 0 {
            return p.wrapping_sub(1);
        }
        for _ in 0..state {
            // SAFETY: the caller's contract.
            p = unsafe { self.entry(p) }.1;
        }
        p
    }

    /// The state whose entry is at `p`: the number of entries starting
    /// before it; -1 for an address before the map.
    ///
    /// # Safety
    /// The map is readable.
    pub unsafe fn state_at(&self, p: usize) -> i32 {
        if p < self.start {
            return EMPTY_STATE;
        }
        let (mut q, mut n) = (self.start, 0i32);
        while q < p && (n as u32) < self.count {
            // SAFETY: the caller's contract.
            q = unsafe { self.entry(q) }.1;
            n += 1;
        }
        n
    }

    /// `FrameUnwindToState`'s walk: the entries met going back from state
    /// `from` until state `to` (or -1) is reached, each with the state it
    /// leads to, in order.
    ///
    /// # Safety
    /// The map is readable; `-1 <= to, from < count`.
    pub unsafe fn walk(&self, from: i32, to: i32) -> UnwindWalk {
        // SAFETY: the caller's contract.
        unsafe { UnwindWalk { map: *self, p: self.position(from), stop: self.position(to) } }
    }
}

/// The entries an unwind of a FH4 frame goes through.
#[derive(Clone, Copy, Debug)]
pub struct UnwindWalk {
    map: UnwindMap4,
    p: usize,
    stop: usize,
}

impl Iterator for UnwindWalk {
    /// (the entry, the state after it).
    type Item = (UnwindEntry4, i32);
    fn next(&mut self) -> Option<(UnwindEntry4, i32)> {
        if self.p < self.map.start || self.p <= self.stop {
            return None;
        }
        // SAFETY: an entry of the map (the walk's caller's contract).
        let (e, _) = unsafe { self.map.entry(self.p) };
        if e.next_offset == 0 {
            // It would lead back to itself: the table is damaged.
            self.p = self.stop;
            return None;
        }
        self.p = self.p.wrapping_sub(e.next_offset as usize);
        // SAFETY: as above.
        let state = unsafe { self.map.state_at(self.p) };
        Some((e, state))
    }
}

// ---------------------------------------------------------------- RTTI ----

/// A virtual table's RTTI (`_RTTICompleteObjectLocator`), at vftable[-1].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectLocator {
    /// 1 in x64 images (the RVAs below are relative to the image found
    /// from `self_rva`); 0 in old ones.
    pub signature: u32,
    /// Where this virtual table pointer is in the complete object.
    pub offset: u32,
    /// Constructor displacement offset (with virtual bases), or 0.
    pub cd_offset: u32,
    pub type_descriptor: i32,
    pub class_descriptor: i32,
    pub self_rva: i32,
}

impl ObjectLocator {
    /// # Safety
    /// `a` is a CompleteObjectLocator.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe {
            ObjectLocator {
                signature: u32_at(a),
                offset: u32_at(a + 4),
                cd_offset: u32_at(a + 8),
                type_descriptor: i32_at(a + 12),
                class_descriptor: i32_at(a + 16),
                self_rva: if u32_at(a) != 0 { i32_at(a + 20) } else { 0 },
            }
        }
    }
}

/// The object locator of polymorphic object `p` (from its first virtual
/// table pointer).
///
/// # Safety
/// `p` is a polymorphic object.
pub unsafe fn object_locator(p: usize) -> usize {
    // SAFETY: the caller's contract.
    unsafe { usize_at(usize_at(p) - 8) }
}

/// The address of the complete object `p` (a pointer to a polymorphic
/// object, possibly to a base part) is part of, with its locator.
///
/// # Safety
/// As for [`object_locator`].
pub unsafe fn complete_object(p: usize) -> (usize, ObjectLocator) {
    // SAFETY: the caller's contract.
    unsafe {
        let col = ObjectLocator::read(object_locator(p));
        let mut c = p.wrapping_sub(col.offset as usize);
        if col.cd_offset != 0 {
            c = c.wrapping_sub(i32_at(p.wrapping_sub(col.cd_offset as usize)) as isize as usize);
        }
        (c, col)
    }
}

/// ClassHierarchyDescriptor attributes.
pub const CHD_MULTINH: u32 = 0x01;
pub const CHD_VIRTINH: u32 = 0x02;
pub const CHD_AMBIGUOUS: u32 = 0x04;

/// BaseClassDescriptor attributes.
pub const BCD_NOTVISIBLE: u32 = 0x01;
pub const BCD_AMBIGUOUS: u32 = 0x02;
pub const BCD_PRIVORPROTBASE: u32 = 0x04;
pub const BCD_PRIVORPROTINCOMPOBJ: u32 = 0x08;
pub const BCD_VBOFCONTOBJ: u32 = 0x10;
pub const BCD_NONPOLYMORPHIC: u32 = 0x20;
pub const BCD_HASPCHD: u32 = 0x40;

/// A base class (`_RTTIBaseClassDescriptor`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseClass {
    pub type_descriptor: i32,
    /// How many of the entries after this one are its own bases.
    pub contained_bases: u32,
    pub location: Pmd,
    pub attributes: u32,
    /// RVA of its own ClassHierarchyDescriptor (BCD_HASPCHD).
    pub class_descriptor: i32,
}

impl BaseClass {
    /// # Safety
    /// `a` is a BaseClassDescriptor.
    pub unsafe fn read(a: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe {
            BaseClass {
                type_descriptor: i32_at(a),
                contained_bases: u32_at(a + 4),
                location: Pmd::read(a + 8),
                attributes: u32_at(a + 20),
                class_descriptor: i32_at(a + 24),
            }
        }
    }
}

/// A class's hierarchy (`_RTTIClassHierarchyDescriptor`): its attributes
/// and its base classes' descriptors (itself first, then its bases depth
/// first).
#[derive(Clone, Copy, Debug)]
pub struct Hierarchy {
    pub attributes: u32,
    pub count: u32,
    array: usize,
    base: usize,
}

impl Hierarchy {
    /// # Safety
    /// `chd` is a ClassHierarchyDescriptor of the image at `base`.
    pub unsafe fn read(chd: usize, base: usize) -> Self {
        // SAFETY: the caller's contract.
        unsafe { Hierarchy { attributes: u32_at(chd + 4), count: u32_at(chd + 8), array: at(base, i32_at(chd + 12)), base } }
    }

    /// The address of base class descriptor `i` (`i < count`).
    pub fn get(&self, i: u32) -> usize {
        // SAFETY: Hierarchy::read's caller promised the array.
        at(self.base, unsafe { i32_at(self.array + 4 * i as usize) })
    }
}

/// The search behind `dynamic_cast`: the base-class descriptor of the
/// `target` type within the complete object `complete` (whose locator is
/// `col`, in the image at `base`), reached from its `src` part at offset
/// `src_offset`, if the cast is allowed (`FindSITargetTypeInstance`,
/// `FindMITargetTypeInstance`, `FindVITargetTypeInstance`).
///
/// # Safety
/// The object and its RTTI are readable; `src` and `target` are
/// TypeDescriptors.
pub unsafe fn find_cast_target(complete: usize, col: &ObjectLocator, base: usize, src: usize, src_offset: isize, target: usize) -> Option<usize> {
    // SAFETY: the caller's contract.
    let h = unsafe { Hierarchy::read(at(base, col.class_descriptor), base) };
    let attributes = h.attributes;
    let td = |bcd: usize| {
        // SAFETY: a BaseClassDescriptor of the image.
        at(base, unsafe { i32_at(bcd) })
    };
    let eq = |bcd: usize, t: usize| {
        // SAFETY: TypeDescriptors.
        unsafe { same_type(td(bcd), t) }
    };
    let attr = |bcd: usize| {
        // SAFETY: as above.
        unsafe { u32_at(bcd + 20) }
    };
    let offset = |bcd: usize| {
        // SAFETY: as above; the object's layout.
        unsafe { pmd_to_offset(complete, Pmd::read(bcd + 8)) }
    };
    if attributes & CHD_MULTINH == 0 {
        // Single inheritance: the target, then the source among the bases
        // after it, all public.
        for pass_by_address in [true, false] {
            let same = |bcd: usize, t: usize| if pass_by_address { td(bcd) == t } else { eq(bcd, t) };
            if let Some(i) = (0..h.count).find(|&i| same(h.get(i), target)) {
                for j in i + 1..h.count {
                    let b = h.get(j);
                    if attr(b) & BCD_PRIVORPROTBASE != 0 {
                        return None;
                    }
                    if same(b, src) {
                        return Some(h.get(i));
                    }
                }
                return None;
            }
        }
        return None;
    }
    if attributes & CHD_VIRTINH == 0 {
        // Multiple inheritance, no virtual bases.
        let (mut target_bcd, mut source_bcd) = (None::<usize>, None::<usize>);
        let (mut n_target, mut n_target_bases) = (u32::MAX, 0u32);
        for i in 0..h.count {
            let b = h.get(i);
            if i.wrapping_sub(n_target) > n_target_bases && eq(b, target) {
                if let Some(s) = source_bcd {
                    if attr(b) & (BCD_NOTVISIBLE | BCD_AMBIGUOUS) != 0 || attr(s) & BCD_NOTVISIBLE != 0 {
                        return None;
                    }
                    return Some(b);
                }
                // SAFETY: a BaseClassDescriptor.
                n_target_bases = unsafe { u32_at(b + 4) };
                target_bcd = Some(b);
                n_target = i;
            }
            if eq(b, src) && offset(b) == src_offset {
                if let Some(t) = target_bcd {
                    if i - n_target <= n_target_bases {
                        // A cast to a class the source is a base of.
                        if attr(t) & BCD_HASPCHD != 0 {
                            // SAFETY: the target's own hierarchy.
                            let own = unsafe { Hierarchy::read(at(base, i32_at(t + 24)), base) };
                            let inner = own.get(i - n_target);
                            return if attr(inner) & BCD_NOTVISIBLE != 0 { None } else { Some(t) };
                        }
                        if n_target != 0 {
                            return Some(t);
                        }
                        return if attr(b) & BCD_NOTVISIBLE != 0 { None } else { Some(t) };
                    }
                    // A cross cast.
                    if attr(t) & (BCD_NOTVISIBLE | BCD_AMBIGUOUS) != 0 || attr(b) & BCD_NOTVISIBLE != 0 {
                        return None;
                    }
                    return Some(t);
                }
                source_bcd = Some(b);
            }
        }
        return None;
    }
    // Virtual inheritance: a target may be reached along several paths;
    // they must all lead to the same place.
    let mut visible_so_far = true;
    let (mut result, mut result_offset) = (None::<usize>, 0isize);
    let mut public_target = None::<usize>;
    let mut source_outside = false;
    let mut last_target = 0usize;
    let (mut n_target, mut n_target_bases) = (u32::MAX, 0u32);
    for i in 0..h.count {
        let b = h.get(i);
        if i.wrapping_sub(n_target) > n_target_bases && eq(b, target) {
            last_target = b;
            if attr(b) & (BCD_NOTVISIBLE | BCD_AMBIGUOUS) == 0 {
                public_target = Some(b);
            }
            n_target = i;
            // SAFETY: a BaseClassDescriptor.
            n_target_bases = unsafe { u32_at(b + 4) };
        }
        if !(eq(b, src) && offset(b) == src_offset) {
            continue;
        }
        if i.wrapping_sub(n_target) > n_target_bases {
            // A source outside every target: a cross cast may do.
            if attr(b) & (BCD_NOTVISIBLE | BCD_PRIVORPROTBASE) == 0 {
                source_outside = true;
            }
            continue;
        }
        // The source is inside the last target found.
        if !visible_so_far {
            continue;
        }
        let t = last_target;
        let public_path = if attr(t) & BCD_HASPCHD != 0 {
            // SAFETY: the target's own hierarchy.
            let own = unsafe { Hierarchy::read(at(base, i32_at(t + 24)), base) };
            let inner = own.get(i - n_target);
            if attr(inner) & BCD_NOTVISIBLE != 0 {
                visible_so_far = false;
            }
            attr(inner) & BCD_PRIVORPROTBASE == 0
        } else {
            if n_target == 0 && attr(b) & BCD_NOTVISIBLE != 0 {
                visible_so_far = false;
            }
            true
        };
        if !visible_so_far || !public_path {
            continue;
        }
        let off = offset(t);
        if result.is_some() && result_offset != off {
            return None;
        }
        result = Some(t);
        result_offset = off;
    }
    if visible_so_far && result.is_some() {
        return result;
    }
    if source_outside {
        return public_target;
    }
    None
}

#[cfg(test)]
mod tests;
