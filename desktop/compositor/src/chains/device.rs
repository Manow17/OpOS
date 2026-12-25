//! The compositor's side of `\Device\Gpu`: which picture is due (SHOWN),
//! its section (LOOK), what is no longer read (RELEASE), what the screen is
//! to show itself (SCAN), and where child windows show theirs (PLACES). The
//! kernel answers them to the display's owner.

use alloc::vec;
use alloc::vec::Vec;
use core::ptr;
use opos_winabi::gpu::{self as abi, AskChain, Look, NewHandle, Place, Places, Release, Scan, Shown};
use opos_winabi::plain::Plain;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    fn NtMapViewOfSection(section: usize, process: usize, base: *mut *mut u8, zero_bits: usize, commit: usize, offset: *const i64, size: *mut usize, inherit: u32, kind: u32, protect: u32) -> i32;
    fn NtUnmapViewOfSection(process: usize, base: *const u8) -> i32;
    fn NtClose(h: usize) -> i32;
}

const THIS_PROCESS: usize = usize::MAX;
const PAGE_READONLY: u32 = 2;
const VIEW_UNMAP: u32 = 2;
/// Bytes that PLACES's answer never needs more than: the most that one call
/// can return.
const MOST_ROOM: usize = 1 << 20;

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

/// A handle on the device.
pub struct Device(usize);

impl Device {
    pub fn open() -> Option<Device> {
        let path: Vec<u16> = abi::GPU.encode_utf16().collect();
        let bytes = (path.len() * 2) as u16;
        let name = UnicodeString { length: bytes, maximum: bytes, buffer: path.as_ptr() };
        let oa = ObjectAttributes { length: size_of::<ObjectAttributes>() as u32, root: 0, name: &name, attributes: 0x40, security: 0, qos: 0 };
        let (mut handle, mut iosb) = (0, [0; 2]);
        // GENERIC_READ | GENERIC_WRITE | SYNCHRONIZE, shared, FILE_OPEN.
        // SAFETY: our structures, alive during the call.
        let s = unsafe { NtCreateFile(&mut handle, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 1, 0, ptr::null(), 0) };
        (s >= 0).then_some(Device(handle))
    }

    fn control(&self, code: u32, inp: &[u8], out: &mut [u8]) -> bool {
        let mut iosb = [0; 2];
        // SAFETY: our buffers, with their lengths; the call is synchronous.
        unsafe { NtDeviceIoControlFile(self.0, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) >= 0 }
    }

    /// The picture `window` is to show; from now on the compositor has it.
    pub fn shown(&self, window: u64) -> Option<Shown> {
        let mut s = Shown::zeroed();
        (self.control(abi::SHOWN, AskChain { window }.as_bytes(), s.as_bytes_mut()) && s.chain != 0).then_some(s)
    }

    /// The compositor is done with a chain's pictures up to `serial`.
    pub fn release(&self, chain: u32, serial: u64) {
        // (It fails for a chain that is gone: nobody waits for it.)
        self.control(abi::RELEASE, Release { chain, reserved: 0, serial }.as_bytes(), &mut []);
    }

    /// The child windows whose chains show, each with the rectangles in which
    /// it is seen.
    pub fn places(&self) -> Vec<(Place, Vec<[i32; 4]>)> {
        let mut room = vec![0_u8; 1024];
        while !self.control(abi::PLACES, &[], &mut room) {
            if room.len() >= MOST_ROOM {
                return Vec::new();
            }
            room.resize(room.len() * 4, 0);
        }
        fn next<T: Plain>(from: &mut &[u8]) -> Option<T> {
            let (one, rest) = from.split_at_checked(size_of::<T>())?;
            *from = rest;
            T::from_bytes(one)
        }
        let from = &mut &room[..];
        let count = next::<Places>(from).map_or(0, |p| p.count);
        let places: Vec<Place> = (0..count).map_while(|_| next(from)).collect();
        places.into_iter().map(|p| (p, (0..p.count).map_while(|_| next(from)).collect())).collect()
    }

    /// The screen shows a picture itself from now on; false: it does not.
    pub fn scan(&self, how: &Scan) -> bool {
        self.control(abi::SCAN, how.as_bytes(), &mut [])
    }

    /// The section picture `buffer` of a chain lies in, mapped to be read.
    pub fn look(&self, chain: u32, buffer: u32) -> Option<View> {
        let mut new = NewHandle::zeroed();
        if !self.control(abi::LOOK, Look { chain, buffer }.as_bytes(), new.as_bytes_mut()) {
            return None;
        }
        let (mut base, mut size) = (ptr::null_mut(), new.size as usize);
        let section = new.handle as usize;
        // SAFETY: a new view at an address the kernel chooses.
        let s = unsafe { NtMapViewOfSection(section, THIS_PROCESS, &mut base, 0, 0, ptr::null(), &mut size, VIEW_UNMAP, 0, PAGE_READONLY) };
        if s < 0 {
            // SAFETY: ours, from the call above.
            unsafe { NtClose(section) };
            return None;
        }
        Some(View { section, base, size: new.size })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: ours, and closed only here.
        unsafe { NtClose(self.0) };
    }
}

/// A section mapped read-only, until this goes.
pub struct View {
    pub section: usize,
    pub base: *const u8,
    pub size: u64,
}

impl Drop for View {
    fn drop(&mut self) {
        // SAFETY: the view and the handle `look` made, used by nobody else.
        unsafe {
            NtUnmapViewOfSection(THIS_PROCESS, self.base);
            NtClose(self.section);
        }
    }
}
