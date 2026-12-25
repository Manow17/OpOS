//! Making a version resource: what version.dll tells of the system's own
//! files, which carry none.

use super::align4;
use alloc::vec::Vec;

/// What a version resource says of a program or a DLL.
pub struct Version<'a> {
    /// Major, minor, build and revision of the file.
    pub file: [u16; 4],
    /// The same of the product.
    pub product: [u16; 4],
    /// A DLL, not a program.
    pub is_dll: bool,
    /// Names and values of the table for US English in Unicode.
    pub strings: &'a [(&'a str, &'a str)],
}

/// Adds a node with a value of `value_len` (units for `text`, bytes
/// otherwise) in `value`, and what `children` adds.
fn node(out: &mut Vec<u8>, key: &str, text: bool, value: &[u8], children: impl FnOnce(&mut Vec<u8>)) {
    out.resize(align4(out.len()), 0);
    let at = out.len();
    let value_len = if text { value.len() / 2 } else { value.len() };
    out.extend([0; 2]);
    out.extend((value_len as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(units(key));
    out.resize(align4(out.len()), 0);
    out.extend_from_slice(value);
    children(out);
    let len = (out.len() - at) as u16;
    out[at..at + 2].copy_from_slice(&len.to_le_bytes());
}

/// `s` in UTF-16 with a NUL.
fn units(s: &str) -> impl Iterator<Item = u8> + '_ {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes)
}

/// The VS_VERSIONINFO of `v`.
pub fn make(v: &Version) -> Vec<u8> {
    const SIGNATURE: u32 = 0xFEEF_04BD;
    const STRUCTURE: u32 = 0x1_0000;
    const FLAGS_MASK: u32 = 0x3F;
    const VOS_NT_WINDOWS32: u32 = 0x4_0004;
    let halves = |n: [u16; 4]| (u32::from(n[0]) << 16 | u32::from(n[1]), u32::from(n[2]) << 16 | u32::from(n[3]));
    let (file, product) = (halves(v.file), halves(v.product));
    let kind = if v.is_dll { 2 } else { 1 };
    // VS_FIXEDFILEINFO: the numbers of the file and the product, no flags,
    // no subtype and no date.
    let fixed = [SIGNATURE, STRUCTURE, file.0, file.1, product.0, product.1, FLAGS_MASK, 0, VOS_NT_WINDOWS32, kind, 0, 0, 0];
    let fixed: Vec<u8> = fixed.into_iter().flat_map(u32::to_le_bytes).collect();
    let mut out = Vec::new();
    node(&mut out, "VS_VERSION_INFO", false, &fixed, |out| {
        node(out, "StringFileInfo", true, &[], |out| {
            node(out, "040904B0", true, &[], |out| {
                for (name, value) in v.strings {
                    let value: Vec<u8> = units(value).collect();
                    node(out, name, true, &value, |_| ());
                }
            });
        });
        node(out, "VarFileInfo", true, &[], |out| node(out, "Translation", false, &[0x09, 0x04, 0xB0, 0x04], |_| ()));
    });
    out
}
