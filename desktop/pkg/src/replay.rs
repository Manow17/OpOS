//! What a system remembers of the catalogues it has accepted, so that an
//! old one cannot be replayed.
//!
//! A signature says who made a catalogue, not that it is the latest: an
//! attacker between the store and the repository could serve last month's
//! catalogue, validly signed, and hide every update since. So a catalogue
//! carries a serial number under its signature, and a system remembers
//! the last one it accepted from each repository: [`accept`] refuses a
//! lower serial, and a second catalogue with the same one (the catalogue's
//! SHA-512 is remembered too).
//!
//! **What the memory is keyed on.** The repository's location, as the
//! user's settings or command line gives it. The network has no say in it
//! (a redirect moves a download, not the key), so nothing a server sends
//! can reach a fresh memory, and repositories at different places never
//! meet, even when one key signs both. The signing key alone would make
//! them block each other. The repository's signed name is remembered as
//! well: with one key signing several repositories, another one's
//! catalogue served here would pass every other check, and its serial
//! could lock the real one out. A folder's memory is keyed on its name
//! too, since sticks holding different repositories take the same drive
//! letter in turn.
//!
//! **What this does not do.** The first catalogue from a location is taken
//! as it comes (there is nothing to compare it with), and a server that
//! goes on serving the last accepted one is not noticed: catalogues do not
//! expire.
//!
//! The memory is one REG_SZ value per repository under [`SEEN`], so a
//! write is there whole or not at all. The value's name is a digest of
//! the key (locations may differ in case only, which value names do not);
//! its data is `serial=N sha512=HEX repository=NAME`. A value that does
//! not read back as that refuses the repository's catalogues until it is
//! deleted: taken as "nothing remembered", it would let a replay through.

use crate::install::{RegValue, System};
use crate::manifest::{Catalogue, check_repository_name, hex, hex64, parse_serial};
use crate::store::Repository;
use alloc::format;
use alloc::string::{String, ToString};
use opos_crypto::sha512::sha512;

/// The registry key of the memory (under HKLM).
pub const SEEN: &str = "SOFTWARE\\OpOS\\Store\\Catalogues";

/// The last catalogue accepted from a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    serial: u64,
    sha512: [u8; 64],
    repository: String,
}

impl Seen {
    fn parse(s: &str) -> Option<Seen> {
        let (serial, rest) = s.strip_prefix("serial=")?.split_once(" sha512=")?;
        let (digest, repository) = rest.split_once(" repository=")?;
        check_repository_name(repository).ok()?;
        Some(Seen { serial: parse_serial(serial)?, sha512: hex64(digest)?, repository: repository.to_string() })
    }

    fn write(&self) -> String {
        format!("serial={} sha512={} repository={}", self.serial, hex(&self.sha512), self.repository)
    }
}

/// The name of the value that remembers `repo`, whose catalogue calls it
/// `name`.
pub fn value_name(repo: &Repository, name: &str) -> String {
    let key = match repo {
        Repository::Http(_) => repo.to_string(),
        // Windows paths ignore case; no path holds a line break.
        Repository::Folder(_) => format!("{}\n{name}", repo.to_string().to_lowercase()),
    };
    hex(&sha512(key.as_bytes())[..16])
}

/// Checks `c`, a catalogue from `repo` whose signature has been verified
/// and whose text has digest `sha512`, against what `sys` remembers, and
/// remembers it. Err says why it is refused; the memory is then as it was.
pub(crate) fn accept(sys: &mut dyn System, repo: &Repository, c: &Catalogue, sha512: [u8; 64]) -> Result<(), String> {
    // Two programs loading at once: each compares and writes with the
    // other shut out, so the serial never goes down.
    sys.lock_seen()?;
    let r = compare_and_write(sys, repo, c, sha512);
    sys.unlock_seen();
    if r? {
        sys.reg_flush(SEEN);
    }
    Ok(())
}

/// [`accept`] with the lock held; whether the memory changed.
fn compare_and_write(sys: &mut dyn System, repo: &Repository, c: &Catalogue, sha512: [u8; 64]) -> Result<bool, String> {
    let value = value_name(repo, &c.repository);
    let damaged = || format!("what this system remembers of its repository is damaged (HKLM\\{SEEN}, value {value})");
    let seen = match sys.reg_query(SEEN, &value).map_err(|_| damaged())? {
        None => None,
        Some(RegValue::Sz(s)) => Some(Seen::parse(&s).ok_or_else(damaged)?),
        Some(RegValue::Dword(_)) => return Err(damaged()),
    };
    let new = Seen { serial: c.serial, sha512, repository: c.repository.clone() };
    if let Some(old) = seen {
        if old == new {
            return Ok(false);
        }
        if old.repository != new.repository {
            return Err(format!("it belongs to the repository \"{}\", but this one is \"{}\"", new.repository, old.repository));
        }
        if new.serial < old.serial {
            return Err(format!("it is older (serial {}) than one this system has accepted before (serial {}), and could hide updates", new.serial, old.serial));
        }
        if new.serial == old.serial {
            return Err(format!("it is not the catalogue this system has accepted before with the same serial ({})", new.serial));
        }
    }
    sys.reg_write(SEEN, &[(&value, RegValue::Sz(new.write()))]).map_err(|e| format!("this system cannot remember its serial: {e}"))?;
    Ok(true)
}
