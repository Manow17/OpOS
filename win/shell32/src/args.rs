//! CommandLineToArgvW.
//!
//! Compared with Windows 11 on every string of up to eight characters of
//! `a`, space, tab, quote and backslash. The first argument has rules of its
//! own: in quotes it goes to the next quote, whatever is before that (what
//! follows the quote is the second argument, with or without a space);
//! otherwise to the first character up to a space (a line that begins with a
//! space has an empty first argument), quotes and all. The others are split
//! as by the C runtime before 2008 (`opos_rtl::cmdline`): `""` within quotes
//! is a quote and ends them.
//!
//! An empty line gives the program's own path. A null one crashes Windows;
//! here it fails with ERROR_INVALID_PARAMETER.

use crate::sys::*;
use alloc::vec::Vec;
use opos_rtl::cmdline;
use opos_shelltext::{put, wide};

const QUOTE: u16 = b'"' as u16;
const SPACE: u16 = b' ' as u16;
const LMEM_FIXED: u32 = 0;

/// The arguments of `line`, which is not empty.
fn split_line(line: &[u16]) -> Vec<Vec<u16>> {
    let (first, rest) = match line {
        [QUOTE, inner @ ..] => {
            let end = inner.iter().position(|&c| c == QUOTE).unwrap_or(inner.len());
            (&inner[..end], inner.get(end + 1..))
        }
        _ => {
            let end = line.iter().position(|&c| c <= SPACE).unwrap_or(line.len());
            (&line[..end], line.get(end + 1..))
        }
    };
    let mut all = alloc::vec![first.to_vec()];
    // `split` takes the first word for the program's name: an empty one.
    let mut others = alloc::vec![SPACE];
    others.extend_from_slice(rest.unwrap_or(&[]));
    all.extend(cmdline::split(&others, false).into_iter().skip(1));
    all
}

/// The path of the program itself.
fn own_path() -> Vec<u16> {
    let mut buffer = alloc::vec![0u16; MAX_PATH];
    loop {
        // SAFETY: a buffer of the size given.
        let n = unsafe { GetModuleFileNameW(0, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
        if n < buffer.len() {
            buffer.truncate(n);
            return buffer;
        }
        buffer.resize(2 * n, 0);
    }
}

/// CommandLineToArgvW: the arguments and a null pointer, then the strings,
/// in one block that LocalFree frees.
///
/// # Safety
/// `line` is null or a NUL-terminated string; `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16 {
    if line.is_null() || count.is_null() {
        set_error(ERROR_INVALID_PARAMETER);
        return core::ptr::null_mut();
    }
    // SAFETY: the caller's string.
    let line = unsafe { wide(line) };
    let all = if line.is_empty() { alloc::vec![own_path()] } else { split_line(line) };
    let pointers = (all.len() + 1) * size_of::<usize>();
    let units: usize = all.iter().map(|a| a.len() + 1).sum();
    // SAFETY: the block holds the pointers and, after them, every string
    // with its NUL.
    unsafe {
        let block = LocalAlloc(LMEM_FIXED, pointers + 2 * units).cast::<*mut u16>();
        if block.is_null() {
            return block;
        }
        let mut at = block.byte_add(pointers).cast::<u16>();
        for (i, a) in all.iter().enumerate() {
            put(at, a);
            block.add(i).write(at);
            at = at.add(a.len() + 1);
        }
        block.add(all.len()).write(core::ptr::null_mut());
        count.write(all.len() as i32);
        block
    }
}
