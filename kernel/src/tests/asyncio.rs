//! Self-tests for asynchronous I/O: file objects signaled by completions,
//! completion ports, anonymous and named pipes with requests that wait,
//! complete and are cancelled.

use super::TestResult;
use crate::arch::cpu;
use crate::io::{Completion, FileIo, Irp, Packet, Port, PortHandle};
use crate::npfs::{self, End, Outcome, State};
use crate::ntstatus::{self as nt, *};
use crate::proc::dispatcher::{self, WAIT_0, Waitable};
use crate::proc::event::Event;
use crate::{sched, time};
use alloc::format;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

const READ: u32 = 0x0012_0089;
const WRITE: u32 = 0x0012_0116;

fn after_ms(ms: u64) -> u64 {
    cpu::rdtsc() + time::us_to_ticks(ms * 1000)
}

/// True if `e` is signaled (a wait of no time).
fn set(e: &Arc<Event>) -> bool {
    dispatcher::wait(&[Waitable::Event(e.clone())], false, Some(0), false, || false) == Ok(WAIT_0)
}

fn read(end: &End, len: usize) -> Result<(Arc<Irp>, Outcome), NtStatus> {
    let irp = Irp::detached(&end.io, len);
    let o = end.read(&irp)?;
    Ok((irp, o))
}

fn write(end: &End, data: &[u8]) -> Result<(Arc<Irp>, Outcome), NtStatus> {
    let irp = Irp::detached(&end.io, data.len());
    let o = end.write(&irp, data.to_vec())?;
    Ok((irp, o))
}

fn got(o: &Outcome) -> Option<(NtStatus, &[u8])> {
    match o {
        Outcome::Read(s, d) => Some((*s, d)),
        _ => None,
    }
}

pub fn file_objects_signal_on_completion() -> TestResult {
    // A file object starts signaled; an I/O clears it as it starts and sets
    // it as it completes, unless the caller gave an event of its own.
    let f = FileIo::new(false);
    check!(set(&f.event), "a new file object is not signaled");
    let c = Completion::start(&f, None, 0, 0, 0).map_err(|e| format!("start: {}", nt::name(e)))?;
    check!(!set(&f.event), "starting an I/O left the file object signaled");
    c.finish(None, SUCCESS, 5, false);
    check!(set(&f.event), "a completed I/O did not signal the file object");
    let e = Arc::new(Event::new(true, false));
    let c = Completion::start(&f, Some(e.clone()), 0, 0, 0).map_err(|e| format!("start: {}", nt::name(e)))?;
    c.finish(None, SUCCESS, 0, false);
    check!(set(&e) && !set(&f.event), "with an event, an asynchronous file object was signaled too");
    // A synchronous file object is signaled whatever the caller passed.
    let sf = FileIo::new(true);
    let e2 = Arc::new(Event::new(true, false));
    Completion::start(&sf, Some(e2.clone()), 0, 0, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 0, true);
    check!(set(&e2) && set(&sf.event), "a synchronous file object's completion signaled {} {}", set(&e2), set(&sf.event));
    // FILE_SKIP_SET_EVENT_ON_HANDLE.
    f.add_notify(crate::io::SKIP_SET_EVENT_ON_HANDLE);
    Completion::start(&f, None, 0, 0, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 0, false);
    check!(!set(&f.event), "FILE_SKIP_SET_EVENT_ON_HANDLE did not keep the event clear");
    // Console output handles are file objects too.
    let out = crate::wincon::Endpoint::new(crate::wincon::system(), false);
    check!(set(&out.io.event), "a console output handle is not signaled");
    Ok(())
}

pub fn completion_ports_queue_packets() -> TestResult {
    let port = Port::new();
    let w = Waitable::Port(port.clone());
    check!(dispatcher::wait(core::slice::from_ref(&w), false, Some(0), false, || false) == Ok(TIMEOUT), "an empty port is signaled");
    for k in 1..=3u64 {
        port.post(Packet { key: k, context: k * 10, status: SUCCESS, info: k }).map_err(|e| format!("post: {}", nt::name(e)))?;
    }
    // A wait sees the packets without taking one.
    check!(dispatcher::wait(core::slice::from_ref(&w), false, Some(0), false, || false) == Ok(WAIT_0));
    check!(port.queued() == 3, "a wait took a packet");
    let two = port.remove(2, None, false).map_err(|e| format!("remove: {}", nt::name(e)))?;
    check!(two.iter().map(|p| p.key).collect::<Vec<_>>() == [1, 2], "packets out of order: {two:?}");
    let one = port.remove(5, None, false).map_err(|e| format!("remove: {}", nt::name(e)))?;
    check!(one.len() == 1 && one[0].context == 30);
    check!(port.remove(1, Some(after_ms(10)), false) == Err(TIMEOUT));
    // A thread waiting gets a packet posted later.
    let out = Arc::new(AtomicU64::new(0));
    let t = {
        let (port, out) = (port.clone(), out.clone());
        sched::spawn("port-taker", move || {
            if let Ok(p) = port.remove(1, Some(after_ms(5000)), false) {
                out.store(p[0].key, Ordering::SeqCst);
            }
        })
    };
    sched::sleep_ms(10);
    port.post(Packet { key: 77, context: 0, status: SUCCESS, info: 0 }).map_err(|e| format!("post: {}", nt::name(e)))?;
    t.join();
    check!(out.load(Ordering::SeqCst) == 77, "the waiting thread got {}", out.load(Ordering::SeqCst));
    // Closing the last handle ends waits with STATUS_ABANDONED_WAIT_0.
    let handle = Arc::new(PortHandle(port.clone()));
    let t = {
        let (port, out) = (port.clone(), out.clone());
        sched::spawn("port-abandoned", move || {
            let r = port.remove(1, Some(after_ms(5000)), false);
            out.store(r.err().map_or(1, |e| e as u32 as u64), Ordering::SeqCst);
        })
    };
    sched::sleep_ms(10);
    drop(handle);
    t.join();
    check!(out.load(Ordering::SeqCst) == ABANDONED_WAIT_0 as u64, "a wait on a closed port gave {:#x}", out.load(Ordering::SeqCst));
    // A file bound to a port: completions become packets (none for a
    // success the call itself returns when told to skip those); bound
    // once; no APC routines.
    let port = Port::new();
    let f = FileIo::new(false);
    f.bind(port.clone(), 9).map_err(|e| format!("bind: {}", nt::name(e)))?;
    check!(f.bind(port.clone(), 9) == Err(INVALID_PARAMETER), "a file was bound twice");
    check!(Completion::start(&f, None, 0x1000, 1, 0).err() == Some(INVALID_PARAMETER), "an APC routine was taken on a bound file");
    Completion::start(&f, None, 0, 0x55, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 3, true);
    Completion::start(&f, None, 0, 0, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 3, true);
    let p = port.remove(4, Some(after_ms(10)), false).map_err(|e| format!("remove: {}", nt::name(e)))?;
    check!(p == [Packet { key: 9, context: 0x55, status: SUCCESS, info: 3 }], "bound file packets: {p:?}");
    f.add_notify(crate::io::SKIP_COMPLETION_PORT_ON_SUCCESS);
    Completion::start(&f, None, 0, 0x66, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 1, true);
    Completion::start(&f, None, 0, 0x77, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, SUCCESS, 2, false);
    Completion::start(&f, None, 0, 0x88, 0).map_err(|e| format!("start: {}", nt::name(e)))?.finish(None, BUFFER_OVERFLOW, 4, true);
    let p = port.remove(4, Some(after_ms(10)), false).map_err(|e| format!("remove: {}", nt::name(e)))?;
    check!(p.iter().map(|k| k.context).collect::<Vec<_>>() == [0x77, 0x88], "skip on success: {p:?}");
    Ok(())
}

pub fn anonymous_pipes_quota_and_end() -> TestResult {
    let (r, w) = npfs::create_anonymous(16, READ, WRITE);
    // A write of 100 bytes waits until all but 16 are read; its data is
    // readable at once.
    let data: Vec<u8> = (0..100u8).collect();
    let (wirp, o) = write(&w, &data).map_err(|e| format!("write: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Pending), "a write beyond the quota did not wait");
    let mut all = Vec::new();
    while all.len() < 100 {
        let (_, o) = read(&r, 7).map_err(|e| format!("read: {}", nt::name(e)))?;
        let (s, d) = got(&o).ok_or("a read with data waiting did not complete")?;
        check!(s == SUCCESS && !d.is_empty() && d.len() <= 7, "a read gave {} bytes, {:#x}", d.len(), s);
        all.extend_from_slice(d);
        let left = 100 - all.len();
        check!(wirp.result().is_some() == (left <= 16), "with {left} bytes left the write is done: {}", wirp.result().is_some());
    }
    check!(all == data, "the data came out changed");
    check!(wirp.result() == Some((SUCCESS, 100)));
    // Peeking leaves the data; a write that fits completes at once.
    let (_, o) = write(&w, b"abc").map_err(|e| format!("write: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Wrote(SUCCESS, 3)));
    let (state, available, _, _, peeked) = r.peek(2).map_err(|e| format!("peek: {}", nt::name(e)))?;
    check!(state == State::Connected && available == 3 && peeked == b"ab", "peek gave {state:?} {available} {peeked:?}");
    let (_, o) = read(&r, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((SUCCESS, &b"abc"[..])));
    // A read of nothing waits for data, and takes none.
    let (zirp, o) = read(&r, 0).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Pending), "a read of 0 bytes did not wait for data");
    // A waiting read gets the next write; closing the write end ends the
    // next one with STATUS_PIPE_BROKEN.
    let (rirp, o) = read(&r, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Pending));
    write(&w, b"xyz").map_err(|e| format!("write: {}", nt::name(e)))?;
    check!(zirp.result() == Some((SUCCESS, 0)) && rirp.result() == Some((SUCCESS, 3)) && rirp.kernel_data() == b"xyz", "waiting reads got {:?} {:?}", zirp.result(), rirp.result());
    let (rirp, _) = read(&r, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    drop(w);
    check!(rirp.result() == Some((PIPE_BROKEN, 0)), "a waiting read got {:?} when the write end closed", rirp.result());
    check!(read(&r, 10).err() == Some(PIPE_BROKEN));
    check!(r.peek(10).err() == Some(PIPE_BROKEN));
    // Writes fail once the read end is gone, also those waiting for room.
    let (r3, w3) = npfs::create_anonymous(8, READ, WRITE);
    let (wirp, _) = write(&w3, &[7u8; 20]).map_err(|e| format!("write: {}", nt::name(e)))?;
    drop(r3);
    check!(wirp.result() == Some((PIPE_CLOSING, 0)), "a waiting write got {:?}", wirp.result());
    check!(write(&w3, b"x").err() == Some(PIPE_CLOSING));
    // A size of 0 is the default.
    let (r4, _w4) = npfs::create_anonymous(0, READ, WRITE);
    check!(r4.instance.quota() == (npfs::DEFAULT_SIZE, npfs::DEFAULT_SIZE));
    Ok(())
}

/// A request is done only once its completion is written: a thread that
/// waits for it (a synchronous handle's) must not return while another
/// thread is still copying the data and writing the status block. And a
/// cancel that comes before a request is queued is not lost.
pub fn requests_done_only_when_written() -> TestResult {
    let (r, w) = npfs::create_anonymous(64, READ, WRITE);
    let (rirp, o) = read(&r, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Pending));
    // The writer completes the read and stops for 30 ms after taking it.
    crate::io::set_test_complete_hold(30_000);
    let writer = sched::spawn("pipe-writer", move || {
        let _ = write(&w, b"xyz");
    });
    sched::sleep_ms(10);
    let completing = rirp.result();
    let r1 = rirp.wait();
    let data = rirp.kernel_data();
    crate::io::set_test_complete_hold(0);
    writer.join();
    check!(completing.is_none(), "a read being completed already had a result: {completing:?}");
    check!(r1 == Ok((SUCCESS, 3)) && data == b"xyz", "the wait returned {r1:?} with {data:?} in the buffer");
    // CancelIoEx between listing a request and queueing it.
    let (r2, _w2) = npfs::create_anonymous(64, READ, WRITE);
    let irp = Irp::detached(&r2.io, 10);
    irp.cancel();
    check!(irp.result().is_none(), "a request not queued yet completed when cancelled");
    check!(matches!(r2.read(&irp), Ok(Outcome::Pending)), "the read did not wait");
    irp.cancel_if_requested();
    check!(irp.result() == Some((CANCELLED, 0)), "a cancel before the request was queued was lost: {:?}", irp.result());
    Ok(())
}

pub fn named_pipes_messages_and_states() -> TestResult {
    const NAME: &str = "opos-selftest-pipe";
    let create = |max| npfs::create_server(NAME, READ | WRITE, false, true, true, false, npfs::DUPLEX, max, [64, 64], -100_000, false);
    let (s, existed) = create(2).map_err(|e| format!("create: {}", nt::name(e)))?;
    check!(!existed && s.state() == State::Listening);
    check!(read(&s, 10).err() == Some(npfs::PIPE_LISTENING));
    check!(npfs::wait_listening(NAME, Some(-10_000)).is_ok(), "no listening instance seen");
    check!(npfs::wait_listening("opos-no-such-pipe", Some(-10_000)) == Err(OBJECT_NAME_NOT_FOUND));
    let listen = Irp::detached(&s.io, 0);
    check!(matches!(s.listen(&listen), Ok(Outcome::Pending)), "ConnectNamedPipe did not wait");
    // Names ignore case; the client completes the listen.
    let c = npfs::open_client("OPOS-SelfTest-Pipe", READ | WRITE, false).map_err(|e| format!("open: {}", nt::name(e)))?;
    check!(listen.result() == Some((SUCCESS, 0)) && s.state() == State::Connected);
    check!(npfs::open_client(NAME, READ, false).err() == Some(npfs::PIPE_NOT_AVAILABLE));
    check!(npfs::wait_listening(NAME, Some(-10_000)) == Err(npfs::IO_TIMEOUT));
    check!(s.listen(&Irp::detached(&s.io, 0)).err() == Some(npfs::PIPE_CONNECTED));
    // Messages: a short read gets the start and STATUS_BUFFER_OVERFLOW.
    write(&c, b"0123456789").map_err(|e| format!("write: {}", nt::name(e)))?;
    let (_, o) = read(&s, 4).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((BUFFER_OVERFLOW, &b"0123"[..])));
    let (state, available, messages, length, peeked) = s.peek(3).map_err(|e| format!("peek: {}", nt::name(e)))?;
    check!(state == State::Connected && available == 6 && messages == 1 && length == 6 && peeked == b"456", "peek gave {available} {messages} {length} {peeked:?}");
    let (_, o) = read(&s, 100).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((SUCCESS, &b"456789"[..])));
    // An empty message; a read of 0 bytes takes it.
    write(&c, b"").map_err(|e| format!("write: {}", nt::name(e)))?;
    write(&c, b"next").map_err(|e| format!("write: {}", nt::name(e)))?;
    let (_, o) = read(&s, 0).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((SUCCESS, &b""[..])));
    let (_, o) = read(&s, 0).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((BUFFER_OVERFLOW, &b""[..])), "a read of 0 bytes before a message");
    let (_, o) = read(&s, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((SUCCESS, &b"next"[..])));
    // The quota: writes complete once everything up to their end fits.
    let (w1, _) = write(&c, &[1u8; 100]).map_err(|e| format!("write: {}", nt::name(e)))?;
    let (w2, _) = write(&c, &[2u8; 10]).map_err(|e| format!("write: {}", nt::name(e)))?;
    check!(w1.result().is_none() && w2.result().is_none());
    read(&s, 30).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(w1.result().is_none() && w2.result().is_none(), "writes completed with 80 bytes queued");
    read(&s, 40).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(w1.result() == Some((SUCCESS, 100)) && w2.result() == Some((SUCCESS, 10)), "with 40 bytes queued: {:?} {:?}", w1.result(), w2.result());
    let (_, o) = read(&s, 100).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o).map(|(s, d)| (s, d.len())) == Some((SUCCESS, 30)));
    read(&s, 100).map_err(|e| format!("read: {}", nt::name(e)))?;
    // A waiting read is cancelled.
    let (rirp, o) = read(&s, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(matches!(o, Outcome::Pending));
    rirp.cancel();
    check!(rirp.result() == Some((CANCELLED, 0)), "a cancelled read: {:?}", rirp.result());
    // Disconnecting cuts the client off; listening again takes a new one,
    // and the old client's handle closing does not disturb it.
    s.disconnect().map_err(|e| format!("disconnect: {}", nt::name(e)))?;
    check!(read(&c, 10).err() == Some(npfs::PIPE_DISCONNECTED) && write(&s, b"x").err() == Some(npfs::PIPE_DISCONNECTED));
    check!(s.peek(10).err() == Some(npfs::INVALID_PIPE_STATE));
    check!(s.disconnect() == Err(npfs::PIPE_DISCONNECTED));
    check!(npfs::open_client(NAME, READ, false).err() == Some(npfs::PIPE_NOT_AVAILABLE), "a disconnected instance took a client");
    let listen = Irp::detached(&s.io, 0);
    check!(matches!(s.listen(&listen), Ok(Outcome::Pending)));
    let c2 = npfs::open_client(NAME, READ | WRITE, false).map_err(|e| format!("open: {}", nt::name(e)))?;
    drop(c);
    check!(s.state() == State::Connected, "the old client's close reached the new connection");
    // A second instance; over the maximum there is none.
    let (s2, existed) = create(2).map_err(|e| format!("create: {}", nt::name(e)))?;
    check!(existed && create(2).err() == Some(npfs::INSTANCE_NOT_AVAILABLE));
    drop(s2);
    // The client closes: the server reads what is left, then the end.
    write(&c2, b"last").map_err(|e| format!("write: {}", nt::name(e)))?;
    drop(c2);
    check!(s.state() == State::Closing);
    check!(write(&s, b"x").err() == Some(PIPE_CLOSING));
    let (_, o) = read(&s, 10).map_err(|e| format!("read: {}", nt::name(e)))?;
    check!(got(&o) == Some((SUCCESS, &b"last"[..])));
    check!(read(&s, 10).err() == Some(PIPE_BROKEN));
    check!(s.listen(&Irp::detached(&s.io, 0)).err() == Some(PIPE_CLOSING));
    drop(s);
    check!(npfs::wait_listening(NAME, Some(-10_000)) == Err(OBJECT_NAME_NOT_FOUND), "the pipe outlived its instances");
    Ok(())
}
