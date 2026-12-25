//! The question to `\Device\Gpu`: which program is in Game Mode (GAME).

use core::ptr;
use opos_winabi::gpu::{self as abi, Game};
use opos_winabi::plain::Plain;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn GetCurrentProcessId() -> u32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtClose(h: usize) -> i32;
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    security: usize,
    qos: usize,
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum: u16,
    buffer: *const u16,
}

/// The device's name, as the kernel takes it.
static DEVICE: [u16; abi::GPU.len()] = {
    let mut wide = [0; abi::GPU.len()];
    let mut i = 0;
    while i < wide.len() {
        wide[i] = abi::GPU.as_bytes()[i] as u16;
        i += 1;
    }
    wide
};

/// The process in Game Mode, if there is one. The device is opened for each
/// question: that is cheap, and leaves no handle in the program's table.
pub fn game() -> Option<u64> {
    let bytes = size_of_val(&DEVICE) as u16;
    let name = UnicodeString { length: bytes, maximum: bytes, buffer: DEVICE.as_ptr() };
    let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, security: 0, qos: 0 };
    let (mut handle, mut iosb) = (0, [0; 2]);
    // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
    // SAFETY: our structures, alive during the call.
    if unsafe { NtCreateFile(&mut handle, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, ptr::null(), 0) } < 0 {
        return None;
    }
    let mut game = Game::zeroed();
    let out = game.as_bytes_mut();
    // SAFETY: the handle just made, closed only here, and our buffer with its
    // length; the call is synchronous.
    let status = unsafe {
        let s = NtDeviceIoControlFile(handle, 0, 0, 0, &mut iosb, abi::GAME, ptr::null(), 0, out.as_mut_ptr(), out.len() as u32);
        NtClose(handle);
        s
    };
    (status >= 0 && game.process != 0).then_some(game.process)
}
