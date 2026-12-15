//! `opos-dns`: OpOS's DNS, written from the RFCs (nothing taken from
//! another implementation).
//!
//! * [`name`]: domain names: text and wire forms, compression pointers
//!   followed only backwards, case-insensitive comparison (RFC 1035 3.1,
//!   4.1.4; RFC 4343).
//! * [`message`]: messages (RFC 1035 4), AAAA (RFC 3596), EDNS(0)'s OPT
//!   record (RFC 6891); a parser that takes every message as hostile and a
//!   writer for queries (and, for the tests, answers).
//! * [`resolver`]: the stub resolver over a [`resolver::Transport`]:
//!   random ids and source ports (RFC 5452), answers taken only from the
//!   server asked and for the question asked, CNAME chains, retries across
//!   the servers on Windows's schedule, TCP when an answer is truncated
//!   (RFC 7766), negative answers (RFC 2308).
//! * [`cache`]: a process's cache, bounded by TTLs and by size.
//! * [`hosts`]: the hosts file, and the names Windows answers itself
//!   (`localhost`, the computer's own name).
//! * [`order`]: RFC 6724's order of destination addresses, as Windows
//!   sorts getaddrinfo's results.
//! * [`addr`]: IPv4 and IPv6 addresses, their text forms and reverse names.
//!
//! The crate does no I/O and reads no clock: dnsapi.dll gives it a
//! transport on the kernel's sockets; the host tests give it scripted
//! servers on simulated time. No `unsafe`, no floating point.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod addr;
pub mod cache;
pub mod hosts;
pub mod message;
pub mod name;
pub mod order;
pub mod resolver;

#[cfg(test)]
mod tests;

pub use addr::Addr;
pub use message::{Message, Question, RData, Record};
pub use name::Name;
