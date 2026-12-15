//! getsockopt and setsockopt: Winsock's levels, names and lengths onto the
//! kernel's options (`opos_winabi::afd::OPT_*`). Measured by
//! `win/tests/c/sockopt.c`:
//!
//! * an unknown level, or one of the other protocol (IPPROTO_TCP on a
//!   UDP socket, IPPROTO_UDP on a TCP one), is WSAEINVAL; an unknown name,
//!   or one the socket's type does not have (SO_BROADCAST on TCP;
//!   SO_KEEPALIVE, SO_LINGER, SO_DONTLINGER, SO_ACCEPTCONN, SO_OOBINLINE on
//!   UDP), WSAENOPROTOOPT; so is setting SO_TYPE or SO_ACCEPTCONN;
//! * SO_KEEPALIVE, SO_DONTROUTE and TCP_NODELAY are BOOLEANs: one byte is
//!   read and written, and the length returned is 1;
//! * the BOOL options read with a length of 4 or more give 4 bytes; with 1
//!   to 3 they give that many bytes of the value and a length of 1; set
//!   with fewer than 4 bytes they take those bytes;
//! * the int options (and SO_LINGER) need 4 bytes: fewer is WSAEFAULT;
//! * SO_LINGER keeps l_onoff as given (5 reads back as 5); SO_DONTLINGER
//!   reads !l_onoff and sets l_onoff to its inverse, keeping l_linger;
//! * SO_RCVBUF and SO_SNDBUF keep any value (65536 at first); SO_ERROR can
//!   be set;
//! * IPV6_V6ONLY (`sock6.c`) is on at first and may be set only before
//!   the socket is bound (WSAEINVAL after); on UDP it is read as a
//!   BOOLEAN (one byte, length 1), on TCP as a BOOL; an AF_INET socket
//!   keeps it (1 at first, settable at any time) and nothing else.

use super::{abi, done, get, info, put, started, wsa, wsa_of};

const SOL_SOCKET: i32 = 0xFFFF;
const IPPROTO_IP: i32 = 0;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;
const IPPROTO_IPV6: i32 = 41;
const IPV6_V6ONLY: i32 = 27;

const SO_DEBUG: i32 = 0x1;
const SO_ACCEPTCONN: i32 = 0x2;
const SO_REUSEADDR: i32 = 0x4;
const SO_KEEPALIVE: i32 = 0x8;
const SO_DONTROUTE: i32 = 0x10;
const SO_BROADCAST: i32 = 0x20;
const SO_LINGER: i32 = 0x80;
const SO_OOBINLINE: i32 = 0x100;
const SO_DONTLINGER: i32 = !SO_LINGER;
const SO_EXCLUSIVEADDRUSE: i32 = !SO_REUSEADDR;
const SO_SNDBUF: i32 = 0x1001;
const SO_RCVBUF: i32 = 0x1002;
const SO_SNDTIMEO: i32 = 0x1005;
const SO_RCVTIMEO: i32 = 0x1006;
const SO_ERROR: i32 = 0x1007;
const SO_TYPE: i32 = 0x1008;
const SO_PROTOCOL_INFOA: i32 = 0x2004;
const SO_PROTOCOL_INFOW: i32 = 0x2005;
const SO_UPDATE_ACCEPT_CONTEXT: i32 = 0x700B;
const SO_CONNECT_TIME: i32 = 0x700C;
const SO_UPDATE_CONNECT_CONTEXT: i32 = 0x7010;
const TCP_NODELAY: i32 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// One byte.
    Boolean,
    /// A BOOL (int).
    Bool,
    Int,
    Linger,
    DontLinger,
    /// SO_TYPE: from the socket's kind.
    Type,
    /// SO_PROTOCOL_INFOA or W.
    ProtocolInfo(bool),
    /// SO_UPDATE_ACCEPT_CONTEXT, SO_UPDATE_CONNECT_CONTEXT: set only, the
    /// value (the listener, or none) not needed.
    Update,
}

/// Who has an option.
#[derive(Clone, Copy, PartialEq, Eq)]
enum For {
    Both,
    Tcp,
    Udp,
}

struct Opt {
    level: i32,
    name: i32,
    kind: Kind,
    /// The kernel's option (0: none).
    kernel: u32,
    of: For,
    settable: bool,
}

const fn o(level: i32, name: i32, kind: Kind, kernel: u32, of: For, settable: bool) -> Opt {
    Opt { level, name, kind, kernel, of, settable }
}

const OPTIONS: &[Opt] = &[
    o(SOL_SOCKET, SO_DEBUG, Kind::Bool, abi::OPT_DEBUG, For::Both, true),
    o(SOL_SOCKET, SO_ACCEPTCONN, Kind::Bool, abi::OPT_ACCEPTCONN, For::Tcp, false),
    o(SOL_SOCKET, SO_REUSEADDR, Kind::Bool, abi::OPT_REUSEADDR, For::Both, true),
    o(SOL_SOCKET, SO_KEEPALIVE, Kind::Boolean, abi::OPT_KEEPALIVE, For::Tcp, true),
    o(SOL_SOCKET, SO_DONTROUTE, Kind::Boolean, abi::OPT_DONTROUTE, For::Both, true),
    o(SOL_SOCKET, SO_BROADCAST, Kind::Bool, abi::OPT_BROADCAST, For::Udp, true),
    o(SOL_SOCKET, SO_LINGER, Kind::Linger, abi::OPT_LINGER, For::Tcp, true),
    o(SOL_SOCKET, SO_OOBINLINE, Kind::Bool, abi::OPT_OOBINLINE, For::Tcp, true),
    o(SOL_SOCKET, SO_DONTLINGER, Kind::DontLinger, abi::OPT_LINGER, For::Tcp, true),
    o(SOL_SOCKET, SO_EXCLUSIVEADDRUSE, Kind::Bool, abi::OPT_EXCLUSIVEADDRUSE, For::Both, true),
    o(SOL_SOCKET, SO_SNDBUF, Kind::Int, abi::OPT_SNDBUF, For::Both, true),
    o(SOL_SOCKET, SO_RCVBUF, Kind::Int, abi::OPT_RCVBUF, For::Both, true),
    o(SOL_SOCKET, SO_SNDTIMEO, Kind::Int, abi::OPT_SNDTIMEO, For::Both, true),
    o(SOL_SOCKET, SO_RCVTIMEO, Kind::Int, abi::OPT_RCVTIMEO, For::Both, true),
    o(SOL_SOCKET, SO_ERROR, Kind::Int, abi::OPT_ERROR, For::Both, true),
    o(SOL_SOCKET, SO_TYPE, Kind::Type, 0, For::Both, false),
    o(SOL_SOCKET, SO_PROTOCOL_INFOA, Kind::ProtocolInfo(false), 0, For::Both, false),
    o(SOL_SOCKET, SO_PROTOCOL_INFOW, Kind::ProtocolInfo(true), 0, For::Both, false),
    // mswsock's (piece 6): seconds connected (-1 if not), and the calls
    // that give a socket of AcceptEx or ConnectEx its names.
    o(SOL_SOCKET, SO_CONNECT_TIME, Kind::Int, abi::OPT_CONNECT_TIME, For::Tcp, false),
    o(SOL_SOCKET, SO_UPDATE_ACCEPT_CONTEXT, Kind::Update, abi::OPT_UPDATE_ACCEPT_CONTEXT, For::Tcp, true),
    o(SOL_SOCKET, SO_UPDATE_CONNECT_CONTEXT, Kind::Update, abi::OPT_UPDATE_CONNECT_CONTEXT, For::Tcp, true),
    o(IPPROTO_TCP, TCP_NODELAY, Kind::Boolean, abi::OPT_NODELAY, For::Tcp, true),
    o(IPPROTO_IPV6, IPV6_V6ONLY, Kind::Bool, abi::OPT_V6ONLY, For::Tcp, true),
    o(IPPROTO_IPV6, IPV6_V6ONLY, Kind::Boolean, abi::OPT_V6ONLY, For::Udp, true),
];

/// The option, or the error for it on a socket of `tcp`'s kind.
fn find(tcp: bool, level: i32, name: i32, set: bool) -> Result<&'static Opt, i32> {
    match level {
        SOL_SOCKET | IPPROTO_IP | IPPROTO_IPV6 => {}
        IPPROTO_TCP if tcp => {}
        IPPROTO_UDP if !tcp => {}
        _ => return Err(wsa::WSAEINVAL),
    }
    let of = |o: &Opt| match o.of {
        For::Both => true,
        For::Tcp => tcp,
        For::Udp => !tcp,
    };
    // The entry for the socket's type when the option has one per type.
    let opt = OPTIONS.iter().find(|x| x.level == level && x.name == name && of(x)).or_else(|| OPTIONS.iter().find(|x| x.level == level && x.name == name)).ok_or(wsa::WSAENOPROTOOPT)?;
    if !of(opt) || (set && !opt.settable) {
        return Err(wsa::WSAENOPROTOOPT);
    }
    Ok(opt)
}

/// WSAPROTOCOL_INFOA (372 bytes) or W (628), as Windows's TCP/IP
/// provider fills it for the socket; `listed` as WSAEnumProtocols and
/// WSADuplicateSocket fill it (measured: a UDP entry's message size is
/// 65527 there, and in an IPv6 socket's SO_PROTOCOL_INFO; 65467 in an
/// IPv4 one's).
pub(crate) fn protocol_info(tcp: bool, v6: bool, wide: bool, out: &mut [u8; 628], listed: bool) -> usize {
    let put = |out: &mut [u8; 628], at: usize, v: u32| out[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // XP1_*: TCP is connection-oriented and graceful; UDP connectionless,
    // with broadcast and multipoint.
    put(out, 0, if tcp { 0x0002_0066 } else { 0x0002_0609 });
    // PFL_MATCHES_PROTOCOL_ZERO.
    put(out, 16, 8);
    // The provider: MSAFD Tcpip, {e70f1aa0-ab8b-11cf-8ca3-00805f48a192}
    // over IPv4, {f9eab0c0-26d4-11d0-bbbf-00aa006c34e4} over IPv6
    // (measured, `sockioctl.c`).
    out[20..36].copy_from_slice(if v6 {
        &[0xC0, 0xB0, 0xEA, 0xF9, 0xD4, 0x26, 0xD0, 0x11, 0xBB, 0xBF, 0x00, 0xAA, 0x00, 0x6C, 0x34, 0xE4]
    } else {
        &[0xA0, 0x1A, 0x0F, 0xE7, 0x8B, 0xAB, 0xCF, 0x11, 0x8C, 0xA3, 0x00, 0x80, 0x5F, 0x48, 0xA1, 0x92]
    });
    put(out, 36, if tcp { 1001 } else { 1002 });
    put(out, 40, 1);
    put(out, 72, 2);
    // iAddressFamily, iMaxSockAddr, iMinSockAddr.
    put(out, 76, if v6 { 23 } else { 2 });
    put(out, 80, if v6 { 28 } else { 16 });
    put(out, 84, if v6 { 28 } else { 16 });
    put(out, 88, if tcp { 1 } else { 2 });
    put(out, 92, if tcp { 6 } else { 17 });
    put(out, 108, if tcp { 0 } else if listed || v6 { 65527 } else { 65467 });
    let name: &[u8] = match (tcp, v6) {
        (true, false) => b"MSAFD Tcpip [TCP/IP]",
        (false, false) => b"MSAFD Tcpip [UDP/IP]",
        (true, true) => b"MSAFD Tcpip [TCP/IPv6]",
        (false, true) => b"MSAFD Tcpip [UDP/IPv6]",
    };
    for (k, &c) in name.iter().enumerate() {
        if wide {
            out[116 + 2 * k] = c;
        } else {
            out[116 + k] = c;
        }
    }
    if wide { 628 } else { 372 }
}

fn get_opt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> Result<i32, i32> {
    started()?;
    let i = info(s)?;
    if val.is_null() || len.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    let tcp = i.kind == abi::SOCK_STREAM;
    let opt = find(tcp, level, name, false)?;
    // SAFETY: the caller's length.
    let have = unsafe { *len };
    let write = |bytes: &[u8], n: usize, reported: i32| {
        // SAFETY: the caller's buffer of `have` bytes (n <= have).
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), val, n);
            *len = reported;
        }
    };
    // Measured: an int read into a longer buffer clears all of it first.
    let clear = || {
        // SAFETY: the caller's buffer of `have` bytes.
        unsafe { core::ptr::write_bytes(val, 0, have as usize) };
    };
    match opt.kind {
        Kind::Boolean => {
            if have < 1 {
                return Err(wsa::WSAEFAULT);
            }
            let v = get(s, opt.kernel).map_err(wsa_of)?;
            write(&[u8::from(v != 0)], 1, 1);
        }
        Kind::Bool | Kind::DontLinger => {
            if have < 1 {
                return Err(wsa::WSAEFAULT);
            }
            let v = get(s, opt.kernel).map_err(wsa_of)?;
            let v = if opt.kind == Kind::DontLinger { i32::from(v & 0xFFFF == 0) } else { i32::from(v != 0) };
            if have >= 4 {
                clear();
                write(&v.to_le_bytes(), 4, 4);
            } else {
                write(&v.to_le_bytes(), have as usize, 1);
            }
        }
        Kind::Int | Kind::Linger | Kind::Type => {
            if have < 4 {
                return Err(wsa::WSAEFAULT);
            }
            let v = if opt.kind == Kind::Type { i.kind } else { get(s, opt.kernel).map_err(wsa_of)? };
            clear();
            write(&v.to_le_bytes(), 4, 4);
        }
        Kind::ProtocolInfo(wide) => {
            let mut b = [0u8; 628];
            let n = protocol_info(tcp, i.family == abi::AF_INET6, wide, &mut b, false);
            if (have as usize) < n || have < 0 {
                return Err(wsa::WSAEFAULT);
            }
            write(&b[..n], n, n as i32);
        }
        Kind::Update => return Err(wsa::WSAENOPROTOOPT),
    }
    Ok(0)
}

fn set_opt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> Result<i32, i32> {
    started()?;
    let i = info(s)?;
    if level == SOL_SOCKET && matches!(name, SO_UPDATE_ACCEPT_CONTEXT | SO_UPDATE_CONNECT_CONTEXT) {
        // Measured: SO_UPDATE_CONNECT_CONTEXT takes no value.
        let opt = find(i.kind == abi::SOCK_STREAM, level, name, true)?;
        put(s, opt.kernel, 1).map_err(wsa_of)?;
        return Ok(0);
    }
    if val.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    let opt = find(i.kind == abi::SOCK_STREAM, level, name, true)?;
    // The first `n` bytes of the value, little-endian.
    let bytes = |n: usize| -> i32 {
        let mut b = [0u8; 4];
        // SAFETY: the caller's value of `len` bytes (n <= len).
        unsafe { core::ptr::copy_nonoverlapping(val, b.as_mut_ptr(), n) };
        i32::from_le_bytes(b)
    };
    let value = match opt.kind {
        Kind::Boolean => {
            if len < 1 {
                return Err(wsa::WSAEFAULT);
            }
            i32::from(bytes(1) & 0xFF != 0)
        }
        Kind::Bool => {
            if len < 1 {
                return Err(wsa::WSAEFAULT);
            }
            i32::from(bytes((len as usize).min(4)) != 0)
        }
        Kind::Int | Kind::Linger => {
            if len < 4 {
                return Err(wsa::WSAEFAULT);
            }
            bytes(4)
        }
        Kind::DontLinger => {
            if len < 1 {
                return Err(wsa::WSAEFAULT);
            }
            let on = bytes((len as usize).min(4)) != 0;
            let old = get(s, abi::OPT_LINGER).map_err(wsa_of)? as u32;
            ((old & 0xFFFF_0000) | u32::from(!on)) as i32
        }
        Kind::Type | Kind::ProtocolInfo(_) | Kind::Update => return Err(wsa::WSAENOPROTOOPT),
    };
    put(s, opt.kernel, value).map_err(wsa_of)?;
    Ok(0)
}

/// # Safety
/// `val` and `len` are NULL or writable (`val` for `*len` bytes).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn getsockopt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> i32 {
    done(get_opt(s, level, name, val, len))
}

/// # Safety
/// `val` is NULL or readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn setsockopt(s: usize, level: i32, name: i32, val: *const u8, len: i32) -> i32 {
    done(set_opt(s, level, name, val, len))
}
