//! Everything in the tables as text: names, slots, sizes, offsets, values.
//! The host test holds it against `headers.txt`, which `cargo xtask d3d-check
//! store` writes from what Microsoft's compiler says of the SDK's headers.
//!
//! ```text
//! interface ID3D11Buffer ID3D11Resource 48570b85-d1ee-4fcd-a250-eb350722b037 GetDesc/10/0,8
//! structure D3D11_BOX 24 4 left@0:4 top@4:4 front@8:4 right@12:4 bottom@16:4 back@20:4
//! numbers D3D11_USAGE_DEFAULT=0 D3D11_USAGE_IMMUTABLE=1
//! ```
//!
//! A method: its slot, the bytes of its result, then of its arguments, with
//! an `f` for floats, which go through other registers. A
//! field: its offset and its bytes. What is in a union without a name stands behind `u.`.

use crate::lists::{Interface, Structure};
use crate::{Guid, common, d3d9, d3d10, d3d11, d3d12, dxgi, windows};
use alloc::string::String;
use core::fmt::{self, Write};

const INTERFACES: [&[Interface]; 6] = [common::INTERFACES, dxgi::INTERFACES, d3d9::INTERFACES, d3d10::INTERFACES, d3d11::INTERFACES, d3d12::INTERFACES];
const STRUCTURES: [&[Structure]; 7] = [windows::STRUCTURES, common::STRUCTURES, dxgi::STRUCTURES, d3d9::STRUCTURES, d3d10::STRUCTURES, d3d11::STRUCTURES, d3d12::STRUCTURES];
const NUMBERS: [&[(&str, u64)]; 12] = [
    common::ENUMERATIONS,
    common::CONSTANTS,
    dxgi::ENUMERATIONS,
    dxgi::CONSTANTS,
    d3d9::ENUMERATIONS,
    d3d9::CONSTANTS,
    d3d10::ENUMERATIONS,
    d3d10::CONSTANTS,
    d3d11::ENUMERATIONS,
    d3d11::CONSTANTS,
    d3d12::ENUMERATIONS,
    d3d12::CONSTANTS,
];

/// The whole text.
pub fn text() -> String {
    let mut out = String::new();
    write(&mut out).expect("a String takes everything");
    out
}

fn write(out: &mut String) -> fmt::Result {
    for i in INTERFACES.into_iter().flatten() {
        write!(out, "interface {} {} ", i.name, i.base)?;
        guid(out, &i.iid)?;
        for (slot, passed) in i.slots.iter().zip(i.passed) {
            write!(out, " {}/{}/", slot.name, slot.slot)?;
            for (n, p) in passed.iter().enumerate() {
                write!(out, "{}{}{}", if n > 0 { "," } else { "" }, p.bytes, if p.float { "f" } else { "" })?;
            }
        }
        out.push('\n');
    }
    for s in STRUCTURES.into_iter().flatten().filter(|s| !s.name.contains("_UNION")) {
        write!(out, "structure {} {} {}", s.name, s.size, s.align)?;
        fields(out, s, "", 0)?;
        out.push('\n');
    }
    for some in NUMBERS.into_iter().flat_map(|n| n.chunks(8)) {
        out.push_str("numbers");
        some.iter().try_for_each(|(name, value)| write!(out, " {name}={value}"))?;
        out.push('\n');
    }
    Ok(())
}

/// The fields of `s`, which is `at` bytes into the structure and is called
/// `path` there; unions that only have a name here are gone through.
fn fields(out: &mut String, s: &Structure, path: &str, at: usize) -> fmt::Result {
    for f in s.fields {
        let name = f.name.trim_start_matches("r#");
        match STRUCTURES.into_iter().flatten().find(|u| u.name == f.ty && f.ty.contains("_UNION")) {
            Some(inner) => {
                let mut inside = String::from(path);
                write!(inside, "{name}.")?;
                fields(out, inner, &inside, at + f.offset)?;
            }
            None => write!(out, " {path}{name}@{}:{}", at + f.offset, f.size)?,
        }
    }
    Ok(())
}

fn guid(out: &mut String, g: &Guid) -> fmt::Result {
    let d = g.d;
    write!(out, "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}", g.a, g.b, g.c, d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7])
}

/// `headers.txt` is the headers' own text (`cargo xtask d3d-check store`).
#[cfg(test)]
#[test]
fn the_tables_are_the_headers() {
    let (ours, theirs) = (text(), include_str!("../headers.txt").replace('\r', ""));
    for (ours, theirs) in ours.lines().zip(theirs.lines()) {
        assert_eq!(ours, theirs);
    }
    assert_eq!(ours.lines().count(), theirs.lines().count());
}
