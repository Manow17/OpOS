//! WIN32_FIND_DATAW, which kernel32's FindFirstFileW and FindNextFileW
//! fill and OpOS's own DLLs (comdlg32) and programs (the File Manager,
//! opsh) read: one declaration, so that its layout is right everywhere.

/// FILETIME as Windows lays it out: two DWORDs, so 4-byte aligned. A `u64`
/// would be 8-byte aligned and add padding in front of it, moving every
/// later field (in WIN32_FIND_DATAW the name would start 4 bytes late and
/// lose its first two characters to a reader using Windows's layout).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileTime {
    pub low: u32,
    pub high: u32,
}

impl FileTime {
    pub const fn of(t: u64) -> FileTime {
        FileTime { low: t as u32, high: (t >> 32) as u32 }
    }

    pub const fn get(self) -> u64 {
        (self.high as u64) << 32 | self.low as u64
    }
}

/// WIN32_FIND_DATAW (592 bytes, the name at byte 44).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FindDataW {
    pub attributes: u32,
    pub creation: FileTime,
    pub access: FileTime,
    pub write: FileTime,
    pub size_high: u32,
    pub size_low: u32,
    pub reserved0: u32,
    pub reserved1: u32,
    pub name: [u16; 260],
    pub alternate: [u16; 14],
}

const _: () = assert!(core::mem::offset_of!(FindDataW, name) == 44 && core::mem::offset_of!(FindDataW, size_high) == 28 && size_of::<FindDataW>() == 592 && align_of::<FindDataW>() == 4);

impl FindDataW {
    pub const ZERO: FindDataW = FindDataW {
        attributes: 0,
        creation: FileTime { low: 0, high: 0 },
        access: FileTime { low: 0, high: 0 },
        write: FileTime { low: 0, high: 0 },
        size_high: 0,
        size_low: 0,
        reserved0: 0,
        reserved1: 0,
        name: [0; 260],
        alternate: [0; 14],
    };

    /// The name, up to its terminating NUL.
    pub fn name(&self) -> &[u16] {
        let n = self.name.iter().position(|&c| c == 0).unwrap_or(self.name.len());
        &self.name[..n]
    }

    /// The size in bytes.
    pub fn size(&self) -> u64 {
        u64::from(self.size_high) << 32 | u64::from(self.size_low)
    }
}
