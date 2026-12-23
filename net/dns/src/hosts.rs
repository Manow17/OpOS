//! The hosts file (`C:\Windows\System32\drivers\etc\hosts`) and the names
//! Windows answers without asking anyone.
//!
//! A line is an address, white space and one or more names; `#` starts a
//! comment anywhere on a line. Lines that do not start with an address
//! Windows can read are skipped, as are names that are not names. The
//! file is read as Windows reads it: bytes, lines ending in LF or CRLF,
//! the first [`MAX_LINES`] lines (and at most [`MAX_FILE`] bytes).
//!
//! Windows (since 7) answers `localhost` itself, with `::1` and
//! `127.0.0.1`, whatever the hosts file says, and the computer's own name
//! with its addresses (see [`special`]). AI_ADDRCONFIG treats these names
//! differently from others (see [`addrconfig`]).

use crate::addr::Addr;
use crate::name::Name;
use alloc::vec::Vec;

pub const MAX_FILE: usize = 1 << 20;
pub const MAX_LINES: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub addr: Addr,
    /// The first name of the line is the address's canonical name; the
    /// others are aliases.
    pub names: Vec<Name>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hosts {
    pub entries: Vec<Entry>,
}

impl Hosts {
    pub fn parse(text: &[u8]) -> Hosts {
        let text = &text[..text.len().min(MAX_FILE)];
        let mut entries = Vec::new();
        for line in text.split(|&c| c == b'\n').take(MAX_LINES) {
            let line = line.split(|&c| c == b'#').next().unwrap_or(&[]);
            let mut words = line.split(|c| c.is_ascii_whitespace()).filter(|w| !w.is_empty());
            let Some(a) = words.next() else { continue };
            let Some(addr) = core::str::from_utf8(a).ok().and_then(Addr::parse) else { continue };
            let names: Vec<Name> = words.filter_map(|w| Name::from_bytes(w).ok()).filter(|n| !n.is_root()).collect();
            if !names.is_empty() {
                entries.push(Entry { addr, names });
            }
        }
        Hosts { entries }
    }

    /// The addresses for `name` (IPv4 if `v4`, else IPv6), in the file's
    /// order, without repeats.
    pub fn lookup(&self, name: &Name, v4: bool) -> Vec<Addr> {
        let mut out: Vec<Addr> = Vec::new();
        for e in &self.entries {
            if e.addr.is_v4() == v4 && e.names.iter().any(|n| n == name) && !out.contains(&e.addr) {
                out.push(e.addr);
            }
        }
        out
    }

    /// Whether the file names `name` at all (for either family).
    pub fn knows(&self, name: &Name) -> bool {
        self.entries.iter().any(|e| e.names.iter().any(|n| n == name))
    }

    /// The first name given for `addr`.
    pub fn reverse(&self, addr: &Addr) -> Option<&Name> {
        self.entries.iter().find(|e| e.addr == *addr).and_then(|e| e.names.first())
    }
}

/// The names Windows answers itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    Localhost,
    /// The computer's own host name (with or without its DNS suffix).
    OwnName,
}

/// Whether `name` is one Windows answers itself: `localhost` (and, since
/// Windows 10, any name under `.localhost`, RFC 6761 6.3), or the
/// computer's name `host`, bare or with `suffix`.
pub fn special(name: &Name, host: &[u8], suffix: Option<&Name>) -> Option<Special> {
    let last = name.labels().last()?;
    if last.eq_ignore_ascii_case(b"localhost") {
        return Some(Special::Localhost);
    }
    let first = name.labels().next()?;
    if !host.is_empty() && first.eq_ignore_ascii_case(host) {
        let n = name.label_count();
        if n == 1 {
            return Some(Special::OwnName);
        }
        if let (Some(s), Ok(h)) = (suffix, Name::from_bytes(host)) {
            if h.join(s).is_ok_and(|full| full == *name) {
                return Some(Special::OwnName);
            }
        }
    }
    None
}

/// Which answers getaddrinfo takes for one address family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    All,
    /// Only for the names Windows answers itself; any other name is not
    /// found.
    Special,
    /// None: the family is not asked for.
    None,
}

/// What AI_ADDRCONFIG leaves of a family, as measured on Windows:
/// everything if the computer has an address of that family (`configured`;
/// loopback ones do not count). If not, nothing when the program takes any
/// family (AF_UNSPEC), and the special names when it `named` this one:
/// `localhost` as AF_INET6 is `::1` on a computer without IPv6.
pub fn addrconfig(named: bool, configured: bool) -> Take {
    match (configured, named) {
        (true, _) => Take::All,
        (false, true) => Take::Special,
        (false, false) => Take::None,
    }
}
