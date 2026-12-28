//! Compiling and preprocessing: what programs hand over, for `opos-hlsl`, and
//! what they are told.

use crate::include::Files;
use crate::{blob, files, given, sound};
use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{CStr, c_char, c_void};
use opos_com::{E_FAIL, E_INVALIDARG, E_NOTIMPL};
use opos_d3d_abi::common::ID3DInclude;
use opos_d3d_abi::d3d9::D3DERR_INVALIDCALL;
use opos_hlsl::Input;

/// D3D_SHADER_MACRO; the last of a list has no name.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Macro {
    name: *const c_char,
    value: *const c_char,
}

/// D3DCOMPILE_*.
mod flag {
    pub const STRICT: u32 = 1 << 11;
    pub const LAX: u32 = 1 << 12;
    pub const WARNINGS_ARE_ERRORS: u32 = 1 << 18;
    pub const MAY_ALIAS: u32 = 1 << 19;
    /// Those of effects, of software shaders and of the future are refused.
    pub const ALL: u32 = 0x20fc_fe3f;
}

/// D3DXERR_INVALIDDATA: a warning that is an error.
const INVALID_DATA: i32 = 0x8876_0b59_u32 as i32;

/// What is wrong, and what is said about it.
type Wrong = (i32, String);

/// A source and what belongs to it.
struct Source<'a> {
    text: &'a [u8],
    name: String,
    defines: Vec<(Cow<'a, str>, Cow<'a, str>)>,
    files: Files,
}

unsafe fn text<'a>(at: *const c_char) -> Option<Cow<'a, str>> {
    // SAFETY: the caller's word: null, or a text that ends in zero.
    (!at.is_null()).then(|| unsafe { CStr::from_ptr(at) }.to_string_lossy())
}

impl<'a> Source<'a> {
    /// # Safety
    /// `name` is null or a text, `macros` null or a list of them, `from` as
    /// [`Files::new`] says.
    unsafe fn new(source: &'a [u8], name: *const c_char, macros: *const Macro, from: *mut ID3DInclude) -> Source<'a> {
        // SAFETY: the caller's word.
        let name = unsafe { text(name) }.unwrap_or_else(|| format!("Shader@0x{:016X}", source.as_ptr().addr()).into());
        let name = if name.is_empty() { String::new() } else { files::full(&name) };
        let mut defines = Vec::new();
        // SAFETY: the list ends with an entry without a name.
        unsafe {
            let mut at = macros;
            while let Some(m) = at.as_ref()
                && let Some(name) = text(m.name)
            {
                defines.push((name, text(m.value).unwrap_or_default()));
                at = at.add(1);
            }
            let files = Files::new(from, &name);
            Source { text: source, name, defines, files }
        }
    }

    /// Hands it to the compiler.
    fn give<T>(&mut self, entry: &str, profile: &str, flags: u32, to: impl FnOnce(&mut Input) -> T) -> T {
        let defines: Vec<(&str, &str)> = self.defines.iter().map(|(a, b)| (&**a, &**b)).collect();
        let none = matches!(self.files, Files::None);
        let mut include = |name: &str, local: bool, around: usize| self.files.read(name, local, around);
        to(&mut Input { source: self.text, name: &self.name, defines: &defines, include: if none { None } else { Some(&mut include) }, entry, profile, flags })
    }
}

/// The container and warnings.
fn compiled(source: &mut Source, entry: &str, profile: &str, flags: u32) -> Result<(Vec<u8>, String), Wrong> {
    let invalid = |why: &str| Err((D3DERR_INVALIDCALL, format!("{why}\n")));
    if flags & !flag::ALL != 0 {
        return invalid("D3DCompile: Invalid flags specified");
    }
    if flags & (flag::STRICT | flag::LAX) == flag::STRICT | flag::LAX {
        return invalid("error X3116: Flags specified both compatibility and strict mode. These are mutually exclusive");
    }
    if flags & flag::MAY_ALIAS != 0 && !profile.starts_with("cs_5") {
        return invalid("error X3719: D3DCompile: resources_may_alias option is only valid for cs_5_0+ targets");
    }
    let made = source.give(entry, profile, flags, opos_hlsl::compile);
    match made.container {
        Some(bytes) => Ok((bytes, made.messages)),
        None => {
            let code = match () {
                _ if made.messages.starts_with("error X3506") => D3DERR_INVALIDCALL,
                _ if flags & flag::WARNINGS_ARE_ERRORS != 0 && made.messages.contains(": error X3129") => INVALID_DATA,
                _ => E_FAIL,
            };
            Err((code, made.messages))
        }
    }
}

/// Gives a program what was made and what was said.
///
/// # Safety
/// Both are null or can be written.
unsafe fn tell(out: *mut *mut c_void, messages: *mut *mut c_void, made: impl FnOnce() -> Result<(Vec<u8>, String), Wrong>) -> i32 {
    // SAFETY: the caller's word.
    let (out, messages) = unsafe { (out.as_mut(), messages.as_mut()) };
    let made = made();
    let (code, bytes, said) = match made {
        Ok((bytes, said)) => (opos_com::S_OK, Some(bytes), said),
        Err((code, said)) => (code, None, said),
    };
    let give = |to: Option<&mut *mut c_void>, bytes: Option<&[u8]>| {
        let Some(to) = to else { return Ok(()) };
        *to = core::ptr::null_mut();
        if let Some(bytes) = bytes {
            *to = blob::of(bytes)?;
        }
        Ok(())
    };
    let said = (!said.is_empty()).then(|| [said.as_bytes(), b"\0"].concat());
    match give(messages, said.as_deref()).and_then(|()| give(out, bytes.as_deref())) {
        Ok(()) => code,
        Err(code) => code,
    }
}

/// D3DCompile.
///
/// # Safety
/// `data` is null or has `size` bytes; the texts are null or end in zero, the
/// macros end with one that has no name; `files` is null, 1 or a program's
/// ID3DInclude; the blobs are null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompile(data: *const u8, size: usize, name: *const c_char, macros: *const Macro, files: *mut ID3DInclude, entry: *const c_char, profile: *const c_char, flags: u32, more: u32, code: *mut *mut c_void, messages: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe { D3DCompile2(data, size, name, macros, files, entry, profile, flags, more, 0, core::ptr::null(), 0, code, messages) }
}

/// D3DCompile2. A second container, whose storage views' places are to be
/// kept, is refused.
///
/// # Safety
/// As [`D3DCompile`]'s; `second` is null or has `second_size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompile2(data: *const u8, size: usize, name: *const c_char, macros: *const Macro, files: *mut ID3DInclude, entry: *const c_char, profile: *const c_char, flags: u32, _more: u32, second_flags: u32, second: *const u8, second_size: usize, code: *mut *mut c_void, messages: *mut *mut c_void) -> i32 {
    /// D3DCOMPILE_SECDATA_*.
    const SECOND: u32 = 7;
    let made = || {
        // SAFETY: the caller's word.
        let (source, entry, profile) = unsafe { (given(data, size).map_err(nothing)?, text(entry), text(profile)) };
        if second_flags & !SECOND != 0 || second_flags == 0 && !second.is_null() {
            return Err(nothing(E_INVALIDARG));
        }
        let entry = entry.ok_or_else(|| (D3DERR_INVALIDCALL, "D3DCompile: pEntrypoint pointer is invalid\n".into()))?;
        let profile = profile.ok_or(nothing(D3DERR_INVALIDCALL))?;
        if !second.is_null() {
            // SAFETY: as above.
            return Err(match sound(unsafe { given(second, second_size) }.map_err(nothing)?) {
                None => (D3DERR_INVALIDCALL, "internal error: compilation aborted unexpectedly\n".into()),
                Some(_) => nothing(E_NOTIMPL),
            });
        }
        // SAFETY: as above.
        compiled(&mut unsafe { Source::new(source, name, macros, files) }, &entry, &profile, flags)
    };
    // SAFETY: as above.
    unsafe { tell(code, messages, made) }
}

/// An error without words.
fn nothing(code: i32) -> Wrong {
    (code, String::new())
}

/// D3DCompileFromFile.
///
/// # Safety
/// As [`D3DCompile`]'s; `file` is null or ends in zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DCompileFromFile(file: *const u16, macros: *const Macro, from: *mut ID3DInclude, entry: *const c_char, profile: *const c_char, flags: u32, more: u32, code: *mut *mut c_void, messages: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's word.
    unsafe {
        let read = if file.is_null() { Err(E_FAIL) } else { files::read(file) };
        match read {
            Ok(bytes) => {
                let name = files::name(file);
                // An empty file is a source, too.
                let source = if bytes.is_empty() { b"".as_ptr() } else { bytes.as_ptr() };
                D3DCompile(source, bytes.len(), name.as_ptr(), macros, from, entry, profile, flags, more, code, messages)
            }
            Err(e) => tell(code, messages, || Err(nothing(e))),
        }
    }
}

/// D3DPreprocess.
///
/// # Safety
/// As [`D3DCompile`]'s.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn D3DPreprocess(data: *const u8, size: usize, name: *const c_char, macros: *const Macro, files: *mut ID3DInclude, out: *mut *mut c_void, messages: *mut *mut c_void) -> i32 {
    let made = || {
        // SAFETY: the caller's word.
        let source = unsafe { given(data, size) }.ok().filter(|_| !out.is_null()).ok_or(nothing(E_INVALIDARG))?;
        // SAFETY: as above.
        let mut source = unsafe { Source::new(source, name, macros, files) };
        let made = source.give("", "", 0, opos_hlsl::preprocess);
        // Only here is that an error.
        if source.files.had_empty() {
            return Err(nothing(E_INVALIDARG));
        }
        let (mut text, said) = made.map_err(|said| (E_FAIL, said))?;
        text.push(0);
        Ok((text, said))
    };
    // SAFETY: as above.
    unsafe { tell(out, messages, made) }
}
