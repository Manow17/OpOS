//! `type_name` against the host's vcruntime140.dll (`__unDName` with the
//! flags `type_info::name()` uses, trailing spaces dropped).

use super::*;
use alloc::string::String;

type Alloc = unsafe extern "C" fn(usize) -> *mut u8;
type Free = unsafe extern "C" fn(*mut u8);
type UnDName = unsafe extern "C" fn(*mut u8, *const u8, i32, Alloc, Free, u16) -> *mut u8;

/// UNDNAME_32_BIT_DECODE | UNDNAME_TYPE_ONLY.
const FLAGS: u16 = 0x2800;

fn windows(decorated: &str) -> Option<String> {
    // SAFETY: the functions' real signatures.
    let (undname, malloc, free) = unsafe {
        (
            crate::host::func::<UnDName>("vcruntime140.dll", "__unDName"),
            crate::host::func::<Alloc>("ucrtbase.dll", "malloc"),
            crate::host::func::<Free>("ucrtbase.dll", "free"),
        )
    };
    let name = alloc::format!("{decorated}\0");
    // SAFETY: a NUL-terminated name; the result is the runtime's malloc
    // block, freed below.
    unsafe {
        let r = undname(core::ptr::null_mut(), name.as_ptr(), 0, malloc, free, FLAGS);
        if r.is_null() {
            return None;
        }
        let len = (0..).find(|&i| *r.add(i) == 0).unwrap();
        let s = String::from_utf8_lossy(core::slice::from_raw_parts(r, len)).trim_end_matches(' ').into();
        free(r);
        Some(s)
    }
}

fn ours(decorated: &str) -> Option<String> {
    type_name(decorated.as_bytes()).map(|v| String::from_utf8(v).unwrap())
}

/// Type names MSVC makes (from `typeid(...).raw_name()` of many kinds of
/// types, without the leading `.`) and a few written by hand.
const NAMES: &[&str] = &[
    "X", "D", "C", "E", "F", "G", "H", "I", "J", "K", "_J", "_K", "M", "N", "O", "_N", "_W", "_Q", "_S", "_U", "$$T",
    "?AUa@0@",
    "?AUAnon@?A0x88063ce8@@",
    "?AUX@inner@?A0x88063ce8@@",
    "?AVK@inner@outer@@",
    "?AUNested@L@inner@outer@@",
    "?AUS@@",
    "?ATU@@",
    "?AW4E@@",
    "?AW4EC@@",
    "?AVruntime_error@std@@",
    "?AV__non_rtti_object@std@@",
    "PEAUS@@",
    "PEBUS@@",
    "PECUS@@",
    "PEDUS@@",
    "PEBQEAUS@@",
    "PEAPEAUS@@",
    "PEAH",
    "PEAPEAH",
    "PEBH",
    "PEBD",
    "PEBQEBD",
    "PEAX",
    "PEBX",
    "QEAH",
    "REAH",
    "SEAH",
    "PEIAH",
    "AEAH",
    "AEBUS@@",
    "AEAPEAH",
    "$$QEAH",
    "$$BY03D",
    "$$BY112H",
    "$$BY04$$CBD",
    "PEAY03H",
    "PEAY112H",
    "$$BY01US@@",
    "P6AXH@Z",
    "P6AXXZ",
    "P6AHXZ",
    "P6AXHZZ",
    "P6AXZZ",
    "P6APEAUS@@PEAU0@0@Z",
    "P6AXHH@Z",
    "P6AXPEBD0@Z",
    "P6AXAEAH@Z",
    "P6AXAEBUS@@@Z",
    "P6AX$$QEAH@Z",
    "PEAP6AXH@Z",
    "PEBQ6AXH@Z",
    "P6AP6AHN@ZH@Z",
    "P6AXP6AXH@Z@Z",
    "P6AXQEAH@Z",
    "P6AXUAnon@?A0x88063ce8@@0@Z",
    "P6AXV?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@@Z",
    "P6QXH@Z",
    "P6A?AUS@@XZ",
    "P6A?BUS@@XZ",
    "$$A6AXH@Z",
    "PEQS@@H",
    "PEQS@@U0@",
    "PERS@@H",
    "P8S@@EAAXH@Z",
    "P8S@@EBAHXZ",
    "?AU?$Box@H@@",
    "?AU?$Box@US@@@@",
    "?AU?$Box@PEAUS@@@@",
    "?AU?$Box@U?$Box@H@@@@",
    "?AU?$Box@PEBD@@",
    "?AU?$Box@P6AXH@Z@@",
    "?AU?$Box@$$BY02H@@",
    "?AU?$Num@$0A@@@",
    "?AU?$Num@$00@@",
    "?AU?$Num@$0?0@@",
    "?AU?$Num@$09@@",
    "?AU?$Num@$0BA@@@",
    "?AU?$Num@$0PP@@@",
    "?AU?$Num@$0BIGKA@@@",
    "?AU?$Num@$0?BIGKA@@@",
    "?AU?$Pair2@US@@$02@@",
    "?AU?$Pack@$$V@@",
    "?AU?$Pack@HN@@",
    "?AU?$Pack@US@@U1@U1@@@",
    "?AU?$Ch@$0GB@@@",
    "?AU?$Neg@$0?IAAAAAAAAAAAAAAA@@@",
    "?AUIn@?$Outer@H@@",
    "?AU?$Box@UAnon@?A0x88063ce8@@@@",
    "?AU?$Box@Ua@1@@@",
    "?AV?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@",
    "?AV?$basic_string@_WU?$char_traits@_W@std@@V?$allocator@_W@2@@std@@",
    "?AV?$vector@HV?$allocator@H@std@@@std@@",
    "?AV?$vector@V?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@V?$allocator@V?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@@2@@std@@",
    "?AV?$map@HV?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@U?$less@H@2@V?$allocator@U?$pair@$$CBHV?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@@std@@@2@@std@@",
    "?AU?$pair@HN@std@@",
    "?AV?$unique_ptr@HU?$default_delete@H@std@@@std@@",
    "?AV?$shared_ptr@US@@@std@@",
    "?AV?$function@$$A6AXH@Z@std@@",
    "?AV?$array@H$02@std@@",
    "?AV?$_Vector_iterator@V?$_Vector_val@U?$_Simple_types@H@std@@@std@@@std@@",
    "?AVexception_ptr@std@@",
];

#[test]
fn type_names_match_windows() {
    for name in NAMES {
        let theirs = windows(name);
        assert!(theirs.is_some(), "{name}: Windows has no name for it");
        assert_eq!(ours(name), theirs, "{name}");
    }
}

/// Names not understood here give None (the decorated name is shown).
#[test]
fn others_are_left_alone() {
    for name in [
        // A lambda (a class local to a function).
        "?AV<lambda_1>@?1??main@@YAHXZ@",
        // A template with a pointer argument.
        "?AU?$Ptr@$1?x@@3HA@@",
        // Unfinished or malformed.
        "?AUS@",
        "PEA",
        "P6AXH",
        "?AU?$Box@H",
        "Z",
        "",
        "HH",
    ] {
        assert_eq!(ours(name), None, "{name}");
    }
}

/// Random strings of the decoration alphabet, and deeply nested ones:
/// never a panic or a stack overflow, and None for most.
#[test]
fn any_input_is_safe() {
    const ALPHABET: &[u8] = b"?$@0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ_";
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut s = Vec::new();
    for _ in 0..300_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.clear();
        for k in 0..(x % 24) {
            s.push(ALPHABET[((x >> (2 * k + 5)) % ALPHABET.len() as u64) as usize]);
        }
        let _ = type_name(&s);
    }
    let deep = b"PEA".repeat(10_000);
    assert_eq!(type_name(&deep), None);
    let mut nested = b"?AU".to_vec();
    for _ in 0..10_000 {
        nested.extend_from_slice(b"?$Box@U");
    }
    assert_eq!(type_name(&nested), None);
}
