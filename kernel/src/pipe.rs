//! Anonymous pipes (`CreatePipe`): a ring buffer between one read end and
//! one write end.
//!
//! Each end is an [`End`]; every handle to it (duplicated or inherited)
//! shares it, so an end is closed when its last handle is. A read returns
//! what is buffered (at most what was asked for), waiting until there is
//! something; once the write end is closed and the buffer is empty it
//! fails with STATUS_PIPE_BROKEN (kernel32 reports ERROR_BROKEN_PIPE, which
//! the C runtimes treat as the end of the data). A write waits while the
//! buffer is full and returns when all its bytes are in; once the read end
//! is closed it fails with STATUS_PIPE_CLOSING.
//!
//! A read takes its bytes under a per-pipe lock and hands them to the
//! caller's copy; if that fails (a buffer that cannot be written), the
//! bytes go back to the front of the pipe, unread, so nothing is lost
//! (Windows checks the buffer before it takes any data).

use crate::ntstatus::*;
use crate::sched::{Mutex, WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// Buffer size when CreatePipe asks for 0 (Windows's default as well).
pub const DEFAULT_SIZE: usize = 4096;
/// The largest buffer a pipe gets, whatever is asked for.
pub const MAX_SIZE: usize = 1 << 20;

struct State {
    buf: VecDeque<u8>,
    capacity: usize,
    read_open: bool,
    write_open: bool,
}

pub struct Pipe {
    state: SpinLock<State>,
    /// Readers waiting for data (or for the write end to close).
    readers: WaitQueue,
    /// Writers waiting for room (or for the read end to close).
    writers: WaitQueue,
    /// Held by a reader from taking bytes until they are copied out (or
    /// put back), so that readers never see the data out of order.
    take: Mutex<()>,
}

/// One end of a pipe.
pub struct End {
    pub pipe: Arc<Pipe>,
    pub write: bool,
}

impl Drop for End {
    fn drop(&mut self) {
        {
            let mut s = self.pipe.state.lock();
            if self.write {
                s.write_open = false;
            } else {
                s.read_open = false;
            }
        }
        self.pipe.readers.wake_all();
        self.pipe.writers.wake_all();
    }
}

/// A new pipe with a buffer of `size` bytes (0 = the default); returns its
/// read and write ends.
pub fn create(size: usize) -> Result<(Arc<End>, Arc<End>), NtStatus> {
    let capacity = if size == 0 { DEFAULT_SIZE } else { size.clamp(1, MAX_SIZE) };
    let mut buf = VecDeque::new();
    if buf.try_reserve_exact(capacity).is_err() || !crate::mm::pmm::user_headroom(capacity.div_ceil(4096) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    let pipe = Arc::new(Pipe {
        state: SpinLock::new(State { buf, capacity, read_open: true, write_open: true }),
        readers: WaitQueue::new(),
        writers: WaitQueue::new(),
        take: Mutex::new(()),
    });
    Ok((Arc::new(End { pipe: pipe.clone(), write: false }), Arc::new(End { pipe, write: true })))
}

impl Pipe {
    /// Takes up to `max` buffered bytes, waiting until there are some.
    /// Ok(empty) only for `max == 0`.
    pub fn read(&self, max: usize, interrupted: impl Fn() -> bool) -> Result<Vec<u8>, NtStatus> {
        let mut out = Vec::new();
        self.read_into(max, interrupted, |data| {
            out = data.to_vec();
            Ok(())
        })?;
        Ok(out)
    }

    /// Takes up to `max` buffered bytes (waiting until there are some) and
    /// hands them to `deliver`; returns how many. If `deliver` fails, the
    /// bytes are put back at the front, unread, and its error returned.
    pub fn read_into(&self, max: usize, interrupted: impl Fn() -> bool, deliver: impl FnOnce(&[u8]) -> Result<(), NtStatus>) -> Result<usize, NtStatus> {
        if max == 0 {
            deliver(&[])?;
            return Ok(0);
        }
        loop {
            {
                let _take = self.take.lock();
                let taken = {
                    let mut s = self.state.lock();
                    if s.buf.is_empty() {
                        if !s.write_open {
                            return Err(PIPE_BROKEN);
                        }
                        None
                    } else {
                        let n = max.min(s.buf.len());
                        let mut out = Vec::new();
                        if out.try_reserve_exact(n).is_err() {
                            return Err(INSUFFICIENT_RESOURCES);
                        }
                        out.extend(s.buf.drain(..n));
                        Some(out)
                    }
                };
                if let Some(data) = taken {
                    return match deliver(&data) {
                        Ok(()) => {
                            self.writers.wake_all();
                            Ok(data.len())
                        }
                        Err(e) => {
                            {
                                let mut s = self.state.lock();
                                for &b in data.iter().rev() {
                                    s.buf.push_front(b);
                                }
                            }
                            // Another reader may have found the pipe empty
                            // meanwhile.
                            self.readers.wake_all();
                            Err(e)
                        }
                    };
                }
            }
            let r = self.readers.wait_timeout(
                || {
                    let s = self.state.lock();
                    !s.buf.is_empty() || !s.write_open
                },
                None,
                &interrupted,
            );
            if r == WaitResult::Interrupted {
                return Err(THREAD_IS_TERMINATING);
            }
        }
    }

    /// Adds all of `data`, waiting for room as needed. On failure returns
    /// the status and how many bytes went in.
    pub fn write(&self, data: &[u8], interrupted: impl Fn() -> bool) -> Result<(), (NtStatus, usize)> {
        let mut done = 0;
        loop {
            {
                let mut s = self.state.lock();
                if !s.read_open {
                    return Err((PIPE_CLOSING, done));
                }
                let room = s.capacity - s.buf.len();
                let n = room.min(data.len() - done);
                s.buf.extend(&data[done..done + n]);
                done += n;
            }
            self.readers.wake_all();
            if done == data.len() {
                return Ok(());
            }
            let r = self.writers.wait_timeout(
                || {
                    let s = self.state.lock();
                    s.buf.len() < s.capacity || !s.read_open
                },
                None,
                &interrupted,
            );
            if r == WaitResult::Interrupted {
                return Err((THREAD_IS_TERMINATING, done));
            }
        }
    }

    /// (bytes buffered, a copy of the first `max` of them, write end open).
    pub fn peek(&self, max: usize) -> Result<(usize, Vec<u8>, bool), NtStatus> {
        let s = self.state.lock();
        let n = max.min(s.buf.len());
        let mut out = Vec::new();
        if out.try_reserve_exact(n).is_err() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        out.extend(s.buf.iter().take(n));
        Ok((s.buf.len(), out, s.write_open))
    }

    /// Bytes buffered.
    pub fn available(&self) -> usize {
        self.state.lock().buf.len()
    }

    pub fn capacity(&self) -> usize {
        self.state.lock().capacity
    }
}
