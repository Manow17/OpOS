//! comdlg32's file dialogs: OPENFILENAMEW and a plain Open.

use crate::dlg::DlgProc;
use crate::sys::wide;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

pub const OFN_OVERWRITEPROMPT: u32 = 0x2;
pub const OFN_HIDEREADONLY: u32 = 0x4;
pub const OFN_NOCHANGEDIR: u32 = 0x8;
pub const OFN_ENABLEHOOK: u32 = 0x20;
pub const OFN_ENABLETEMPLATEHANDLE: u32 = 0x80;
pub const OFN_PATHMUSTEXIST: u32 = 0x800;
pub const OFN_FILEMUSTEXIST: u32 = 0x1000;
pub const OFN_EXPLORER: u32 = 0x80000;

/// OPENFILENAMEW.
#[repr(C)]
pub struct Ofn {
    pub size: u32,
    pub owner: usize,
    pub instance: usize,
    pub filter: *const u16,
    pub custom_filter: *mut u16,
    pub max_cust_filter: u32,
    pub filter_index: u32,
    pub file: *mut u16,
    pub max_file: u32,
    pub file_title: *mut u16,
    pub max_file_title: u32,
    pub initial_dir: *const u16,
    pub title: *const u16,
    pub flags: u32,
    pub file_offset: u16,
    pub file_extension: u16,
    pub def_ext: *const u16,
    pub cust_data: isize,
    pub hook: Option<DlgProc>,
    pub template_name: *const u16,
    pub reserved_ptr: usize,
    pub reserved: u32,
    pub flags_ex: u32,
}

const _: () = assert!(size_of::<Ofn>() == 152);

#[link(name = "comdlg32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetOpenFileNameW(ofn: *mut Ofn) -> i32;
    pub fn GetSaveFileNameW(ofn: *mut Ofn) -> i32;
}

/// A filter list for OPENFILENAME: (description, patterns) pairs, each
/// string ended by a NUL and the list by another.
pub fn filter(types: &[(&str, &str)]) -> Vec<u16> {
    let mut f = Vec::new();
    for (name, patterns) in types {
        f.extend(name.encode_utf16());
        f.push(0);
        f.extend(patterns.encode_utf16());
        f.push(0);
    }
    f.push(0);
    f
}

/// The Open dialog (Explorer style) for a file that must exist, owned by
/// `owner`, starting in `folder` (else the current directory), offering
/// `types` (the first chosen). The current directory is left as it was.
/// None if the dialog was cancelled.
pub fn open_file(owner: usize, types: &[(&str, &str)], folder: Option<&str>) -> Option<String> {
    let filter = filter(types);
    let dir = folder.map(wide);
    let mut file = vec![0u16; 1024];
    let mut o = Ofn {
        size: size_of::<Ofn>() as u32,
        owner,
        instance: 0,
        filter: filter.as_ptr(),
        custom_filter: core::ptr::null_mut(),
        max_cust_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: core::ptr::null_mut(),
        max_file_title: 0,
        initial_dir: dir.as_ref().map_or(core::ptr::null(), |d| d.as_ptr()),
        title: core::ptr::null(),
        flags: OFN_HIDEREADONLY | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        file_offset: 0,
        file_extension: 0,
        def_ext: core::ptr::null(),
        cust_data: 0,
        hook: None,
        template_name: core::ptr::null(),
        reserved_ptr: 0,
        reserved: 0,
        flags_ex: 0,
    };
    // SAFETY: an OPENFILENAMEW whose buffers live through the call.
    if unsafe { GetOpenFileNameW(&mut o) } == 0 {
        return None;
    }
    let n = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(String::from_utf16_lossy(&file[..n]))
}
