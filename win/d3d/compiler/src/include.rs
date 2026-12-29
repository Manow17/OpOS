//! The files a source includes: from the program's own ID3DInclude, or from
//! the disk, beside the source.

use crate::files;
use alloc::ffi::CString;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_void;
use opos_d3d_abi::common::ID3DInclude;

/// D3D_COMPILE_STANDARD_FILE_INCLUDE.
const STANDARD: usize = 1;

pub enum Files {
    /// Every `#include` is an error.
    None,
    /// A folder's; `""` or with a separator at its end.
    Disk(String),
    Program(Own),
}

/// A program's, and the files it gave that nobody closed.
pub struct Own {
    from: *mut ID3DInclude,
    open: Vec<*const c_void>,
    /// A file had nothing in it.
    empty: bool,
}

impl Files {
    /// What a program handed over, for a source of this name.
    ///
    /// # Safety
    /// `from` is null, 1 or an ID3DInclude that lives as long as this.
    pub unsafe fn new(from: *mut ID3DInclude, source: &str) -> Files {
        match from.addr() {
            0 => Files::None,
            STANDARD => Files::Disk(source[..source.rfind(['/', '\\']).map_or(0, |at| at + 1)].into()),
            _ => Files::Program(Own { from, open: Vec::new(), empty: false }),
        }
    }

    /// A file; `around`: how many files the `#include` is in, not counting the
    /// source.
    pub fn read(&mut self, name: &str, local: bool, around: usize) -> Option<Vec<u8>> {
        match self {
            Files::None => None,
            Files::Disk(folder) => {
                let whole = name.starts_with(['/', '\\']) || name.as_bytes().get(1) == Some(&b':');
                let beside = if whole { None } else { files::read_text(&alloc::format!("{folder}{name}")).ok() };
                // Otherwise where the program is.
                beside.or_else(|| files::read_text(name).ok())
            }
            Files::Program(own) => own.read(name, local, around),
        }
    }

    /// Whether the program gave a file with nothing in it.
    pub fn had_empty(&self) -> bool {
        matches!(self, Files::Program(Own { empty: true, .. }))
    }
}

impl Own {
    fn read(&mut self, name: &str, local: bool, around: usize) -> Option<Vec<u8>> {
        // Those behind it came to their ends.
        self.close(around);
        let name = CString::new(name).ok()?;
        let parent = self.open.last().copied().unwrap_or_default();
        let (mut data, mut size) = (core::ptr::null(), 0);
        // SAFETY: by `new`, an object with this table.
        if unsafe { ((*(*self.from).table).Open)(self.from, u32::from(!local), name.as_ptr(), parent, &mut data, &mut size) } < 0 {
            return None;
        }
        self.open.push(data);
        self.empty |= size == 0;
        if data.is_null() {
            return Some(Vec::new());
        }
        // SAFETY: the program gave as many bytes, until they are closed.
        Some(unsafe { core::slice::from_raw_parts(data.cast(), size as usize) }.to_vec())
    }

    /// Closes all but the first `left`.
    fn close(&mut self, left: usize) {
        while self.open.len() > left {
            let data = self.open.pop().unwrap_or_default();
            // SAFETY: as in `read`; it gave these bytes.
            unsafe { ((*(*self.from).table).Close)(self.from, data) };
        }
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        self.close(0);
    }
}
