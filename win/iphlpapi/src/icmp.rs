//! Echo requests: IcmpCreateFile and Icmp6CreateFile (an AFD socket of the
//! family, which the kernel's NET_ECHO is sent on), IcmpSendEcho,
//! IcmpSendEcho2(Ex), Icmp6SendEcho2, the parse calls and
//! IcmpCloseHandle.
//!
//! Measured on Windows 11 (`iphlpicmp.c`, to 127.0.0.1 and ::1):
//!
//! * a reply buffer smaller than the reply structure (40 bytes, 36 for
//!   IPv6), no reply buffer, a handle that is not an echo handle of the
//!   family, or a timeout of 0 is ERROR_INVALID_PARAMETER; no data with a
//!   size is ERROR_NOACCESS; destination 0.0.0.0 or a source not ours is
//!   ERROR_INVALID_NETNAME;
//! * a reply buffer that has not room for the structure and the request's
//!   data fails with IP_GENERAL_FAILURE (11050), also in the reply's
//!   status;
//! * the reply's data follows its structure; its TTL is the replier's
//!   (128 on loopback);
//! * with an event or an APC routine the call returns 0 and
//!   ERROR_IO_PENDING, and the event (or APC) comes when the reply is in
//!   the buffer; IcmpParseReplies then gives the count (kept in the reply's
//!   Reserved field until then). A source not ours fails at once there too
//!   (`iphlpecho.c`); a request that fails later leaves a reply of its
//!   status (no replies) before the event;
//! * an ICMP error about the request (TTL expired, unreachable) is a reply
//!   (the count 1) whose status says so, from the router that sent it; a
//!   timeout or a request that could not be sent is no reply (0, the
//!   status as the error).

use crate::nt::{self, AF_INET as SOCK_INET, AF_INET6 as SOCK_INET6};
use crate::*;
use alloc::boxed::Box;
use alloc::vec::Vec;
use opos_winabi::afd::{self as abi, EchoReply, EchoRequest, ip_status};

const INVALID_HANDLE_VALUE: usize = usize::MAX;
const REPLY4: usize = 40;
const REPLY6: usize = 36;

/// IcmpCreateFile: an IPv4 echo handle.
#[unsafe(no_mangle)]
pub extern "system" fn IcmpCreateFile() -> usize {
    match nt::open_socket(SOCK_INET) {
        Some(h) => h,
        None => {
            nt::set_error(ERROR_NOT_ENOUGH_MEMORY);
            INVALID_HANDLE_VALUE
        }
    }
}

/// Icmp6CreateFile: an IPv6 echo handle.
#[unsafe(no_mangle)]
pub extern "system" fn Icmp6CreateFile() -> usize {
    match nt::open_socket(SOCK_INET6) {
        Some(h) => h,
        None => {
            nt::set_error(ERROR_NOT_ENOUGH_MEMORY);
            INVALID_HANDLE_VALUE
        }
    }
}

/// IcmpCloseHandle.
#[unsafe(no_mangle)]
pub extern "system" fn IcmpCloseHandle(h: usize) -> i32 {
    if family_of(h).is_none() {
        nt::set_error(ERROR_INVALID_HANDLE);
        return 0;
    }
    nt::close_socket(h);
    1
}

/// The family of an echo handle (None: not one).
fn family_of(h: usize) -> Option<i32> {
    if h == 0 || h == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut b = [0u8; 16];
    let (r, _) = nt::control(h, abi::INFO, &[], &mut b);
    (r >= 0).then(|| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// One echo through the kernel: the reply and its data.
fn echo(h: usize, req: &EchoRequest, data: &[u8]) -> Result<(EchoReply, Vec<u8>), u32> {
    let mut r = *req;
    r.data = data.as_ptr() as u64;
    r.data_len = data.len() as u32;
    let mut inp = [0u8; EchoRequest::SIZE];
    r.encode(&mut inp);
    let mut out = alloc::vec![0u8; EchoReply::SIZE + data.len().max(64) + 64];
    let (s, n) = nt::control(h, abi::NET_ECHO, &inp, &mut out);
    if s < 0 {
        return Err(if s == abi::status::INVALID_ADDRESS_COMPONENT { ERROR_INVALID_NETNAME } else if s == abi::status::INVALID_PARAMETER { ERROR_INVALID_PARAMETER } else { ERROR_GEN_FAILURE });
    }
    let reply = EchoReply::decode(&out);
    let got = out[EchoReply::SIZE..n.max(EchoReply::SIZE)].to_vec();
    Ok((reply, got))
}

/// Whether `r` is a reply IcmpSendEcho counts: the echo's, or an ICMP
/// error about the request (not a timeout, nor a request the stack could
/// not send: a packet too big for the link is the destination's when the
/// stack refused it).
fn counted(r: &EchoReply, dst: &[u8; 16]) -> bool {
    use ip_status::*;
    match r.status {
        SUCCESS => true,
        REQ_TIMED_OUT | GENERAL_FAILURE => false,
        PACKET_TOO_BIG => r.from != *dst,
        // The statuses of ICMP errors (IPv4's, then IPv6's own).
        DEST_NET_UNREACHABLE..=SOURCE_QUENCH | DEST_UNREACHABLE..=BAD_HEADER => true,
        _ => false,
    }
}

/// Writes an IPv4 reply (ICMP_ECHO_REPLY and its data) at `p`; the
/// return value IcmpSendEcho gives.
///
/// # Safety
/// `p` is writable for `size` bytes.
unsafe fn write_reply4(p: *mut u8, size: usize, r: &EchoReply, data: &[u8], reserved: u16, dst: &[u8; 16]) -> u32 {
    let ok = r.status == ip_status::SUCCESS;
    let count = counted(r, dst);
    let n = if ok { data.len().min(size - REPLY4) } else { 0 };
    let mut b = [0u8; REPLY4];
    b[0..4].copy_from_slice(&r.from[..4]);
    b[4..8].copy_from_slice(&r.status.to_le_bytes());
    b[8..12].copy_from_slice(&(if count { r.rtt_ms } else { 0 }).to_le_bytes());
    b[12..14].copy_from_slice(&(n as u16).to_le_bytes());
    b[14..16].copy_from_slice(&(if count { reserved } else { 0 }).to_le_bytes());
    b[16..24].copy_from_slice(&(p as u64 + REPLY4 as u64).to_le_bytes());
    if ok {
        b[24] = r.ttl;
        b[25] = r.tos;
        b[26] = r.flags;
        b[32..40].copy_from_slice(&(p as u64 + (REPLY4 + n) as u64).to_le_bytes());
    }
    // SAFETY: the caller's buffer.
    unsafe {
        write_bytes(p, &b);
        write_bytes(p.add(REPLY4), &data[..n]);
    }
    u32::from(count)
}

/// Writes an IPv6 reply (ICMPV6_ECHO_REPLY and its data) at `p`.
///
/// # Safety
/// `p` is writable for `size` bytes.
unsafe fn write_reply6(p: *mut u8, size: usize, r: &EchoReply, data: &[u8], dst: &[u8; 16]) -> u32 {
    let ok = r.status == ip_status::SUCCESS;
    let count = counted(r, dst);
    let n = if ok { data.len().min(size - REPLY6) } else { 0 };
    let mut b = [0u8; REPLY6];
    // IPV6_ADDRESS_EX (packed): port, flow information, the address as
    // eight 16-bit words in network order, the scope.
    b[6..22].copy_from_slice(&r.from);
    b[22..26].copy_from_slice(&r.scope.to_le_bytes());
    b[28..32].copy_from_slice(&r.status.to_le_bytes());
    b[32..36].copy_from_slice(&(if count { r.rtt_ms } else { 0 }).to_le_bytes());
    // SAFETY: the caller's buffer.
    unsafe {
        write_bytes(p, &b);
        write_bytes(p.add(REPLY6), &data[..n]);
    }
    u32::from(count)
}

/// What a request asks, checked as Windows checks it.
struct Ask {
    h: usize,
    v6: bool,
    req: EchoRequest,
    data: Vec<u8>,
    reply: *mut u8,
    size: usize,
}

/// A request waiting in a thread (an event or an APC routine was given).
struct Job {
    ask: Ask,
    event: usize,
    apc: usize,
    apc_context: usize,
    thread: usize,
    iosb: [u64; 2],
}

/// Runs the echo and writes the reply; the count of replies (or 0 and
/// the error). `later`: the call has returned (an event or APC routine),
/// so a request that fails still leaves a reply, of its error and no
/// count, for the parse calls to find.
fn run(a: &Ask, later: bool) -> Result<u32, u32> {
    let (r, data) = match echo(a.h, &a.req, &a.data) {
        Ok(x) => x,
        Err(e) if later => (EchoReply { status: e, from: a.req.dst, ..EchoReply::default() }, Vec::new()),
        Err(e) => return Err(e),
    };
    // SAFETY: the caller's reply buffer, checked to be `size` bytes.
    let n = unsafe { if a.v6 { write_reply6(a.reply, a.size, &r, &data, &a.req.dst) } else { write_reply4(a.reply, a.size, &r, &data, u16::from(later), &a.req.dst) } };
    if n == 0 { Err(r.status) } else { Ok(n) }
}

/// Whether `src` is unspecified or one of the stack's addresses of the
/// family (an IPv4 loopback address always is); true when the stack
/// cannot say.
fn source_ours(v6: bool, src: &[u8; 16]) -> bool {
    let len = if v6 { 16 } else { 4 };
    if src[..len].iter().all(|&b| b == 0) || (!v6 && src[0] == 127) {
        return true;
    }
    let family = if v6 { SOCK_INET6 } else { SOCK_INET } as u16;
    nt::State::read().is_none_or(|s| s.addresses.iter().any(|a| a.family == family && a.addr[..len] == src[..len]))
}

unsafe extern "system" fn apc_trampoline(job: usize) {
    // SAFETY: the job the worker queued, ours to free now.
    let j = unsafe { Box::from_raw(job as *mut Job) };
    // PIO_APC_ROUTINE(ApcContext, IoStatusBlock, Reserved).
    // SAFETY: the program's routine, as it gave it.
    let routine: unsafe extern "system" fn(usize, *const [u64; 2], u32) = unsafe { core::mem::transmute(j.apc) };
    // SAFETY: as above.
    unsafe { routine(j.apc_context, &j.iosb, 0) };
    // SAFETY: our duplicate of the thread's handle.
    unsafe { nt::CloseHandle(j.thread) };
}

unsafe extern "system" fn worker(job: usize) -> u32 {
    // SAFETY: the job IcmpSendEcho2 boxed for this thread.
    let mut j = unsafe { Box::from_raw(job as *mut Job) };
    let r = run(&j.ask, true);
    j.iosb = [if r.is_ok() { 0 } else { 0xC000_0001 }, 0];
    if j.event != 0 {
        // SAFETY: the program's event.
        unsafe { nt::SetEvent(j.event) };
    }
    if j.apc != 0 {
        let thread = j.thread;
        let p = Box::into_raw(j) as usize;
        // SAFETY: the caller's thread (our duplicate of its handle); the
        // trampoline frees the job.
        if unsafe { nt::QueueUserAPC(apc_trampoline, thread, p) } == 0 {
            // SAFETY: not queued: ours again.
            let j = unsafe { Box::from_raw(p as *mut Job) };
            // SAFETY: our duplicate.
            unsafe { nt::CloseHandle(j.thread) };
        }
    }
    0
}

/// The common part of the send calls: checks, then runs the echo now or
/// in a thread.
#[allow(clippy::too_many_arguments)]
fn send(v6: bool, h: usize, event: usize, apc: usize, apc_context: usize, src: [u8; 16], dst: [u8; 16], data: *const u8, len: u16, opts: *const u8, reply: *mut u8, size: u32, timeout: u32) -> u32 {
    let fail = |e: u32| {
        nt::set_error(e);
        0
    };
    let room = if v6 { REPLY6 } else { REPLY4 };
    let want = if v6 { SOCK_INET6 } else { SOCK_INET };
    if reply.is_null() || family_of(h) != Some(want) || (size as usize) < room || timeout == 0 {
        return fail(ERROR_INVALID_PARAMETER);
    }
    if data.is_null() && len > 0 {
        return fail(ERROR_NOACCESS);
    }
    let unspecified = if v6 { dst == [0; 16] } else { dst[..4] == [0; 4] };
    if unspecified {
        return fail(ERROR_INVALID_NETNAME);
    }
    if (size as usize) < room + usize::from(len) {
        // SAFETY: the caller's buffer holds the structure; the status is
        // written there too.
        unsafe { write_bytes(reply.add(if v6 { 28 } else { 4 }), &ip_status::GENERAL_FAILURE.to_le_bytes()) };
        return fail(ip_status::GENERAL_FAILURE);
    }
    let mut req = EchoRequest { family: if v6 { 23 } else { 2 }, timeout_ms: timeout, dst, src, ..EchoRequest::default() };
    if !opts.is_null() {
        // SAFETY: the caller's IP_OPTION_INFORMATION (TTL, TOS, flags).
        let o = unsafe { core::slice::from_raw_parts(opts, 3) };
        (req.ttl, req.tos, req.flags) = (o[0], o[1], o[2] & abi::ECHO_DF);
    }
    // SAFETY: the caller's data.
    let data = if len == 0 { Vec::new() } else { unsafe { core::slice::from_raw_parts(data, usize::from(len)) }.to_vec() };
    let ask = Ask { h, v6, req, data, reply, size: size as usize };
    if event == 0 && apc == 0 {
        return match run(&ask, false) {
            Ok(n) => n,
            Err(e) => fail(e),
        };
    }
    // Measured: a source not ours fails in the call, as without an event.
    if !source_ours(v6, &src) {
        return fail(ERROR_INVALID_NETNAME);
    }
    let mut thread = 0;
    if apc != 0 {
        // SAFETY: plain calls; our duplicate of the caller's thread.
        unsafe { nt::DuplicateHandle(nt::GetCurrentProcess(), nt::GetCurrentThread(), nt::GetCurrentProcess(), &mut thread, 0, 0, 2) };
    }
    let job = Box::into_raw(Box::new(Job { ask, event, apc, apc_context, thread, iosb: [0; 2] }));
    // SAFETY: the worker takes the job.
    let t = unsafe { nt::CreateThread(0, 0, worker, job as usize, 0, core::ptr::null_mut()) };
    if t == 0 {
        // SAFETY: not started: ours again.
        drop(unsafe { Box::from_raw(job) });
        if thread != 0 {
            // SAFETY: our duplicate.
            unsafe { nt::CloseHandle(thread) };
        }
        return fail(ERROR_NOT_ENOUGH_MEMORY);
    }
    // SAFETY: our thread handle.
    unsafe { nt::CloseHandle(t) };
    fail(ERROR_IO_PENDING)
}

fn v4_addr(a: u32) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&a.to_le_bytes());
    b
}

/// IcmpSendEcho: waits for the reply.
#[unsafe(no_mangle)]
pub extern "system" fn IcmpSendEcho(h: usize, dst: u32, data: *const u8, len: u16, opts: *const u8, reply: *mut u8, size: u32, timeout: u32) -> u32 {
    send(false, h, 0, 0, 0, [0; 16], v4_addr(dst), data, len, opts, reply, size, timeout)
}

/// IcmpSendEcho2: with an event or APC routine, returns at once.
#[unsafe(no_mangle)]
pub extern "system" fn IcmpSendEcho2(h: usize, event: usize, apc: usize, apc_context: usize, dst: u32, data: *const u8, len: u16, opts: *const u8, reply: *mut u8, size: u32, timeout: u32) -> u32 {
    send(false, h, event, apc, apc_context, [0; 16], v4_addr(dst), data, len, opts, reply, size, timeout)
}

/// IcmpSendEcho2Ex: IcmpSendEcho2 from a source address.
#[unsafe(no_mangle)]
pub extern "system" fn IcmpSendEcho2Ex(h: usize, event: usize, apc: usize, apc_context: usize, src: u32, dst: u32, data: *const u8, len: u16, opts: *const u8, reply: *mut u8, size: u32, timeout: u32) -> u32 {
    send(false, h, event, apc, apc_context, v4_addr(src), v4_addr(dst), data, len, opts, reply, size, timeout)
}

/// Icmp6SendEcho2: `src` and `dst` are SOCKADDR_IN6 (only the address is
/// read).
///
/// # Safety
/// The pointers are the caller's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Icmp6SendEcho2(h: usize, event: usize, apc: usize, apc_context: usize, src: *const u8, dst: *const u8, data: *const u8, len: u16, opts: *const u8, reply: *mut u8, size: u32, timeout: u32) -> u32 {
    let addr = |p: *const u8| -> [u8; 16] {
        let mut a = [0u8; 16];
        if !p.is_null() {
            // SAFETY: the caller's SOCKADDR_IN6.
            a.copy_from_slice(unsafe { core::slice::from_raw_parts(p.add(8), 16) });
        }
        a
    };
    if dst.is_null() {
        nt::set_error(ERROR_INVALID_PARAMETER);
        return 0;
    }
    send(true, h, event, apc, apc_context, addr(src), addr(dst), data, len, opts, reply, size, timeout)
}

/// IcmpParseReplies: the count of replies an asynchronous IcmpSendEcho2
/// left (0, and the reply's status as the error, if none).
///
/// # Safety
/// `reply` is the caller's buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IcmpParseReplies(reply: *mut u8, _size: u32) -> u32 {
    if reply.is_null() {
        nt::set_error(ERROR_GEN_FAILURE);
        return 0;
    }
    // SAFETY: the caller's ICMP_ECHO_REPLY.
    unsafe {
        let count = (reply.add(14) as *const u16).read_unaligned();
        let status = (reply.add(4) as *const u32).read_unaligned();
        if count == 0 {
            nt::set_error(status);
            return 0;
        }
        (reply.add(14) as *mut u16).write_unaligned(0);
        u32::from(count)
    }
}

/// Icmp6ParseReplies: 1 if the reply succeeded (0 and its status as the
/// error if not).
///
/// # Safety
/// `reply` is the caller's buffer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Icmp6ParseReplies(reply: *mut u8, _size: u32) -> u32 {
    if reply.is_null() {
        nt::set_error(ERROR_GEN_FAILURE);
        return 0;
    }
    // SAFETY: the caller's ICMPV6_ECHO_REPLY.
    let status = unsafe { (reply.add(28) as *const u32).read_unaligned() };
    if status != 0 {
        nt::set_error(status);
        return 0;
    }
    1
}
