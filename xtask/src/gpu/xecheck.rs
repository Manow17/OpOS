//! `cargo xtask xe-check`: every Xe-LP encoding against Intel's own assembler,
//! `iga64.dll`, where the host has it, else "not compared". Piece 16's.
//!
//! `cargo xtask xe-check store` keeps some of its answers for the tests that
//! need no DLL; `cargo xtask xe-check -` shows what it makes of the lines on
//! its input.

/// `gpu/xe/isa/examples/iga.rs`.
pub fn command(args: &[String]) -> Result<(), String> {
    if args.len() > 1 || args.iter().any(|a| a != "-" && a != "store") {
        return Err("cargo xtask xe-check [store | -]".into());
    }
    crate::step("Comparing Xe-LP's encodings with iga64.dll");
    let status = crate::cargo().args(["run", "--quiet", "--release", "--package", "opos-xe-isa", "--example", "iga", "--"]).args(args).status();
    if status.map_err(|e| format!("starting cargo: {e}"))?.success() { Ok(()) } else { Err("the check failed".into()) }
}
