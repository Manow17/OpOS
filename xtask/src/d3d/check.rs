//! `cargo xtask d3d-check`: every table of `win/d3d/abi` against the headers
//! of the Windows SDK, as Microsoft's compiler reads them.
//!
//! From the names in our own text ([`opos_d3d_abi::table`], printed by an
//! example of that crate) it writes a C and a C++ program that print the same
//! text: in C the headers have each interface's table as a structure, whose
//! offsets are the slots; C++ knows IIDs and the sizes of results and
//! arguments. `cargo xtask d3d-check store` keeps the answer as
//! `win/d3d/abi/headers.txt`, which that crate's tests compare on hosts
//! without the SDK. It holds names and numbers, nothing else of the headers.

use super::output;
use std::fmt::Write;
use std::fs;
use std::path::Path;

const HEADERS: &str = "#include <initguid.h>
#include <windows.h>
#include <d3d9.h>
#include <dxgi1_6.h>
#include <d3d10_1.h>
#include <d3d10shader.h>
#include <d3d11_4.h>
#include <d3d11shader.h>
#include <d3d12.h>
#include <d3d12shader.h>
#include <d3dcompiler.h>
";

/// The C++ program's helpers.
const PRINT: &str = r#"#include <stddef.h>
#include <stdio.h>
#include <type_traits>
extern "C" const unsigned short SLOTS[];
extern "C" const unsigned short TABLES[];
static int slot = 0, table = 0;
template<class T> constexpr size_t size() {
    if constexpr (std::is_void_v<T>) return 0;
    else if constexpr (std::is_reference_v<T>) return sizeof(void*);
    else return sizeof(T);
}
// Its slots, with the base's behind it, are all of the table.
template<class I, class B> void interface_(const char* name, const char* base, const GUID& g, int own) {
    static_assert(std::is_base_of_v<B, I>);
    printf("interface %s %s %08lx-%04x-%04x-%02x%02x-", name, base, g.Data1, g.Data2, g.Data3, g.Data4[0], g.Data4[1]);
    for (int i = 2; i < 8; i++) printf("%02x", g.Data4[i]);
    if (own != TABLES[table] - TABLES[table + 1]) printf(" (it has %d methods, not %d)", TABLES[table] - TABLES[table + 1], own);
    table += 2;
}
struct Nothing {};
template<class R, class C, class... A> void method(const char* name, R (__stdcall C::*)(A...)) {
    printf(" %s/%d/%zu%s", name, SLOTS[slot++], size<R>(), std::is_floating_point_v<R> ? "f" : "");
    (printf(",%zu%s", size<A>(), std::is_floating_point_v<A> ? "f" : ""), ...);
}
template<class T> void number(const char* name, T value) {
    printf(" %s=%llu", name, sizeof(T) == 8 ? (unsigned long long)value : (unsigned long long)(unsigned)value);
}
"#;

/// What the C and the C++ program print for `text`.
fn programs(text: &str) -> Result<[String; 2], String> {
    let mut slots = format!("{HEADERS}#include <stddef.h>\nconst unsigned short SLOTS[] = {{\n");
    let mut tables = String::from("const unsigned short TABLES[] = {\n");
    let mut cpp = format!("{HEADERS}{PRINT}");
    // MSVC takes minutes for one function with all of it.
    let mut parts = 0;
    for part in text.lines().collect::<Vec<_>>().chunks(50) {
        writeln!(cpp, "static void part{parts}() {{").unwrap();
        parts += 1;
        for line in part {
            let words: Vec<&str> = line.split(' ').collect();
            match words[..] {
                ["interface", name, base, _, ref methods @ ..] => {
                    // `Nothing` is no base in C++; it has no table either.
                    let (of, held) = if base == "Nothing" { (name, "0".into()) } else { (base, format!("sizeof({base}Vtbl) / 8")) };
                    // Only a shader's reflection has no `uuid` in the headers.
                    let iid = if name.contains("Reflection") { format!("IID_{name}") } else { format!("__uuidof({name})") };
                    writeln!(tables, "sizeof({name}Vtbl) / 8, {held},").unwrap();
                    writeln!(cpp, "interface_<{name}, {of}>(\"{name}\", \"{base}\", {iid}, {});", methods.len()).unwrap();
                    for method in methods.iter().filter_map(|m| m.split('/').next()) {
                        writeln!(slots, "offsetof({name}Vtbl, {method}) / 8,").unwrap();
                        writeln!(cpp, "method(\"{method}\", &{name}::{method});").unwrap();
                    }
                }
                ["structure", name, _, _, ref fields @ ..] => {
                    write!(cpp, "printf(\"structure {name} %zu %zu\", sizeof({name}), alignof({name}));").unwrap();
                    for field in fields.iter().filter_map(|f| f.split('@').next()) {
                        let there = field.trim_start_matches("u.");
                        writeln!(cpp, "printf(\" {field}@%zu:%zu\", offsetof({name}, {there}), sizeof((({name}*)0)->{there}));").unwrap();
                    }
                }
                ["numbers", ref numbers @ ..] => {
                    cpp.push_str("printf(\"numbers\");\n");
                    for number in numbers.iter().filter_map(|n| n.split('=').next()) {
                        writeln!(cpp, "number(\"{number}\", {number});").unwrap();
                    }
                }
                _ => return Err(format!("what is this line of the tables' text? {line}")),
            }
            cpp.push_str("puts(\"\");\n");
        }
        cpp.push_str("}\n");
    }
    writeln!(slots, "0}};\n{tables}0}};").unwrap();
    writeln!(cpp, "int main() {{ {} }}", (0..parts).map(|n| format!("part{n}();")).collect::<String>()).unwrap();
    Ok([slots, cpp])
}

pub fn command(args: &[String]) -> Result<(), String> {
    let store = match args {
        [] => false,
        [a] if a == "store" => true,
        _ => return Err("cargo xtask d3d-check [store]".into()),
    };
    crate::step("Comparing Direct3D's tables with the Windows SDK's headers");
    let ours = output(crate::cargo().args(["run", "--quiet", "--package", "opos-d3d-abi", "--example", "table"]))?;
    let theirs = headers(&ours, &crate::out_dir().join("d3d/check"))?;
    let wrong: Vec<String> = ours.lines().zip(theirs.lines()).filter(|(a, b)| a != b).map(|(a, b)| difference(a, b)).collect();
    if !wrong.is_empty() || ours.lines().count() != theirs.lines().count() {
        return Err(format!("{} lines differ from the headers:\n{}", wrong.len(), wrong.join("\n")));
    }
    let count = |what: &str| ours.lines().filter(|l| l.starts_with(what)).count();
    let words = |what: &str, drop: usize| ours.lines().filter(|l| l.starts_with(what)).map(|l| l.split(' ').count() - drop).sum::<usize>();
    println!("    {} interfaces with {} methods, {} structures, {} numbers: all as in the headers", count("interface"), words("interface", 4), count("structure"), words("numbers", 1));
    let kept = crate::root().join("win/d3d/abi/headers.txt");
    if store {
        return crate::write(&kept, theirs.as_bytes());
    }
    if fs::read_to_string(&kept).unwrap_or_default().replace('\r', "") != theirs {
        return Err("win/d3d/abi/headers.txt is not this text: cargo xtask d3d-check store".into());
    }
    Ok(())
}

/// The text as the headers have it.
fn headers(ours: &str, dir: &Path) -> Result<String, String> {
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let [slots, cpp] = programs(ours)?;
    crate::write(&dir.join("slots.c"), slots.as_bytes())?;
    crate::write(&dir.join("check.cpp"), cpp.as_bytes())?;
    let mut cl = crate::ctests::msvc_command("cl.exe")?.ok_or("this needs Microsoft's C++ Build Tools (OPOS_VCVARS names another vcvars64.bat)")?;
    output(cl.current_dir(dir).args(["/nologo", "/std:c++17", "/Od", "/MP2", "/w", "slots.c", "check.cpp", "/Fe:check.exe"]))?;
    Ok(output(&mut std::process::Command::new(dir.join("check.exe")))?.replace('\r', ""))
}

/// The words of a line that are not the headers'.
fn difference(ours: &str, theirs: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (ours.split(' ').collect(), theirs.split(' ').collect());
    let mut out = a[..a.len().min(2)].join(" ");
    for n in 0..a.len().max(b.len()) {
        let (a, b) = (a.get(n).unwrap_or(&"nothing"), b.get(n).unwrap_or(&"nothing"));
        if a != b {
            write!(out, "\n    ours {a}, the headers {b}").unwrap();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_becomes_its_questions() {
        let [c, cpp] = programs("interface IA IUnknown 00-0 Go/3/4,8\nstructure S 8 4 a@0:4 u.b@4:4\nnumbers N=1").unwrap();
        assert!(c.contains("offsetof(IAVtbl, Go) / 8,") && c.contains("sizeof(IAVtbl) / 8, sizeof(IUnknownVtbl) / 8,"));
        assert!(cpp.contains("method(\"Go\", &IA::Go);") && cpp.contains("printf(\" u.b@%zu:%zu\", offsetof(S, b), sizeof(((S*)0)->b));") && cpp.contains("number(\"N\", N);"));
        assert!(programs("what").is_err());
    }

    #[test]
    fn a_difference_names_both_sides() {
        assert_eq!(difference("numbers A=1 B=2", "numbers A=1 B=3"), "numbers A=1\n    ours B=2, the headers B=3");
    }
}
