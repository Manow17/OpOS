//! OpOS's mswsock.dll (Phase 6 piece 6): Winsock's Microsoft extensions on
//! the kernel's AFD endpoints. Measured by `win/tests/c/sockmsx.c` and
//! `sockiocp.c`:
//!
//! * AcceptEx is always left pending (WSA_IO_PENDING), even with a
//!   connection waiting; it completes with the bytes of the first data
//!   (none if no buffer for it), the local address at the buffer's
//!   `recv_len` and the remote address `local_len` after it (16 bytes
//!   each); the accepted socket has no names until
//!   SO_UPDATE_ACCEPT_CONTEXT (getsockname WSAEINVAL, getpeername
//!   WSAENOTCONN). An accept socket already used, bound or not TCP, or a
//!   listener not listening, is WSAEINVAL; closing either socket cancels
//!   the request;
//! * ConnectEx needs a bound socket (WSAEINVAL), sends its data once
//!   connected and completes with the bytes sent; getpeername is
//!   WSAENOTCONN until SO_UPDATE_CONNECT_CONTEXT; a connected socket is
//!   WSAEISCONN; a refused connection completes with WSAECONNREFUSED;
//! * DisconnectEx sends a FIN; with TF_REUSE_SOCKET it completes once the
//!   connection has ended (the peer closed too), after which the socket
//!   can be given to AcceptEx or ConnectEx again; without, it returns TRUE
//!   at once; a socket never connected is WSAENOTCONN;
//! * TransmitFile sends the head, the file (from the OVERLAPPED's offset,
//!   all of it or the bytes asked for) and the tail as one send, always
//!   reported pending when it has an OVERLAPPED; with TF_DISCONNECT it
//!   sends all of it (even on a non-blocking socket), then ends as
//!   DisconnectEx does;
//! * WSARecvMsg (datagrams only: a stream socket or no message is
//!   WSAEFAULT) reports a datagram cut short as WSAEMSGSIZE with MSG_TRUNC
//!   in the message's flags (overlapped: pending, MSG_TRUNC set when the
//!   datagram was there at once; one that comes later needs the kernel to
//!   write the flags) and the control buffer's length 0; WSARecvEx
//!   returns the bytes of a datagram cut short with MSG_PARTIAL.
//!
//! The functions ws2_32's WSAIoctl hands out are exports without names
//! (see build.rs); AcceptEx, GetAcceptExSockaddrs and TransmitFile are
//! also exported by name, as other entry points (measured: the pointers
//! differ).

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::afd::{self as abi, status as st, wsa};

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtDeviceIoControlFile(h: usize, event: usize, apc: usize, ctx: usize, iosb: *mut [u64; 2], code: u32, inp: *const u8, in_len: u32, out: *mut u8, out_len: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateEventW(sa: usize, manual: i32, initial: i32, name: usize) -> usize;
    fn CloseHandle(h: usize) -> i32;
    fn WaitForSingleObject(h: usize, ms: u32) -> u32;
    fn ReadFile(h: usize, buf: *mut u8, len: u32, read: *mut u32, ov: *mut Overlapped) -> i32;
    fn GetOverlappedResult(h: usize, ov: *mut Overlapped, n: *mut u32, wait: i32) -> i32;
    fn GetFileSizeEx(h: usize, size: *mut i64) -> i32;
    fn SetFilePointerEx(h: usize, distance: i64, new: *mut i64, method: u32) -> i32;
    fn GetProcessHeap() -> usize;
    fn HeapAlloc(h: usize, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(h: usize, flags: u32, p: *mut u8) -> i32;
    fn SetEvent(h: usize) -> i32;
    fn CreateThread(sa: usize, stack: usize, start: usize, arg: usize, flags: u32, id: *mut u32) -> usize;
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSASetLastError(e: i32);
    fn WSAGetLastError() -> i32;
    fn getsockopt(s: usize, level: i32, name: i32, val: *mut u8, len: *mut i32) -> i32;
    fn WSARecv(s: usize, bufs: *const WsaBuf, count: u32, received: *mut u32, flags: *mut u32, ov: *mut Overlapped, routine: usize) -> i32;
    fn WSARecvFrom(s: usize, bufs: *const WsaBuf, count: u32, received: *mut u32, flags: *mut u32, from: *mut u8, from_len: *mut i32, ov: *mut Overlapped, routine: usize) -> i32;
    fn WSASendMsg(s: usize, msg: *const WsaMsg, flags: u32, sent: *mut u32, ov: *mut Overlapped, routine: usize) -> i32;
}

/// OVERLAPPED on x64.
#[repr(C)]
pub struct Overlapped {
    internal: u64,
    internal_high: u64,
    offset: u32,
    offset_high: u32,
    event: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WsaBuf {
    len: u32,
    buf: *mut u8,
}

/// WSAMSG on x64.
#[repr(C)]
pub struct WsaMsg {
    name: *mut u8,
    name_len: i32,
    buffers: *mut WsaBuf,
    count: u32,
    control: WsaBuf,
    flags: u32,
}

/// TRANSMIT_FILE_BUFFERS on x64.
#[repr(C)]
pub struct TransmitBuffers {
    head: *const u8,
    head_len: u32,
    tail: *const u8,
    tail_len: u32,
}

const SOCKET_ERROR: i32 = -1;
const STATUS_PENDING: i32 = st::PENDING;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// A BOOL call's end: TRUE, or FALSE with the error set.
fn boolean(r: Result<(), i32>) -> i32 {
    match r {
        Ok(()) => 1,
        Err(e) => {
            // SAFETY: a plain call.
            unsafe { WSASetLastError(e) };
            0
        }
    }
}

/// Issues `code` on `s`: with the caller's OVERLAPPED (its event, or its
/// port; an event with the low bit set queues no packet), or waiting for
/// it to end when there is none. `Some(count)` when done, `None` when
/// left pending.
///
/// # Safety
/// The input (and what it points to) is valid for the request's life;
/// `ov` is NULL or the caller's OVERLAPPED.
unsafe fn issue(s: usize, code: u32, inp: &[u8], ov: *mut Overlapped) -> Result<Option<u64>, i32> {
    if ov.is_null() {
        // SAFETY: a new manual-reset event, not signaled.
        let ev = unsafe { CreateEventW(0, 1, 0, 0) };
        if ev == 0 {
            return Err(wsa::WSAENOBUFS);
        }
        let mut iosb = [0u64; 2];
        // SAFETY: our status block, which lives until the request ends
        // (waited for below).
        let r = unsafe { NtDeviceIoControlFile(s, ev, 0, 0, &mut iosb, code, inp.as_ptr(), inp.len() as u32, core::ptr::null_mut(), 0) };
        let status = if r == STATUS_PENDING {
            // SAFETY: our event; the status block is written before it is
            // set.
            unsafe {
                WaitForSingleObject(ev, u32::MAX);
                core::ptr::read_volatile(&iosb[0]) as u32 as i32
            }
        } else {
            r
        };
        // SAFETY: our event.
        unsafe { CloseHandle(ev) };
        if status < 0 {
            return Err(abi::wsa_overlapped_error(status));
        }
        // SAFETY: written by the kernel.
        return Ok(Some(unsafe { core::ptr::read_volatile(&iosb[1]) }));
    }
    // SAFETY: the caller's OVERLAPPED.
    let h = unsafe { (*ov).event };
    let (event, context) = (h & !1, if h & 1 != 0 { 0 } else { ov as usize });
    // SAFETY: the caller's OVERLAPPED, whose first two fields are the
    // status block the kernel writes.
    let r = unsafe {
        core::ptr::write_volatile(&mut (*ov).internal, STATUS_PENDING as u64);
        NtDeviceIoControlFile(s, event, 0, context, ov.cast(), code, inp.as_ptr(), inp.len() as u32, core::ptr::null_mut(), 0)
    };
    match r {
        STATUS_PENDING => Ok(None),
        r if (r as u32) >> 30 == 2 => Ok(None),
        r if r < 0 => Err(abi::wsa_error(r)),
        // SAFETY: written by the kernel.
        _ => Ok(Some(unsafe { core::ptr::read_volatile(&(*ov).internal_high) })),
    }
}

/// The end of an extension's BOOL call: TRUE (and the count) when done,
/// FALSE with WSA_IO_PENDING when pending.
///
/// # Safety
/// `count` is NULL or writable.
unsafe fn ended(r: Result<Option<u64>, i32>, count: *mut u32) -> i32 {
    boolean(r.and_then(|done| match done {
        Some(n) => {
            if !count.is_null() {
                // SAFETY: the caller's count.
                unsafe { count.write(n as u32) };
            }
            Ok(())
        }
        None => Err(wsa::WSA_IO_PENDING),
    }))
}

// ----------------------------------------------------------- AcceptEx ----

/// # Safety
/// `buf` is writable for `recv_len + local_len + remote_len` bytes until
/// the request ends; `received` NULL or writable; `ov` the caller's
/// OVERLAPPED (or NULL: then the call waits).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AcceptEx(listener: usize, accept: usize, buf: *mut u8, recv_len: u32, local_len: u32, remote_len: u32, received: *mut u32, ov: *mut Overlapped) -> i32 {
    let mut r = [0u8; 32];
    r[0..8].copy_from_slice(&(accept as u64).to_le_bytes());
    r[8..16].copy_from_slice(&(buf as u64).to_le_bytes());
    r[16..20].copy_from_slice(&recv_len.to_le_bytes());
    r[20..24].copy_from_slice(&local_len.to_le_bytes());
    r[24..28].copy_from_slice(&remote_len.to_le_bytes());
    // SAFETY: our request; the caller's buffer and OVERLAPPED.
    unsafe { ended(issue(listener, abi::ACCEPT_INTO, &r, ov), received) }
}

/// AcceptEx as WSAIoctl gives it (another entry point, as on Windows).
///
/// # Safety
/// As for [`AcceptEx`].
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn ExtAcceptEx(listener: usize, accept: usize, buf: *mut u8, recv_len: u32, local_len: u32, remote_len: u32, received: *mut u32, ov: *mut Overlapped) -> i32 {
    // SAFETY: as the caller says.
    unsafe { AcceptEx(listener, accept, buf, recv_len, local_len, remote_len, received, ov) }
}

/// The length of the SOCKADDR at `p` by its family: SOCKADDR_IN6's 28
/// bytes for AF_INET6 (piece 8), else SOCKADDR_IN's 16.
///
/// # Safety
/// `p` is readable for two bytes.
unsafe fn sockaddr_len(p: *const u8) -> i32 {
    const AF_INET6: u16 = 23;
    // SAFETY: as the caller says.
    if unsafe { (p as *const u16).read_unaligned() } == AF_INET6 { 28 } else { abi::SOCKADDR_IN as i32 }
}

/// Where AcceptEx put the addresses: each at the start of its slot.
///
/// # Safety
/// `buf` is an AcceptEx buffer of those lengths; the outputs are NULL or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetAcceptExSockaddrs(buf: *mut u8, recv_len: u32, local_len: u32, _remote_len: u32, local: *mut *mut u8, local_size: *mut i32, remote: *mut *mut u8, remote_size: *mut i32) {
    if buf.is_null() {
        return;
    }
    // SAFETY: the caller's buffer and outputs.
    unsafe {
        let l = buf.add(recv_len as usize);
        let r = l.add(local_len as usize);
        if !local.is_null() {
            local.write(l);
        }
        if !local_size.is_null() {
            local_size.write(sockaddr_len(l));
        }
        if !remote.is_null() {
            remote.write(r);
        }
        if !remote_size.is_null() {
            remote_size.write(sockaddr_len(r));
        }
    }
}

/// GetAcceptExSockaddrs as WSAIoctl gives it.
///
/// # Safety
/// As for [`GetAcceptExSockaddrs`].
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn ExtGetAcceptExSockaddrs(buf: *mut u8, recv_len: u32, local_len: u32, remote_len: u32, local: *mut *mut u8, local_size: *mut i32, remote: *mut *mut u8, remote_size: *mut i32) {
    // SAFETY: as the caller says.
    unsafe { GetAcceptExSockaddrs(buf, recv_len, local_len, remote_len, local, local_size, remote, remote_size) }
}

// ---------------------------------------------- ConnectEx, DisconnectEx ----

/// # Safety
/// `name` is readable for `len` bytes; `data` for `data_len` bytes;
/// `sent` NULL or writable; `ov` the caller's OVERLAPPED (or NULL).
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConnectEx(s: usize, name: *const u8, len: i32, data: *const u8, data_len: u32, sent: *mut u32, ov: *mut Overlapped) -> i32 {
    if name.is_null() || len < abi::SOCKADDR_IN as i32 {
        return boolean(Err(wsa::WSAEFAULT));
    }
    let n = (len as usize).min(abi::MAX_ADDRESS);
    let mut r = [0u8; 16 + abi::MAX_ADDRESS];
    r[0..8].copy_from_slice(&(data as u64).to_le_bytes());
    r[8..16].copy_from_slice(&(if data.is_null() { 0 } else { u64::from(data_len) }).to_le_bytes());
    // SAFETY: the caller's address.
    unsafe { core::ptr::copy_nonoverlapping(name, r.as_mut_ptr().add(16), n) };
    // SAFETY: our request; the caller's data and OVERLAPPED.
    unsafe { ended(issue(s, abi::CONNECT_EX, &r[..16 + n], ov), sent) }
}

/// The kernel's DISCONNECT: `info` is the count the request completes
/// with.
///
/// # Safety
/// `ov` is NULL or the caller's OVERLAPPED.
unsafe fn disconnect(s: usize, ov: *mut Overlapped, flags: u32, info: u64) -> Result<Option<u64>, i32> {
    let mut r = [0u8; 16];
    r[0..4].copy_from_slice(&(flags & (abi::TF_DISCONNECT | abi::TF_REUSE_SOCKET)).to_le_bytes());
    r[8..16].copy_from_slice(&info.to_le_bytes());
    // SAFETY: as the caller says.
    unsafe { issue(s, abi::DISCONNECT, &r, ov) }
}

/// # Safety
/// `ov` is NULL or the caller's OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DisconnectEx(s: usize, ov: *mut Overlapped, flags: u32, _reserved: u32) -> i32 {
    // SAFETY: as the caller says.
    unsafe { ended(disconnect(s, ov, flags, 0), core::ptr::null_mut()) }
}

// ------------------------------------------------------- TransmitFile ----

/// The bytes of `file` TransmitFile sends: from `offset`, `len` of them
/// (0: to the end), read into a buffer of the process heap.
fn read_file(file: usize, offset: u64, len: u32) -> Result<(*mut u8, usize), i32> {
    let mut size = 0i64;
    // SAFETY: the caller's file.
    if unsafe { GetFileSizeEx(file, &mut size) } == 0 {
        return Err(wsa::WSAEINVAL);
    }
    let left = (size.max(0) as u64).saturating_sub(offset);
    let n = if len == 0 { left } else { u64::from(len).min(left) } as usize;
    if n > abi::MAX_SEND {
        return Err(wsa::WSAENOBUFS);
    }
    if n == 0 {
        return Ok((core::ptr::null_mut(), 0));
    }
    // SAFETY: plain calls.
    let p = unsafe { HeapAlloc(GetProcessHeap(), 0, n) };
    if p.is_null() {
        return Err(wsa::WSAENOBUFS);
    }
    let free = || {
        // SAFETY: our block.
        unsafe { HeapFree(GetProcessHeap(), 0, p) };
    };
    // SAFETY: a new manual-reset event, not signaled.
    let ev = unsafe { CreateEventW(0, 1, 0, 0) };
    if ev == 0 {
        free();
        return Err(wsa::WSAENOBUFS);
    }
    let mut done = 0usize;
    let mut failed = false;
    while done < n {
        let at = offset + done as u64;
        // The low bit: no packet to a port the file may be bound to.
        let mut o = Overlapped { internal: 0, internal_high: 0, offset: at as u32, offset_high: (at >> 32) as u32, event: ev | 1 };
        let mut got = 0u32;
        let chunk = (n - done).min(1 << 24) as u32;
        // SAFETY: our buffer and OVERLAPPED; for an asynchronous file the
        // read ends before GetOverlappedResult returns.
        let ok = unsafe { ReadFile(file, p.add(done), chunk, &mut got, &mut o) != 0 || GetOverlappedResult(file, &mut o, &mut got, 1) != 0 };
        if !ok || got == 0 {
            failed = !ok;
            break;
        }
        done += got as usize;
    }
    // SAFETY: our event.
    unsafe { CloseHandle(ev) };
    if failed {
        free();
        return Err(wsa::WSAEINVAL);
    }
    Ok((p, done))
}

/// # Safety
/// `file` is NULL or a file handle; `buffers` NULL or the caller's
/// TRANSMIT_FILE_BUFFERS; `ov` NULL or the caller's OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TransmitFile(s: usize, file: usize, len: u32, _per_send: u32, ov: *mut Overlapped, buffers: *const TransmitBuffers, flags: u32) -> i32 {
    boolean((|| {
        let offset = if file == 0 {
            0
        } else if !ov.is_null() {
            // SAFETY: the caller's OVERLAPPED.
            unsafe { u64::from((*ov).offset) | u64::from((*ov).offset_high) << 32 }
        } else {
            let mut pos = 0i64;
            // SAFETY: the caller's file (FILE_CURRENT).
            unsafe { SetFilePointerEx(file, 0, &mut pos, 1) };
            pos.max(0) as u64
        };
        let (data, n) = if file == 0 { (core::ptr::null_mut(), 0) } else { read_file(file, offset, len)? };
        let mut v = [WsaBuf { len: 0, buf: core::ptr::null_mut() }; 3];
        let mut count = 0;
        let mut add = |p: *const u8, l: u32| {
            if !p.is_null() && l > 0 {
                v[count] = WsaBuf { len: l, buf: p as *mut u8 };
                count += 1;
            }
        };
        if !buffers.is_null() {
            // SAFETY: the caller's TRANSMIT_FILE_BUFFERS.
            let b = unsafe { buffers.read() };
            add(b.head, b.head_len);
            add(data, n as u32);
            add(b.tail, b.tail_len);
        } else {
            add(data, n as u32);
        }
        // Nothing to send is one empty buffer.
        let count = count.max(1);
        let disconnecting = flags & (abi::TF_DISCONNECT | abi::TF_REUSE_SOCKET) != 0;
        let mut t = [0u8; 40];
        // Overlapped (all of it, even on a non-blocking socket) with an
        // OVERLAPPED, or before the end.
        t[0..4].copy_from_slice(&(abi::XFER_VECTOR | if ov.is_null() && !disconnecting { 0 } else { abi::XFER_OVERLAPPED }).to_le_bytes());
        t[8..16].copy_from_slice(&(v.as_ptr() as u64).to_le_bytes());
        t[16..24].copy_from_slice(&(count as u64).to_le_bytes());
        // The kernel copies what it sends in the call: the file's buffer
        // can go once it returns.
        let r = if disconnecting {
            // The data first, then the end, which the caller's request
            // waits for.
            // SAFETY: our request; the caller's OVERLAPPED.
            unsafe { send_then_disconnect(s, &t, v[0].len > 0, ov, flags) }
        } else {
            // SAFETY: our request; the caller's OVERLAPPED.
            unsafe { issue(s, abi::SEND, &t, ov) }
        };
        if !data.is_null() {
            // SAFETY: our block.
            unsafe { HeapFree(GetProcessHeap(), 0, data) };
        }
        match r? {
            // Measured: with an OVERLAPPED, TransmitFile is reported
            // pending even when it is done at once (the completion is
            // there: the event set, the port's packet queued).
            Some(_) if ov.is_null() => Ok(()),
            _ => Err(wsa::WSA_IO_PENDING),
        }
    })())
}

/// TransmitFile's data sent before its end: the send's status block and
/// event, kept until the send is done.
struct Ending {
    iosb: [u64; 2],
    event: usize,
    s: usize,
    ov: *mut Overlapped,
    flags: u32,
}

/// Ends the caller's TransmitFile request, as the kernel would, with a
/// status it failed with (no port packet: a socket bound to a port gets
/// none for such a failure).
///
/// # Safety
/// `ov` is the caller's OVERLAPPED.
unsafe fn fail_request(ov: *mut Overlapped, status: i32) {
    // SAFETY: as the caller says.
    unsafe {
        core::ptr::write_volatile(&mut (*ov).internal_high, 0);
        core::ptr::write_volatile(&mut (*ov).internal, status as u32 as u64);
        let e = (*ov).event & !1;
        if e != 0 {
            SetEvent(e);
        }
    }
}

/// The DISCONNECT after the data, with the caller's OVERLAPPED, on a
/// thread of its own when the data's send was left pending.
unsafe extern "system" fn finish_ending(p: usize) -> u32 {
    // SAFETY: the Ending send_then_disconnect left for this thread.
    let e = unsafe { &mut *(p as *mut Ending) };
    // SAFETY: our event; the status block is written before it is set.
    let (status, sent) = unsafe {
        WaitForSingleObject(e.event, u32::MAX);
        (core::ptr::read_volatile(&e.iosb[0]) as u32 as i32, core::ptr::read_volatile(&e.iosb[1]))
    };
    // SAFETY: the caller's OVERLAPPED.
    unsafe {
        if status < 0 {
            fail_request(e.ov, status);
        } else if disconnect(e.s, e.ov, e.flags, sent).is_err() {
            fail_request(e.ov, st::INVALID_CONNECTION);
        }
        CloseHandle(e.event);
        HeapFree(GetProcessHeap(), 0, p as *mut u8);
    }
    0
}

/// TransmitFile with TF_DISCONNECT or TF_REUSE_SOCKET: sends all of the
/// data (`t`, overlapped: on a non-blocking socket too), then the end.
/// Without an OVERLAPPED both are waited for; with one, the end is the
/// caller's request, issued at once when the data was taken at once, else
/// once it has been (the call returns meanwhile).
///
/// # Safety
/// `t` is a SEND's transfer of the caller's buffers; `ov` NULL or the
/// caller's OVERLAPPED.
unsafe fn send_then_disconnect(s: usize, t: &[u8; 40], any: bool, ov: *mut Overlapped, flags: u32) -> Result<Option<u64>, i32> {
    if !any {
        // SAFETY: as the caller says.
        return unsafe { disconnect(s, ov, flags, 0) };
    }
    if ov.is_null() {
        // SAFETY: our request, waited for.
        let sent = unsafe { issue(s, abi::SEND, t, core::ptr::null_mut()) }?;
        // SAFETY: as the caller says.
        return unsafe { disconnect(s, ov, flags, sent.unwrap_or(0)) };
    }
    // SAFETY: plain calls.
    let (heap, event) = unsafe { (GetProcessHeap(), CreateEventW(0, 1, 0, 0)) };
    // SAFETY: as above.
    let p = unsafe { HeapAlloc(heap, 0, core::mem::size_of::<Ending>()) } as *mut Ending;
    if event == 0 || p.is_null() {
        // SAFETY: what was made.
        unsafe {
            if event != 0 {
                CloseHandle(event);
            }
            if !p.is_null() {
                HeapFree(heap, 0, p.cast());
            }
        }
        return Err(wsa::WSAENOBUFS);
    }
    // SAFETY: our block; the kernel copies the data in the call, and
    // writes the status block (no port packet: no context) before it sets
    // the event.
    let r = unsafe {
        p.write(Ending { iosb: [0; 2], event, s, ov, flags });
        NtDeviceIoControlFile(s, event, 0, 0, &mut (*p).iosb, abi::SEND, t.as_ptr(), 40, core::ptr::null_mut(), 0)
    };
    if r == STATUS_PENDING {
        // SAFETY: the caller's OVERLAPPED, pending until the thread ends
        // the request.
        unsafe { core::ptr::write_volatile(&mut (*ov).internal, STATUS_PENDING as u64) };
        // SAFETY: the thread takes the block.
        let th = unsafe { CreateThread(0, 0, finish_ending as *const () as usize, p as usize, 0, core::ptr::null_mut()) };
        if th != 0 {
            // SAFETY: our handle to the thread, which runs on.
            unsafe { CloseHandle(th) };
            return Ok(None);
        }
        // No thread: done here, waiting.
        // SAFETY: as finish_ending's caller.
        unsafe { finish_ending(p as usize) };
        return Ok(None);
    }
    // SAFETY: our block and event (the send is done).
    let sent = unsafe { (*p).iosb[1] };
    // SAFETY: as above.
    unsafe {
        CloseHandle(event);
        HeapFree(heap, 0, p.cast());
    }
    if r < 0 {
        return Err(abi::wsa_error(r));
    }
    // SAFETY: the caller's OVERLAPPED.
    unsafe { disconnect(s, ov, flags, sent) }
}

/// TransmitFile as WSAIoctl gives it.
///
/// # Safety
/// As for [`TransmitFile`].
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "system" fn ExtTransmitFile(s: usize, file: usize, len: u32, per_send: u32, ov: *mut Overlapped, buffers: *const TransmitBuffers, flags: u32) -> i32 {
    // SAFETY: as the caller says.
    unsafe { TransmitFile(s, file, len, per_send, ov, buffers, flags) }
}

// ------------------------------------------- WSARecvMsg and WSARecvEx ----

const SOL_SOCKET: i32 = 0xFFFF;
const SO_TYPE: i32 = 0x1008;
const MSG_TRUNC: u32 = 0x100;
const MSG_PARTIAL: u32 = 0x8000;

/// The socket's type (SOCK_STREAM or SOCK_DGRAM), or its error.
fn kind(s: usize) -> Result<i32, i32> {
    let mut v = 0i32;
    let mut len = 4;
    // SAFETY: our value.
    if unsafe { getsockopt(s, SOL_SOCKET, SO_TYPE, (&mut v as *mut i32).cast(), &mut len) } != 0 {
        // SAFETY: a plain call.
        return Err(unsafe { WSAGetLastError() });
    }
    Ok(v)
}

/// # Safety
/// `msg` is NULL or the caller's WSAMSG; `received` NULL or writable;
/// `ov` NULL or the caller's OVERLAPPED.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecvMsg(s: usize, msg: *mut WsaMsg, received: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    let fail = |e: i32| {
        // SAFETY: a plain call.
        unsafe { WSASetLastError(e) };
        SOCKET_ERROR
    };
    if msg.is_null() {
        return fail(wsa::WSAEFAULT);
    }
    match kind(s) {
        Ok(abi::SOCK_DGRAM) => {}
        Ok(_) => return fail(wsa::WSAEFAULT),
        Err(e) => return fail(e),
    }
    // SAFETY: the caller's WSAMSG.
    unsafe {
        let m = &mut *msg;
        // No control data (OpOS has none to give).
        m.control.len = 0;
        let (name, name_len) = if m.name.is_null() { (core::ptr::null_mut(), core::ptr::null_mut()) } else { (m.name, &mut m.name_len as *mut i32) };
        let r = WSARecvFrom(s, m.buffers, m.count, received, &mut m.flags, name, name_len, ov, routine);
        let e = if r != 0 { WSAGetLastError() } else { 0 };
        // Overlapped, a datagram cut short is reported pending (measured);
        // one that was there at once has its status already.
        let cut = e == wsa::WSAEMSGSIZE || (e == wsa::WSA_IO_PENDING && !ov.is_null() && core::ptr::read_volatile(&(*ov).internal) as u32 as i32 == st::BUFFER_OVERFLOW);
        if cut {
            m.flags = MSG_TRUNC;
        }
        r
    }
}

/// # Safety
/// `buf` is writable for `len` bytes; `flags` the caller's flags.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WSARecvEx(s: usize, buf: *mut u8, len: i32, flags: *mut i32) -> i32 {
    if flags.is_null() || len < 0 {
        // SAFETY: a plain call.
        unsafe { WSASetLastError(wsa::WSAEFAULT) };
        return SOCKET_ERROR;
    }
    let b = WsaBuf { len: len as u32, buf };
    let mut n = 0u32;
    // SAFETY: the caller's flags.
    let mut f = unsafe { flags.read() } as u32;
    // SAFETY: the caller's buffer.
    let r = unsafe { WSARecv(s, &b, 1, &mut n, &mut f, core::ptr::null_mut(), 0) };
    if r == 0 {
        // SAFETY: the caller's flags.
        unsafe { flags.write(f as i32) };
        return n as i32;
    }
    // SAFETY: a plain call.
    if unsafe { WSAGetLastError() } == wsa::WSAEMSGSIZE {
        // Measured: the bytes that fitted, with MSG_PARTIAL.
        // SAFETY: as above.
        unsafe { flags.write(MSG_PARTIAL as i32) };
        return n as i32;
    }
    SOCKET_ERROR
}

/// WSASendMsg, as WSAIoctl gives it (ws2_32's export does the work).
///
/// # Safety
/// As ws2_32's WSASendMsg.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ExtWSASendMsg(s: usize, msg: *const WsaMsg, flags: u32, sent: *mut u32, ov: *mut Overlapped, routine: usize) -> i32 {
    // SAFETY: passed on.
    unsafe { WSASendMsg(s, msg, flags, sent, ov, routine) }
}
