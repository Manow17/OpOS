//! A process's cache of answers (positive, and negative as RFC 2308 says),
//! each kept no longer than its TTL, Windows's ceilings applied (a day for
//! answers, 15 minutes for negative ones: the DNS client's MaxCacheTtl
//! and MaxNegativeCacheTtl), at most [`MAX_ENTRIES`] at once: when it is
//! full, what has expired goes first, then what expires soonest.

use crate::message::Record;
use crate::name::Name;
use alloc::vec::Vec;

pub const MAX_ENTRIES: usize = 256;
/// Seconds.
pub const MAX_TTL: u32 = 86_400;
pub const MAX_NEGATIVE_TTL: u32 = 900;

/// What a lookup found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The records (a CNAME chain first, if there was one), their TTLs
    /// counted down to now.
    Records(Vec<Record>),
    /// The name does not exist.
    NxDomain,
    /// The name exists without records of the type.
    NoData,
}

struct Entry {
    name: Name,
    qtype: u16,
    answer: Answer,
    stored: u64,
    expires: u64,
}

#[derive(Default)]
pub struct Cache {
    entries: Vec<Entry>,
}

impl Cache {
    pub fn new() -> Cache {
        Cache::default()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The answer for `name` and `qtype` at `now` (milliseconds), if one
    /// is kept and has not expired.
    pub fn get(&mut self, now: u64, name: &Name, qtype: u16) -> Option<Answer> {
        let k = self.entries.iter().position(|e| e.qtype == qtype && e.name == *name)?;
        let e = &self.entries[k];
        if now >= e.expires {
            self.entries.swap_remove(k);
            return None;
        }
        // `now` may be a little before `stored`: another thread stored
        // the entry after this one read the clock.
        let gone = (now.saturating_sub(e.stored) / 1000) as u32;
        Some(match &e.answer {
            Answer::Records(r) => Answer::Records(r.iter().map(|r| Record { ttl: r.ttl.saturating_sub(gone), ..r.clone() }).collect()),
            a => a.clone(),
        })
    }

    /// Keeps an answer for `ttl` seconds (capped). A TTL of 0 keeps
    /// nothing.
    pub fn put(&mut self, now: u64, name: &Name, qtype: u16, answer: Answer, ttl: u32) {
        let cap = if matches!(answer, Answer::Records(_)) { MAX_TTL } else { MAX_NEGATIVE_TTL };
        let ttl = ttl.min(cap);
        self.entries.retain(|e| !(e.qtype == qtype && e.name == *name));
        if ttl == 0 {
            return;
        }
        if self.entries.len() >= MAX_ENTRIES {
            self.entries.retain(|e| e.expires > now);
        }
        if self.entries.len() >= MAX_ENTRIES {
            if let Some(k) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.expires).map(|(k, _)| k) {
                self.entries.swap_remove(k);
            }
        }
        self.entries.push(Entry { name: name.lower(), qtype, answer, stored: now, expires: now + u64::from(ttl) * 1000 });
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}
