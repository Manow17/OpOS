//! What iphlpapi uses from ntdll and kernel32, and the kernel's network
//! state through an AFD socket of its own.

use alloc::vec::Vec;
use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering};
use opos_winabi::afd::{self as abi, NetAddress, NetHeader, NetInterface, NetRoute, NetServer, NetSocket};
use opos_winabi::{peb as P, teb as T};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: *const u8, ea_len: u32) -> i32;
    pub fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
    pub fn NtClose(h: usize) -> i32;
    pub fn RtlAllocateHeap(heap: usize, flags: u32, size: usize) -> *mut u8;
    pub fn RtlFreeHeap(heap: usize, flags: u32, p: *mut u8) -> u8;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn SetLastError(e: u32);
    pub fn GetTickCount64() -> u64;
    pub fn CreateThread(sa: usize, stack: usize, start: unsafe extern "system" fn(usize) -> u32, param: usize, flags: u32, id: *mut u32) -> usize;
    pub fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    pub fn CreateEventW(sa: usize, manual: i32, set: i32, name: *const u16) -> usize;
    pub fn SetEvent(h: usize) -> i32;
    pub fn ResetEvent(h: usize) -> i32;
    pub fn SwitchToThread() -> i32;
    pub fn CloseHandle(h: usize) -> i32;
    pub fn QueueUserAPC(f: unsafe extern "system" fn(usize), thread: usize, data: usize) -> u32;
    pub fn DuplicateHandle(sp: usize, h: usize, tp: usize, out: *mut usize, access: u32, inherit: i32, options: u32) -> i32;
    pub fn GetCurrentProcess() -> usize;
    pub fn GetCurrentThread() -> usize;
    pub fn GetCurrentThreadId() -> u32;
}

/// OBJECT_ATTRIBUTES.
#[repr(C)]
pub struct ObjectAttributes {
    pub length: u32,
    pub root: usize,
    pub name: *const UnicodeString,
    pub attributes: u32,
    pub security: usize,
    pub qos: usize,
}

#[repr(C)]
pub struct UnicodeString {
    pub length: u16,
    pub maximum: u16,
    pub buffer: *const u16,
}

pub fn process_heap() -> usize {
    let teb: *const u8;
    // SAFETY: GS points at the TEB in user mode; the PEB pointer and the
    // process heap are fields there.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
        let peb = (teb.add(T::PEB) as *const *const u8).read();
        (peb.add(P::PROCESS_HEAP) as *const usize).read()
    }
}

/// A heap block for a program (FreeMibTable frees it).
pub fn heap_alloc(size: usize) -> *mut u8 {
    // SAFETY: a plain heap call; HEAP_ZERO_MEMORY.
    unsafe { RtlAllocateHeap(process_heap(), 8, size.max(1)) }
}

pub fn heap_free(p: *mut u8) {
    if !p.is_null() {
        // SAFETY: a block from `heap_alloc` (the caller's word).
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

/// The heap iphlpapi's Rust code comes from.
pub struct ProcessHeap;

// SAFETY: blocks come from the process heap, which is thread-safe; at most
// 16-byte alignment is asked for by this crate.
unsafe impl core::alloc::GlobalAlloc for ProcessHeap {
    unsafe fn alloc(&self, l: core::alloc::Layout) -> *mut u8 {
        // SAFETY: plain heap calls.
        unsafe { RtlAllocateHeap(process_heap(), 0, l.size()) }
    }
    unsafe fn dealloc(&self, p: *mut u8, _l: core::alloc::Layout) {
        // SAFETY: a block from `alloc`.
        unsafe { RtlFreeHeap(process_heap(), 0, p) };
    }
}

pub fn set_error(e: u32) {
    // SAFETY: a plain call.
    unsafe { SetLastError(e) };
}

// ------------------------------------------------------------ sockets ----

pub const AF_INET: i32 = 2;
pub const AF_INET6: i32 = 23;

/// A UDP socket of `family` (iphlpapi's own: never bound, so no table
/// lists it).
pub fn open_socket(family: i32) -> Option<usize> {
    let name = abi::EA_NAME;
    let mut ea = [0u8; 64];
    ea[5] = name.len() as u8;
    ea[6..8].copy_from_slice(&16u16.to_le_bytes());
    ea[8..8 + name.len()].copy_from_slice(name);
    let v = 9 + name.len();
    ea[v..v + 4].copy_from_slice(&family.to_le_bytes());
    ea[v + 4..v + 8].copy_from_slice(&abi::SOCK_DGRAM.to_le_bytes());
    ea[v + 8..v + 12].copy_from_slice(&abi::IPPROTO_UDP.to_le_bytes());
    let mut path = [0u16; 20];
    for (k, c) in abi::ENDPOINT.bytes().enumerate() {
        path[k] = u16::from(c);
    }
    let us = UnicodeString { length: 40, maximum: 40, buffer: path.as_ptr() };
    // OBJ_CASE_INSENSITIVE, not inherited.
    let oa = ObjectAttributes { length: 48, root: 0, name: &us, attributes: 0x40, security: 0, qos: 0 };
    let mut h = 0;
    let mut iosb = [0u64; 2];
    // SAFETY: our structures.
    let s = unsafe { NtCreateFile(&mut h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 3, 0, ea.as_ptr(), (v + 16) as u32) };
    (s >= 0).then_some(h)
}

pub fn close_socket(h: usize) {
    // SAFETY: our socket.
    unsafe {
        let mut iosb = [0u64; 2];
        NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, abi::CLOSE, core::ptr::null(), 0, core::ptr::null_mut(), 0);
        NtClose(h);
    }
}

/// The socket the state is read through, opened once.
static SOCKET: AtomicUsize = AtomicUsize::new(0);

fn socket() -> Option<usize> {
    let h = SOCKET.load(Ordering::Acquire);
    if h != 0 {
        return Some(h);
    }
    let h = open_socket(AF_INET)?;
    match SOCKET.compare_exchange(0, h, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => Some(h),
        Err(other) => {
            close_socket(h);
            Some(other)
        }
    }
}

/// A control code on `h` that completes in the call: (status, bytes).
pub fn control(h: usize, code: u32, inp: &[u8], out: &mut [u8]) -> (i32, usize) {
    let mut iosb = [0u64; 2];
    // SAFETY: our buffers; these codes complete in the call.
    let r = unsafe { NtDeviceIoControlFile(h, 0, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, out.as_mut_ptr(), out.len() as u32) };
    (r, iosb[1] as usize)
}

/// A code whose answer is a [`NetHeader`] and records, read whole
/// (growing the buffer until it fits).
fn read_all(code: u32) -> Option<Vec<u8>> {
    let h = socket()?;
    let mut size = 16 << 10;
    for _ in 0..8 {
        let mut b = alloc::vec![0u8; size];
        let (r, n) = control(h, code, &[], &mut b);
        if r < 0 || n < NetHeader::SIZE {
            return None;
        }
        let head = NetHeader::decode(&b);
        if head.needed as usize <= size {
            b.truncate(n);
            return Some(b);
        }
        size = head.needed as usize + 4096;
    }
    None
}

/// The stack's interfaces, addresses, routes and DNS servers.
pub struct State {
    pub interfaces: Vec<NetInterface>,
    pub addresses: Vec<NetAddress>,
    pub routes: Vec<NetRoute>,
    pub servers: Vec<NetServer>,
}

impl State {
    pub fn read() -> Option<State> {
        let b = read_all(abi::NET_STATE)?;
        let h = NetHeader::decode(&b);
        let mut at = NetHeader::SIZE;
        let mut take = |size: usize| {
            let r = b.get(at..at + size);
            at += size;
            r
        };
        let mut s = State { interfaces: Vec::new(), addresses: Vec::new(), routes: Vec::new(), servers: Vec::new() };
        for _ in 0..h.interfaces {
            s.interfaces.push(NetInterface::decode(take(NetInterface::SIZE)?));
        }
        for _ in 0..h.addresses {
            s.addresses.push(NetAddress::decode(take(NetAddress::SIZE)?));
        }
        for _ in 0..h.routes {
            s.routes.push(NetRoute::decode(take(NetRoute::SIZE)?));
        }
        for _ in 0..h.servers {
            s.servers.push(NetServer::decode(take(NetServer::SIZE)?));
        }
        Some(s)
    }

    pub fn by_index(&self, index: u32) -> Option<&NetInterface> {
        self.interfaces.iter().find(|i| i.index == index)
    }

    pub fn by_luid(&self, luid: u64) -> Option<&NetInterface> {
        self.interfaces.iter().find(|i| i.luid == luid)
    }
}

/// The stack's TCP and UDP sockets.
pub fn sockets() -> Option<Vec<NetSocket>> {
    let b = read_all(abi::NET_SOCKETS)?;
    let h = NetHeader::decode(&b);
    let mut out = Vec::new();
    for k in 0..h.sockets as usize {
        let at = NetHeader::SIZE + k * NetSocket::SIZE;
        out.push(NetSocket::decode(b.get(at..at + NetSocket::SIZE)?));
    }
    Some(out)
}

/// Waits up to `ms` for a change after `seen`; the change number now.
pub fn wait_change(seen: u64, ms: u32) -> Option<u64> {
    let h = socket()?;
    let mut inp = [0u8; 12];
    inp[..8].copy_from_slice(&seen.to_le_bytes());
    inp[8..].copy_from_slice(&ms.to_le_bytes());
    let mut out = [0u8; 8];
    let (r, _) = control(h, abi::NET_WAIT_CHANGE, &inp, &mut out);
    (r >= 0).then(|| u64::from_le_bytes(out))
}

/// The change number now.
pub fn change_now() -> u64 {
    read_all(abi::NET_SOCKETS).map_or(0, |b| NetHeader::decode(&b).change)
}

/// NET_CONFIGURE on interface `index`.
pub fn configure(index: u32) -> i32 {
    match socket() {
        Some(h) => control(h, abi::NET_CONFIGURE, &index.to_le_bytes(), &mut []).0,
        None => abi::status::INSUFFICIENT_RESOURCES,
    }
}

/// The host name, the primary DNS suffix and the resolver's servers.
pub fn resolver() -> Option<abi::ResolverInfo> {
    let h = socket()?;
    let mut b = [0u8; core::mem::size_of::<abi::ResolverInfo>()];
    let (r, _) = control(h, abi::RESOLVER, &[], &mut b);
    (r >= 0).then(|| abi::ResolverInfo::from_bytes(&b))
}
