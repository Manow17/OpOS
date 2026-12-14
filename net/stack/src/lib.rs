//! `opos-net`: the protocols of OpOS's network stack, written from the
//! RFCs (nothing taken from another implementation).
//!
//! * [`wire`]: the formats: the Internet checksum (RFC 1071), Ethernet II,
//!   ARP (RFC 826), the IPv4 header (RFC 791), ICMP (RFC 792), UDP (RFC
//!   768).
//! * [`arp`]: an interface's neighbour cache (bounded, a few packets held
//!   per address being resolved, no entries from replies nobody asked for).
//! * [`frag`]: IPv4 reassembly within the design's limits.
//! * [`dhcp`]: the DHCP client of RFC 2131 and 2132.
//! * [`stack`]: interfaces, addresses (probed and announced as RFC 5227
//!   says), the routing table by longest prefix, IPv4 in and out with
//!   fragmentation, ICMP (echo, errors sent rate-limited and received),
//!   UDP sockets, the loopback interface.
//! * [`timer`]: the stack's deadlines in one heap.
//!
//! The crate does no I/O and reads no clock: frames, time and calls come
//! in; frames (through a [`Driver`]), deadlines and events go out. The
//! kernel runs it under one lock from its `net` thread; the host tests run
//! it on simulated time. No `unsafe`, no floating point (the kernel is
//! soft-float), and every parser takes its input as hostile.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod addr;
pub mod arp;
pub mod dhcp;
pub mod frag;
pub mod stack;
pub mod timer;
pub mod wire;

#[cfg(test)]
mod tests;

pub use addr::{Ipv4, Mac};
pub use stack::{Driver, Error, Event, Stack, Timing};
