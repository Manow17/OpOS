//! Disassembly: a container as a text.
//!
//! * `head.rs`: the comments before the shader, from what reflection says;
//! * here: the shader's lines, which `opos-dxbc` writes, with their numbers
//!   and places, and the functions.

mod head;

use crate::blob::give;
use crate::reflect::Reflection;
use crate::{given, sound, whole};
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_char, c_void};
use core::fmt::Write;
use opos_com::{E_FAIL, E_INVALIDARG};
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;
use opos_dxbc::{Line, LineOf};
use opos_dxcontainer::Container;

/// D3D_DISASM_*.
mod flag {
    pub const COLOR: u32 = 1;
    /// Windows's own DLL writes first values with it and without.
    pub const FIRST_VALUES: u32 = 2;
    pub const NUMBERS: u32 = 4;
    pub const NO_DEBUG: u32 = 0x10;
    pub const PLACES: u32 = 0x20;
    pub const INSTRUCTIONS_ONLY: u32 = 0x40;
    pub const HEX: u32 = 0x80;
    pub const ALL: u32 = COLOR | FIRST_VALUES | NUMBERS | NO_DEBUG | PLACES | INSTRUCTIONS_ONLY | HEX;
}

/// The colors of a listing in HTML.
mod color {
    pub const REMARK: &str = "#a0a0a0";
    pub const PLAIN: &str = "#e0e0e0";
    pub const WORD: &str = "#ffff40";
    pub const NUMBER: &str = "#00ffff";
}

/// Which lines of the bytecode: `count` of those that stand at `from` or
/// behind it.
#[derive(Clone, Copy)]
pub struct Region {
    pub from: usize,
    pub count: usize,
}

/// The listing of a container. None if it holds no shader that can be read.
pub fn listing(bytes: &[u8], flags: u32, remark: &[u8]) -> Option<Vec<u8>> {
    let c = sound(bytes)?;
    let code = opos_dxbc::decode(c.tokens()?).ok()?;
    Some(text(&c, &code.lines(flags & flag::HEX != 0), 0, flags, remark))
}

/// The same of a region, and where the first line behind it stands. The error
/// is what D3DDisassembleRegion says.
pub fn region(bytes: &[u8], flags: u32, remark: &[u8], region: Region) -> Result<(Vec<u8>, usize), i32> {
    let c = whole(bytes).ok_or(E_INVALIDARG)?;
    let tokens = c.tokens().filter(|_| c.sum_holds()).ok_or(E_FAIL)?;
    let all = opos_dxbc::decode(tokens).map_err(|_| E_FAIL)?.lines(flags & flag::HEX != 0);
    if region.from > tokens.len() {
        return Err(E_INVALIDARG);
    }
    let from = all.iter().position(|l| l.at >= region.from || l.of == LineOf::Version && region.from < FIRST).unwrap_or(all.len());
    let to = from.saturating_add(region.count).min(all.len());
    let before = all[..from].iter().filter(|l| l.of == LineOf::Instruction).count();
    // The version's line leads nowhere.
    let end = if to <= 1 || region.count == 0 { 0 } else { all.get(to).map_or(tokens.len(), |l| l.at) };
    Ok((text(&c, &all[from..to], before, flags, remark), end))
}

/// Where the first token stands.
const FIRST: usize = 8;

/// The comments and these lines, before which `first` instructions stood.
fn text(c: &Container, shown: &[Line], first: usize, flags: u32, remark: &[u8]) -> Vec<u8> {
    // Without its signatures it is only code.
    let said = Reflection::read(c).filter(|_| flags & flag::INSTRUCTIONS_ONLY == 0);
    let colored = flags & flag::COLOR != 0;
    let mut out = Vec::new();
    let mut put = |text: &str| out.extend_from_slice(text.as_bytes());
    if colored {
        put("<pre><body bgcolor=\"#000000\">");
    }
    if let Some(said) = &said {
        let head = head::head(said);
        let start = head::made_by(said);
        put(&if colored { alloc::format!("<font color = \"{}\">{start}", color::REMARK) } else { start });
        out.extend_from_slice(remark);
        out.extend_from_slice(head.as_bytes());
    }
    let mut put = |text: &str| out.extend_from_slice(text.as_bytes());
    if colored {
        put(if said.is_some() { "</font>" } else { "" });
        put(&alloc::format!("<font color = \"{}\">", color::PLAIN));
    }
    put(&lines(shown, flags, first));
    let foot = said.map(|said| alloc::format!("// Approximately {} instruction slots used\n", said.counts[0] as i32));
    match (foot, colored) {
        (Some(foot), true) => put(&alloc::format!("</font><font color = \"{}\">{foot}</font></pre>", color::REMARK)),
        (None, true) => put("</font></pre>"),
        (Some(foot), false) => put(&foot),
        (None, false) => {}
    }
    out
}

/// The lines, of which `first` instructions were before.
fn lines(lines: &[Line], flags: u32, first: usize) -> String {
    let mut out = String::new();
    let mut number = first;
    for l in lines {
        let place = alloc::format!("0x{:08X}: ", l.at);
        let instruction = l.of == LineOf::Instruction;
        // A String takes everything.
        let _ = match (flags & flag::NUMBERS != 0, flags & flag::PLACES != 0) {
            _ if flags & flag::COLOR != 0 => {
                if instruction {
                    let _ = write!(out, "<!-- id={number} -->");
                }
                if flags & flag::PLACES != 0 { write!(out, "<font color = \"{}\">{place}</font>", color::PLAIN) } else { Ok(()) }
            }
            (true, true) if instruction => write!(out, "{number:4}  {place}"),
            (true, false) if instruction => write!(out, "{number:4}: "),
            (true, both) => write!(out, "      {}", if both { &place } else { "" }),
            (false, true) => out.write_str(&place),
            (false, false) => Ok(()),
        };
        if flags & flag::COLOR != 0 && l.of != LineOf::Version {
            paint(&l.text, &mut out);
        } else {
            out.push_str(&l.text);
        }
        out.push('\n');
        number += usize::from(instruction);
    }
    out
}

/// A line with colors: its first word, its numbers and its remarks.
fn paint(line: &str, out: &mut String) {
    let word = line.trim_start();
    let (word, rest) = word.split_at(word.find([' ', '(']).unwrap_or(word.len()));
    out.push_str(&line[..line.len() - word.len() - rest.len()]);
    let font = |color: &str, text: &str, out: &mut String| out.push_str(&alloc::format!("<font color = \"{color}\">{text}</font>"));
    font(color::WORD, word, out);
    let mut rest = rest;
    while let Some(at) = rest.find("l(").map(|at| at + 1).into_iter().chain(rest.find(" {")).min() {
        let (before, from) = rest.split_at(at);
        let end = from.find([')', '}']).map_or(from.len(), |end| end + 1);
        out.push_str(before);
        font(if from.starts_with('(') { color::NUMBER } else { color::REMARK }, &from[..end], out);
        rest = &from[end..];
    }
    out.push_str(rest);
}

/// The bytes of a program's text, without the 0 behind it.
///
/// # Safety
/// `text` is null or ends with a 0, for as long as it is used.
unsafe fn remark<'a>(text: *const c_char) -> &'a [u8] {
    // SAFETY: the caller's word.
    if text.is_null() { b"" } else { unsafe { CStr::from_ptr(text) }.to_bytes() }
}

/// D3DDisassemble.
///
/// # Safety
/// `data` is null or has `size` bytes, `remarks` is null or ends with a 0,
/// `out` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassemble(data: *const u8, size: usize, flags: u32, remarks: *const c_char, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    let made = || unsafe {
        let bytes = given(data, size)?;
        if flags & !flag::ALL != 0 {
            return Err(D3DERR_INVALIDCALL);
        }
        let mut text = listing(bytes, flags, remark(remarks)).ok_or(E_FAIL)?;
        text.push(0);
        Ok(text)
    };
    // SAFETY: as above.
    crate::code(unsafe { give(out, made) })
}

/// D3DDisassembleRegion: `count` lines from byte `from` of the bytecode on.
///
/// # Safety
/// As [`D3DDisassemble`]'s; `end` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DDisassembleRegion(data: *const u8, size: usize, flags: u32, remarks: *const c_char, from: usize, count: usize, end: *mut usize, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    let made = || unsafe {
        let bytes = given(data, size)?;
        if flags & !flag::ALL != 0 {
            return Err(D3DERR_INVALIDCALL);
        }
        let (mut text, behind) = region(bytes, flags, remark(remarks), Region { from, count })?;
        if let Some(end) = end.as_mut() {
            *end = behind;
        }
        text.push(0);
        Ok(text)
    };
    // SAFETY: as above.
    crate::code(unsafe { give(out, made) })
}

/// D3DGetTraceInstructionOffsets: where instructions `first` and the `count - 1`
/// behind it stand, and how many there are.
///
/// # Safety
/// `data` is null or has `size` bytes; `places` is null or has room for `count`,
/// `all` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DGetTraceInstructionOffsets(data: *const u8, size: usize, flags: u32, first: usize, count: usize, places: *mut usize, all: *mut usize) -> i32 {
    /// D3D_GET_INST_OFFSETS_INCLUDE_NON_EXECUTABLE.
    const DECLARATIONS: u32 = 1;
    let made = || {
        // SAFETY: the caller's word.
        let c = whole(unsafe { given(data, size) }?).ok_or(D3DERR_INVALIDCALL)?;
        if flags & !DECLARATIONS != 0 {
            return Err(E_INVALIDARG);
        }
        let code = c.tokens().filter(|_| c.sum_holds()).and_then(|t| opos_dxbc::decode(t).ok()).ok_or(E_FAIL)?;
        let lines = code.lines(false);
        let shown = || lines.iter().filter(|l| l.of == LineOf::Instruction || flags != 0 && l.of == LineOf::Declaration);
        if !places.is_null() {
            for (n, l) in shown().skip(first).take(count).enumerate() {
                // SAFETY: the caller's word: n is below count.
                unsafe { places.add(n).write(l.at) };
            }
        }
        // SAFETY: as above.
        if let Some(all) = unsafe { all.as_mut() } {
            *all = shown().count();
        }
        Ok(())
    };
    crate::code(made())
}
