//! What a process may have of the small things the kernel keeps for it in
//! its own memory, however many devices and fences it spreads them over:
//! bindings, and events that wait for fences.

use crate::ntstatus::*;
use crate::sync::SpinLock;
use alloc::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Binding,
    Event,
}

impl Kind {
    /// Most a process may have.
    pub const fn limit(self) -> usize {
        match self {
            Kind::Binding => 1 << 18,
            Kind::Event => 1 << 16,
        }
    }
}

/// How many there are, by process and kind; none that is 0.
static USED: SpinLock<BTreeMap<(u64, Kind), usize>> = SpinLock::new(BTreeMap::new());

/// One of them, counted until it is dropped (also after its process: a
/// fence may be another's too).
pub struct Share(u64, Kind);

impl Share {
    /// One more of `pid`, if it may have it.
    pub fn new(pid: u64, kind: Kind) -> Result<Share, NtStatus> {
        let mut used = USED.lock();
        let n = used.entry((pid, kind)).or_insert(0);
        if *n >= kind.limit() {
            return Err(INSUFFICIENT_RESOURCES);
        }
        *n += 1;
        Ok(Share(pid, kind))
    }

    /// One more, whatever the limit says: a part of what there was.
    pub fn split(&self) -> Share {
        *USED.lock().entry((self.0, self.1)).or_insert(0) += 1;
        Share(self.0, self.1)
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let mut used = USED.lock();
        if let Some(n) = used.get_mut(&(self.0, self.1)) {
            *n -= 1;
            if *n == 0 {
                used.remove(&(self.0, self.1));
            }
        }
    }
}

/// How many there are, of all processes (for the self-tests).
pub fn counted() -> usize {
    USED.lock().values().sum()
}
