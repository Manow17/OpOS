//! The steps of a request: taken at once, or in an asynchronous session one
//! after another on a thread of the pool, each telling how it went. Closing a
//! request, also from a callback, ends the step it is at: nothing more is
//! sent, and that it is closed is told last, before a waiting call returns
//! (measured with whsend.c).

use crate::object::*;
use crate::steps::{Done, Step};
use alloc::sync::Arc;
use opos_webclient::errors::*;
use opos_webclient::pool;

/// WINHTTP_CALLBACK_STATUS_*.
const HANDLE_CLOSING: u32 = 0x800;
const HEADERS_AVAILABLE: u32 = 0x2_0000;
const DATA_AVAILABLE: u32 = 0x4_0000;
const READ_COMPLETE: u32 = 0x8_0000;
const WRITE_COMPLETE: u32 = 0x10_0000;
const REQUEST_ERROR: u32 = 0x20_0000;
const SENDREQUEST_COMPLETE: u32 = 0x40_0000;

/// Takes a step: at once, or later if the session is asynchronous. A handle
/// that is closed meanwhile is no handle any more.
pub fn take(object: &Arc<Object>, step: Step) -> Result<Done, u32> {
    let queue = &object.as_request()?.queue;
    if !queue.enter() {
        return Err(INVALID_HANDLE);
    }
    if !object.session().is_some_and(|s| s.asynchronous) {
        let done = step.run(object);
        leave(object);
        return done;
    }
    if !queue.add(step) {
        // The thread that is at it takes this one too.
        leave(object);
        return Ok(Done::Later);
    }
    let context = Arc::into_raw(object.clone()) as usize;
    if !pool::submit(run, context) {
        // SAFETY: nobody took it.
        drop(unsafe { Arc::from_raw(context as *const Object) });
        queue.clear();
        leave(object);
        return Err(CONNECTION_ERROR);
    }
    Ok(Done::Later)
}

extern "system" fn run(instance: usize, context: usize) {
    // SAFETY: from `take`, for this call.
    let object = unsafe { Arc::from_raw(context as *const Object) };
    pool::will_wait(instance);
    let Ok(request) = object.as_request() else { return };
    while let Some(step) = request.queue.next() {
        let api = step.api();
        match step.run(&object) {
            Ok(done) => match done {
                Done::Sent => object.tell(SENDREQUEST_COMPLETE, &[], 0),
                Done::Answered => object.tell(HEADERS_AVAILABLE, &[], 0),
                Done::Available(n) => object.tell(DATA_AVAILABLE, &n.to_le_bytes(), 4),
                Done::Written(n) => object.tell(WRITE_COMPLETE, &n.to_le_bytes(), 4),
                // SAFETY: the program's buffer, which it leaves alone until
                // it has been told.
                Done::Read(at, n) => object.tell(READ_COMPLETE, unsafe { core::slice::from_raw_parts(at.max(1) as *const u8, n) }, n),
                Done::Later => {}
            },
            Err(e) => {
                // WINHTTP_ASYNC_RESULT.
                let mut result = [0; 16];
                result[..8].copy_from_slice(&api.to_le_bytes());
                result[8..12].copy_from_slice(&e.to_le_bytes());
                object.tell(REQUEST_ERROR, &result, result.len());
            }
        }
    }
    leave(&object);
}

/// Goes from the request; the last to go after it was closed tells the end.
fn leave(object: &Object) {
    if object.as_request().is_ok_and(|r| r.queue.leave()) {
        ended(object);
    }
}

/// Tells that the handle is no more.
fn ended(object: &Object) {
    if let Ok(request) = object.as_request() {
        request.run.lock().let_go(object);
    }
    object.tell(HANDLE_CLOSING, &object.handle().to_le_bytes(), 8);
}

/// The handle has been closed.
pub fn close(object: &Object) {
    if let Ok(request) = object.as_request() {
        request.cancel.cancel();
        if !request.queue.close() {
            return;
        }
    }
    ended(object);
}
