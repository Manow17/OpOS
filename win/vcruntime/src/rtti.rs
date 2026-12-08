//! Run-time type information: `dynamic_cast` (`__RTDynamicCast`), `typeid`
//! (`__RTtypeid`), `type_info`, and the exception classes the runtime itself
//! throws when a cast or `typeid` fails: `std::bad_cast`, `std::bad_typeid`
//! and `std::__non_rtti_object`. Those come with the whole of what makes a
//! thrown class (its virtual table and RTTI, and the table `throw` and
//! `catch` match by), written out in the assembly data below, because what
//! the tables hold are image-relative offsets only the linker can fill in.

use crate::abi;
use crate::guard::{self, FAULTED, Guard};
use crate::throw::_CxxThrowException;
use core::arch::global_asm;
use core::ffi::c_void;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_rtl::cxxeh::{self as eh, Pmd, find_cast_target};

/// The image base of the module a RTTI object locator is in.
///
/// # Safety
/// `col` is a CompleteObjectLocator.
unsafe fn locator_base(col: &eh::ObjectLocator, at: usize) -> usize {
    if col.signature == 0 {
        let mut found = 0usize;
        // SAFETY: plain call, with an address inside the image.
        unsafe { abi::RtlPcToFileHeader(at, &mut found) }
    } else {
        at.wrapping_sub(col.self_rva as isize as usize)
    }
}

/// Runs `f(a)`, one of the RTTI walks below, guarded as Microsoft's runtime
/// guards them (`__try` with a filter that takes access violations only):
/// an object whose virtual table or RTTI cannot be read throws
/// `std::__non_rtti_object` ("Access violation - no RTTI data!"), while a
/// C++ exception the walk throws (`std::bad_cast`) goes on.
///
/// # Safety
/// `f` takes `a` as its walk expects.
unsafe fn rtti_walk(f: unsafe extern "C" fn(usize) -> usize, a: usize) -> usize {
    // SAFETY: the caller's contract.
    let r = unsafe { guard::call(f as usize, a, 0, Guard::AccessViolation) };
    if r == FAULTED {
        // SAFETY: the throw's own data.
        unsafe { throw(&NON_RTTI, c"Access violation - no RTTI data!") };
    }
    r
}

/// `__RTCastToVoid` (`dynamic_cast<void *>`): the address of the complete
/// object `p` is part of.
///
/// # Safety
/// `p` is null or a polymorphic object (or one whose RTTI cannot be read).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTCastToVoid(p: usize) -> usize {
    if p == 0 {
        return 0;
    }
    unsafe extern "C" fn walk(p: usize) -> usize {
        // SAFETY: `__RTCastToVoid`'s contract; the call is guarded.
        unsafe { eh::complete_object(p).0 }
    }
    // SAFETY: as above.
    unsafe { rtti_walk(walk, p) }
}

/// `__RTDynamicCast`'s arguments, for its guarded walk.
#[repr(C)]
struct CastArgs {
    p: usize,
    vf_delta: i32,
    src: usize,
    target: usize,
    is_reference: i32,
}

/// `__RTDynamicCast` (`dynamic_cast`): `p` (the address of a `src` part of
/// an object, `vf_delta` bytes into it from the virtual table pointer's)
/// as a pointer to a `target`, or null; for a reference, `std::bad_cast` is
/// thrown instead of null.
///
/// # Safety
/// `p` is null or a polymorphic object (or one whose RTTI cannot be read);
/// `src` and `target` are TypeDescriptors.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTDynamicCast(p: usize, vf_delta: i32, src: usize, target: usize, is_reference: i32) -> usize {
    if p == 0 {
        return 0;
    }
    unsafe extern "C" fn walk(args: usize) -> usize {
        // SAFETY: `__RTDynamicCast`'s arguments and contract; the object's
        // RTTI; the call is guarded.
        unsafe {
            let a = &*(args as *const CastArgs);
            let col_addr = eh::object_locator(a.p);
            let col = eh::ObjectLocator::read(col_addr);
            let (complete, _) = eh::complete_object(a.p);
            let base = locator_base(&col, col_addr);
            let src_offset = (a.p as isize).wrapping_sub(a.vf_delta as isize).wrapping_sub(complete as isize);
            if let Some(bcd) = find_cast_target(complete, &col, base, a.src, src_offset, a.target) {
                return eh::adjust_pointer(complete, Pmd::read(bcd + 8));
            }
            if a.is_reference != 0 {
                throw(&BAD_CAST, c"Bad dynamic_cast!");
            }
            0
        }
    }
    let args = CastArgs { p, vf_delta, src, target, is_reference };
    // SAFETY: as above; `args` outlives the call.
    unsafe { rtti_walk(walk, &args as *const CastArgs as usize) }
}

/// `__RTtypeid` (`typeid` of a polymorphic object): its TypeDescriptor.
///
/// # Safety
/// `p` is null or a polymorphic object (or one whose RTTI cannot be read).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __RTtypeid(p: usize) -> usize {
    if p == 0 {
        // SAFETY: the throw's own data.
        unsafe { throw(&BAD_TYPEID, c"Attempted a typeid of nullptr pointer!") };
    }
    unsafe extern "C" fn walk(p: usize) -> usize {
        // SAFETY: `__RTtypeid`'s contract; the object's RTTI; the call is
        // guarded.
        unsafe {
            let col_addr = eh::object_locator(p);
            let col = eh::ObjectLocator::read(col_addr);
            let base = locator_base(&col, col_addr);
            let td = eh::at(base, col.type_descriptor);
            if td == 0 {
                throw(&NON_RTTI, c"Bad read pointer - no RTTI data!");
            }
            td
        }
    }
    // SAFETY: as above.
    unsafe { rtti_walk(walk, p) }
}

// ----------------------------------------------------------- type_info ----

/// `__std_type_info_compare`: 0 when the two `type_info`s (their
/// `__std_type_info_data`) are the same type: the decorated names match
/// (past the first character).
///
/// # Safety
/// Both are `__std_type_info_data`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_compare(a: *const u8, b: *const u8) -> i32 {
    if a == b {
        return 0;
    }
    // SAFETY: the caller's contract; the decorated name is at offset 8.
    unsafe {
        let (mut x, mut y) = (a.add(9), b.add(9));
        loop {
            let (cx, cy) = (*x, *y);
            if cx != cy {
                return i32::from(cx) - i32::from(cy);
            }
            if cx == 0 {
                return 0;
            }
            x = x.add(1);
            y = y.add(1);
        }
    }
}

/// `__std_type_info_hash`: FNV-1a over the decorated name (past the first
/// character), its high half then folded into the low one, as the 64-bit
/// vcruntime140 does (measured: `typeid(int).hash_code()` is
/// af64054c2966377b, FNV-1a of "H" xor itself shifted right by 32).
///
/// # Safety
/// `data` is a `__std_type_info_data`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_hash(data: *const u8) -> usize {
    let mut h: u64 = 14_695_981_039_346_656_037;
    // SAFETY: the caller's contract.
    unsafe {
        let mut c = data.add(9);
        while *c != 0 {
            h ^= u64::from(*c);
            h = h.wrapping_mul(1_099_511_628_211);
            c = c.add(1);
        }
    }
    (h ^ (h >> 32)) as usize
}

/// The undecorated names made so far (a list through the first word of
/// each, which `__std_type_info_destroy_list` frees), for the roots programs
/// pass (`__type_info_root_node`; only its first word is used here).
const NAME_NODE: usize = 8;

/// `__std_type_info_name`: the readable name of the type (`int`,
/// `class Base`), made on first use and kept in the `type_info`.
///
/// # Safety
/// `data` is a `__std_type_info_data`; `root` is a list head that goes with it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_name(data: *mut [usize; 2], root: *mut AtomicUsize) -> *const u8 {
    // SAFETY: the caller's contract; the cache is the first word.
    unsafe {
        let cache = &*(data as *const AtomicUsize);
        let known = cache.load(Ordering::Acquire);
        if known != 0 {
            return known as *const u8;
        }
        let decorated = (data as *const u8).add(9);
        let mut text = [0u8; 256];
        let n = undecorate(decorated, &mut text);
        let node = abi::malloc(NAME_NODE + n + 1) as *mut u8;
        if node.is_null() {
            return c"".as_ptr().cast();
        }
        core::ptr::copy_nonoverlapping(text.as_ptr(), node.add(NAME_NODE), n);
        *node.add(NAME_NODE + n) = 0;
        // Keep the node on the list so it is freed with it.
        let head = &*root;
        let mut old = head.load(Ordering::Acquire);
        loop {
            (node as *mut usize).write(old);
            match head.compare_exchange(old, node as usize, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => break,
                Err(now) => old = now,
            }
        }
        let name = node.add(NAME_NODE) as usize;
        match cache.compare_exchange(0, name, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => name as *const u8,
            // Another thread was first: its name is used (this one stays on
            // the list).
            Err(first) => first as *const u8,
        }
    }
}

/// `__std_type_info_destroy_list`: frees the names `__std_type_info_name`
/// made for a root.
///
/// # Safety
/// `root` is a list head `__std_type_info_name` was given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __std_type_info_destroy_list(root: *mut AtomicUsize) {
    // SAFETY: the caller's contract.
    unsafe {
        let mut p = (*root).swap(0, Ordering::AcqRel);
        while p != 0 {
            let next = *(p as *const usize);
            abi::free(p as *mut c_void);
            p = next;
        }
    }
}

/// The readable form of a decorated type name (without its leading `.`), for
/// the simple types: the built-in ones, and classes in namespaces. Anything
/// else comes out as it is. Returns the length written.
///
/// # Safety
/// `name` is NUL-terminated.
unsafe fn undecorate(name: *const u8, out: &mut [u8]) -> usize {
    let mut n = 0;
    let mut put = |s: &[u8]| {
        for &b in s {
            if n < out.len() {
                out[n] = b;
                n += 1;
            }
        }
    };
    // SAFETY: the caller's contract.
    let bytes = unsafe { core::slice::from_raw_parts(name, crate::c_strlen(name)) };
    let builtin = |s: &[u8]| -> Option<&'static [u8]> {
        Some(match s {
            b"X" => b"void",
            b"D" => b"char",
            b"C" => b"signed char",
            b"E" => b"unsigned char",
            b"F" => b"short",
            b"G" => b"unsigned short",
            b"H" => b"int",
            b"I" => b"unsigned int",
            b"J" => b"long",
            b"K" => b"unsigned long",
            b"M" => b"float",
            b"N" => b"double",
            b"O" => b"long double",
            b"_N" => b"bool",
            b"_J" => b"__int64",
            b"_K" => b"unsigned __int64",
            b"_W" => b"wchar_t",
            b"_S" => b"char16_t",
            b"_U" => b"char32_t",
            _ => return None,
        })
    };
    if let Some(t) = builtin(bytes) {
        put(t);
        return n;
    }
    // `?AVname@scope@@` (class), `?AU` (struct), `?AT` (union), `?AW4` (enum).
    let (kind, rest): (&[u8], &[u8]) = match bytes {
        [b'?', b'A', b'V', r @ ..] => (b"class ", r),
        [b'?', b'A', b'U', r @ ..] => (b"struct ", r),
        [b'?', b'A', b'T', r @ ..] => (b"union ", r),
        [b'?', b'A', b'W', b'4', r @ ..] => (b"enum ", r),
        _ => {
            put(bytes);
            return n;
        }
    };
    let Some(body) = rest.strip_suffix(b"@@") else {
        put(bytes);
        return n;
    };
    if body.contains(&b'?') {
        // A template or a nested name with special parts: not undecorated.
        put(bytes);
        return n;
    }
    put(kind);
    // The scopes come last-to-first: `name@outer@`.
    let mut parts: [&[u8]; 16] = [&[]; 16];
    let mut count = 0;
    for part in body.split(|&b| b == b'@') {
        if count < parts.len() {
            parts[count] = part;
            count += 1;
        }
    }
    for (i, part) in parts[..count].iter().rev().enumerate() {
        if i > 0 {
            put(b"::");
        }
        put(part);
    }
    n
}

// ---------------------------------------------------- exception classes ----

/// A `std::exception` as the Microsoft ABI lays it out: the virtual table
/// pointer, then `__std_exception_data`.
#[repr(C)]
struct ExceptionObject {
    vtable: *const usize,
    what: *const u8,
    do_free: u8,
}

/// What the assembly below defines for one of the classes: its virtual
/// table (the address of the first function slot) and the ThrowInfo.
struct Class {
    vtable: &'static [usize; 2],
    throw_info: &'static [u32; 4],
}

unsafe extern "C" {
    static opos_eh_vt_bad_cast: [usize; 2];
    static opos_eh_ti_bad_cast: [u32; 4];
    static opos_eh_vt_bad_typeid: [usize; 2];
    static opos_eh_ti_bad_typeid: [u32; 4];
    static opos_eh_vt_non_rtti: [usize; 2];
    static opos_eh_ti_non_rtti: [u32; 4];
}

// SAFETY (all three): statics the assembly below defines; immutable.
static BAD_CAST: Class = Class { vtable: unsafe { &opos_eh_vt_bad_cast }, throw_info: unsafe { &opos_eh_ti_bad_cast } };
static BAD_TYPEID: Class = Class { vtable: unsafe { &opos_eh_vt_bad_typeid }, throw_info: unsafe { &opos_eh_ti_bad_typeid } };
static NON_RTTI: Class = Class { vtable: unsafe { &opos_eh_vt_non_rtti }, throw_info: unsafe { &opos_eh_ti_non_rtti } };

/// Throws a new exception of class `class` with the message `what`, a
/// string constant (the exception does not own it). The object lives in
/// this frame, which stays on the stack until the exception is handled.
///
/// # Safety
/// Plain: the assembly tables are in place.
#[inline(never)]
unsafe fn throw(class: &Class, what: &'static core::ffi::CStr) -> ! {
    let mut object = ExceptionObject { vtable: class.vtable.as_ptr(), what: what.as_ptr().cast(), do_free: 0 };
    // SAFETY: the object and its ThrowInfo.
    unsafe { _CxxThrowException(&mut object as *mut ExceptionObject as usize, class.throw_info.as_ptr().cast()) };
    abi::abort()
}

/// `exception::what()`: the message, or the generic one.
unsafe extern "C" fn exception_what(this: *const ExceptionObject) -> *const u8 {
    // SAFETY: the caller's object.
    let what = unsafe { (*this).what };
    if what.is_null() { c"Unknown exception".as_ptr().cast() } else { what }
}

/// The destructor of the classes: frees what the message data owns.
unsafe extern "C" fn exception_destroy(this: *mut ExceptionObject) {
    // SAFETY: the caller's object.
    unsafe { crate::__std_exception_destroy((&raw mut (*this).what).cast()) };
}

/// The scalar deleting destructor in the virtual tables: destroys, and with
/// bit 0 of `flags` frees the object.
unsafe extern "C" fn exception_delete(this: *mut ExceptionObject, flags: u32) -> *mut ExceptionObject {
    // SAFETY: the caller's object.
    unsafe {
        exception_destroy(this);
        if flags & 1 != 0 {
            abi::free(this.cast());
        }
    }
    this
}

/// The copy constructor, for the class whose virtual table is `vtable`.
unsafe fn copy_into(this: *mut ExceptionObject, other: *const ExceptionObject, vtable: *const usize) -> *mut ExceptionObject {
    // SAFETY: the caller's objects.
    unsafe {
        (*this).vtable = vtable;
        (*this).what = core::ptr::null();
        (*this).do_free = 0;
        crate::__std_exception_copy((&raw const (*other).what).cast(), (&raw mut (*this).what).cast());
        (*this).vtable = vtable;
    }
    this
}

unsafe extern "C" fn copy_bad_cast(this: *mut ExceptionObject, other: *const ExceptionObject) -> *mut ExceptionObject {
    // SAFETY: the caller's objects; the class's own virtual table.
    unsafe { copy_into(this, other, opos_eh_vt_bad_cast.as_ptr()) }
}

unsafe extern "C" fn copy_bad_typeid(this: *mut ExceptionObject, other: *const ExceptionObject) -> *mut ExceptionObject {
    // SAFETY: as above.
    unsafe { copy_into(this, other, opos_eh_vt_bad_typeid.as_ptr()) }
}

unsafe extern "C" fn copy_non_rtti(this: *mut ExceptionObject, other: *const ExceptionObject) -> *mut ExceptionObject {
    // SAFETY: as above.
    unsafe { copy_into(this, other, opos_eh_vt_non_rtti.as_ptr()) }
}

/// The copy constructor of `std::exception` itself (a handler that takes
/// the base class by value uses it).
unsafe extern "C" fn copy_exception(this: *mut ExceptionObject, other: *const ExceptionObject) -> *mut ExceptionObject {
    // SAFETY: as above.
    unsafe { copy_into(this, other, opos_eh_vt_exception.as_ptr()) }
}

unsafe extern "C" {
    static opos_eh_vt_exception: [usize; 2];
}

// The tables. For each class: its TypeDescriptor (data: `type_info`'s
// name cache is written to), its RTTI (object locator, class hierarchy,
// base class descriptors), its virtual table (the locator, the scalar
// deleting destructor and `what`), and, for those that are thrown, the
// ThrowInfo with the types it can be caught as. `std::exception` is the
// base of all; `std::__non_rtti_object` derives from `std::bad_typeid`
// (as in Microsoft's vcruntime_typeinfo.h), so `catch (std::bad_typeid &)`
// takes it.
global_asm!(
    ".data",
    ".balign 8",
    // The `type_info` virtual table the TypeDescriptors point at.
    "opos_eh_vt_type_info:",
    ".quad {delete}",
    "opos_eh_td_exception:",
    ".quad opos_eh_vt_type_info, 0",
    ".asciz \".?AVexception@std@@\"",
    ".balign 8",
    "opos_eh_td_bad_cast:",
    ".quad opos_eh_vt_type_info, 0",
    ".asciz \".?AVbad_cast@std@@\"",
    ".balign 8",
    "opos_eh_td_bad_typeid:",
    ".quad opos_eh_vt_type_info, 0",
    ".asciz \".?AVbad_typeid@std@@\"",
    ".balign 8",
    "opos_eh_td_non_rtti:",
    ".quad opos_eh_vt_type_info, 0",
    ".asciz \".?AV__non_rtti_object@std@@\"",
    ".section .rdata,\"dr\"",
    ".balign 8",
    // ---- virtual tables (the locator, then the two slots)
    ".quad opos_eh_col_exception",
    ".globl opos_eh_vt_exception",
    "opos_eh_vt_exception:",
    ".quad {delete}, {what}",
    ".quad opos_eh_col_bad_cast",
    ".globl opos_eh_vt_bad_cast",
    "opos_eh_vt_bad_cast:",
    ".quad {delete}, {what}",
    ".quad opos_eh_col_bad_typeid",
    ".globl opos_eh_vt_bad_typeid",
    "opos_eh_vt_bad_typeid:",
    ".quad {delete}, {what}",
    ".quad opos_eh_col_non_rtti",
    ".globl opos_eh_vt_non_rtti",
    "opos_eh_vt_non_rtti:",
    ".quad {delete}, {what}",
    // ---- object locators: signature, offset, cdOffset, type, hierarchy, self
    ".balign 4",
    "opos_eh_col_exception:",
    ".long 1, 0, 0, opos_eh_td_exception@IMGREL, opos_eh_chd_exception@IMGREL, opos_eh_col_exception@IMGREL",
    "opos_eh_col_bad_cast:",
    ".long 1, 0, 0, opos_eh_td_bad_cast@IMGREL, opos_eh_chd_bad_cast@IMGREL, opos_eh_col_bad_cast@IMGREL",
    "opos_eh_col_bad_typeid:",
    ".long 1, 0, 0, opos_eh_td_bad_typeid@IMGREL, opos_eh_chd_bad_typeid@IMGREL, opos_eh_col_bad_typeid@IMGREL",
    "opos_eh_col_non_rtti:",
    ".long 1, 0, 0, opos_eh_td_non_rtti@IMGREL, opos_eh_chd_non_rtti@IMGREL, opos_eh_col_non_rtti@IMGREL",
    // ---- class hierarchies: signature, attributes, count, base array
    "opos_eh_chd_exception:",
    ".long 0, 0, 1, opos_eh_bca_exception@IMGREL",
    "opos_eh_chd_bad_cast:",
    ".long 0, 0, 2, opos_eh_bca_bad_cast@IMGREL",
    "opos_eh_chd_bad_typeid:",
    ".long 0, 0, 2, opos_eh_bca_bad_typeid@IMGREL",
    "opos_eh_chd_non_rtti:",
    ".long 0, 0, 3, opos_eh_bca_non_rtti@IMGREL",
    "opos_eh_bca_exception:",
    ".long opos_eh_bcd_exception_self@IMGREL",
    "opos_eh_bca_bad_cast:",
    ".long opos_eh_bcd_bad_cast_self@IMGREL, opos_eh_bcd_exception_in_bad_cast@IMGREL",
    "opos_eh_bca_bad_typeid:",
    ".long opos_eh_bcd_bad_typeid_self@IMGREL, opos_eh_bcd_exception_in_bad_typeid@IMGREL",
    "opos_eh_bca_non_rtti:",
    ".long opos_eh_bcd_non_rtti_self@IMGREL, opos_eh_bcd_bad_typeid_in_non_rtti@IMGREL, opos_eh_bcd_exception_in_non_rtti@IMGREL",
    // ---- base class descriptors: type, contained bases, PMD (0, -1, 0),
    // attributes (0x40: has its class hierarchy), hierarchy
    "opos_eh_bcd_exception_self:",
    ".long opos_eh_td_exception@IMGREL, 0, 0, -1, 0, 0x40, opos_eh_chd_exception@IMGREL",
    "opos_eh_bcd_bad_cast_self:",
    ".long opos_eh_td_bad_cast@IMGREL, 1, 0, -1, 0, 0x40, opos_eh_chd_bad_cast@IMGREL",
    "opos_eh_bcd_exception_in_bad_cast:",
    ".long opos_eh_td_exception@IMGREL, 0, 0, -1, 0, 0x40, opos_eh_chd_exception@IMGREL",
    "opos_eh_bcd_bad_typeid_self:",
    ".long opos_eh_td_bad_typeid@IMGREL, 1, 0, -1, 0, 0x40, opos_eh_chd_bad_typeid@IMGREL",
    "opos_eh_bcd_exception_in_bad_typeid:",
    ".long opos_eh_td_exception@IMGREL, 0, 0, -1, 0, 0x40, opos_eh_chd_exception@IMGREL",
    "opos_eh_bcd_non_rtti_self:",
    ".long opos_eh_td_non_rtti@IMGREL, 2, 0, -1, 0, 0x40, opos_eh_chd_non_rtti@IMGREL",
    "opos_eh_bcd_bad_typeid_in_non_rtti:",
    ".long opos_eh_td_bad_typeid@IMGREL, 1, 0, -1, 0, 0x40, opos_eh_chd_bad_typeid@IMGREL",
    "opos_eh_bcd_exception_in_non_rtti:",
    ".long opos_eh_td_exception@IMGREL, 0, 0, -1, 0, 0x40, opos_eh_chd_exception@IMGREL",
    // ---- what is thrown: ThrowInfo (attributes, destructor, forwarding
    // handler, catchable types), the array of types, and each type (properties,
    // descriptor, PMD, size, copy constructor)
    ".globl opos_eh_ti_bad_cast",
    "opos_eh_ti_bad_cast:",
    ".long 0, {destroy}@IMGREL, 0, opos_eh_cta_bad_cast@IMGREL",
    ".globl opos_eh_ti_bad_typeid",
    "opos_eh_ti_bad_typeid:",
    ".long 0, {destroy}@IMGREL, 0, opos_eh_cta_bad_typeid@IMGREL",
    ".globl opos_eh_ti_non_rtti",
    "opos_eh_ti_non_rtti:",
    ".long 0, {destroy}@IMGREL, 0, opos_eh_cta_non_rtti@IMGREL",
    "opos_eh_cta_bad_cast:",
    ".long 2, opos_eh_ct_bad_cast@IMGREL, opos_eh_ct_exception_copy@IMGREL",
    "opos_eh_cta_bad_typeid:",
    ".long 2, opos_eh_ct_bad_typeid@IMGREL, opos_eh_ct_exception_copy@IMGREL",
    "opos_eh_cta_non_rtti:",
    ".long 3, opos_eh_ct_non_rtti@IMGREL, opos_eh_ct_bad_typeid_for_non_rtti@IMGREL, opos_eh_ct_exception_copy@IMGREL",
    "opos_eh_ct_bad_cast:",
    ".long 0, opos_eh_td_bad_cast@IMGREL, 0, -1, 0, 0x18, {copy_bad_cast}@IMGREL",
    "opos_eh_ct_bad_typeid:",
    ".long 0, opos_eh_td_bad_typeid@IMGREL, 0, -1, 0, 0x18, {copy_bad_typeid}@IMGREL",
    "opos_eh_ct_non_rtti:",
    ".long 0, opos_eh_td_non_rtti@IMGREL, 0, -1, 0, 0x18, {copy_non_rtti}@IMGREL",
    "opos_eh_ct_bad_typeid_for_non_rtti:",
    ".long 0, opos_eh_td_bad_typeid@IMGREL, 0, -1, 0, 0x18, {copy_bad_typeid}@IMGREL",
    "opos_eh_ct_exception_copy:",
    ".long 0, opos_eh_td_exception@IMGREL, 0, -1, 0, 0x18, {copy_exception}@IMGREL",
    ".text",
    delete = sym exception_delete,
    what = sym exception_what,
    destroy = sym exception_destroy,
    copy_bad_cast = sym copy_bad_cast,
    copy_bad_typeid = sym copy_bad_typeid,
    copy_non_rtti = sym copy_non_rtti,
    copy_exception = sym copy_exception,
);
