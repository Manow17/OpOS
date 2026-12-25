//! What MD5, SHA-1 and SHA-256 have in common: a message taken in pieces,
//! cut into blocks of 64 bytes, and padded at its end with a 1 bit, zeros
//! and the message's length in bits (RFC 1321 sections 3.1 and 3.2, FIPS
//! 180-4 section 5.1.1).

/// The block's length in bytes.
pub const BLOCK_LEN: usize = 64;

/// The unfinished block of a message, and the message's length so far.
#[derive(Clone)]
pub(crate) struct Blocks {
    buf: [u8; BLOCK_LEN],
    used: usize,
    /// Bytes taken in all.
    len: u64,
}

impl Blocks {
    pub(crate) const fn new() -> Blocks {
        Blocks { buf: [0; BLOCK_LEN], used: 0, len: 0 }
    }

    /// Takes the next bytes of the message; `compress` gets each block that
    /// is complete.
    pub(crate) fn update(&mut self, mut data: &[u8], mut compress: impl FnMut(&[u8; BLOCK_LEN])) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if self.used > 0 {
            let take = (BLOCK_LEN - self.used).min(data.len());
            self.buf[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used < BLOCK_LEN {
                return;
            }
            compress(&self.buf);
        }
        let mut blocks = data.chunks_exact(BLOCK_LEN);
        for b in &mut blocks {
            compress(b.try_into().unwrap());
        }
        let rest = blocks.remainder();
        self.buf[..rest.len()].copy_from_slice(rest);
        self.used = rest.len();
    }

    /// Pads the message. `length` puts its length in bits into eight bytes.
    pub(crate) fn finish(mut self, length: fn(u64) -> [u8; 8], compress: impl FnMut(&[u8; BLOCK_LEN])) {
        let bits = length(self.len.wrapping_mul(8));
        let mut pad = [0u8; 2 * BLOCK_LEN];
        pad[0] = 0x80;
        // To eight bytes before a block's end.
        let n = 1 + (2 * BLOCK_LEN - 9 - self.used) % BLOCK_LEN;
        pad[n..n + 8].copy_from_slice(&bits);
        self.update(&pad[..n + 8], compress);
        debug_assert_eq!(self.used, 0);
    }
}
