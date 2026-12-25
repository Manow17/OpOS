//! Callbacks for overlapped I/O: what kernel32's `CreateThreadpoolIo` and
//! `StartThreadpoolIo` are built on.
//!
//! All files of these objects report to one completion port, which one
//! thread reads; it queues the callback of the object an operation belongs
//! to. The application announces each operation before it starts it
//! ([`OpTpStartIo`]) and takes it back if the operation fails at once
//! ([`OpTpCancelIo`]), so an object knows what is still to come.
//!
//! Measured on Windows (k32tpio.c): waiting for the callbacks also waits for
//! the operations announced; with "cancel" it does not, and their callbacks
//! are not called any more. An object that is closed still gets the callbacks
//! of its operations.

use super::*;
use crate::nt::{NtCreateIoCompletion, NtRemoveIoCompletion, NtSetInformationFile};
use core::sync::atomic::{AtomicUsize, Ordering};

const IO_COMPLETION_ALL_ACCESS: usize = 0x1F_0003;
const FILE_COMPLETION_INFORMATION: usize = 30;

/// What an operation ended with.
pub(super) struct Completion {
    overlapped: usize,
    status: i32,
    bytes: usize,
}

/// The operations of an I/O object.
#[derive(Default)]
pub(super) struct Operations {
    /// Announced and not over.
    outstanding: u32,
    /// Not over either, but their callbacks were cancelled.
    ignored: u32,
    /// Over; their callbacks are queued, the oldest first.
    over: VecDeque<Completion>,
}

impl Operations {
    /// Forgets the callbacks that are queued.
    pub(super) fn clear(&mut self) {
        self.over.clear();
    }
}

/// PTP_WIN32_IO_CALLBACK: instance, context, OVERLAPPED, error, bytes, object.
type IoFn = unsafe extern "system" fn(usize, usize, usize, u32, usize, usize);

/// The completion port, once there is one.
static PORT: AtomicUsize = AtomicUsize::new(0);

/// The port, made with its thread at the first use.
fn port() -> Result<usize, i32> {
    lock();
    let mut port = PORT.load(Ordering::Relaxed);
    let mut status = STATUS_SUCCESS;
    if port == 0 {
        // SAFETY: a valid out pointer.
        status = unsafe { NtCreateIoCompletion(&raw mut port as usize, IO_COMPLETION_ALL_ACCESS, 0, 0) };
        if status >= 0 && !create_thread(port_main, port, 0, 0) {
            // SAFETY: the handle just made.
            unsafe { NtClose(port) };
            status = STATUS_NO_MEMORY;
        }
        if status >= 0 {
            PORT.store(port, Ordering::Relaxed);
        }
    }
    unlock();
    if status < 0 { Err(status) } else { Ok(port) }
}

/// Reads the port: each packet's key is the object.
unsafe extern "system" fn port_main(port: usize) -> u32 {
    loop {
        let (mut object, mut overlapped, mut iosb) = (0usize, 0usize, [0usize; 2]);
        // SAFETY: valid out pointers.
        let s = unsafe { NtRemoveIoCompletion(port, &raw mut object as usize, &raw mut overlapped as usize, iosb.as_mut_ptr() as usize, 0) };
        if s < 0 {
            // The application closed a handle that was not its own.
            return 0;
        }
        let o = object as *mut Object;
        lock();
        // SAFETY: the operation holds a reference on its object.
        unsafe {
            if (*o).io.ignored > 0 {
                (*o).io.ignored -= 1;
            } else {
                (*o).io.outstanding = (*o).io.outstanding.saturating_sub(1);
                (*o).io.over.push_back(Completion { overlapped, status: iosb[0] as i32, bytes: iosb[1] });
                post(o, WAIT_OBJECT_0);
            }
            LOCK.done.wake_all();
            unref(o, 1);
        }
        unlock();
    }
}

/// What the callback of `o` that starts now is about.
///
/// # Safety
/// The lock is held.
pub(super) unsafe fn next(o: *mut Object) -> Option<Completion> {
    // SAFETY: the caller's contract.
    unsafe { (*o).io.over.pop_front() }
}

/// Calls the application's callback.
///
/// # Safety
/// `callback` is a PTP_WIN32_IO_CALLBACK.
pub(super) unsafe fn call(callback: usize, instance: usize, context: usize, o: usize, done: Option<Completion>) {
    let Some(done) = done else { return };
    let error = if done.status < 0 { opos_rtl::error::from_status(done.status) } else { 0 };
    // SAFETY: the caller's contract.
    unsafe { core::mem::transmute::<usize, IoFn>(callback)(instance, context, done.overlapped, error, done.bytes, o) }
}

/// Makes an I/O object for `file`, which must have been opened for overlapped
/// I/O and belong to no completion port yet.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpAllocIo(out: *mut usize, file: usize, callback: usize, context: usize, env: usize) -> i32 {
    let port = match port() {
        Ok(port) => port,
        Err(s) => return s,
    };
    // SAFETY: the application's environment.
    let o = match unsafe { new_object(Kind::Io, callback, context, env, false, false) } {
        Ok(o) => o as usize,
        Err(s) => return s,
    };
    let (information, mut iosb) = ([port, o], [0usize; 2]);
    // SAFETY: a FILE_COMPLETION_INFORMATION; then the application's out
    // pointer.
    unsafe {
        let s = NtSetInformationFile(file, iosb.as_mut_ptr() as usize, information.as_ptr() as usize, 16, FILE_COMPLETION_INFORMATION);
        if s < 0 {
            release_object(o);
            return s;
        }
        out.write(o);
    }
    STATUS_SUCCESS
}

/// The application is about to start an operation.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpStartIo(object: usize) {
    let o = object as *mut Object;
    lock();
    // SAFETY: the application's object.
    unsafe {
        (*o).io.outstanding += 1;
        (*o).refs += 1;
    }
    unlock();
}

/// The operation announced last did not start.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpCancelIo(object: usize) {
    let o = object as *mut Object;
    lock();
    // SAFETY: the application's object.
    unsafe {
        if (*o).io.outstanding > 0 {
            (*o).io.outstanding -= 1;
            LOCK.done.wake_all();
            unref(o, 1);
        } else if (*o).io.ignored > 0 {
            // (A wait with "cancel" came between.)
            (*o).io.ignored -= 1;
            unref(o, 1);
        }
    }
    unlock();
}

/// Waits for the operations announced and their callbacks, or cancels the
/// callbacks that have not started and waits for the running ones.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpWaitForIo(object: usize, cancel: u32) {
    if RtlDllShutdownInProgress() != 0 {
        return;
    }
    let o = object as *mut Object;
    lock();
    // SAFETY: the application's object; the extra reference keeps it while
    // the lock is released.
    unsafe {
        (*o).refs += 1;
        if cancel != 0 {
            ignore(o);
        } else {
            wait_operations(o);
        }
        unref(o, 1);
    }
    unlock();
    wait_callbacks(object, cancel);
}

/// Waits for the operations announced.
///
/// # Safety
/// The lock is held; `o` does not go away meanwhile.
pub(super) unsafe fn wait_operations(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe {
        while (*o).io.outstanding > 0 {
            sleep_on(&LOCK.done, None);
        }
    }
}

/// The callbacks of the operations under way are not wanted any more.
///
/// # Safety
/// The lock is held.
pub(super) unsafe fn ignore(o: *mut Object) {
    // SAFETY: the caller's contract.
    unsafe { (*o).io.ignored += core::mem::take(&mut (*o).io.outstanding) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpTpReleaseIo(object: usize) {
    release_object(object);
}
