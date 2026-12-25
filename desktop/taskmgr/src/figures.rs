//! What the kernel tells of the GPUs (`\Device\Gpu`): which there are, and
//! what each does for a process or for all.
//!
//! The driver of the GPU's exit tests (`gpu/tests/apps`) includes this file.

use alloc::vec::Vec;
use opos_winabi::gpu::{self as abi, Adapter, Figures};
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const [usize; 6], iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: usize, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtClose(h: usize) -> i32;
}

pub const NONE: Figures = Figures { busy: [0; 3], memory: 0, jobs: 0, resets: 0 };

/// A handle on the GPU device.
pub struct Gpus(usize);

impl Gpus {
    pub fn open() -> Option<Gpus> {
        let path: Vec<u16> = abi::GPU.encode_utf16().collect();
        let bytes = path.len() * 2;
        // UNICODE_STRING, and OBJECT_ATTRIBUTES with OBJ_CASE_INSENSITIVE.
        let name = [bytes | bytes << 16, path.as_ptr() as usize];
        let attributes = [48, 0, name.as_ptr() as usize, 0x40, 0, 0];
        let (mut handle, mut iosb) = (0, [0; 2]);
        // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
        // SAFETY: our structures, alive during the call.
        let status = unsafe { NtCreateFile(&mut handle, 0xC010_0000, &attributes, &mut iosb, 0, 0, 3, 1, 0, 0, 0) };
        (status >= 0).then_some(Gpus(handle))
    }

    fn ask<O: Plain>(&self, code: u32, inp: &[u8]) -> Option<O> {
        let (mut out, mut iosb) = (O::zeroed(), [0; 2]);
        let room = out.as_bytes_mut();
        // SAFETY: our buffers, with their lengths.
        let status = unsafe { NtDeviceIoControlFile(self.0, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, room.as_mut_ptr(), room.len() as u32) };
        (status >= 0).then_some(out)
    }

    /// Real ones first; the software one is always there and last.
    pub fn adapters(&self) -> Vec<Adapter> {
        self.ask::<abi::Adapters>(abi::ADAPTERS, &[]).map_or(Vec::new(), |all| all.list.into_iter().take(all.count as usize).collect())
    }

    /// Of a process since it started; of all since the system did if
    /// `process` is 0.
    pub fn figures(&self, adapter: u32, process: u64) -> Figures {
        self.ask(abi::FIGURES, abi::AskFigures { adapter, reserved: 0, process }.as_bytes()).unwrap_or(NONE)
    }

    /// The process in Game Mode; 0: none. (The tests' driver does not ask.)
    #[allow(dead_code)]
    pub fn game(&self) -> u64 {
        self.ask::<abi::Game>(abi::GAME, &[]).map_or(0, |g| g.process)
    }
}

impl Drop for Gpus {
    fn drop(&mut self) {
        // SAFETY: our handle.
        unsafe { NtClose(self.0) };
    }
}
