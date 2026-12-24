//! `cargo xtask xe-check`: every Xe-LP encoding against Intel's own assembler,
//! `iga64.dll`, where the host has it, else "not compared". Piece 16's.
//!
//! `cargo xtask xe-check -` shows what it makes of the lines on its input.

/// `gpu/xe/isa/examples/iga.rs`.
pub fn command(args: &[String]) -> Result<(), String> {
    if !matches!(args, [] | [_]) || args.iter().any(|a| a != "-") {
        return Err("cargo xtask xe-check [-]".into());
    }
    crate::step("Comparing Xe-LP's encodings with iga64.dll");
    let status = crate::cargo().args(["run", "--quiet", "--release", "--package", "opos-xe-isa", "--example", "iga", "--"]).args(args).status();
    if status.map_err(|e| format!("starting cargo: {e}"))?.success() { Ok(()) } else { Err("some encodings differ".into()) }
}
