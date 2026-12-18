//! WSAIoctl, WSADuplicateSocket and WSAEnumProtocols (Phase 6 piece 6).
//! Measured by `win/tests/c/sockioctl.c`:
//!
//! * SIO_GET_EXTENSION_FUNCTION_POINTER gives functions of mswsock.dll
//!   (not its exports of the same name: those are other entry points;
//!   ConnectEx, DisconnectEx, WSARecvMsg and WSASendMsg are not exported
//!   by name), on a socket of either type; an unknown GUID is WSAEINVAL,
//!   an input under 16 bytes, an output under 8 or none WSAEFAULT;
//! * SIO_KEEPALIVE_VALS turns SO_KEEPALIVE on or off with its times; on a
//!   datagram socket it is WSAEOPNOTSUPP; with an OVERLAPPED it is done at
//!   once and the event set;
//! * FIONBIO, FIONREAD and SIOCATMARK as ioctlsocket, with WSAEFAULT for
//!   a value too small or missing; FIONREAD and SIOCATMARK return 4 bytes;
//! * SIO_BASE_HANDLE (and the BSP handles) give the socket itself;
//! * SIO_ADDRESS_LIST_SORT puts an IPv6 socket's list of SOCKADDR_IN6s in
//!   RFC 6724's order (IPv4-mapped ones as IPv4); on an IPv4 socket, or
//!   for an empty list, an AF_INET entry or a buffer shorter than the
//!   list, it is WSAEINVAL; an unknown code WSAEOPNOTSUPP;
//! * WSADuplicateSocket fills the protocol's WSAPROTOCOL_INFO with a
//!   handle duplicated into the process (dwProviderReserved), which
//!   WSASocket(FROM_PROTOCOL_INFO) takes up; a process that does not
//!   exist is WSAEINVAL, no WSAPROTOCOL_INFO WSAEFAULT;
//! * WSAEnumProtocols lists the TCP/IP provider's TCP and UDP entries,
//!   over IPv4 then IPv6
//!   (Windows also lists layered providers' entries; OpOS has none): a
//!   buffer too small is WSAENOBUFS with the size needed, no size
//!   WSAEFAULT, protocols it has none of 0 entries.

use super::overlapped::{Issued, Overlapped, issue};
use super::{CloseHandle, DuplicateHandle, GetCurrentProcess, GetCurrentThread, GetProcAddress, LoadLibraryW, NtQueueApcThread, OpenProcess, SetEvent, Wait, abi, done, get, info, opts, put, started, wsa, wsa_of};
extern crate alloc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicUsize, Ordering};

const SIO_GET_EXTENSION_FUNCTION_POINTER: u32 = 0xC800_0006;
const SIO_KEEPALIVE_VALS: u32 = 0x9800_0004;
const SIO_ADDRESS_LIST_SORT: u32 = 0xC800_0019;
const SIO_BSP_HANDLE: u32 = 0x4800_001B;
const SIO_BSP_HANDLE_SELECT: u32 = 0x4800_001C;
const SIO_BSP_HANDLE_POLL: u32 = 0x4800_001D;
const SIO_BASE_HANDLE: u32 = 0x4800_0022;
const FIONBIO: u32 = 0x8004_667E;
const FIONREAD: u32 = 0x4004_667F;
const SIOCATMARK: u32 = 0x4004_7307;

/// The extension functions: GUID and mswsock's ordinal for it (its
/// NONAME exports, see win/mswsock/build.rs).
const EXTENSIONS: &[([u8; 16], u16)] = &[
    // WSAID_ACCEPTEX {b5367df1-cbac-11cf-95ca-00805f48a192}
    (guid(0xb536_7df1, 0xcbac, 0x11cf, [0x95, 0xca, 0x00, 0x80, 0x5f, 0x48, 0xa1, 0x92]), 501),
    // WSAID_CONNECTEX {25a207b9-ddf3-4660-8ee9-76e58c74063e}
    (guid(0x25a2_07b9, 0xddf3, 0x4660, [0x8e, 0xe9, 0x76, 0xe5, 0x8c, 0x74, 0x06, 0x3e]), 502),
    // WSAID_DISCONNECTEX {7fda2e11-8630-436f-a031-f536a6eec157}
    (guid(0x7fda_2e11, 0x8630, 0x436f, [0xa0, 0x31, 0xf5, 0x36, 0xa6, 0xee, 0xc1, 0x57]), 503),
    // WSAID_GETACCEPTEXSOCKADDRS {b5367df2-cbac-11cf-95ca-00805f48a192}
    (guid(0xb536_7df2, 0xcbac, 0x11cf, [0x95, 0xca, 0x00, 0x80, 0x5f, 0x48, 0xa1, 0x92]), 504),
    // WSAID_TRANSMITFILE {b5367df0-cbac-11cf-95ca-00805f48a192}
    (guid(0xb536_7df0, 0xcbac, 0x11cf, [0x95, 0xca, 0x00, 0x80, 0x5f, 0x48, 0xa1, 0x92]), 505),
    // WSAID_WSARECVMSG {f689d7c8-6f1f-436b-8a53-e54fe351c322}
    (guid(0xf689_d7c8, 0x6f1f, 0x436b, [0x8a, 0x53, 0xe5, 0x4f, 0xe3, 0x51, 0xc3, 0x22]), 506),
    // WSAID_WSASENDMSG {a441e712-754f-43ca-84a7-0dee44cf606d}
    (guid(0xa441_e712, 0x754f, 0x43ca, [0x84, 0xa7, 0x0d, 0xee, 0x44, 0xcf, 0x60, 0x6d]), 507),
];

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let a = d1.to_le_bytes();
    let b = d2.to_le_bytes();
    let c = d3.to_le_bytes();
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]]
}

/// mswsock.dll, once loaded.
static MSWSOCK: AtomicUsize = AtomicUsize::new(0);

fn mswsock() -> Result<usize, i32> {
    let m = MSWSOCK.load(Ordering::Acquire);
    if m != 0 {
        return Ok(m);
    }
    let name: [u16; 12] = [b'm' as u16, b's' as u16, b'w' as u16, b's' as u16, b'o' as u16, b'c' as u16, b'k' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0];
    // SAFETY: a NUL-terminated name.
    let m = unsafe { LoadLibraryW(name.as_ptr()) };
    if m == 0 {
        return Err(wsa::WSAEINVAL);
    }
    MSWSOCK.store(m, Ordering::Release);
    Ok(m)
}

/// The control's input as a slice (none if NULL).
///
/// # Safety
/// `p` is NULL or readable for `n` bytes.
unsafe fn input<'a>(p: *const u8, n: u32) -> &'a [u8] {
    // SAFETY: as the caller says.
    if p.is_null() { &[] } else { unsafe { core::slice::from_raw_parts(p, n as usize) } }
}

/// Writes `v` into the caller's output of `len` bytes (WSAEFAULT if it
/// does not fit); the bytes returned.
///
/// # Safety
/// `out` is NULL or writable for `len` bytes.
unsafe fn output(out: *mut u8, len: u32, v: &[u8]) -> Result<u32, i32> {
    if out.is_null() || (len as usize) < v.len() {
        return Err(wsa::WSAEFAULT);
    }
    // SAFETY: as the caller says.
    unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
    Ok(v.len() as u32)
}

/// A control done in the call, reported through the caller's OVERLAPPED
/// too: its status block and its event, or with a completion routine
/// (measured: the event is then left alone, the status block says 0
/// bytes) the routine, queued to the thread.
///
/// # Safety
/// `ov` is NULL or the caller's OVERLAPPED; `routine` 0 or the caller's
/// completion routine.
unsafe fn completed(ov: *mut Overlapped, n: u32, routine: usize) {
    if ov.is_null() {
        return;
    }
    // SAFETY: the caller's OVERLAPPED and routine; the APC calls the
    // routine with the status block as the OVERLAPPED.
    unsafe {
        (*ov).internal = 0;
        if routine != 0 {
            (*ov).internal_high = 0;
            NtQueueApcThread(GetCurrentThread(), super::overlapped::completion as *const () as usize, routine, ov as usize, 0);
            return;
        }
        (*ov).internal_high = u64::from(n);
        let e = (*ov).event & !1;
        if e != 0 {
            SetEvent(e);
        }
    }
}

/// SIO_ADDRESS_LIST_SORT: the SOCKET_ADDRESS_LIST in `inb` (a count, then
/// at offset 8 entries of a SOCKADDR pointer and its length, 16 bytes
/// each) written to `out` in RFC 6724's order; the bytes of the list.
/// Measured: only an IPv6 socket sorts, and only a list of one or more
/// SOCKADDR_IN6s; anything else (an IPv4 socket, an empty list, an
/// AF_INET entry, an input or output shorter than the list) is
/// WSAEINVAL. The output may be the input.
///
/// # Safety
/// `out` is NULL or writable for `out_len` bytes; the list's pointers are
/// the caller's.
unsafe fn sort_list(family: i32, inb: &[u8], out: *mut u8, out_len: u32) -> Result<u32, i32> {
    if family != abi::AF_INET6 || inb.len() < 4 {
        return Err(wsa::WSAEINVAL);
    }
    let count = i32::from_le_bytes([inb[0], inb[1], inb[2], inb[3]]);
    let need = usize::try_from(count).ok().filter(|&c| c > 0 && c <= 4096).map(|c| 8 + 16 * c).ok_or(wsa::WSAEINVAL)?;
    if inb.len() < need || out.is_null() || (out_len as usize) < need {
        return Err(wsa::WSAEINVAL);
    }
    let mut entries = Vec::new();
    let mut addrs = Vec::new();
    for k in 0..count as usize {
        let e: [u8; 16] = inb[8 + 16 * k..24 + 16 * k].try_into().unwrap_or([0; 16]);
        let p = u64::from_le_bytes(e[..8].try_into().unwrap_or([0; 8])) as *const u8;
        let len = i32::from_le_bytes(e[8..12].try_into().unwrap_or([0; 4]));
        if p.is_null() || len < 28 {
            return Err(wsa::WSAEINVAL);
        }
        // SAFETY: the caller's SOCKADDR of `len` (at least 28) bytes.
        let sa = unsafe { core::slice::from_raw_parts(p, 28) };
        if u16::from_le_bytes([sa[0], sa[1]]) != abi::AF_INET6 as u16 {
            return Err(wsa::WSAEINVAL);
        }
        entries.push(e);
        addrs.push(<[u8; 16]>::try_from(&sa[8..24]).unwrap_or([0; 16]));
    }
    let order = super::resolver::rfc6724_order(&addrs);
    // SAFETY: `out` is writable for `need` bytes (checked); the input was
    // copied, so it may be the same buffer.
    unsafe {
        core::ptr::copy_nonoverlapping(count.to_le_bytes().as_ptr(), out, 4);
        for (k, &from) in order.iter().enumerate() {
            core::ptr::copy_nonoverlapping(entries[from].as_ptr(), out.add(8 + 16 * k), 16);
        }
    }
    Ok(need as u32)
}

/// # Safety
/// The buffers are NULL or valid for their lengths; `returned` NULL or
/// writable; `ov` NULL or the caller's OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAIoctl(s: usize, code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32, returned: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    done((|| {
        started()?;
        let i = info(s)?;
        // SAFETY: the caller's input.
        let inb = unsafe { input(inp, in_len) };
        let n = match code {
            SIO_GET_EXTENSION_FUNCTION_POINTER => {
                if inb.len() < 16 || out.is_null() || out_len < 8 {
                    return Err(wsa::WSAEFAULT);
                }
                let ordinal = EXTENSIONS.iter().find(|(g, _)| g[..] == inb[..16]).map(|&(_, o)| o).ok_or(wsa::WSAEINVAL)?;
                // SAFETY: an ordinal of mswsock's.
                let f = unsafe { GetProcAddress(mswsock()?, ordinal as usize as *const u8) };
                if f == 0 {
                    return Err(wsa::WSAEINVAL);
                }
                // SAFETY: the caller's output.
                unsafe { output(out, out_len, &(f as u64).to_le_bytes())? }
            }
            SIO_KEEPALIVE_VALS => {
                if inb.len() < 12 {
                    return Err(wsa::WSAEFAULT);
                }
                if i.kind != abi::SOCK_STREAM {
                    return Err(wsa::WSAEOPNOTSUPP);
                }
                // SAFETY: our input; the caller's OVERLAPPED.
                match unsafe { issue(s, abi::KEEPALIVE_VALS, inb.as_ptr(), 12, core::ptr::null_mut(), 0, ov, routine, Wait::Forever)? } {
                    Issued::Done(..) => 0,
                    Issued::Pending => return Err(wsa::WSA_IO_PENDING),
                }
            }
            FIONBIO => {
                if inb.len() < 4 {
                    return Err(wsa::WSAEFAULT);
                }
                let on = u32::from_le_bytes([inb[0], inb[1], inb[2], inb[3]]) != 0;
                put(s, abi::OPT_NONBLOCKING, i32::from(on)).map_err(wsa_of)?;
                0
            }
            FIONREAD | SIOCATMARK => {
                if out.is_null() || out_len < 4 {
                    return Err(wsa::WSAEFAULT);
                }
                let v = get(s, if code == FIONREAD { abi::OPT_READABLE } else { abi::OPT_ATMARK }).map_err(wsa_of)?;
                // SAFETY: the caller's output.
                unsafe { output(out, out_len, &(v as u32).to_le_bytes())? }
            }
            SIO_BASE_HANDLE | SIO_BSP_HANDLE | SIO_BSP_HANDLE_SELECT | SIO_BSP_HANDLE_POLL => {
                // SAFETY: the caller's output.
                unsafe { output(out, out_len, &(s as u64).to_le_bytes())? }
            }
            // SAFETY: the caller's buffers.
            SIO_ADDRESS_LIST_SORT => unsafe { sort_list(i.family, inb, out, out_len)? },
            _ => return Err(wsa::WSAEOPNOTSUPP),
        };
        if !returned.is_null() {
            // SAFETY: the caller's count.
            unsafe { returned.write(n) };
        }
        if code != SIO_KEEPALIVE_VALS {
            // SAFETY: the caller's OVERLAPPED.
            unsafe { completed(ov, n, routine) };
        }
        Ok(0)
    })())
}

// ---------------------------------------------------------- protocols ----

const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;

/// WSADuplicateSocket: the handle duplicated into `pid`, in the socket's
/// WSAPROTOCOL_INFO.
fn duplicate(s: usize, pid: u32, out: *mut u8, wide: bool) -> Result<i32, i32> {
    started()?;
    if out.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    let i = info(s)?;
    const PROCESS_DUP_HANDLE: u32 = 0x40;
    const DUPLICATE_SAME_ACCESS: u32 = 2;
    // SAFETY: plain calls.
    let target = unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, pid) };
    if target == 0 {
        return Err(wsa::WSAEINVAL);
    }
    let mut h = 0usize;
    // SAFETY: our handles.
    let ok = unsafe { DuplicateHandle(GetCurrentProcess(), s, target, &mut h, 0, 0, DUPLICATE_SAME_ACCESS) };
    // SAFETY: our handle to the process.
    unsafe { CloseHandle(target) };
    if ok == 0 {
        return Err(wsa::WSAEINVAL);
    }
    let mut b = [0u8; 628];
    let n = opts::protocol_info(i.kind == abi::SOCK_STREAM, i.family == abi::AF_INET6, wide, &mut b, true);
    b[112..116].copy_from_slice(&(h as u32).to_le_bytes());
    // SAFETY: the caller's WSAPROTOCOL_INFO.
    unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), out, n) };
    Ok(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn WSADuplicateSocketW(s: usize, pid: u32, info: *mut u8) -> i32 {
    done(duplicate(s, pid, info, true))
}

#[unsafe(no_mangle)]
pub extern "system" fn WSADuplicateSocketA(s: usize, pid: u32, info: *mut u8) -> i32 {
    done(duplicate(s, pid, info, false))
}

/// WSAEnumProtocols: the entries for the protocols listed (a
/// zero-terminated list; NULL for all).
///
/// # Safety
/// `protocols` is NULL or a zero-terminated list; `buf` NULL or writable
/// for `*len` bytes; `len` NULL or writable.
unsafe fn enumerate(protocols: *const i32, buf: *mut u8, len: *mut u32, wide: bool) -> Result<i32, i32> {
    started()?;
    if len.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    let wanted = |p: i32| {
        if protocols.is_null() {
            return true;
        }
        let mut k = 0;
        loop {
            // SAFETY: the caller's list, ended by 0.
            let v = unsafe { protocols.add(k).read() };
            if v == 0 {
                return false;
            }
            if v == p {
                return true;
            }
            k += 1;
        }
    };
    // The base provider's entries, in Windows's order: TCP and UDP over
    // IPv4, then over IPv6.
    const ENTRIES: [(i32, bool); 4] = [(IPPROTO_TCP, false), (IPPROTO_UDP, false), (IPPROTO_TCP, true), (IPPROTO_UDP, true)];
    let mut list = [false; 4];
    let mut count = 0;
    for (k, (p, _)) in ENTRIES.into_iter().enumerate() {
        if wanted(p) {
            list[k] = true;
            count += 1;
        }
    }
    let size = if wide { 628 } else { 372 };
    let need = (count * size) as u32;
    // SAFETY: the caller's length.
    if buf.is_null() || unsafe { len.read() } < need {
        // SAFETY: as above.
        unsafe { len.write(need) };
        return Err(wsa::WSAENOBUFS);
    }
    let mut at = 0;
    for (k, &on) in list.iter().enumerate() {
        if on {
            let mut b = [0u8; 628];
            opts::protocol_info(ENTRIES[k].0 == IPPROTO_TCP, ENTRIES[k].1, wide, &mut b, true);
            // SAFETY: the caller's buffer of at least `need` bytes.
            unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), buf.add(at), size) };
            at += size;
        }
    }
    Ok(count as i32)
}

/// # Safety
/// As for [`enumerate`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAEnumProtocolsW(protocols: *const i32, buf: *mut u8, len: *mut u32) -> i32 {
    // SAFETY: as the caller says.
    done(unsafe { enumerate(protocols, buf, len, true) })
}

/// # Safety
/// As for [`enumerate`].
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAEnumProtocolsA(protocols: *const i32, buf: *mut u8, len: *mut u32) -> i32 {
    // SAFETY: as the caller says.
    done(unsafe { enumerate(protocols, buf, len, false) })
}
