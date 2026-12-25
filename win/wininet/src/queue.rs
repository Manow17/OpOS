//! The steps of a request: taken at once, or in an asynchronous session one
//! after another on a thread of the pool, each telling when it is done.
//! Closing a request, also from a callback, ends the step it is at: nothing
//! more is sent, and that it is closed is told last, before a waiting call
//! returns (measured with wiclose.c).

use crate::object::*;
use crate::steps::{Step, with_way};
use crate::sys::IO_PENDING;
use alloc::boxed::Box;
use alloc::sync::Arc;
use core::sync::atomic::Ordering;
use opos_webclient::errors::*;
use opos_webclient::pool;

type Job = Box<dyn FnOnce() + Send>;

/// Runs `job` on a thread of the pool; false if there is none.
pub fn later(job: Job) -> bool {
    let context = Box::into_raw(Box::new(job));
    // `run` takes the job back.
    if pool::submit(run, context as usize) {
        return true;
    }
    // SAFETY: nobody took it.
    drop(unsafe { Box::from_raw(context) });
    false
}

extern "system" fn run(instance: usize, context: usize) {
    // SAFETY: from `later`, for this call.
    let job = unsafe { Box::from_raw(context as *mut Job) };
    pool::will_wait(instance);
    job();
}

/// Does something of a request on this thread. A handle that is closed
/// meanwhile is no handle any more.
pub fn at_once(object: &Object, what: impl FnOnce() -> Result<(), u32>) -> Result<(), u32> {
    if !object.as_request()?.queue.enter() {
        return Err(INVALID_HANDLE);
    }
    let done = what();
    leave(object);
    done
}

/// Takes a step: at once, or later (ERROR_IO_PENDING) if the session is
/// asynchronous and the step would have to wait.
pub fn take(object: &Arc<Object>, step: Step) -> Result<(), u32> {
    let request = object.as_request()?;
    if !object.asynchronous() || step.ready(request) {
        return at_once(object, || step.run(object));
    }
    if !request.queue.enter() {
        return Err(INVALID_HANDLE);
    }
    if !request.queue.add(step) {
        // The thread that is at it takes this one too.
        leave(object);
        return Err(IO_PENDING);
    }
    let own = object.clone();
    if !later(Box::new(move || drain(&own))) {
        request.queue.clear();
        leave(object);
        return Err(CONNECTION_ERROR);
    }
    Err(IO_PENDING)
}

/// Takes all the steps that wait, on a thread that has entered for it, and
/// goes.
pub fn drain(object: &Object) {
    let Ok(request) = object.as_request() else { return };
    while let Some(step) = request.queue.next() {
        let error = step.run(object).err();
        object.complete(object.context.load(Ordering::Relaxed), usize::from(error.is_none()), error.unwrap_or(0));
    }
    leave(object);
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
        let talk = request.run.lock().talk.take();
        if let Some(talk) = talk {
            // Its connection may serve others.
            let _ = with_way(object, |way| {
                talk.done(false, way);
                Ok(())
            });
        }
    }
    object.tell_closed();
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
