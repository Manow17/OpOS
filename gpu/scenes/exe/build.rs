//! Link settings: a Windows program with its own entry point (no CRT); and
//! the table of the references in `../warp`.
use std::path::Path;
use std::{env, fs};

fn main() {
    for arg in ["/NODEFAULTLIB", "/ENTRY:start", "/SUBSYSTEM:CONSOLE", "/DYNAMICBASE"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
    let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../warp");
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut pictures: Vec<_> = fs::read_dir(&folder).unwrap().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "raw")).collect();
    pictures.sort();
    let mut table = String::from("&[\n");
    for p in pictures {
        println!("cargo:rerun-if-changed={}", p.display());
        table += &format!("    ({:?}, include_bytes!({:?})),\n", p.file_stem().unwrap().to_str().unwrap(), p.to_str().unwrap());
    }
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("references.rs"), table + "]\n").unwrap();
}
