//! The preprocessor by itself: what `fxc /P` makes of a text, and what it says
//! of mistakes. All expected texts are fxc's own answers; where it says the
//! same twice, once is enough.

use opos_hlsl::{Input, preprocess};

const FILES: [(&str, &str); 5] = [
    ("a.h", "int a;\n"),
    ("two.h", "#include \"a.h\"\nint b;"),
    ("if.h", "#if 1\nint c;\n"),
    ("end.h", "#endif\n"),
    ("guard.h", "#ifndef G\n#define G\nint g;\n#endif\n"),
];

/// The text without its first `#line`, or the messages.
fn answer(source: &str, defines: &[(&str, &str)]) -> String {
    let mut include = |name: &str, _: bool, _: usize| FILES.iter().find(|f| f.0 == name).map(|f| f.1.as_bytes().to_vec());
    let made = preprocess(&mut Input { source: source.as_bytes(), name: "f", defines, include: Some(&mut include), entry: "main", profile: "ps_5_0", flags: 0 });
    match made {
        // Here every message counts.
        Ok((_, messages)) if messages.contains("error") => messages,
        Ok((text, _)) => {
            let text = String::from_utf8(text).unwrap();
            text.strip_prefix("#line 1 \"f\"\n").unwrap_or(&text).into()
        }
        Err(messages) => messages,
    }
}

fn compare(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        assert_eq!(answer(source, &[]), *expected, "of {source:?}");
    }
}

/// Every token is written with a blank after it.
#[test]
fn tokens() {
    compare(&[
        ("a+++b--->c", "a ++ + b -- -> c "),
        ("1.5f 1.e3 1.xx .5h 0x1Fu 017 08 08.5 1ull 1..2", "1.5f 1.e3 1. xx .5h 0x1Fu 017 0 8 08.5 1ul l 1. .2 "),
        ("a<<=b>>=c<=d&&e||f^=g", "a <<= b >>= c <= d && e || f ^= g "),
        ("'a' '\\n' 'ab' \"x\\\"y\"", "'a' '\\n' ' ab ' \"x\\\"y\" "),
        ("@ $ ` a::b ... ~= <>", "@ $ ` a::b ... ~ = < > "),
        ("1.#INF 1.#IND 1.#x", "1.#INF 1.#IND 1. # x "),
    ]);
}

/// Lines stay where they were.
#[test]
fn lines() {
    compare(&[
        ("a\nb\n\n\nc", "a \nb \n\n#line 5\nc "),
        ("a /* x\ny */ b\nc", "a \nb \nc "),
        ("a // b \\\nc\nd", "a \n\nd "),
        ("a\\\nb c\nd", "a \nb c \nd "),
        ("\n\n  a", "\n\na "),
        ("a\n#define X\nb", "a \n\nb "),
        ("a\n\n\n#define X\n\n\nb", "a \n\n#line 4\n\n\n#line 7\nb "),
        ("", ""),
        ("// nothing\n", "\n"),
    ]);
}

/// Macros without parameters.
#[test]
fn objects() {
    compare(&[
        ("#define A 1\nA A", "\n1 1 "),
        ("#define A B\n#define B A\nA B", "\n\nA B "),
        ("#define A B\n#define B 2\nA", "\n\n2 "),
        ("#define A\nx A y", "\nx y "),
        ("#define A #x ## y\nA", "\n# x ## y "),
        ("#define A 1\n#undef A\nA", "\n\nA "),
        ("#define A B C\n#define B A\nC A", "\n\nC A "),
        ("__LINE__ __FILE__\n__LINE__", "1 \"f\" \n2 "),
        ("D3DX_VERSION", "0xa2f "),
    ]);
}

/// Macros with parameters.
#[test]
fn functions() {
    compare(&[
        ("#define f(x) [x]\nf(1) f((1,2)) f({1,2}) f([1,2])", "\n[ 1 ] [ ( 1 , 2 ) ] [ { 1 , 2 } ] [ [ 1 , 2 ] ] "),
        ("#define f(x) x+1\nf(f(f(2)))", "\n2 + 1 + 1 + 1 "),
        ("#define f(x) [x]\nf", "\nf "),
        ("#define f(x) [x]\nf (1)", "\n[ 1 ] "),
        ("#define f(x,y) x y\nf(1\n2,\n3) z", "\n1 2 3 \n#line 4\nz "),
        ("#define c 1,2\n#define f(x,y) x y\nf(c)", "\n\n1 2 "),
        ("#define f(x) x\n#define g f\ng(3)", "\n\n3 "),
        ("#define f (x)\nf(1)", "\n( x ) ( 1 ) "),
        ("#define f(a,b) f(b,a)\nf(1,2)", "\nf ( 1 , 2 ) "),
    ]);
}

/// `#`, `#@` and `##`.
#[test]
fn pasted() {
    compare(&[
        ("#define s(x) #x\ns(a  +  \"b\\n\" 'c')", "\n\"a + \\\"b\\\\n\\\" 'c'\" "),
        ("#define s(x) #@x\ns(a) s(ab)", "\n'a' ' "),
        ("#define p(a,b) a##b\np(x,1) p(+,=) p(1,.5)", "\nx1 += 1.5 "),
        ("#define p(a,b) a ## b c\np(x y,z w)", "\nx yz w c "),
        ("#define one 1\n#define s(x) #x\ns(one)", "\n\n\"1\" "),
        ("#define one 1\n#define p(a) a##one\np(x) p(one)", "\n\nxone 1 1 "),
        ("#define h(a) a##\nh(1)", "\n1 ## "),
    ]);
}

/// `#if` and its family.
#[test]
fn conditions() {
    compare(&[
        ("#if 1\na\n#else\nb\n#endif\nc", "\na \n\n#line 5\n\nc "),
        ("#if 0\na\n#elif 1\nb\n#elif 1\nc\n#else\nd\n#endif", "#line 3 \"f\"\n\nb \n"),
        ("#if 0\n#if 1\na\n#else\nb\n#endif\n#else\nc\n#endif", "#line 7 \"f\"\n\nc \n"),
        ("#define X\n#if defined X && defined(X) && !defined Y\na\n#endif", "\n\na \n"),
        ("#ifdef X\na\n#endif\n#ifndef X\nb\n#endif", "#line 3 \"f\"\n\n\nb \n"),
        ("#if (1+2)*3 == 9 && -1 > 1 && 7/2 == 3\na\n#endif", "\na \n"),
        ("#if (6 & 3 == 2) == 0 && (1 | 2 ^ 3) == 1 && -1 / 2 > 5 && (0 ? 1 : 1 ? 2 : 3) == 2 && + - 1 == 0 - 1\na\n#endif", "\na \n"),
        ("#if 'a' == 97 && X == 0\na\n#endif", "\na \n"),
        ("#define D defined\n#if D(D)\na\n#endif", "\n\na \n"),
        ("#if 2 - 1 - 1\na\n#else\nb\n#endif", "#line 3 \"f\"\n\nb \n"),
    ]);
}

/// Files in files; `two.h` has `a.h` in it.
#[test]
fn included() {
    compare(&[
        ("#include \"a.h\"\nx", "\n\n#line 1 \"a.h\"\nint a ; \n\n\n#line 2 \"f\"\nx "),
        ("x\n#include <two.h>\ny", "x \n\n\n#line 1 \"two.h\"\n\n\n#line 1 \"a.h\"\nint a ; \n\n\n#line 2 \"two.h\"\nint b ; \n\n#line 3 \"f\"\ny "),
        ("#include \"guard.h\"\n#include \"guard.h\"\nx", "\n\n#line 1 \"guard.h\"\n\n\nint g ; \n\n\n\n#line 2 \"f\"\n\n\n#line 4 \"guard.h\"\n\n\n\n#line 3 \"f\"\nx "),
        ("#include \"a.h\"\n#include \"a.h\"", "\n\n#line 1 \"a.h\"\nint a ; \n\n\n#line 2 \"f\"\n\n\n#line 1 \"a.h\"\nint a ; \n\n"),
    ]);
}

/// `#line`.
#[test]
fn numbered() {
    compare(&[
        ("#line 7\na\nb", "\n\n#line 7\na \nb "),
        ("a\n#line 7 \"g\"\nb\nc", "a \n\n#line 6 \"g\"\n\nb \nc "),
        ("#line 7\n__LINE__", "\n\n#line 7\n7 "),
    ]);
}

/// `#pragma`.
#[test]
fn pragmas() {
    compare(&[
        ("#pragma pack_matrix(row_major)\na", "\n#pragma pack_matrix(row_major)\na "),
        ("a\n#pragma pack_matrix(row_major)\nb\n#pragma pack_matrix(column_major)\nc", "a \n\n#pragma pack_matrix(row_major)\nb \n#line 3\n\n\n#pragma pack_matrix(column_major)\nc "),
        ("#pragma warning(disable: 3206 3207; error: 3571)\na", "#pragma warning (disable:3206)\n#pragma warning (disable:3207)\n#pragma warning (error:3571)\n#line 1 \"f\"\n\na "),
        ("#pragma warning(once: 3206)\n#pragma warning(default: 3206)\na", "\n\na "),
        ("a\n#pragma\nb", "a \n\nb "),
    ]);
}

/// Mistakes in `#define`, and in calls.
#[test]
fn wrong_defines() {
    compare(&[
        ("#define", "f(1,8): error X1500: syntax error : unexpected end of file\n"),
        ("#define 1", "f(1,9): error X1500: syntax error : unexpected integer '1l'\n"),
        ("#define f(", "f(1,11): error X1500: syntax error : unexpected end of file\n"),
        ("#define f()", "f(1,11): error X1500: syntax error : unexpected token ')'\n"),
        ("#define f(a,a) a", "f(1,13): error X1511: duplicate macro parameter 'a'\n"),
        ("#define defined", "f(1,9-15): error X1500: syntax error : unexpected token 'defined'\n"),
        ("#define f(a,b) a b\nf(1)", "f(2,1): error X1516: not enough actual parameters for macro 'f'\n"),
        ("#define f(a) a\nx f()", "f(2,3): error X1516: not enough actual parameters for macro 'f'\n"),
        ("#define f(a) a\nf(1", "f(2,1): error X1515: unexpected end of file in macro expansion\n"),
        ("#undef", "f(1,7): error X1500: syntax error : unexpected end of file\n"),
        ("#undef a b", "f(1,10): error X1500: syntax error : unexpected token 'b'\n"),
    ]);
}

/// Mistakes in `#if`.
#[test]
fn wrong_conditions() {
    compare(&[
        ("#if\n#endif", "f(1,4): error X1500: syntax error : unexpected end of line\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 1 +\n#endif", "f(1,8): error X1500: syntax error : unexpected end of line\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 1 2\na\n#endif", "f(1,7): error X1500: syntax error : unexpected integer '2l'\n"),
        ("#if 1 / 0\n#endif", "f(1,9): error X1503: division by zero in preprocessor expression\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if (1\n#endif", "f(1,7): error X1500: syntax error : unexpected end of line\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 1 % 1\n#endif", "f(1,7): error X1500: syntax error : unexpected token '%'\n"),
        ("#if \"a\"\n#endif", "f(1,5-7): error X1500: syntax error : unexpected string constant\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 1.5\n#endif", "f(1,5-7): error X1500: syntax error : unexpected float '1.5'\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#define f(x) x\n#if f\n#endif", "f(2,5): error X1518: invalid or unsupported integer constant expression\n"),
        ("#ifdef\n#endif", "f(1,7): error X1500: syntax error : unexpected end of line\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#ifdef a b\n#endif", "f(1,10): error X1500: syntax error : unexpected token 'b'\n"),
        ("#if 1\na", "f(2,2): error X1502: unexpected end of file\n"),
        ("#elif 1", "f(1,8): error X1508: unexpected #elif\n"),
        ("#elif 1 2", "f(1,9): error X1508: unexpected #elif\nf(1,9): error X1500: syntax error : unexpected integer '2l'\n"),
        ("#else x", "f(1,2-5): error X1509: unexpected #else\nf(1,7): error X1500: syntax error : unexpected token 'x'\n"),
        ("#elif", "f(1,6): error X1500: syntax error : unexpected end of file\n"),
        ("#endif", "f(1,2-6): error X1510: unexpected #endif\n"),
        ("#if 1\n#else\n#else\n#endif", "f(3,2-5): error X1514: unexpected #else following #else\n"),
        ("#if 1\n#else\n#elif 1\n#endif", "f(3,2-5): error X1513: unexpected #elif following #else\n"),
        ("#if 0\n#else\n#elif 1\n#endif", "f(3,8): error X1513: unexpected #elif following #else\n"),
        ("#if 1 ? 0 ? 5 : 0 : 7\n#endif", "f(1,11): error X1500: syntax error : unexpected token '?'\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 1 ? 2 : 3 : 4\n#endif", "f(1,15): error X1500: syntax error : unexpected token ':'\n"),
        ("#if 0 && 1 / 0\n#endif", "f(1,14): error X1503: division by zero in preprocessor expression\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if (2\n#endif", "f(1,7): error X1500: syntax error : unexpected end of line\nf(2,2-6): error X1510: unexpected #endif\n"),
        ("#if 4294967296\n#endif", "f(1,5-14): error X1500: syntax error : unexpected integer '4294967296'\nf(2,2-6): error X1510: unexpected #endif\n"),
    ]);
}

/// Other mistakes.
#[test]
fn wrong_lines() {
    compare(&[
        ("#foo", "f(1,2-4): error X1504: invalid preprocessor command 'foo'\n"),
        ("a\n  # 1", "f(2,5): error X1500: syntax error : unexpected integer '1l'\n"),
        ("#error a  \"b\n", "f(1,2-6): error: a  \"b\n"),
        ("#include \"none.h\"", "f(1,10-17): error X1507: failed to open source file: 'none.h'\n"),
        ("#include \"if.h\"\nx", "if.h(3,1): error X1502: unexpected end of file\n"),
        ("#include \"end.h\"\nx", "end.h(1,2-6): error X1510: unexpected #endif\n"),
        ("#line x", "f(1,7): error X1500: syntax error : unexpected token 'x'\n"),
        ("#line", "f(1,6): error X1500: syntax error : unexpected end of file\n"),
        ("a /* b\n", "f(2,2): error X1001: comment continues past end of file\n"),
        ("#pragma foo", "\n"),
    ]);
}

/// Of messages that come in rows only the first is as fxc's.
#[test]
fn first_mistake() {
    for (source, expected) in [
        ("#define f(a b) a", "f(1,13): error X1500: syntax error : unexpected token 'b'\n"),
        ("#define f(...) a", "f(1,11-13): error X1500: syntax error : unexpected token '...'\n"),
        ("#include a.h", "f(1,10): error X1500: syntax error : unexpected token 'a'\n"),
        ("\"abc", "f(1,1): error X1006: string continues past end of file\n"),
        ("\"abc\n\"", "f(1,1): error X1005: string continues past end of line\n"),
        ("#if 1 ? 2 )\na\n#endif", "f(1,11): error X1500: syntax error : unexpected token ')'\n"),
    ] {
        assert!(answer(source, &[]).starts_with(expected), "of {source:?}: {}", answer(source, &[]));
    }
}

/// What the caller defines comes before the source.
#[test]
fn defined_by_the_caller() {
    let defines = [("ONE", "1"), ("TWICE", "ONE ONE"), ("NONE", ""), ("9", "x"), ("D", "a /* b */")];
    assert_eq!(answer("ONE TWICE NONE x D", &defines), "1 1 1 x a ");
    assert_eq!(answer("a", &[("A", "\"x")]), "(1,1): error X1006: string continues past end of file\n");
}

/// Texts that grow without end are errors, and come soon.
#[test]
fn limits() {
    let mut doubled = String::from("#define a0 x x\n");
    for n in 1..64 {
        doubled += &format!("#define a{n} a{} a{}\n", n - 1, n - 1);
    }
    let tenfold = "#define r(x) x x x x x x x x x x\n".to_owned() + &"r(".repeat(9) + "1" + &")".repeat(9);
    for source in [doubled + "a63", tenfold, "#if ".to_owned() + &"(".repeat(3 << 20) + "1"] {
        assert!(answer(&source, &[]).contains("error X15"), "{}", &source[..40]);
    }

    let mut include = |name: &str, _: bool, _: usize| Some(format!("#include \"{name}\"\n").into_bytes());
    let made = preprocess(&mut Input { source: b"#include \"x\"", name: "f", defines: &[], include: Some(&mut include), entry: "main", profile: "ps_5_0", flags: 0 });
    assert_eq!(made.unwrap_err(), "x(1,10-12): error X1506: too many nested #includes\n");
}

/// Long and deep, but good.
#[test]
fn large() {
    let mut chain = String::from("#define a0 x\n");
    for n in 1..5000 {
        chain += &format!("#define a{n} a{}\n", n - 1);
    }
    assert!(answer(&(chain + "a4999"), &[]).ends_with("x "));
    let deep = "(".repeat(5000) + "1" + &")".repeat(5000);
    assert_eq!(answer(&format!("#if {deep}\na\n#endif"), &[]), "\na \n");
    let calls = "#define f(x) x\n".to_owned() + &"f(".repeat(5000) + "1" + &")".repeat(5000);
    assert_eq!(answer(&calls, &[]), "\n1 ");
}

/// Bytes of every kind come through, and nothing panics on them.
#[test]
fn any_bytes() {
    let mut n = 1u32;
    for _ in 0..2000 {
        let source: Vec<u8> = (0..60)
            .map(|_| {
                n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let set = b"#()\\\n\"' ,.1ax/*definefudefineif0123456789<>?:&|+-=\xff\0";
                set[(n >> 16) as usize % set.len()]
            })
            .collect();
        let mut include = |_: &str, _: bool, _: usize| None;
        let _ = preprocess(&mut Input { source: &source, name: "f", defines: &[], include: Some(&mut include), entry: "main", profile: "ps_5_0", flags: 0 });
    }
}
