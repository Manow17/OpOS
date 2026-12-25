//! What winhttp.dll and wininet.dll share.
//!
//! * [`ask`]: a request, and what a redirect makes of it;
//! * [`url`]: addresses taken apart, escaped and unescaped;
//! * [`fields`]: header fields, their numbers and Windows's order of them;
//! * [`cookies`]: what servers left with us;
//! * [`date`]: HTTP's dates;
//! * [`wire`]: a connection over Winsock that waits only so long and can be
//!   ended from another thread;
//! * [`talk`]: a request sent and its answer read, connections kept for the
//!   next;
//! * [`proxy`]: the proxy a program's list names;
//! * [`queue`]: steps that wait their turn, and who is at a request;
//! * [`pool`]: work on other threads;
//! * [`errors`]: the numbers both DLLs give the same names;
//! * [`lock`]: a lock; [`table`]: handles.
//!
//! There is no TLS: [`ask::Ask::server`] refuses a request for HTTPS, so that
//! none goes out in the open.

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod ask;
pub mod cookies;
pub mod date;
pub mod errors;
pub mod fields;
pub mod lock;
pub mod pool;
pub mod proxy;
pub mod queue;
pub mod table;
pub mod talk;
pub mod url;
pub mod wire;
