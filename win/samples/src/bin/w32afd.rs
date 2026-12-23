//! Sockets' system calls with hostile arguments, for the kernel's
//! self-tests (which run it from the initrd and expect exit code 0;
//! otherwise it is the number of failed checks, each also printed). It
//! calls `NtCreateFile` and `NtDeviceIoControlFile` itself, as a hostile
//! program could, where ws2_32 never would:
//!
//! * the open packet: missing, short, misnamed, the wrong size, too long,
//!   at a kernel address, an unknown family, type, protocol or flag;
//! * every control code with buffers too short and too long, at kernel
//!   addresses and unmapped ones, with unknown options, flags, events and
//!   handles, and an unknown code;
//! * POLL with no entries, too many, lengths that disagree, another
//!   object's handle and a closed one;
//! * piece 6's codes (EVENT_SELECT, ENUM_EVENTS, ACCEPT_INTO, CONNECT_EX,
//!   DISCONNECT, KEEPALIVE_VALS) short, at kernel addresses, with
//!   handles of the wrong kind, lengths that overflow and sockets in the
//!   wrong state;
//! * piece 11's codes (NET_STATE, NET_SOCKETS, NET_ECHO, NET_WAIT_CHANGE,
//!   NET_CONFIGURE) short, at kernel and unmapped addresses, with echo
//!   data too long or at a kernel address, an unknown family, and the
//!   loopback or an unknown interface to configure;
//! * NtReadFile on a socket without an offset (Windows's
//!   ERROR_INVALID_PARAMETER for ReadFile without an OVERLAPPED);
//! * TCP, then UDP sockets until the buffers' charge runs out, then all
//!   closed and one more made;
//! * and, to show the calls work when the arguments are right, a
//!   connection on 127.0.0.1 through the same codes.
//!
//! The codes are OpOS's own (`opos_winabi::afd`): there is no Windows
//! behaviour to compare here; ws2_32's calls are compared by `sock*.c`.

#![no_std]
#![no_main]

use core::sync::atomic::{AtomicUsize, Ordering};
use opos_dllmem as _;
use opos_dllrt as _;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> usize;
    fn WriteFile(h: usize, buf: *const u8, len: u32, written: *mut u32, overlapped: usize) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn CreateEventW(sa: usize, manual: i32, initial: i32, name: usize) -> usize;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn CloseHandle(h: usize) -> i32;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtCreateFile(out: *mut usize, access: u32, oa: *const ObjectAttributes, iosb: *mut [u64; 2], size: usize, attributes: u32, share: u32, disposition: u32, options: u32, ea: usize, ea_len: u32) -> i32;
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: usize, in_len: u32, out: usize, out_len: u32) -> i32;
    fn NtReadFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], buf: usize, len: u32, offset: usize, key: usize) -> i32;
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    max: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root: usize,
    name: *const UnicodeString,
    attributes: u32,
    sd: usize,
    qos: usize,
}

// The ABI's values (opos_winabi::afd), written out: this program uses
// only what any program could.
const fn code(f: u32) -> u32 {
    (0x12 << 16) | (f << 2) | 3
}
const BIND: u32 = code(1);
const CONNECT: u32 = code(2);
const LISTEN: u32 = code(3);
const ACCEPT: u32 = code(4);
const RECV: u32 = code(5);
const SEND: u32 = code(6);
const SHUTDOWN: u32 = code(7);
const GET_NAME: u32 = code(8);
const GET_PEER: u32 = code(9);
const GET_OPTION: u32 = code(10);
const SET_OPTION: u32 = code(11);
const POLL: u32 = code(12);
const INFO: u32 = code(14);
const EVENT_SELECT: u32 = code(15);
const ENUM_EVENTS: u32 = code(16);
const ACCEPT_INTO: u32 = code(17);
const CONNECT_EX: u32 = code(18);
const DISCONNECT: u32 = code(19);
const KEEPALIVE_VALS: u32 = code(20);
const NET_STATE: u32 = code(80);
const NET_SOCKETS: u32 = code(81);
const NET_ECHO: u32 = code(82);
const NET_WAIT_CHANGE: u32 = code(83);
const NET_CONFIGURE: u32 = code(84);
/// The longest echo request's data.
const MAX_ECHO: u32 = 65_535;
const OPT_NONBLOCKING: u32 = 15;
const OPT_RCVBUF: u32 = 4;
const EV_RECEIVE: u32 = 1;
const EV_ACCEPT: u32 = 0x80;

const SUCCESS: i32 = 0;
const PENDING: i32 = 0x103;
const INVALID_HANDLE: i32 = 0xC000_0008u32 as i32;
const INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
const INVALID_DEVICE_REQUEST: i32 = 0xC000_0010u32 as i32;
const OBJECT_TYPE_MISMATCH: i32 = 0xC000_0024u32 as i32;
const INSUFFICIENT_RESOURCES: i32 = 0xC000_009Au32 as i32;
const DEVICE_NOT_READY: i32 = 0xC000_00A3u32 as i32;
const INVALID_CONNECTION: i32 = 0xC000_0140u32 as i32;
const INVALID_ADDRESS: i32 = 0xC000_0141u32 as i32;
const NOT_SUPPORTED: i32 = 0xC000_00BBu32 as i32;
const CANCELLED: i32 = 0xC000_0120u32 as i32;

/// An address no program may hand the kernel.
const KERNEL: usize = 0xFFFF_8000_0000_1000;
/// An address nothing is mapped at.
const UNMAPPED: usize = 0x10;

static FAILURES: AtomicUsize = AtomicUsize::new(0);

fn out(s: &[u8]) {
    let mut n = 0u32;
    // SAFETY: a valid buffer; the standard output handle.
    unsafe { WriteFile(GetStdHandle(-11i32 as u32), s.as_ptr(), s.len() as u32, &mut n, 0) };
}

fn hex(v: u32) -> [u8; 8] {
    let mut b = [0u8; 8];
    for (k, c) in b.iter_mut().enumerate() {
        let d = (v >> (28 - 4 * k)) & 0xF;
        *c = if d < 10 { b'0' + d as u8 } else { b'a' + d as u8 - 10 };
    }
    b
}

fn check(ok: bool, what: &[u8]) {
    if !ok {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b"\r\n");
    }
}

/// `got` must be `want`.
fn status(got: i32, want: i32, what: &[u8]) {
    if got != want {
        FAILURES.fetch_add(1, Ordering::Relaxed);
        out(b"FAILED: ");
        out(what);
        out(b": status 0x");
        out(&hex(got as u32));
        out(b", expected 0x");
        out(&hex(want as u32));
        out(b"\r\n");
    }
}

/// FILE_FULL_EA_INFORMATION with one entry.
fn ea(name: &[u8], value: &[u8], buf: &mut [u8; 64]) -> usize {
    buf.fill(0);
    buf[5] = name.len() as u8;
    buf[6..8].copy_from_slice(&(value.len() as u16).to_le_bytes());
    buf[8..8 + name.len()].copy_from_slice(name);
    buf[9 + name.len()..9 + name.len() + value.len()].copy_from_slice(value);
    9 + name.len() + value.len()
}

fn packet(family: i32, kind: i32, protocol: i32, flags: u32) -> [u8; 16] {
    let mut v = [0u8; 16];
    v[0..4].copy_from_slice(&family.to_le_bytes());
    v[4..8].copy_from_slice(&kind.to_le_bytes());
    v[8..12].copy_from_slice(&protocol.to_le_bytes());
    v[12..16].copy_from_slice(&flags.to_le_bytes());
    v
}

const NAME: &[u8] = b"OpOSAfdOpenPacket";

/// NtCreateFile on the endpoint device with the EA at `ea` (`len` bytes).
fn open_raw(ea: usize, len: u32, h: &mut usize) -> i32 {
    let name: [u16; 20] = {
        let s = b"\\Device\\Afd\\Endpoint";
        let mut n = [0u16; 20];
        for (k, c) in s.iter().enumerate() {
            n[k] = u16::from(*c);
        }
        n
    };
    let us = UnicodeString { length: 40, max: 40, buffer: name.as_ptr() };
    let oa = ObjectAttributes { length: 48, root: 0, name: &us, attributes: 0x40, sd: 0, qos: 0 };
    let mut iosb = [0u64; 2];
    // SAFETY: the structures are ours; `ea` is whatever the check wants.
    unsafe { NtCreateFile(h, 0xC010_0000, &oa, &mut iosb, 0, 0, 3, 3, 0, ea, len) }
}

fn open(kind: i32) -> usize {
    let mut b = [0u8; 64];
    let n = ea(NAME, &packet(2, kind, 0, 0), &mut b);
    let mut h = 0;
    status(open_raw(b.as_ptr() as usize, n as u32, &mut h), SUCCESS, b"a socket opens");
    h
}

/// A control code on `h` (no event: the calls here never wait, except
/// where `event` is given).
fn ctl_with(h: usize, event: usize, code: u32, inp: usize, in_len: u32, out: usize, out_len: u32, iosb: &mut [u64; 2]) -> i32 {
    // SAFETY: the buffers are whatever the check wants.
    unsafe { NtDeviceIoControlFile(h, event, 0, 0, iosb, code, inp, in_len, out, out_len) }
}

fn ctl(h: usize, code: u32, inp: usize, in_len: u32, out: usize, out_len: u32) -> i32 {
    let mut iosb = [0u64; 2];
    ctl_with(h, 0, code, inp, in_len, out, out_len, &mut iosb)
}

fn loopback(port: u16) -> [u8; 16] {
    let mut a = [0u8; 16];
    a[0] = 2;
    a[2..4].copy_from_slice(&port.to_be_bytes());
    a[4..8].copy_from_slice(&[127, 0, 0, 1]);
    a
}

fn set(h: usize, option: u32, value: i32) -> i32 {
    let mut r = [0u8; 8];
    r[0..4].copy_from_slice(&option.to_le_bytes());
    r[4..8].copy_from_slice(&value.to_le_bytes());
    ctl(h, SET_OPTION, r.as_ptr() as usize, 8, 0, 0)
}

fn transfer(flags: u32, buffer: usize, length: u64, addr: usize, addr_len: u32, addr_len_ptr: usize) -> [u8; 40] {
    let mut t = [0u8; 40];
    t[0..4].copy_from_slice(&flags.to_le_bytes());
    t[4..8].copy_from_slice(&addr_len.to_le_bytes());
    t[8..16].copy_from_slice(&(buffer as u64).to_le_bytes());
    t[16..24].copy_from_slice(&length.to_le_bytes());
    t[24..32].copy_from_slice(&(addr as u64).to_le_bytes());
    t[32..40].copy_from_slice(&(addr_len_ptr as u64).to_le_bytes());
    t
}

fn opens() {
    let mut h = 0;
    let mut b = [0u8; 64];
    status(open_raw(0, 0, &mut h), INVALID_PARAMETER, b"no open packet");
    let n = ea(NAME, &packet(2, 1, 0, 0), &mut b);
    status(open_raw(b.as_ptr() as usize, 4, &mut h), INVALID_PARAMETER, b"an open packet of 4 bytes");
    status(open_raw(b.as_ptr() as usize, n as u32 - 1, &mut h), INVALID_PARAMETER, b"an open packet one byte short");
    status(open_raw(b.as_ptr() as usize, 1 << 20, &mut h), INVALID_PARAMETER, b"an open packet of 1 MiB");
    status(open_raw(KERNEL, n as u32, &mut h), ACCESS_VIOLATION, b"an open packet at a kernel address");
    status(open_raw(UNMAPPED, n as u32, &mut h), ACCESS_VIOLATION, b"an open packet at an unmapped address");
    let n = ea(b"OpOSAfdOpenPackeT", &packet(2, 1, 0, 0), &mut b);
    status(open_raw(b.as_ptr() as usize, n as u32, &mut h), INVALID_PARAMETER, b"an attribute of another name");
    let n = ea(NAME, &packet(2, 1, 0, 0)[..15], &mut b);
    status(open_raw(b.as_ptr() as usize, n as u32, &mut h), INVALID_PARAMETER, b"a value of 15 bytes");
    for (p, what) in [
        (packet(6, 1, 0, 0), &b"family AF_IPX"[..]),
        (packet(0, 1, 0, 0), b"family AF_UNSPEC"),
        (packet(2, 3, 0, 0), b"type SOCK_RAW"),
        (packet(2, 1, 17, 0), b"TCP with IPPROTO_UDP"),
        (packet(2, 2, 6, 0), b"UDP with IPPROTO_TCP"),
        (packet(2, 1, 0, 1), b"a flag"),
    ] {
        let n = ea(NAME, &p, &mut b);
        status(open_raw(b.as_ptr() as usize, n as u32, &mut h), INVALID_PARAMETER, what);
    }
}

fn codes() {
    let s = open(1);
    let mut a = loopback(0);
    let mut o = [0u8; 64];
    let op = o.as_mut_ptr() as usize;
    status(ctl(s, code(99), 0, 0, 0, 0), INVALID_DEVICE_REQUEST, b"an unknown code");
    status(ctl(s, 0x0012_0003 | (1 << 14), 0, 0, 0, 0), INVALID_DEVICE_REQUEST, b"a code of another access");
    // BIND.
    status(ctl(s, BIND, a.as_ptr() as usize, 8, op, 16), INVALID_PARAMETER, b"BIND with 8 bytes of address");
    status(ctl(s, BIND, a.as_ptr() as usize, 4096, op, 16), INVALID_PARAMETER, b"BIND with 4096 bytes of address");
    status(ctl(s, BIND, KERNEL, 16, op, 16), ACCESS_VIOLATION, b"BIND from a kernel address");
    status(ctl(s, BIND, a.as_ptr() as usize, 16, op, 4), INVALID_PARAMETER, b"BIND's answer in 4 bytes");
    status(ctl(s, BIND, a.as_ptr() as usize, 16, KERNEL, 16), ACCESS_VIOLATION, b"BIND's answer to a kernel address");
    status(ctl(s, BIND, a.as_ptr() as usize, 16, UNMAPPED, 16), ACCESS_VIOLATION, b"BIND's answer to an unmapped address");
    a[0] = 23;
    status(ctl(s, BIND, a.as_ptr() as usize, 16, op, 16), INVALID_ADDRESS, b"BIND to family 23");
    a[0] = 2;
    status(ctl(s, GET_NAME, 0, 0, op, 16), INVALID_PARAMETER, b"GET_NAME before BIND");
    status(ctl(s, BIND, a.as_ptr() as usize, 16, op, 16), SUCCESS, b"BIND to 127.0.0.1:0");
    check(o[0] == 2 && o[4..8] == [127, 0, 0, 1] && o[2..4] != [0, 0], b"BIND's answer is the address with a port");
    status(ctl(s, BIND, a.as_ptr() as usize, 16, op, 16), INVALID_PARAMETER, b"BIND again");
    status(ctl(s, GET_NAME, 0, 0, op, 15), INVALID_PARAMETER, b"GET_NAME into 15 bytes");
    status(ctl(s, GET_NAME, 0, 0, KERNEL, 16), ACCESS_VIOLATION, b"GET_NAME into a kernel address");
    status(ctl(s, GET_PEER, 0, 0, op, 16), INVALID_CONNECTION, b"GET_PEER unconnected");
    // Options.
    let opt = [0u8, 0, 0, 0];
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 4, op, 4), INVALID_PARAMETER, b"GET_OPTION 0");
    let opt = 99u32.to_le_bytes();
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 4, op, 4), INVALID_PARAMETER, b"GET_OPTION 99");
    let opt = OPT_RCVBUF.to_le_bytes();
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 2, op, 4), INVALID_PARAMETER, b"GET_OPTION with 2 bytes in");
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 4, op, 3), INVALID_PARAMETER, b"GET_OPTION with 3 bytes out");
    status(ctl(s, GET_OPTION, KERNEL, 4, op, 4), ACCESS_VIOLATION, b"GET_OPTION from a kernel address");
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 4, KERNEL, 4), ACCESS_VIOLATION, b"GET_OPTION to a kernel address");
    status(ctl(s, GET_OPTION, opt.as_ptr() as usize, 4, op, 4), SUCCESS, b"GET_OPTION SO_RCVBUF");
    check(o[0..4] == 65536i32.to_le_bytes(), b"SO_RCVBUF is 65536");
    status(set(s, 0, 1), INVALID_PARAMETER, b"SET_OPTION 0");
    status(set(s, 16, 1), INVALID_PARAMETER, b"SET_OPTION of a read-only one (FIONREAD)");
    status(set(s, 0xFFFF_FFFF, 1), INVALID_PARAMETER, b"SET_OPTION 0xFFFFFFFF");
    status(ctl(s, SET_OPTION, opt.as_ptr() as usize, 4, 0, 0), INVALID_PARAMETER, b"SET_OPTION with 4 bytes");
    // The rest on an unconnected socket.
    let n = 7u32.to_le_bytes();
    status(ctl(s, SHUTDOWN, n.as_ptr() as usize, 4, 0, 0), INVALID_PARAMETER, b"SHUTDOWN 7");
    status(ctl(s, SHUTDOWN, n.as_ptr() as usize, 2, 0, 0), INVALID_PARAMETER, b"SHUTDOWN with 2 bytes");
    status(ctl(s, LISTEN, n.as_ptr() as usize, 3, 0, 0), INVALID_PARAMETER, b"LISTEN with 3 bytes");
    status(ctl(s, ACCEPT, 0, 0, op, 40), INVALID_PARAMETER, b"ACCEPT not listening");
    status(ctl(s, ACCEPT, 0, 0, op, 39), INVALID_PARAMETER, b"ACCEPT into 39 bytes");
    let t = transfer(0, op, 64, 0, 0, 0);
    status(ctl(s, RECV, t.as_ptr() as usize, 39, 0, 0), INVALID_PARAMETER, b"RECV with 39 bytes");
    status(ctl(s, RECV, t.as_ptr() as usize, 41, 0, 0), INVALID_PARAMETER, b"RECV with 41 bytes");
    status(ctl(s, RECV, KERNEL, 40, 0, 0), ACCESS_VIOLATION, b"RECV's request at a kernel address");
    status(ctl(s, RECV, t.as_ptr() as usize, 40, 0, 0), INVALID_CONNECTION, b"RECV unconnected");
    let t = transfer(0, KERNEL, 64, 0, 0, 0);
    status(ctl(s, RECV, t.as_ptr() as usize, 40, 0, 0), ACCESS_VIOLATION, b"RECV into a kernel address");
    let t = transfer(0, op, 64, op, 0, 0);
    status(ctl(s, RECV, t.as_ptr() as usize, 40, 0, 0), INVALID_PARAMETER, b"RECV's address without its length");
    let t = transfer(0, op, u64::MAX, 0, 0, 0);
    status(ctl(s, RECV, t.as_ptr() as usize, 40, 0, 0), ACCESS_VIOLATION, b"RECV of 2^64-1 bytes");
    let t = transfer(0, op, 1 << 40, 0, 0, 0);
    status(ctl(s, SEND, t.as_ptr() as usize, 40, 0, 0), INSUFFICIENT_RESOURCES, b"SEND of 1 TiB");
    let t = transfer(0, KERNEL, 64, 0, 0, 0);
    status(ctl(s, SEND, t.as_ptr() as usize, 40, 0, 0), ACCESS_VIOLATION, b"SEND from a kernel address");
    let t = transfer(0x4000, op, 1, 0, 0, 0);
    status(ctl(s, SEND, t.as_ptr() as usize, 40, 0, 0), NOT_SUPPORTED, b"SEND with flag 0x4000");
    let t = transfer(0, op, 1, op, 4, 0);
    status(ctl(s, SEND, t.as_ptr() as usize, 40, 0, 0), INVALID_PARAMETER, b"SEND to an address of 4 bytes");
    status(ctl(s, INFO, 0, 0, op, 15), INVALID_PARAMETER, b"INFO into 15 bytes");
    status(ctl(s, INFO, 0, 0, op, 16), SUCCESS, b"INFO");
    check(o[0] == 2 && o[4] == 1 && o[8] == 6 && o[12] == 1, b"INFO: AF_INET, SOCK_STREAM, IPPROTO_TCP, bound");
    // ReadFile without an offset.
    let mut iosb = [0u64; 2];
    // SAFETY: our buffer.
    let r = unsafe { NtReadFile(s, 0, 0, 0, &mut iosb, op, 16, 0, 0) };
    status(r, INVALID_PARAMETER, b"NtReadFile without an offset");
    // UDP refuses what only TCP does.
    let u = open(2);
    let n = 5u32.to_le_bytes();
    status(ctl(u, LISTEN, n.as_ptr() as usize, 4, 0, 0), NOT_SUPPORTED, b"LISTEN on UDP");
    let t = transfer(1, op, 64, 0, 0, 0);
    status(ctl(u, RECV, t.as_ptr() as usize, 40, 0, 0), NOT_SUPPORTED, b"RECV MSG_OOB on UDP");
    // RECV's message (a WSAMSG, 56 bytes), which only UDP takes.
    let a = loopback(0);
    status(ctl(u, BIND, a.as_ptr() as usize, 16, op, 16), SUCCESS, b"BIND on UDP");
    status(set(u, OPT_NONBLOCKING, 1), SUCCESS, b"UDP made non-blocking");
    let t = transfer(0, op, 8, 0, 0, 0);
    let tp = t.as_ptr() as usize;
    status(ctl(s, RECV, tp, 40, op, 56), INVALID_PARAMETER, b"RECV with a message on TCP");
    status(ctl(u, RECV, tp, 40, op, 55), INVALID_PARAMETER, b"RECV with a message of 55 bytes");
    status(ctl(u, RECV, tp, 40, KERNEL, 56), ACCESS_VIOLATION, b"RECV with a message at a kernel address");
    status(ctl(u, RECV, tp, 40, UNMAPPED, 56), ACCESS_VIOLATION, b"RECV with an unmapped message");
    status(ctl(u, RECV, tp, 40, usize::MAX - 20, 56), ACCESS_VIOLATION, b"RECV with a message past the end of memory");
    status(ctl(u, RECV, tp, 40, op, 56), DEVICE_NOT_READY, b"RECV with a message, nothing there");
    // SAFETY: plain calls.
    unsafe {
        CloseHandle(u);
        CloseHandle(s);
    }
}

fn polls() {
    let s = open(2);
    let e = unsafe { CreateEventW(0, 1, 0, 0) };
    let mut req = [0u8; 8 + 16 * 2];
    let mut ans = [0u8; 8 + 16 * 2];
    let ap = ans.as_mut_ptr() as usize;
    let put = |req: &mut [u8], count: u32, h0: usize, ev0: u32| {
        req[0..4].copy_from_slice(&0u32.to_le_bytes());
        req[4..8].copy_from_slice(&count.to_le_bytes());
        req[8..16].copy_from_slice(&(h0 as u64).to_le_bytes());
        req[16..20].copy_from_slice(&ev0.to_le_bytes());
    };
    put(&mut req, 0, s, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 8, ap, 8), INVALID_PARAMETER, b"POLL of no entries");
    put(&mut req, 1025, s, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), INVALID_PARAMETER, b"POLL of 1025 entries");
    put(&mut req, 2, s, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), INVALID_PARAMETER, b"POLL of 2 entries in 24 bytes");
    put(&mut req, 1, s, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 23), INVALID_PARAMETER, b"POLL's answer in 23 bytes");
    status(ctl(s, POLL, req.as_ptr() as usize, 24, KERNEL, 24), ACCESS_VIOLATION, b"POLL's answer to a kernel address");
    status(ctl(s, POLL, KERNEL, 24, ap, 24), ACCESS_VIOLATION, b"POLL's request at a kernel address");
    put(&mut req, 1, s, 0x1000);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), INVALID_PARAMETER, b"POLL for event 0x1000");
    put(&mut req, 1, e, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), OBJECT_TYPE_MISMATCH, b"POLL of an event");
    put(&mut req, 1, 0x7FF0, EV_RECEIVE);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), INVALID_HANDLE, b"POLL of a handle never made");
    // A UDP socket is writable at once.
    put(&mut req, 1, s, 4);
    status(ctl(s, POLL, req.as_ptr() as usize, 24, ap, 24), SUCCESS, b"POLL of a UDP socket for room to send");
    check(ans[20..24] == 4u32.to_le_bytes(), b"a UDP socket has room to send");
    // SAFETY: plain calls.
    unsafe {
        CloseHandle(e);
        CloseHandle(s);
    }
}

/// Piece 6's codes with hostile arguments.
fn asynchronous() {
    let s = open(1);
    let u = open(2);
    // SAFETY: plain call.
    let ev = unsafe { CreateEventW(0, 1, 0, 0) };
    let sel = |h: usize, mask: u32, flags: u32| {
        let mut r = [0u8; 16];
        r[0..8].copy_from_slice(&(h as u64).to_le_bytes());
        r[8..12].copy_from_slice(&mask.to_le_bytes());
        r[12..16].copy_from_slice(&flags.to_le_bytes());
        r
    };
    let r = sel(ev, 1, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 8, 0, 0), INVALID_PARAMETER, b"EVENT_SELECT with 8 bytes");
    status(ctl(s, EVENT_SELECT, KERNEL, 16, 0, 0), ACCESS_VIOLATION, b"EVENT_SELECT from a kernel address");
    let r = sel(s, 1, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 16, 0, 0), OBJECT_TYPE_MISMATCH, b"EVENT_SELECT with a socket for the event");
    let r = sel(0x1234, 1, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 16, 0, 0), INVALID_HANDLE, b"EVENT_SELECT with a handle that is not open");
    let r = sel(ev, 0x400, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 16, 0, 0), INVALID_PARAMETER, b"EVENT_SELECT of an unknown event");
    let r = sel(ev, 1, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 16, 0, 0), SUCCESS, b"EVENT_SELECT");
    let mut o = [0u8; 64];
    let op = o.as_mut_ptr() as usize;
    status(ctl(s, ENUM_EVENTS, 0, 0, op, 43), INVALID_PARAMETER, b"ENUM_EVENTS into 43 bytes");
    status(ctl(s, ENUM_EVENTS, 0, 0, KERNEL, 44), ACCESS_VIOLATION, b"ENUM_EVENTS into a kernel address");
    let h = (s as u64).to_le_bytes();
    status(ctl(s, ENUM_EVENTS, h.as_ptr() as usize, 8, op, 44), OBJECT_TYPE_MISMATCH, b"ENUM_EVENTS resetting a socket");
    status(ctl(s, ENUM_EVENTS, 0, 0, op, 44), SUCCESS, b"ENUM_EVENTS");
    let r = sel(0, 0, 0);
    status(ctl(s, EVENT_SELECT, r.as_ptr() as usize, 16, 0, 0), SUCCESS, b"EVENT_SELECT of nothing");
    // ACCEPT_INTO.
    let into = |target: usize, buf: usize, recv: u32, local: u32, remote: u32| {
        let mut r = [0u8; 32];
        r[0..8].copy_from_slice(&(target as u64).to_le_bytes());
        r[8..16].copy_from_slice(&(buf as u64).to_le_bytes());
        r[16..20].copy_from_slice(&recv.to_le_bytes());
        r[20..24].copy_from_slice(&local.to_le_bytes());
        r[24..28].copy_from_slice(&remote.to_le_bytes());
        r
    };
    let t = open(1);
    let r = into(t, op, 0, 32, 32);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 31, 0, 0), INVALID_PARAMETER, b"ACCEPT_INTO with 31 bytes");
    let r = into(t, KERNEL, 0, 32, 32);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), ACCESS_VIOLATION, b"ACCEPT_INTO into a kernel address");
    let r = into(t, op, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFF);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), INVALID_PARAMETER, b"ACCEPT_INTO with lengths that overflow");
    let r = into(ev, op, 0, 32, 32);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), OBJECT_TYPE_MISMATCH, b"ACCEPT_INTO an event");
    let r = into(t, op, 0, 32, 32);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), INVALID_PARAMETER, b"ACCEPT_INTO from a socket not listening");
    let r = into(u, op, 0, 32, 32);
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), INVALID_PARAMETER, b"ACCEPT_INTO a datagram socket");
    // CONNECT_EX.
    let a = loopback(9);
    let mut c = [0u8; 32];
    c[16..32].copy_from_slice(&a);
    status(ctl(t, CONNECT_EX, c.as_ptr() as usize, 16, 0, 0), INVALID_PARAMETER, b"CONNECT_EX without an address");
    status(ctl(t, CONNECT_EX, KERNEL, 32, 0, 0), ACCESS_VIOLATION, b"CONNECT_EX from a kernel address");
    c[0..8].copy_from_slice(&(KERNEL as u64).to_le_bytes());
    c[8..16].copy_from_slice(&16u64.to_le_bytes());
    status(ctl(t, CONNECT_EX, c.as_ptr() as usize, 32, 0, 0), ACCESS_VIOLATION, b"CONNECT_EX with data at a kernel address");
    c[0..16].fill(0);
    status(ctl(t, CONNECT_EX, c.as_ptr() as usize, 32, 0, 0), INVALID_PARAMETER, b"CONNECT_EX on a socket not bound");
    // DISCONNECT, KEEPALIVE_VALS.
    let d = [0u8; 16];
    status(ctl(t, DISCONNECT, d.as_ptr() as usize, 8, 0, 0), INVALID_PARAMETER, b"DISCONNECT with 8 bytes");
    status(ctl(t, DISCONNECT, d.as_ptr() as usize, 16, 0, 0), INVALID_CONNECTION, b"DISCONNECT of a socket not connected");
    status(ctl(u, DISCONNECT, d.as_ptr() as usize, 16, 0, 0), NOT_SUPPORTED, b"DISCONNECT of a datagram socket");
    let k = [1u32, 1000, 1000];
    status(ctl(t, KEEPALIVE_VALS, k.as_ptr() as usize, 8, 0, 0), INVALID_PARAMETER, b"KEEPALIVE_VALS with 8 bytes");
    status(ctl(u, KEEPALIVE_VALS, k.as_ptr() as usize, 12, 0, 0), NOT_SUPPORTED, b"KEEPALIVE_VALS on a datagram socket");
    status(ctl(t, KEEPALIVE_VALS, k.as_ptr() as usize, 12, 0, 0), SUCCESS, b"KEEPALIVE_VALS");
    // An ACCEPT_INTO that waits, cancelled by closing the accept socket.
    let a0 = loopback(0);
    let mut bound = [0u8; 16];
    status(ctl(s, BIND, a0.as_ptr() as usize, 16, bound.as_mut_ptr() as usize, 16), SUCCESS, b"BIND for ACCEPT_INTO");
    let backlog = 2u32.to_le_bytes();
    status(ctl(s, LISTEN, backlog.as_ptr() as usize, 4, 0, 0), SUCCESS, b"LISTEN for ACCEPT_INTO");
    let r = into(t, op, 0, 32, 32);
    let mut iosb = [0u64; 2];
    status(ctl_with(s, ev, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0, &mut iosb), PENDING, b"ACCEPT_INTO waits");
    status(ctl(s, ACCEPT_INTO, r.as_ptr() as usize, 32, 0, 0), INVALID_PARAMETER, b"ACCEPT_INTO the same socket again");
    // SAFETY: plain calls.
    unsafe { CloseHandle(t) };
    check(unsafe { WaitForSingleObject(ev, 5000) } == 0, b"closing the accept socket ends the ACCEPT_INTO");
    check(iosb[0] as i32 == CANCELLED, b"the ACCEPT_INTO is cancelled");
    // SAFETY: our handles.
    unsafe {
        CloseHandle(s);
        CloseHandle(u);
        CloseHandle(ev);
    }
}

/// A connection on 127.0.0.1 through the codes, a poll that waits for it
/// and one that waits for data.
fn connection() {
    let l = open(1);
    let c = open(1);
    let ev = unsafe { CreateEventW(0, 1, 0, 0) };
    let a = loopback(0);
    let mut bound = [0u8; 16];
    status(ctl(l, BIND, a.as_ptr() as usize, 16, bound.as_mut_ptr() as usize, 16), SUCCESS, b"the listener binds");
    let backlog = 5u32.to_le_bytes();
    status(ctl(l, LISTEN, backlog.as_ptr() as usize, 4, 0, 0), SUCCESS, b"LISTEN");
    // A poll that waits for the connection.
    let mut req = [0u8; 24];
    req[0..4].copy_from_slice(&1u32.to_le_bytes());
    req[4..8].copy_from_slice(&1u32.to_le_bytes());
    req[8..16].copy_from_slice(&(l as u64).to_le_bytes());
    req[16..20].copy_from_slice(&EV_ACCEPT.to_le_bytes());
    let mut ans = [0u8; 24];
    let mut piosb = [0u64; 2];
    let pe = unsafe { CreateEventW(0, 1, 0, 0) };
    let r = ctl_with(l, pe, POLL, req.as_ptr() as usize, 24, ans.as_mut_ptr() as usize, 24, &mut piosb);
    status(r, PENDING, b"a poll for a connection waits");
    status(set(c, OPT_NONBLOCKING, 1), SUCCESS, b"non-blocking");
    let mut iosb = [0u64; 2];
    status(ctl_with(c, ev, CONNECT, bound.as_ptr() as usize, 16, 0, 0, &mut iosb), DEVICE_NOT_READY, b"a non-blocking CONNECT is under way");
    // SAFETY: plain call.
    check(unsafe { WaitForSingleObject(pe, 5000) } == 0, b"the poll completes");
    check(piosb[0] == 0 && piosb[1] == 1, b"the poll's status block: success, one entry");
    check(ans[20..24] == EV_ACCEPT.to_le_bytes(), b"the poll reports a connection");
    let mut reply = [0u8; 40];
    status(ctl(l, ACCEPT, 0, 0, reply.as_mut_ptr() as usize, 40), SUCCESS, b"ACCEPT");
    let s = u64::from_le_bytes(reply[0..8].try_into().unwrap_or([0; 8])) as usize;
    check(s != 0 && s % 4 == 0, b"ACCEPT gives a handle");
    check(reply[8] == 2 && reply[12..16] == [127, 0, 0, 1], b"ACCEPT gives the peer");
    let mut peer = [0u8; 16];
    status(ctl(c, GET_PEER, 0, 0, peer.as_mut_ptr() as usize, 16), SUCCESS, b"GET_PEER once connected");
    check(peer == bound, b"the client's peer is the listener's address");
    // A receive that waits, then the data.
    let mut buf = [0u8; 8];
    let t = transfer(0, buf.as_mut_ptr() as usize, 8, 0, 0, 0);
    let mut riosb = [0u64; 2];
    let re = unsafe { CreateEventW(0, 1, 0, 0) };
    status(ctl_with(s, re, RECV, t.as_ptr() as usize, 40, 0, 0, &mut riosb), PENDING, b"a RECV waits");
    let data = *b"afd!";
    let t = transfer(0, data.as_ptr() as usize, 4, 0, 0, 0);
    status(ctl(c, SEND, t.as_ptr() as usize, 40, 0, 0), SUCCESS, b"SEND");
    // SAFETY: plain call.
    check(unsafe { WaitForSingleObject(re, 5000) } == 0, b"the RECV completes");
    check(riosb[0] == 0 && riosb[1] == 4 && buf[..4] == data, b"the RECV got the 4 bytes");
    // The endpoint's send buffer: a non-blocking send is taken whole while
    // less than SO_SNDBUF is held, the next waits; what was taken reaches
    // the peer after the handle is closed, then the end of the stream.
    let big = core::ptr::addr_of_mut!(BIG) as usize;
    let t = transfer(0, big, BIG_LEN as u64, 0, 0, 0);
    let mut siosb = [0u64; 2];
    status(ctl_with(c, 0, SEND, t.as_ptr() as usize, 40, 0, 0, &mut siosb), SUCCESS, b"a non-blocking SEND of 1 MiB is taken whole");
    check(siosb[1] == BIG_LEN as u64, b"the SEND reports 1 MiB");
    let t = transfer(0, data.as_ptr() as usize, 1, 0, 0, 0);
    status(ctl(c, SEND, t.as_ptr() as usize, 40, 0, 0), DEVICE_NOT_READY, b"the next SEND waits for the buffer");
    // SAFETY: plain call.
    unsafe { CloseHandle(c) };
    let mut total = 0u64;
    let mut ended = false;
    for _ in 0..10_000 {
        let t = transfer(0, big, BIG_LEN as u64, 0, 0, 0);
        let mut io = [0u64; 2];
        let mut r = ctl_with(s, re, RECV, t.as_ptr() as usize, 40, 0, 0, &mut io);
        if r == PENDING {
            // SAFETY: plain call.
            r = if unsafe { WaitForSingleObject(re, 5000) } == 0 { io[0] as i32 } else { -1 };
        }
        if r != SUCCESS {
            break;
        }
        if io[1] == 0 {
            ended = true;
            break;
        }
        total += io[1];
    }
    check(ended && total == BIG_LEN as u64, b"the peer reads the 1 MiB after the close, then the end");
    // SAFETY: plain calls.
    unsafe {
        CloseHandle(s);
        CloseHandle(l);
        CloseHandle(ev);
        CloseHandle(pe);
        CloseHandle(re);
    }
}

const BIG_LEN: usize = 1 << 20;
static mut BIG: [u8; BIG_LEN] = [0; BIG_LEN];

/// Sockets until their buffers' charge runs out; all closed, one more.
/// An echo request (opos_winabi::afd::EchoRequest, 64 bytes) to
/// 127.0.0.1 with `len` bytes at `data`.
fn echo_request(family: u16, data: usize, len: u32) -> [u8; 64] {
    let mut r = [0u8; 64];
    r[0..2].copy_from_slice(&family.to_le_bytes());
    r[4..8].copy_from_slice(&1000u32.to_le_bytes());
    r[12..16].copy_from_slice(&len.to_le_bytes());
    r[16..24].copy_from_slice(&(data as u64).to_le_bytes());
    r[24..28].copy_from_slice(&[127, 0, 0, 1]);
    r
}

fn net_codes() {
    let s = open(2);
    let mut o = [0u8; 4096];
    let op = o.as_mut_ptr() as usize;
    for c in [NET_STATE, NET_SOCKETS] {
        status(ctl(s, c, 0, 0, op, 31), INVALID_PARAMETER, b"NET_STATE or NET_SOCKETS into 31 bytes");
        status(ctl(s, c, 0, 0, KERNEL, 4096), ACCESS_VIOLATION, b"NET_STATE or NET_SOCKETS into a kernel address");
        status(ctl(s, c, 0, 0, UNMAPPED, 4096), ACCESS_VIOLATION, b"NET_STATE or NET_SOCKETS into an unmapped address");
        status(ctl(s, c, 0, 0, op, 32), SUCCESS, b"NET_STATE or NET_SOCKETS into the header's 32 bytes");
        check(u32::from_le_bytes([o[0], o[1], o[2], o[3]]) >= 32, b"the header gives the room needed");
    }
    status(ctl(s, NET_STATE, 0, 0, op, 4096), SUCCESS, b"NET_STATE into 4096 bytes");
    check(u32::from_le_bytes([o[4], o[5], o[6], o[7]]) >= 1, b"NET_STATE lists the loopback interface");
    // NET_ECHO.
    let data = [0x5Au8; 16];
    let good = echo_request(2, data.as_ptr() as usize, 16);
    status(ctl(s, NET_ECHO, good.as_ptr() as usize, 63, op, 4096), INVALID_PARAMETER, b"NET_ECHO with 63 bytes of request");
    status(ctl(s, NET_ECHO, KERNEL, 64, op, 4096), ACCESS_VIOLATION, b"NET_ECHO's request at a kernel address");
    status(ctl(s, NET_ECHO, good.as_ptr() as usize, 64, op, 39), INVALID_PARAMETER, b"NET_ECHO's reply into 39 bytes");
    status(ctl(s, NET_ECHO, good.as_ptr() as usize, 64, KERNEL, 4096), ACCESS_VIOLATION, b"NET_ECHO's reply to a kernel address");
    let long = echo_request(2, data.as_ptr() as usize, MAX_ECHO + 1);
    status(ctl(s, NET_ECHO, long.as_ptr() as usize, 64, op, 4096), INVALID_PARAMETER, b"NET_ECHO with too much data");
    let kernel = echo_request(2, KERNEL, 16);
    status(ctl(s, NET_ECHO, kernel.as_ptr() as usize, 64, op, 4096), ACCESS_VIOLATION, b"NET_ECHO's data at a kernel address");
    let family = echo_request(99, data.as_ptr() as usize, 16);
    status(ctl(s, NET_ECHO, family.as_ptr() as usize, 64, op, 4096), INVALID_PARAMETER, b"NET_ECHO to family 99");
    let huge = echo_request(2, 0, 0x7FFF_FFFF);
    status(ctl(s, NET_ECHO, huge.as_ptr() as usize, 64, op, 4096), INVALID_PARAMETER, b"NET_ECHO with 2 GiB of data");
    status(ctl(s, NET_ECHO, good.as_ptr() as usize, 64, op, 4096), SUCCESS, b"NET_ECHO to 127.0.0.1");
    check(o[0..4] == [0, 0, 0, 0] && o[16..20] == [127, 0, 0, 1] && o[40..56] == data, b"NET_ECHO's reply: success, from 127.0.0.1, the data");
    // NET_WAIT_CHANGE.
    let w = [0u8; 12];
    status(ctl(s, NET_WAIT_CHANGE, w.as_ptr() as usize, 11, op, 8), INVALID_PARAMETER, b"NET_WAIT_CHANGE with 11 bytes in");
    status(ctl(s, NET_WAIT_CHANGE, w.as_ptr() as usize, 12, op, 7), INVALID_PARAMETER, b"NET_WAIT_CHANGE into 7 bytes");
    status(ctl(s, NET_WAIT_CHANGE, KERNEL, 12, op, 8), ACCESS_VIOLATION, b"NET_WAIT_CHANGE from a kernel address");
    status(ctl(s, NET_WAIT_CHANGE, w.as_ptr() as usize, 12, KERNEL, 8), ACCESS_VIOLATION, b"NET_WAIT_CHANGE into a kernel address");
    status(ctl(s, NET_WAIT_CHANGE, w.as_ptr() as usize, 12, op, 8), SUCCESS, b"NET_WAIT_CHANGE, no time to wait");
    // NET_CONFIGURE.
    let one = 1u32.to_le_bytes();
    status(ctl(s, NET_CONFIGURE, one.as_ptr() as usize, 3, 0, 0), INVALID_PARAMETER, b"NET_CONFIGURE with 3 bytes");
    status(ctl(s, NET_CONFIGURE, KERNEL, 4, 0, 0), ACCESS_VIOLATION, b"NET_CONFIGURE from a kernel address");
    status(ctl(s, NET_CONFIGURE, one.as_ptr() as usize, 4, 0, 0), INVALID_PARAMETER, b"NET_CONFIGURE of the loopback interface");
    let unknown = 999_999u32.to_le_bytes();
    status(ctl(s, NET_CONFIGURE, unknown.as_ptr() as usize, 4, 0, 0), INVALID_PARAMETER, b"NET_CONFIGURE of an unknown interface");
    // SAFETY: our handle.
    unsafe { CloseHandle(s) };
}

fn charges(kind: i32) {
    let mut hs = [0usize; 1024];
    let mut n = 0;
    let mut last = SUCCESS;
    let mut b = [0u8; 64];
    let len = ea(NAME, &packet(2, kind, 0, 0), &mut b);
    while n < hs.len() {
        let mut h = 0;
        last = open_raw(b.as_ptr() as usize, len as u32, &mut h);
        if last != SUCCESS {
            break;
        }
        hs[n] = h;
        n += 1;
        // 4 MiB of receive buffer each: the charge runs out soon.
        last = set(h, OPT_RCVBUF, 0x7FFF_FFFF);
        if last != SUCCESS {
            break;
        }
    }
    status(last, INSUFFICIENT_RESOURCES, b"the buffers' charge runs out");
    check(n > 4 && n < hs.len(), b"some sockets were made first");
    for h in &hs[..n] {
        // SAFETY: our handles.
        unsafe { CloseHandle(*h) };
    }
    let s = open(kind);
    status(set(s, OPT_RCVBUF, 0x7FFF_FFFF), SUCCESS, b"after closing them, a large buffer again");
    // SAFETY: our handle.
    unsafe { CloseHandle(s) };
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    opens();
    codes();
    polls();
    asynchronous();
    connection();
    net_codes();
    charges(1);
    charges(2);
    let failures = FAILURES.load(Ordering::Relaxed) as u32;
    out(if failures == 0 { b"w32afd: all checks passed\r\n" } else { b"w32afd: some checks FAILED\r\n" });
    // SAFETY: plain call.
    unsafe { ExitProcess(failures) }
}
