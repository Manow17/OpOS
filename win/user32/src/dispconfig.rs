//! The display configuration (GetDisplayConfigBufferSizes,
//! QueryDisplayConfig, DisplayConfigGetDeviceInfo): one source, the desktop,
//! on one target, the screen, and the mode it is in.
//!
//! Measured on Windows 11 (win/tests/c/dispconfig.c): the target's mode
//! comes first, then the source's, then, for programs that know virtual
//! modes, the desktop image's, and the path's indices then share their words
//! with the desktop's; a topology is asked for with
//! QDC_DATABASE_CURRENT and only with it.
//!
//! The screen's timing beyond its size and rate is not known: it is given
//! without blanking. How the screen is connected is "other". The
//! configuration is changed with ChangeDisplaySettings only:
//! SetDisplayConfig and DisplayConfigSetDeviceInfo are not supported.

use crate::display::{self, MONITOR_INTERFACE};
use opos_winabi::gui::Mode;

const ERROR_SUCCESS: i32 = 0;
const ERROR_GEN_FAILURE: i32 = 31;
const ERROR_NOT_SUPPORTED: i32 = 50;
const ERROR_INVALID_PARAMETER: i32 = 87;
const ERROR_INSUFFICIENT_BUFFER: i32 = 122;

const QDC_ALL_PATHS: u32 = 1;
const QDC_ONLY_ACTIVE_PATHS: u32 = 2;
const QDC_DATABASE_CURRENT: u32 = 4;
const QDC_VIRTUAL_MODE_AWARE: u32 = 0x10;
const QDC_INCLUDE_HMD: u32 = 0x20;
const QDC_VIRTUAL_REFRESH_RATE_AWARE: u32 = 0x40;
const TOPOLOGY_INTERNAL: u32 = 1;

/// The adapter's LUID, the source's and the target's number.
const ADAPTER: [u32; 2] = [0x1_0000, 0];
const SOURCE: u32 = 0;
const TARGET: u32 = 0x100;
const ADAPTER_INTERFACE: &str = r"\\?\ROOT#OPOS_DISPLAY#0000#{5b45201d-f2f2-4f3b-85bb-30ff1f953599}";

/// DISPLAYCONFIG_OUTPUT_TECHNOLOGY_OTHER.
const OTHER: u32 = u32::MAX;
const IDENTITY: u32 = 1;
const PROGRESSIVE: u32 = 1;
const FORMAT_32BPP: u32 = 4;
/// D3DKMDT_VSS_OTHER.
const STANDARD_OTHER: u32 = 255;

/// DISPLAYCONFIG_PATH_INFO and DISPLAYCONFIG_MODE_INFO, in words.
type Path = [u32; 18];
type ModeInfo = [u32; 16];

/// How many modes a query with these flags gives; None: wrong flags.
fn modes_for(flags: u32) -> Option<usize> {
    let extra = QDC_VIRTUAL_MODE_AWARE | QDC_INCLUDE_HMD | QDC_VIRTUAL_REFRESH_RATE_AWARE;
    matches!(flags & !extra, QDC_ALL_PATHS | QDC_ONLY_ACTIVE_PATHS | QDC_DATABASE_CURRENT).then_some(if flags & QDC_VIRTUAL_MODE_AWARE != 0 { 3 } else { 2 })
}

/// DISPLAYCONFIG_VIDEO_SIGNAL_INFO of a mode.
fn signal(m: &Mode) -> [u32; 12] {
    let lines = u64::from(m.refresh_mhz) * u64::from(m.height);
    let pixels = lines * u64::from(m.width) / 1000;
    [
        pixels as u32,
        (pixels >> 32) as u32,
        lines as u32,
        1000,
        m.refresh_mhz,
        1000,
        m.width,
        m.height,
        m.width,
        m.height,
        STANDARD_OTHER,
        PROGRESSIVE,
    ]
}

fn mode_info(kind: u32, id: u32, what: &[u32]) -> ModeInfo {
    let mut o = [0; 16];
    o[..4].copy_from_slice(&[kind, id, ADAPTER[0], ADAPTER[1]]);
    o[4..4 + what.len()].copy_from_slice(what);
    o
}

fn path(m: &Mode, virtual_modes: bool) -> Path {
    const ACTIVE: u32 = 1;
    const IN_USE: u32 = 1;
    const SUPPORT_VIRTUAL_MODE: u32 = 8;
    // The source's mode is number 1, the target's 0, the desktop image's 2.
    // (With virtual modes the desktop's number, and for the source a group of
    // clones, here none, are the low halves.)
    let (source, target, flags) = if virtual_modes { (1 << 16 | 0xFFFF, 2, ACTIVE | SUPPORT_VIRTUAL_MODE) } else { (1, 0, ACTIVE) };
    [
        ADAPTER[0],
        ADAPTER[1],
        SOURCE,
        source,
        IN_USE,
        ADAPTER[0],
        ADAPTER[1],
        TARGET,
        target,
        OTHER,
        IDENTITY,
        IDENTITY,
        m.refresh_mhz,
        1000,
        PROGRESSIVE,
        1,
        IN_USE,
        flags,
    ]
}

/// # Safety
/// `paths` and `modes` are null or point at counts.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDisplayConfigBufferSizes(flags: u32, paths: *mut u32, modes: *mut u32) -> i32 {
    if paths.is_null() || modes.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    let n = modes_for(flags);
    // SAFETY: the caller's counts. (Of a failed call the first is cleared.)
    unsafe {
        *paths = u32::from(n.is_some());
        let Some(n) = n else { return ERROR_INVALID_PARAMETER };
        *modes = n as u32;
    }
    ERROR_SUCCESS
}

/// # Safety
/// The counts are null or say how much room `paths` and `modes` have;
/// `topology` is null or points at a DISPLAYCONFIG_TOPOLOGY_ID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn QueryDisplayConfig(flags: u32, path_count: *mut u32, paths: *mut Path, mode_count: *mut u32, modes: *mut ModeInfo, topology: *mut u32) -> i32 {
    let Some(n) = modes_for(flags) else { return ERROR_INVALID_PARAMETER };
    if path_count.is_null() || mode_count.is_null() || paths.is_null() || modes.is_null() || (flags & QDC_DATABASE_CURRENT != 0) == topology.is_null() {
        return ERROR_INVALID_PARAMETER;
    }
    // SAFETY: the caller's counts.
    let room = unsafe { (*path_count, *mode_count as usize) };
    if room.0 == 0 || room.1 == 0 {
        return ERROR_INVALID_PARAMETER;
    }
    if room.1 < n {
        return ERROR_INSUFFICIENT_BUFFER;
    }
    let Some(m) = display::current() else { return ERROR_GEN_FAILURE };
    let (w, h) = (m.width, m.height);
    let list = [
        mode_info(2, TARGET, &signal(&m)),
        mode_info(1, SOURCE, &[w, h, FORMAT_32BPP, 0, 0]),
        mode_info(3, TARGET, &[w, h, 0, 0, w, h, 0, 0, w, h]),
    ];
    // SAFETY: room for one path and `n` modes, as the counts say.
    unsafe {
        paths.write_unaligned(path(&m, n == 3));
        for (i, v) in list[..n].iter().enumerate() {
            modes.add(i).write_unaligned(*v);
        }
        *path_count = 1;
        *mode_count = n as u32;
        if !topology.is_null() {
            *topology = TOPOLOGY_INTERNAL;
        }
    }
    ERROR_SUCCESS
}

/// DISPLAYCONFIG_DEVICE_INFO_HEADER.
#[repr(C)]
pub struct Header {
    kind: u32,
    size: u32,
    adapter: [u32; 2],
    id: u32,
}

/// # Safety
/// `info` is null or points at a structure of the kind and size its header
/// says.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DisplayConfigGetDeviceInfo(info: *mut Header) -> i32 {
    const SOURCE_NAME: u32 = 1;
    const TARGET_NAME: u32 = 2;
    const PREFERRED_MODE: u32 = 3;
    const ADAPTER_NAME: u32 = 4;
    const BASE_TYPE: u32 = 6;
    const VIRTUAL_RESOLUTION: u32 = 7;
    const ADVANCED_COLOR: u32 = 9;
    const SDR_WHITE: u32 = 11;
    if info.is_null() {
        return ERROR_GEN_FAILURE;
    }
    // SAFETY: the caller's header.
    let h = unsafe { &*info };
    let size = match h.kind {
        SOURCE_NAME => 84,
        TARGET_NAME => 420,
        PREFERRED_MODE => 80,
        ADAPTER_NAME => 276,
        BASE_TYPE | VIRTUAL_RESOLUTION | SDR_WHITE => 24,
        ADVANCED_COLOR => 32,
        _ => return ERROR_INVALID_PARAMETER,
    };
    if (h.size as usize) < size {
        return ERROR_INVALID_PARAMETER;
    }
    let known = match h.kind {
        SOURCE_NAME => h.id == SOURCE,
        ADAPTER_NAME => true,
        _ => h.id == TARGET,
    };
    if h.adapter != ADAPTER || !known {
        return ERROR_GEN_FAILURE;
    }
    let mut b = [0u8; 420];
    let mut words = |at: usize, v: &[u32]| {
        for (i, v) in v.iter().enumerate() {
            b[at + 4 * i..][..4].copy_from_slice(&v.to_le_bytes());
        }
    };
    match h.kind {
        TARGET_NAME | BASE_TYPE => words(if h.kind == TARGET_NAME { 24 } else { 20 }, &[OTHER]),
        PREFERRED_MODE => {
            let Some(m) = display::preferred() else { return ERROR_GEN_FAILURE };
            words(20, &[m.width, m.height]);
            words(32, &signal(&m));
        }
        // RGB, 8 bits each: no advanced colour.
        ADVANCED_COLOR => words(28, &[8]),
        // 80 nits.
        SDR_WHITE => words(20, &[1000]),
        _ => {}
    }
    let (at, name) = match h.kind {
        SOURCE_NAME => (20, display::DEVICE),
        TARGET_NAME => (164, MONITOR_INTERFACE),
        ADAPTER_NAME => (20, ADAPTER_INTERFACE),
        _ => (0, ""),
    };
    for (i, c) in name.bytes().enumerate() {
        b[at + 2 * i] = c;
    }
    // SAFETY: the structure has `size` bytes, the header 20 of them.
    unsafe { info.cast::<u8>().add(20).copy_from_nonoverlapping(b[20..].as_ptr(), size - 20) };
    ERROR_SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn DisplayConfigSetDeviceInfo(_info: usize) -> i32 {
    ERROR_NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDisplayConfig(_path_count: u32, _paths: usize, _mode_count: u32, _modes: usize, _flags: u32) -> i32 {
    ERROR_NOT_SUPPORTED
}
