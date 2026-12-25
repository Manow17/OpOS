//! OpOS's winhttp.dll: HTTP requests, waiting for each step or telling by
//! callback. What Windows does was measured with `win/tests/c/whsync.c`,
//! `whasync.c` and `whurl.c`.
//!
//! * `object.rs`: sessions, connections, requests and their handles;
//! * `session.rs`: opening, closing, callbacks;
//! * `options.rs`: options and time limits;
//! * `request.rs`: making a request and taking its steps;
//! * `steps.rs`: what each step does, on whichever thread;
//! * `queue.rs`: the steps of asynchronous requests, one after another;
//! * `headers.rs`: what an answer's (or the request's) head says;
//! * `urls.rs`: addresses and dates;
//! * `proxies.rs`: proxies, which only a program itself can name;
//! * `sockets.rs`: web sockets, which are not there;
//! * `sys.rs`: imports, errors, memory.
//!
//! HTTPS is refused with ERROR_WINHTTP_SECURE_CHANNEL_ERROR when the
//! request is sent, or when a redirect leads there: OpOS has no TLS yet.
//! Proxies are asked for plain HTTP; finding one by itself (WPAD, scripts)
//! is refused. Of the ways to log in there is only Basic.

#![no_std]

extern crate alloc;

mod headers;
mod object;
mod options;
mod proxies;
mod queue;
mod request;
mod session;
mod sockets;
mod steps;
mod sys;
mod urls;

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
