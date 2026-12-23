//! `cargo xtask xe-check`: every Xe-LP encoding against Intel's own assembler,
//! `iga64.dll`, where the host has it, else "not compared". Piece 16's.

pub fn command(_args: &[String]) -> Result<(), String> {
    Err("the check against iga64.dll is not there yet (piece 16)".into())
}
