//! HOSTENT, SERVENT and PROTOENT: a name, its other names, and what it
//! stands for, in one block with everything the structure points at.

use super::resolver::{AF_INET, block};
use alloc::vec::Vec;
use opos_dns::Addr;

/// What a name stands for.
pub(crate) enum What {
    /// Addresses, all of this family.
    Host(i32, Vec<Addr>),
    /// A port under a protocol.
    Service(&'static [u8], u16),
    /// A protocol's number.
    Protocol(u8),
}

pub(crate) struct Named {
    pub name: Vec<u8>,
    pub aliases: Vec<Vec<u8>>,
    pub what: What,
}

/// The structures' size (the largest: HOSTENT's; the others leave a rest).
const HEAD: usize = 32;

impl Named {
    /// The block as it must be to stand at `base`; its length does not
    /// depend on that.
    pub fn image(&self, base: usize) -> Vec<u8> {
        let addresses: Vec<&[u8]> = match &self.what {
            What::Host(_, a) => a.iter().map(|a| match a {
                Addr::V4(b) => &b[..],
                Addr::V6(b) => &b[..],
            }).collect(),
            _ => Vec::new(),
        };
        let lists = 8 * (self.aliases.len() + 1 + addresses.len() + 1);
        // The texts and addresses after the lists: where each begins.
        let mut tail: Vec<u8> = Vec::new();
        let mut put = |bytes: &[u8], end: &[u8]| {
            let at = base + HEAD + lists + tail.len();
            tail.extend_from_slice(bytes);
            tail.extend_from_slice(end);
            at as u64
        };
        let addresses: Vec<u64> = addresses.iter().map(|a| put(a, &[])).collect();
        let name = put(&self.name, &[0]);
        let aliases: Vec<u64> = self.aliases.iter().map(|a| put(a, &[0])).collect();
        let alias_list = (base + HEAD) as u64;
        let address_list = alias_list + 8 * (aliases.len() as u64 + 1);
        let (third, fourth) = match &self.what {
            What::Host(family, _) => ((*family as u64) | (if *family == AF_INET { 4 } else { 16 }) << 16, address_list),
            What::Service(protocol, port) => (put(protocol, &[0]), u64::from(port.to_be())),
            What::Protocol(number) => (u64::from(*number), 0),
        };
        let words = [name, alias_list, third, fourth].into_iter().chain(aliases).chain([0]).chain(addresses).chain([0]);
        let mut all: Vec<u8> = words.flat_map(u64::to_le_bytes).collect();
        all.append(&mut tail);
        all
    }

    /// The entry in a block of its own; null without memory.
    pub fn block(&self) -> *mut u8 {
        let p = block(self.image(0).len());
        if !p.is_null() {
            let image = self.image(p as usize);
            // SAFETY: the block has the image's length.
            unsafe { core::ptr::copy_nonoverlapping(image.as_ptr(), p, image.len()) };
        }
        p
    }
}
