//! OpOS's wininet.dll: HTTP requests, the old interface, waiting for each
//! step or telling by callback (INTERNET_FLAG_ASYNC). What Windows does was
//! measured with `win/tests/c/wisync.c`, `wiasync.c` and `wiurl.c`.
//!
//! * `object.rs`: sessions, connections, requests and their handles;
//! * `session.rs`: opening, closing, callbacks;
//! * `options.rs`: options and time limits;
//! * `request.rs`: making a request and taking its steps;
//! * `open.rs`: InternetOpenUrl, all of it in one call;
//! * `steps.rs`: what each step does, on whichever thread;
//! * `message.rs`: what is sent, and changes to a request's fields;
//! * `queue.rs`: the steps of asynchronous requests, one after another;
//! * `headers.rs`: what an answer's (or the request's) head says;
//! * `crack.rs`: addresses taken apart and put together;
//! * `whole.rs`: addresses made whole;
//! * `text.rs`: strings of both kinds, and answers in the caller's buffer;
//! * `state.rs`: dates, the cache there is not, whether there is a network;
//! * `sys.rs`: imports, errors.
//!
//! What it refuses: HTTPS (ERROR_INTERNET_SECURITY_CHANNEL_ERROR when the
//! request is sent, or when a redirect leads there: OpOS has no TLS yet),
//! FTP and Gopher, proxies, HTTP/0.9 answers, and unpacking of packed
//! answers. Of the ways to log in there is only Basic. Nothing is cached.

#![no_std]

extern crate alloc;

mod crack;
mod headers;
mod message;
mod object;
mod open;
mod options;
mod queue;
mod request;
mod session;
mod state;
mod steps;
mod sys;
mod text;
mod whole;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
