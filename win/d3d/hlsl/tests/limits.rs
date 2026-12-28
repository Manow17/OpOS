//! Sources that nest, repeat or grow without end give a shader or a mistake,
//! in little time and memory, on the megabyte of stack that a program's thread has.

mod common;

use opos_hlsl::{Input, preprocess, read};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

/// Counts what each thread holds, and the most it ever held.
struct Counting;

thread_local! {
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

fn hold(bytes: isize) {
    let _ = HELD.try_with(|h| {
        let now = h.get().0 + bytes;
        h.set((now, h.get().1.max(now)));
    });
}

// SAFETY: every call goes on to the system's allocator as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        hold(layout.size() as isize);
        // SAFETY: the caller's promises are the same.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        hold(-(layout.size() as isize));
        // SAFETY: likewise; `at` came from `System`.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

/// Unoptimised code needs more stack, and takes longer.
const STACK: usize = if cfg!(debug_assertions) { 8 << 20 } else { 1 << 20 };
const MANY: usize = if cfg!(debug_assertions) { 20_000 } else { 100_000 };
/// Of memory: the fuzzer has the same limit.
const LARGE: isize = 256 << 20;
const LONG: Duration = Duration::from_secs(if cfg!(debug_assertions) { 40 } else { 10 });

/// "" for a shader, or its first mistake.
fn ask(source: &str) -> String {
    let work = || {
        let begun = Instant::now();
        let mut include = |_: &str, _: bool, _: usize| Some(b"#include \"itself\"\n".to_vec());
        let mut input = Input { source: source.as_bytes(), name: "f", defines: &[], include: Some(&mut include), entry: "main", profile: "ps_5_0", flags: 0 };
        let _ = preprocess(&mut input);
        let said = match read(&mut input) {
            Ok(_) => String::new(),
            Err(e) => e.lines().find(|l| l.contains("error")).expect("a reason").into(),
        };
        let took = begun.elapsed();
        let most = HELD.get().1;
        assert!(took < LONG, "{took:?} for {:.60}: {said}", source);
        assert!(most < LARGE, "{most} bytes of memory for {:.60}: {said}", source);
        if std::env::var_os("OPOS_HLSL_LOUD").is_some() {
            println!("{:>8} ms {:>8} KB {:>8} bytes {:.70} -> {said:.110}", took.as_millis(), most >> 10, source.len(), source.replace('\n', " "));
        }
        said
    };
    std::thread::scope(|s| std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, work).unwrap().join().unwrap())
}

/// `open` and `close` around something, so many times.
fn around(n: usize, open: &str, inner: &str, close: &str) -> String {
    [&open.repeat(n), inner, &close.repeat(n)].concat()
}

fn body(statements: &str) -> String {
    format!("float4 c; int n; float4 main(float4 p : A) : SV_Target {{ float4 a = p; float b = 1; {statements} return a + b; }}")
}

fn value(e: &str) -> String {
    body(&format!("b = {e};"))
}

/// What may be long without being deep, or stays below every limit, compiles.
#[test]
fn long() {
    let sources = [
        value(&around(2000, "c.x + ", "1", "")),
        value(&around(2000, "c.x * p.y + ", "1", "")),
        value(&around(100, "(", "c.x", ")")),
        value(&around(100, "sin(", "c.x", ")")),
        value(&around(100, "- ", "c.x", "")),
        value(&around(100, "n ? c.x : ", "p.x", "")),
        body(&around(100, "{ ", "b = c.x;", " }")),
        body(&around(60, "if (c.x > b) { b += p.x; ", "b = c.x;", " }")),
        body(&around(1000, "if (n == b) b = c.x; else ", "b = c.y;", "")),
        body(&"b += c.x * p.x; ".repeat(5000)),
        body(&format!("switch (n) {{ {} }}", (0..1000).map(|k| format!("case {k}: b = c.x + {k}; break; ")).collect::<String>())),
        body("[unroll] for (int i = 0; i < 1000; i++) b += c.x * i;"),
        body("for (int i = 0; i < 1000000; i++) b += c.x * i;"),
        (0..3000).map(|k| format!("float g{k}(float x) {{ return x + {k}; }}\n")).collect::<String>() + &value("g7(c.x)"),
        (0..100).map(|k| format!("float g{}(float x) {{ return g{k}(x) + 1; }}\n", k + 1)).fold("float g0(float x) { return x; }\n".into(), |a: String, b| a + &b) + &value("g100(c.x)"),
    ];
    assert_eq!(common::all(&sources, |s| Some(ask(s)).filter(|e| !e.is_empty())), Vec::<String>::new());
}

/// What nests or grows without end ends.
#[test]
fn without_end() {
    let doubled = |n: usize, body: &str| "#define M0(x) x\n".to_owned() + &(0..n).map(|k| format!("#define M{}(x) {}\n", k + 1, body.replace('M', &format!("M{k}")))).collect::<String>();
    let calls = |n: usize, twice: &str| (0..n).fold(String::from("float g0(float x) { return x * c.x; }\n"), |a: String, k| a + &format!("float g{}(float x) {{ return g{k}(x) + {twice}; }}\n", k + 1).replace("AGAIN", &format!("g{k}(x + 1)")));
    let globals = "cbuffer C { float4 c; int n; }\n";
    let mut sources = Vec::new();
    for n in [150, 3000, MANY] {
        sources.extend([
            value(&around(n, "(", "1", ")")),
            value(&around(n, "- ", "c.x", "")),
            value(&around(n, "- (", "c.x", ")")),
            value(&around(n, "!", "c.x", "")),
            value(&around(n, "++", "b", "")),
            value(&around(n, "(float)", "c.x", "")),
            value(&around(n, "(float4)", "c.x", "")),
            value(&around(n, "sin(", "c.x", ")")),
            value(&around(n, "float2(1, ", "c.x", ").x")),
            value(&around(n, "a[", "0", "]")),
            value(&around(n, "b = ", "c.x", "")),
            value(&around(n, "c.x + ", "1", "")),
            value(&around(n, "c.x == ", "1", "")),
            value(&around(n, "c.x, ", "1", "")),
            value(&around(n, "n && ", "n", "")),
            value(&around(n, "n ? 2 : ", "3", "")),
            value(&around(n, "n ? ", "3", " : 2")),
            value(&format!("p{}", ".xyzw".repeat(n))),
            value(&around(n, "(", "", "")),
            value(&around(n, "f(", "", "")),
            body(&around(n, "{", ";", "}")),
            body(&around(n, "{", "", "")),
            body(&around(n, "", "", "}")),
            body(&around(n, "if (n) ", "b++;", "")),
            body(&around(n, "if (n) { b += c.x; ", "b++;", "}")),
            body(&around(n, "if (n) b = 1; else ", "b++;", "")),
            body(&around(n, "while (n) ", "b++;", "")),
            body(&around(n, "do ", "b++;", " while (n);")),
            body(&around(n, "for (;;) ", "break;", "")),
            body(&around(n, "switch (n) { case 0: ", "b++;", " break; }")),
            body(&around(n, "switch (n) { ", "", "")),
            body(&format!("switch (n) {{ {} b++; }}", "case 1: ".repeat(n))),
            body(&format!("switch (n) {{ {} }}", (0..n).map(|k| format!("case {k}: b++; break; ")).collect::<String>())),
            body(&format!("float x{};", "[2]".repeat(n))),
            body(&format!("float x[{n}] = {{ {} }};", around(n, "{ ", "1", "}, "))),
            body(&format!("float x[4] = {};", around(n, "{ ", "1, 1, 1, 1", " }"))),
            body(&format!("float x{};", ", y = 1".repeat(n))),
            body(&"b += c.x; ".repeat(n)),
            body(&"[unroll] ".repeat(n)),
            body(&"[loop] for (int i = 0; i < n; i++) b += c.y; ".repeat(n)),
            around(n, "struct { ", "int a;", " } a;"),
            around(n, "struct S { ", "", ""),
            around(n, "namespace N { ", "", " }"),
            around(n, "vector<", "float", ", 4>"),
            around(n, "cbuffer C { ", "int a;", " }"),
            around(n, "typedef ", "int a;", ""),
            format!("int a{};", ", a".repeat(n)),
            format!("int f({}int z);", "int a, ".repeat(n)),
            format!("\"{}", "\\\"".repeat(n)),
            format!("{}\n{}", "#if 1\n".repeat(n), value("1")),
            format!("#if {}\n#endif\n{}", around(n, "(", "1", ")"), value("1")),
            format!("#if {}\n#endif\n{}", around(n, "!", "1", ""), value("1")),
            format!("#if {}\n#endif\n{}", around(n, "1 ? 1 : ", "1", ""), value("1")),
            format!("#if {}\n#endif\n{}", around(n, "1 + ", "1", ""), value("1")),
            format!("#define F(x) x\n{}", value(&around(n, "F(", "1", ")"))),
            format!("#define F(x) x\n{}", value(&around(n, "F(", "", ""))),
            format!("#define F(x) x F\n{}", value(&format!("F{}", "(1)".repeat(n)))),
            (0..n).map(|k| format!("#define A{k} A{}\n", k + 1)).collect::<String>() + &value("A0"),
            (0..n).fold(String::new(), |a: String, k| a + &format!("struct S{} {{ {} x; }};\n", k + 1, if k == 0 { "float".into() } else { format!("S{k}") })),
            calls(n.min(5000), "1") + &value(&format!("g{}(1)", n.min(5000))),
        ]);
    }
    for n in if cfg!(debug_assertions) { vec![8, 60] } else { vec![8, 20, 60, 300] } {
        sources.extend([
            doubled(n, "M(x) M(x)") + &value(&format!("M{n}(1)")),
            doubled(n, "M(x x)") + &value(&format!("M{n}(1)")),
            doubled(n, "M(M(x))") + &value(&format!("M{n}(1)")),
            doubled(n, "M(x)##M(x)") + &value(&format!("M{n}(1)")),
            globals.to_owned() + &calls(n, "AGAIN") + "float4 main() : SV_Target { return g" + &n.to_string() + "(1); }",
            globals.to_owned() + &calls(n, "AGAIN") + "float4 main() : SV_Target { return n ? g" + &n.to_string() + "(1) : 0; }",
            (0..n).fold(String::from("struct S0 { float4 a; };\n"), |a: String, k| a + &format!("struct S{} {{ S{k} a, b; }};\n", k + 1)) + &body(&format!("S{n} s = (S{n})b; b = s.a.a.a.a.a.a.a.a.a.x;")),
            (0..n).fold(String::from("typedef float T0;\n"), |a: String, k| a + &format!("typedef T{k} T{}[7];\n", k + 1)) + &body(&format!("static T{n} t; b = t[n][n][n][n][n][n][n][n];")),
            body(&(0..n).fold(String::from("b += c.x;"), |a: String, k| format!("[unroll] for (int i{k} = 0; i{k} < 8; i{k}++) {{ {a} }}"))),
            body(&(0..n).fold(String::from("b += c.x;"), |a: String, k| format!("for (int i{k} = 0; i{k} < 8; i{k}++) {{ {a} }}"))),
            body(&(0..n).fold(String::from("b += c.x;"), |a: String, k| format!("[loop] for (int i{k} = 0; i{k} < 8; i{k}++) {{ {a} }}"))),
            body(&(0..n).fold(String::from(""), |a: String, k| format!("{a} int i{k} = 0; while (i{k}++ < 1000) {{ for (int k = 0; k < 1000; k++) b += k; }}"))),
        ]);
    }
    for n in ["2147483647", "4294967295", "0x7fffffff", "65536", "1000000"] {
        for with in [
            "float x[N]; b = x[n];",
            "float x[N]; for (int i = 0; i < 9; i++) x[i] = i; b = x[n];",
            "static const float x[N] = { 1 }; b = x[n];",
            "for (uint i = 0; i < N; i++) b++;",
            "[unroll] for (uint i = 0; i < N; i++) b++;",
            "[unroll(N)] while (b < c.x) b++;",
            "for (uint i = 0; i < N; i++) { if (i == N - 1) b += c.x; }",
            "for (uint i = N; i > 0; i--) { a[i & 3] = a[(i + 1) & 3]; }",
            "float4x4 x[N][N]; b = x[n][n][n][n];",
        ] {
            sources.push(body(&with.replace('N', n)));
        }
        sources.push(format!("float4 x[{n}]; float y[{n}][{n}]; Texture2D t[{n}]; {}", value("x[n].x + y[n][n]")));
        sources.push(format!("float4 main(float4 x[{n}] : A) : SV_Target {{ return x[1]; }}"));
        sources.push(format!("struct S {{ float4 x[{n}]; }}; RWStructuredBuffer<S> s; {}", value("s[1].x[n].x")));
    }
    common::all(&sources, |s| Some(ask(s)));
    assert!(ask("#include \"itself\"\n").contains("error X1"));
}
