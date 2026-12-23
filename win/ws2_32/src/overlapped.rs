//! Winsock 2's own calls on sockets (Phase 6 piece 6): WSASocket,
//! WSAConnect, WSARecv, WSARecvFrom, WSASend, WSASendTo and WSASendMsg,
//! overlapped or not; WSAGetOverlappedResult; Winsock's events and
//! WSAWaitForMultipleEvents; WSAHtonl and the like. Measured by
//! `win/tests/c/sockovl.c` and `sockiocp.c`:
//!
//! * an overlapped call reports WSA_IO_PENDING (its OVERLAPPED's Internal
//!   then STATUS_PENDING) or completes at once (0, the count given); either
//!   way its event is set, its completion routine queued or its port's
//!   packet queued when it completes (not with
//!   FILE_SKIP_COMPLETION_PORT_ON_SUCCESS for one done at once, nor for an
//!   event with its low bit set);
//! * a datagram longer than the buffer: the part that fits, and
//!   WSAEMSGSIZE; an overlapped call reports it as WSA_IO_PENDING (the
//!   status is in the OVERLAPPED), a blocking one still gives the count;
//! * WSAGetOverlappedResult: WSA_IO_INCOMPLETE while pending (or waits),
//!   the error of the status otherwise, WSA_OPERATION_ABORTED for a cancel;
//!   WSAENOTSOCK for a handle that is no longer a socket;
//! * a completion routine on a socket bound to a port is WSAEINVAL;
//! * a socket made without WSA_FLAG_OVERLAPPED does its I/O synchronously:
//!   an overlapped call on it waits until it is done.

use super::{CloseHandle, CreateEventW, NtDeviceIoControlFile, ResetEvent, STATUS_PENDING, SetEvent, Sleep, WaitForMultipleObjectsEx, WaitForSingleObject, Wait, abi, asyncsel, call, caller_flags, done, fail, info, open_with, started, wsa, wsa_of};
use opos_winabi::afd::status as st;

/// WSAOVERLAPPED.
#[repr(C)]
pub struct Overlapped {
    pub internal: u64,
    pub internal_high: u64,
    pub offset: u32,
    pub offset_high: u32,
    pub event: usize,
}

/// WSABUF.
#[repr(C)]
pub struct WsaBuf {
    pub len: u32,
    pub buf: *mut u8,
}

const STATUS_CANCELLED: i32 = st::CANCELLED;

/// The completion routine's APC: calls the caller's routine with the
/// Winsock error, the bytes moved, the OVERLAPPED (whose first fields are
/// the status block) and the flags.
pub(crate) unsafe extern "system" fn completion(routine: usize, iosb: *mut [u64; 2], _reserved: usize) {
    // SAFETY: the kernel passes the status block it completed.
    let (status, n) = unsafe { ((*iosb)[0] as u32 as i32, (*iosb)[1] as u32) };
    let error = if status == 0 { 0 } else { abi::wsa_overlapped_error(status) };
    // SAFETY: the routine the caller gave.
    unsafe {
        let f: unsafe extern "system" fn(u32, u32, *mut Overlapped, u32) = core::mem::transmute(routine);
        f(error as u32, n, iosb.cast(), 0);
    }
}

/// How an issued request ended.
pub(crate) enum Issued {
    /// Done at once: the status (success, or a warning) and count.
    Done(i32, u64),
    /// Pending (an overlapped request).
    Pending,
}

/// Issues `code` on `s`: an overlapped request of the caller's when `ov`
/// is not NULL (its event, completion routine or port), else a call that
/// waits as the blocking calls do. An error the call fails with at once is
/// its Winsock error.
///
/// # Safety
/// The buffers are valid for the request's life; `ov` is NULL or the
/// caller's OVERLAPPED.
pub(crate) unsafe fn issue(s: usize, code: u32, inp: *const u8, in_len: usize, out: *mut u8, out_len: usize, ov: *mut Overlapped, routine: usize, wait: Wait) -> Result<Issued, i32> {
    if ov.is_null() {
        // SAFETY: as the caller says.
        let (status, n) = unsafe { call(s, code, inp, in_len, out, out_len, wait) };
        if (status as u32) >> 30 == 3 {
            return Err(wsa_of(status));
        }
        return Ok(Issued::Done(status, n));
    }
    // SAFETY: the caller's OVERLAPPED.
    let (event, apc, context) = unsafe {
        let h = (*ov).event;
        if routine != 0 {
            (0, completion as *const () as usize, routine)
        } else {
            // An event with its low bit set queues no packet to a port.
            (h & !1, 0, if h & 1 != 0 { 0 } else { ov as usize })
        }
    };
    // SAFETY: the caller's OVERLAPPED, whose first two fields are the
    // status block the kernel writes.
    let r = unsafe {
        core::ptr::write_volatile(&mut (*ov).internal, STATUS_PENDING as u64);
        NtDeviceIoControlFile(s, event, apc, context, ov.cast(), code, inp, in_len as u32, out, out_len as u32)
    };
    match r {
        STATUS_PENDING => Ok(Issued::Pending),
        // Measured: a warning (a datagram cut short) is reported pending.
        r if (r as u32) >> 30 == 2 => Ok(Issued::Pending),
        r if r < 0 => Err(if r == st::INVALID_PARAMETER && routine != 0 { wsa::WSAEINVAL } else { wsa_of(r) }),
        // SAFETY: written by the kernel.
        r => Ok(Issued::Done(r, unsafe { core::ptr::read_volatile(&(*ov).internal_high) })),
    }
}

/// The end of an overlapped call: 0 (and the count) or the error.
///
/// # Safety
/// `count` is NULL or writable.
pub(crate) unsafe fn finish(r: Result<Issued, i32>, count: *mut u32) -> Result<i32, i32> {
    match r? {
        Issued::Pending => Err(wsa::WSA_IO_PENDING),
        Issued::Done(status, n) => {
            if !count.is_null() {
                // SAFETY: the caller's count.
                unsafe { count.write(n as u32) };
            }
            if status == st::BUFFER_OVERFLOW { Err(wsa::WSAEMSGSIZE) } else { Ok(0) }
        }
    }
}

// ----------------------------------------------------------- sockets ----

const FROM_PROTOCOL_INFO: i32 = -1;
const WSA_FLAG_OVERLAPPED: u32 = 0x01;
const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;

/// WSASocket: from a WSAPROTOCOL_INFO WSADuplicateSocket filled (its
/// handle), or a new socket.
///
/// # Safety
/// `info` is NULL or a readable WSAPROTOCOL_INFO.
unsafe fn wsa_socket(af: i32, kind: i32, protocol: i32, info: *const u8, flags: u32) -> Result<usize, i32> {
    started()?;
    let (mut af, mut kind, mut protocol) = (af, kind, protocol);
    if !info.is_null() {
        // SAFETY: the caller's WSAPROTOCOL_INFO (family at 76, type at
        // 88, protocol at 92, dwProviderReserved at 112).
        let (f, t, p, reserved) = unsafe { ((info.add(76) as *const i32).read_unaligned(), (info.add(88) as *const i32).read_unaligned(), (info.add(92) as *const i32).read_unaligned(), (info.add(112) as *const u32).read_unaligned()) };
        if reserved != 0 && af == FROM_PROTOCOL_INFO && kind == FROM_PROTOCOL_INFO && protocol == FROM_PROTOCOL_INFO {
            let h = reserved as usize;
            info_of(h)?;
            return Ok(h);
        }
        if af == FROM_PROTOCOL_INFO {
            af = f;
        }
        if kind == FROM_PROTOCOL_INFO {
            kind = t;
        }
        if protocol == FROM_PROTOCOL_INFO {
            protocol = p;
        }
    }
    open_with(af, kind, protocol, flags & WSA_FLAG_OVERLAPPED != 0, flags & WSA_FLAG_NO_HANDLE_INHERIT == 0)
}

fn info_of(s: usize) -> Result<abi::Info, i32> {
    info(s)
}

/// # Safety
/// `info` is NULL or a readable WSAPROTOCOL_INFOW.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASocketW(af: i32, kind: i32, protocol: i32, info: *const u8, _group: u32, flags: u32) -> usize {
    // SAFETY: as the caller says.
    done(unsafe { wsa_socket(af, kind, protocol, info, flags) })
}

/// # Safety
/// `info` is NULL or a readable WSAPROTOCOL_INFOA.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASocketA(af: i32, kind: i32, protocol: i32, info: *const u8, _group: u32, flags: u32) -> usize {
    // SAFETY: the A and W structures agree up to dwProviderReserved.
    done(unsafe { wsa_socket(af, kind, protocol, info, flags) })
}

/// WSAConnect: connect (no caller or callee data, no quality of service).
///
/// # Safety
/// As for connect.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAConnect(s: usize, name: *const u8, len: i32, _caller: usize, _callee: usize, _sqos: usize, _gqos: usize) -> i32 {
    // SAFETY: forwarded.
    unsafe { super::connect(s, name, len) }
}

// ------------------------------------------------------ the transfers ----

/// The Transfer for `count` WSABUFs at `bufs`: one buffer as itself, more
/// as XFER_VECTOR.
fn transfer(flags: u32, bufs: *const WsaBuf, count: u32, addr: usize, addr_len: u32, addr_len_ptr: usize, overlapped: bool) -> [u8; 40] {
    let mut t = [0u8; 40];
    let (mut f, buffer, length) = if count == 1 {
        // SAFETY: the caller's one WSABUF.
        let b = unsafe { bufs.read() };
        (flags, b.buf as u64, u64::from(b.len))
    } else {
        (flags | abi::XFER_VECTOR, bufs as u64, u64::from(count))
    };
    if overlapped {
        f |= abi::XFER_OVERLAPPED;
    }
    t[0..4].copy_from_slice(&f.to_le_bytes());
    t[4..8].copy_from_slice(&addr_len.to_le_bytes());
    t[8..16].copy_from_slice(&buffer.to_le_bytes());
    t[16..24].copy_from_slice(&length.to_le_bytes());
    t[24..32].copy_from_slice(&(addr as u64).to_le_bytes());
    t[32..40].copy_from_slice(&(addr_len_ptr as u64).to_le_bytes());
    t
}

/// A receive (WSARecv, WSARecvFrom, WSARecvMsg, which gives its `msg`: the
/// kernel leaves the datagram's flags there).
///
/// # Safety
/// The caller's arguments, as Winsock describes them; `msg` is NULL or the
/// caller's WSAMSG.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn receive(s: usize, bufs: *const WsaBuf, count: u32, received: *mut u32, flags: *mut u32, from: usize, from_len: usize, msg: *mut WsaMsg, ov: *mut Overlapped, routine: usize) -> Result<i32, i32> {
    started()?;
    if bufs.is_null() || count == 0 || count as usize > abi::MAX_BUFFERS {
        return Err(wsa::WSAEINVAL);
    }
    if flags.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    // Measured: with no count and no OVERLAPPED the data is taken, then
    // the call fails with WSAEFAULT.
    let mut scratch = 0u32;
    let no_count = received.is_null() && ov.is_null();
    let received = if no_count { &mut scratch as *mut u32 } else { received };
    // SAFETY: the caller's flags.
    let f = caller_flags(unsafe { flags.read() })?;
    let t = transfer(f, bufs, count, from, 0, from_len, !ov.is_null());
    // SAFETY: the caller's buffers.
    let r = unsafe { issue(s, abi::RECV, t.as_ptr(), 40, msg.cast(), if msg.is_null() { 0 } else { abi::WSAMSG }, ov, routine, Wait::Recv) };
    asyncsel::reenable(s, abi::FD_READ | abi::FD_OOB);
    if matches!(r, Ok(Issued::Done(..))) {
        // SAFETY: the caller's flags (no MSG_PARTIAL: measured).
        unsafe { flags.write(0) };
    }
    // SAFETY: the caller's count (or ours).
    let r = unsafe { finish(r, received) };
    if no_count && r.is_ok() { Err(wsa::WSAEFAULT) } else { r }
}

/// A send (WSASend, WSASendTo, WSASendMsg).
///
/// # Safety
/// The caller's arguments, as Winsock describes them.
pub(crate) unsafe fn transmit(s: usize, bufs: *const WsaBuf, count: u32, sent: *mut u32, flags: u32, to: usize, to_len: i32, ov: *mut Overlapped, routine: usize) -> Result<i32, i32> {
    started()?;
    if bufs.is_null() || count == 0 || count as usize > abi::MAX_BUFFERS {
        return Err(wsa::WSAEINVAL);
    }
    if sent.is_null() && ov.is_null() {
        return Err(wsa::WSAEFAULT);
    }
    let to_len = if to == 0 {
        0
    } else if to_len < abi::SOCKADDR_IN as i32 {
        return Err(wsa::WSAEFAULT);
    } else {
        (to_len as usize).min(abi::MAX_ADDRESS) as u32
    };
    let t = transfer(caller_flags(flags)?, bufs, count, to, to_len, 0, !ov.is_null());
    // SAFETY: the caller's buffers.
    let r = unsafe { issue(s, abi::SEND, t.as_ptr(), 40, core::ptr::null_mut(), 0, ov, routine, Wait::Send) };
    if matches!(r, Err(wsa::WSAEWOULDBLOCK)) {
        asyncsel::reenable(s, abi::FD_WRITE);
    }
    // SAFETY: the caller's count.
    unsafe { finish(r, sent) }
}

/// # Safety
/// The caller's arguments, as Winsock describes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecv(s: usize, bufs: *const WsaBuf, count: u32, received: *mut u32, flags: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: forwarded.
    done(unsafe { receive(s, bufs, count, received, flags, 0, 0, core::ptr::null_mut(), ov, routine) })
}

/// # Safety
/// The caller's arguments, as Winsock describes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecvFrom(s: usize, bufs: *const WsaBuf, count: u32, received: *mut u32, flags: *mut u32, from: *mut u8, from_len: *mut i32, ov: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: the caller's address and length.
    if from.is_null() != from_len.is_null() || (!from_len.is_null() && unsafe { *from_len } < abi::SOCKADDR_IN as i32) {
        return fail(wsa::WSAEFAULT);
    }
    // SAFETY: forwarded.
    done(unsafe { receive(s, bufs, count, received, flags, from as usize, from_len as usize, core::ptr::null_mut(), ov, routine) })
}

/// # Safety
/// The caller's arguments, as Winsock describes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASend(s: usize, bufs: *const WsaBuf, count: u32, sent: *mut u32, flags: u32, ov: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: forwarded.
    done(unsafe { transmit(s, bufs, count, sent, flags, 0, 0, ov, routine) })
}

/// # Safety
/// The caller's arguments, as Winsock describes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASendTo(s: usize, bufs: *const WsaBuf, count: u32, sent: *mut u32, flags: u32, to: *const u8, to_len: i32, ov: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: forwarded.
    done(unsafe { transmit(s, bufs, count, sent, flags, to as usize, to_len, ov, routine) })
}

/// WSAMSG on x64 (Control is a WSABUF: at 32, its buffer at 40).
#[repr(C)]
pub struct WsaMsg {
    pub name: *mut u8,
    pub name_len: i32,
    pub buffers: *mut WsaBuf,
    pub count: u32,
    pub control: WsaBuf,
    pub flags: u32,
}

// Where the kernel writes.
const _: () = assert!(size_of::<WsaMsg>() == abi::WSAMSG && core::mem::offset_of!(WsaMsg, control) == abi::WSAMSG_CONTROL_LEN && core::mem::offset_of!(WsaMsg, flags) == abi::WSAMSG_FLAGS);

/// WSARecvMsg, which mswsock hands out: datagrams only (measured: a stream
/// socket, or no message, is WSAEFAULT).
///
/// # Safety
/// `msg` is NULL or the caller's WSAMSG; the rest as Winsock describes it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecvMsg(s: usize, msg: *mut WsaMsg, received: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    done((|| {
        started()?;
        if msg.is_null() || info(s)?.kind != abi::SOCK_DGRAM {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's WSAMSG.
        let (name, name_len, bufs, count, mut flags) = unsafe { ((*msg).name, &raw mut (*msg).name_len, (*msg).buffers, (*msg).count, (*msg).flags) };
        // SAFETY: as above.
        if !name.is_null() && unsafe { *name_len } < abi::SOCKADDR_IN as i32 {
            return Err(wsa::WSAEFAULT);
        }
        let name_len = if name.is_null() { 0 } else { name_len as usize };
        // SAFETY: forwarded (the message's flags are the kernel's to write).
        unsafe { receive(s, bufs, count, received, &mut flags, name as usize, name_len, msg, ov, routine) }
    })())
}

/// Measured: on a stream socket (and with no message) WSAEFAULT.
///
/// # Safety
/// `msg` is NULL or the caller's WSAMSG.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSASendMsg(s: usize, msg: *const WsaMsg, flags: u32, sent: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    done((|| {
        started()?;
        if msg.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        if info(s)?.kind == abi::SOCK_STREAM {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's WSAMSG.
        let m = unsafe { msg.read() };
        // SAFETY: forwarded.
        unsafe { transmit(s, m.buffers, m.count, sent, flags, m.name as usize, m.name_len, ov, routine) }
    })())
}

// ---------------------------------------------------------- results ----

/// # Safety
/// `ov` is the OVERLAPPED of a request on `s`; `count` and `flags` are
/// NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAGetOverlappedResult(s: usize, ov: *mut Overlapped, count: *mut u32, wait: i32, flags: *mut u32) -> i32 {
    let r = (|| {
        // Measured: a handle that is not (or no longer) a socket first.
        info(s)?;
        if ov.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's OVERLAPPED, which the kernel writes.
        let pending = || unsafe { core::ptr::read_volatile(&(*ov).internal) } == STATUS_PENDING as u64;
        if pending() && wait == 0 {
            return Err(wsa::WSA_IO_INCOMPLETE);
        }
        // SAFETY: as above.
        let event = unsafe { (*ov).event } & !1;
        let mut waits = 0u32;
        // Until the request is done: the event (or the socket's handle) may
        // also be signaled by another request.
        while pending() {
            if waits > 0 {
                // SAFETY: a plain call (a signal left by another request
                // stays: no spinning on it).
                unsafe { Sleep(1) };
            }
            // SAFETY: the OVERLAPPED's event, or the socket (signaled when
            // its I/O completes).
            unsafe { WaitForSingleObject(if event != 0 { event } else { s }, u32::MAX) };
            waits += 1;
        }
        // SAFETY: written by the kernel.
        let (status, n) = unsafe { (core::ptr::read_volatile(&(*ov).internal) as u32 as i32, core::ptr::read_volatile(&(*ov).internal_high)) };
        // SAFETY: the caller's out pointers.
        unsafe {
            if !count.is_null() {
                count.write(n as u32);
            }
            if !flags.is_null() {
                flags.write(0);
            }
        }
        if status == 0 || ((status as u32) >> 30 < 2 && status != STATUS_CANCELLED) { Ok(1) } else { Err(abi::wsa_overlapped_error(status)) }
    })();
    match r {
        Ok(v) => v,
        Err(e) => {
            super::set_error(e);
            0
        }
    }
}

// ----------------------------------------------------------- events ----

#[unsafe(no_mangle)]
pub extern "system" fn WSACreateEvent() -> usize {
    // SAFETY: a new manual-reset event, not signaled.
    let h = unsafe { CreateEventW(0, 1, 0, 0) };
    if h == 0 {
        super::set_error(wsa::WSAENOBUFS);
    }
    h
}

#[unsafe(no_mangle)]
pub extern "system" fn WSACloseEvent(h: usize) -> i32 {
    // SAFETY: the caller's handle.
    if unsafe { CloseHandle(h) } != 0 { 1 } else { invalid_handle() }
}

#[unsafe(no_mangle)]
pub extern "system" fn WSASetEvent(h: usize) -> i32 {
    // SAFETY: as above.
    if unsafe { SetEvent(h) } != 0 { 1 } else { invalid_handle() }
}

#[unsafe(no_mangle)]
pub extern "system" fn WSAResetEvent(h: usize) -> i32 {
    // SAFETY: as above.
    if unsafe { ResetEvent(h) } != 0 { 1 } else { invalid_handle() }
}

fn invalid_handle() -> i32 {
    super::set_error(wsa::WSA_INVALID_HANDLE);
    0
}

/// WaitForMultipleObjectsEx's results are WSAWaitForMultipleEvents's
/// (WSA_WAIT_IO_COMPLETION is WAIT_IO_COMPLETION, and so on).
///
/// # Safety
/// `events` holds `n` handles.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAWaitForMultipleEvents(n: u32, events: *const usize, all: i32, ms: u32, alertable: i32) -> u32 {
    // SAFETY: the caller's handles.
    unsafe { WaitForMultipleObjectsEx(n, events, all, ms, alertable) }
}

// ------------------------------------------------------ byte order ----

/// # Safety
/// `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAHtonl(s: usize, v: u32, out: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { order(s, out, v.to_be()) }
}

/// # Safety
/// `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSANtohl(s: usize, v: u32, out: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { order(s, out, u32::from_be(v)) }
}

/// # Safety
/// `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSAHtons(s: usize, v: u16, out: *mut u16) -> i32 {
    // SAFETY: as above.
    unsafe { order(s, out, v.to_be()) }
}

/// # Safety
/// `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSANtohs(s: usize, v: u16, out: *mut u16) -> i32 {
    // SAFETY: as above.
    unsafe { order(s, out, u16::from_be(v)) }
}

unsafe fn order<T>(s: usize, out: *mut T, v: T) -> i32 {
    done((|| {
        started()?;
        info(s)?;
        if out.is_null() {
            return Err(wsa::WSAEFAULT);
        }
        // SAFETY: the caller's out pointer.
        unsafe { out.write(v) };
        Ok(0)
    })())
}
