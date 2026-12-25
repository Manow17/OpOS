//! CallNtPowerInformation: three of its levels, the others are invalid
//! parameters as those that Windows has not.
//!
//! Measured: input, or no buffer, is an invalid parameter for these levels;
//! a buffer may be larger than the answer.

use alloc::vec::Vec;

const STATUS_SUCCESS: i32 = 0;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000D_u32 as i32;
const STATUS_BUFFER_TOO_SMALL: i32 = 0xC000_0023_u32 as i32;

const SYSTEM_POWER_CAPABILITIES: i32 = 4;
const SYSTEM_BATTERY_STATE: i32 = 5;
const PROCESSOR_INFORMATION: i32 = 11;

/// Size of SYSTEM_POWER_CAPABILITIES.
const CAPABILITIES: usize = 76;
/// Size of SYSTEM_BATTERY_STATE.
const BATTERY: usize = 32;

/// SYSTEM_INFO.
#[repr(C)]
#[derive(Default)]
struct SystemInfo {
    kind: u32,
    page: u32,
    range: [usize; 2],
    mask: usize,
    processors: u32,
    rest: [u32; 3],
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetSystemInfo(info: *mut SystemInfo);
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
}

/// The machine has a power button and can be turned off; it cannot sleep.
fn capabilities() -> [u8; CAPABILITIES] {
    const POWER_BUTTON: usize = 0;
    const OFF: usize = 7;
    let mut c = [0; CAPABILITIES];
    c[POWER_BUTTON] = 1;
    c[OFF] = 1;
    c
}

/// On the mains, without a battery, as Windows says where it finds none.
fn battery() -> [u8; BATTERY] {
    const ON_LINE: usize = 0;
    let mut b = [0; BATTERY];
    b[ON_LINE] = 1;
    b
}

/// PROCESSOR_POWER_INFORMATION of every processor: its number, three clocks
/// in MHz, the deepest idle state and the present one. OpOS's performance
/// counter is the time-stamp counter, which runs at the nominal clock; it
/// neither changes nor limits the clock, and idles in the first state.
fn processors() -> Vec<u8> {
    let mut info = SystemInfo::default();
    let mut frequency = 0;
    // SAFETY: places for both answers.
    unsafe {
        GetSystemInfo(&mut info);
        QueryPerformanceFrequency(&mut frequency);
    }
    let clock = (frequency / 1_000_000) as u32;
    (0..info.processors).flat_map(|n| [n, clock, clock, clock, 1, 1]).flat_map(u32::to_le_bytes).collect()
}

/// # Safety
/// `to` is null or takes `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallNtPowerInformation(level: i32, input: *const u8, input_size: u32, to: *mut u8, size: u32) -> i32 {
    if !input.is_null() || input_size != 0 || to.is_null() {
        return STATUS_INVALID_PARAMETER;
    }
    let answer = match level {
        SYSTEM_POWER_CAPABILITIES => capabilities().to_vec(),
        SYSTEM_BATTERY_STATE => battery().to_vec(),
        PROCESSOR_INFORMATION => processors(),
        _ => return STATUS_INVALID_PARAMETER,
    };
    if (size as usize) < answer.len() {
        return STATUS_BUFFER_TOO_SMALL;
    }
    // SAFETY: the caller's buffer, which is large enough.
    unsafe { core::ptr::copy_nonoverlapping(answer.as_ptr(), to, answer.len()) };
    STATUS_SUCCESS
}

/// # Safety
/// `to` takes a SYSTEM_POWER_CAPABILITIES.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPwrCapabilities(to: *mut [u8; CAPABILITIES]) -> u8 {
    // SAFETY: the caller's place.
    unsafe { to.write(capabilities()) };
    1
}
