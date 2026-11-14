//! Writing a hive file (format version 1.5).
//!
//! Layout of a file: a 4 KiB base block, then hive bins ("hbin", multiples
//! of 4 KiB with a 32-byte header) packed with cells. A cell is a 32-bit
//! size (negative when in use, a multiple of 8, counting itself) and its
//! payload; cells never cross a bin, so a large cell gets a bin of its own.
//! Every offset in the file is relative to the first bin and points at a
//! cell's size field. The cells written:
//!
//! * `nk` key node: flags, last-write time, parent, counts and offsets of
//!   the subkey index, value list, security cell and class name, the
//!   "largest ..." figures, and the name (one byte per character when every
//!   character fits, flag KEY_COMP_NAME);
//! * `lh` subkey list: (nk offset, name hash) pairs sorted by name, below an
//!   `ri` index root when a key has more than [`LEAF_MAX`] subkeys;
//! * value list: nk's array of `vk` offsets;
//! * `vk` value: name, type, data size and data offset. Up to 4 bytes of
//!   data live in the offset field itself (size bit 31 set); more than
//!   [`BIG_SEGMENT`] bytes go in a `db` big-data cell that lists segments of
//!   at most that size;
//! * `sk` security: a self-relative security descriptor, shared by every
//!   key that uses it, in a circular list of all of them;
//! * class name: the UTF-16 text.

use crate::{Error, Hive, KeyId, Result, Value, flags, name};
use alloc::vec;
use alloc::vec::Vec;

/// Size of the base block, and the unit of hive bins.
pub const BLOCK: usize = 4096;
/// Header bytes of a hive bin.
pub const BIN_HEADER: usize = 32;
/// Most data bytes in one cell before a value needs a big-data cell (and
/// the size of each big-data segment).
pub const BIG_SEGMENT: usize = 16_344;
/// Most entries in one `lh` list; more subkeys get an `ri` index root.
pub const LEAF_MAX: usize = 512;
/// "No cell" in an offset field.
pub const NONE: u32 = u32::MAX;
/// Fixed parts of nk, vk and sk cells (before the name or descriptor).
pub const NK_FIXED: usize = 0x4C;
pub const VK_FIXED: usize = 0x14;
pub const SK_FIXED: usize = 0x14;
/// VALUE_COMP_NAME in vk flags.
pub const VALUE_COMP_NAME: u16 = 0x0001;
/// Format version written (1.5: Windows XP and later).
pub const MINOR_VERSION: u32 = 5;

pub(crate) fn get_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn get_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub(crate) fn get_u64(b: &[u8], o: usize) -> u64 {
    u64::from(get_u32(b, o)) | (u64::from(get_u32(b, o + 4)) << 32)
}
fn put_u16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
fn put_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes());
}

/// The base block checksum: the XOR of its first 127 32-bit words, with 0
/// and 0xFFFFFFFF avoided as Windows avoids them.
pub fn checksum(base: &[u8]) -> u32 {
    let x = (0..127).fold(0u32, |x, i| x ^ get_u32(base, 4 * i));
    match x {
        0 => 1,
        u32::MAX => u32::MAX - 1,
        x => x,
    }
}

/// Places cells in hive bins.
struct Writer {
    /// The hive bins (the file without its base block).
    buf: Vec<u8>,
    bin_end: usize,
    next: usize,
    time: u64,
}

impl Writer {
    /// A new cell for `payload` bytes; returns its offset.
    fn alloc(&mut self, payload: usize) -> Result<u32> {
        let size = (payload + 4).next_multiple_of(8);
        if size > i32::MAX as usize / 2 {
            return Err(Error::TooLarge);
        }
        if self.next + size > self.bin_end {
            self.close_bin();
            let bin = (size + BIN_HEADER).next_multiple_of(BLOCK);
            let start = self.buf.len();
            if start + bin > (u32::MAX as usize) - BLOCK {
                return Err(Error::TooLarge);
            }
            self.buf.try_reserve(bin).map_err(|_| Error::NoMemory)?;
            self.buf.resize(start + bin, 0);
            let b = &mut self.buf[start..];
            b[0..4].copy_from_slice(b"hbin");
            put_u32(b, 4, start as u32);
            put_u32(b, 8, bin as u32);
            put_u64(b, 20, self.time);
            self.bin_end = start + bin;
            self.next = start + BIN_HEADER;
        }
        let off = self.next;
        put_u32(&mut self.buf, off, (size as i32).wrapping_neg() as u32);
        self.next += size;
        Ok(off as u32)
    }

    /// The payload of a cell placed by `alloc`.
    fn cell(&mut self, off: u32) -> &mut [u8] {
        let o = off as usize;
        let size = (get_u32(&self.buf, o) as i32).unsigned_abs() as usize;
        &mut self.buf[o + 4..o + size]
    }

    /// Marks the rest of the current bin as one free cell.
    fn close_bin(&mut self) {
        if self.next < self.bin_end {
            let rest = (self.bin_end - self.next) as u32;
            put_u32(&mut self.buf, self.next, rest);
            self.next = self.bin_end;
        }
    }

    /// A cell holding `data`.
    fn bytes(&mut self, data: &[u8]) -> Result<u32> {
        let off = self.alloc(data.len())?;
        self.cell(off)[..data.len()].copy_from_slice(data);
        Ok(off)
    }
}

fn nk_payload(n: &[u16]) -> usize {
    NK_FIXED + name::stored_len(n)
}

/// Writes the subkey index of a key whose (sorted) subkeys are `keys`, at
/// nk cells `offs`.
fn write_index(w: &mut Writer, h: &Hive, keys: &[KeyId], offs: &[u32]) -> Result<u32> {
    let leaf = |w: &mut Writer, keys: &[KeyId], offs: &[u32]| -> Result<u32> {
        let off = w.alloc(4 + 8 * keys.len())?;
        let c = w.cell(off);
        c[0..2].copy_from_slice(b"lh");
        put_u16(c, 2, keys.len() as u16);
        for (i, (&k, &o)) in keys.iter().zip(offs).enumerate() {
            let n = h.key(k).map_or(&[][..], |k| k.name());
            put_u32(c, 4 + 8 * i, o);
            put_u32(c, 8 + 8 * i, name::hash(n));
        }
        Ok(off)
    };
    if keys.len() <= LEAF_MAX {
        return leaf(w, keys, offs);
    }
    let count = keys.len().div_ceil(LEAF_MAX);
    if count > u16::MAX as usize {
        return Err(Error::TooLarge);
    }
    let mut leaves = Vec::new();
    leaves.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
    for (k, o) in keys.chunks(LEAF_MAX).zip(offs.chunks(LEAF_MAX)) {
        leaves.push(leaf(w, k, o)?);
    }
    let off = w.alloc(4 + 4 * count)?;
    let c = w.cell(off);
    c[0..2].copy_from_slice(b"ri");
    put_u16(c, 2, count as u16);
    for (i, &l) in leaves.iter().enumerate() {
        put_u32(c, 4 + 4 * i, l);
    }
    Ok(off)
}

/// Writes one value's data; returns the vk size and offset fields.
fn write_data(w: &mut Writer, data: &[u8]) -> Result<(u32, u32)> {
    let len = data.len();
    if len <= 4 {
        let mut inline = [0u8; 4];
        inline[..len].copy_from_slice(data);
        return Ok((0x8000_0000 | len as u32, u32::from_le_bytes(inline)));
    }
    if len <= BIG_SEGMENT {
        return Ok((len as u32, w.bytes(data)?));
    }
    let count = len.div_ceil(BIG_SEGMENT);
    if count > u16::MAX as usize {
        return Err(Error::TooLarge);
    }
    let list = w.alloc(4 * count)?;
    for (i, seg) in data.chunks(BIG_SEGMENT).enumerate() {
        // Every segment cell is full size, the last one too: Windows drops
        // big values whose last segment is smaller.
        let s = w.alloc(BIG_SEGMENT)?;
        w.cell(s)[..seg.len()].copy_from_slice(seg);
        put_u32(w.cell(list), 4 * i, s);
    }
    let db = w.alloc(8)?;
    let c = w.cell(db);
    c[0..2].copy_from_slice(b"db");
    put_u16(c, 2, count as u16);
    put_u32(c, 4, list);
    Ok((len as u32, db))
}

fn write_values(w: &mut Writer, values: &[Value]) -> Result<u32> {
    let list = w.alloc(4 * values.len())?;
    for (i, v) in values.iter().enumerate() {
        let n = name::stored_len(&v.name);
        let vk = w.alloc(VK_FIXED + n)?;
        let (size, data) = write_data(w, &v.data)?;
        let c = w.cell(vk);
        c[0..2].copy_from_slice(b"vk");
        put_u16(c, 2, n as u16);
        put_u32(c, 4, size);
        put_u32(c, 8, data);
        put_u32(c, 0x0C, v.kind);
        put_u16(c, 0x10, if name::compressible(&v.name) { VALUE_COMP_NAME } else { 0 });
        name::store(&v.name, &mut c[VK_FIXED..VK_FIXED + n]);
        put_u32(w.cell(list), 4 * i, vk);
    }
    Ok(list)
}

pub(crate) fn write(h: &Hive, time: u64) -> Result<Vec<u8>> {
    let mut w = Writer { buf: Vec::new(), bin_end: 0, next: 0, time };
    let root = h.root();
    let rk = h.key(root).ok_or(Error::NotFound)?;
    let root_off = w.alloc(nk_payload(rk.name()))?;

    // Security cells: the descriptors saved keys use, with their counts.
    let mut refs = Vec::new();
    refs.try_reserve_exact(h.securities.len()).map_err(|_| Error::NoMemory)?;
    refs.resize(h.securities.len(), 0u32);
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        let Some(k) = h.key(id) else { continue };
        if let Some(r) = refs.get_mut(k.security as usize) {
            *r += 1;
        }
        stack.try_reserve(k.subkeys.len()).map_err(|_| Error::NoMemory)?;
        stack.extend_from_slice(&k.subkeys);
    }
    let mut sk = vec![NONE; h.securities.len()];
    let used: Vec<usize> = (0..refs.len()).filter(|&i| refs[i] > 0).collect();
    for &i in &used {
        sk[i] = w.alloc(SK_FIXED + h.securities[i].len())?;
    }
    for (n, &i) in used.iter().enumerate() {
        let next = sk[used[(n + 1) % used.len()]];
        let prev = sk[used[(n + used.len() - 1) % used.len()]];
        let d = &h.securities[i];
        let c = w.cell(sk[i]);
        c[0..2].copy_from_slice(b"sk");
        put_u32(c, 4, next);
        put_u32(c, 8, prev);
        put_u32(c, 0x0C, refs[i]);
        put_u32(c, 0x10, d.len() as u32);
        c[SK_FIXED..SK_FIXED + d.len()].copy_from_slice(d);
    }

    // Keys, depth first: each key's subkey nk cells are placed together,
    // then its index, values and class, then the subkeys' own contents.
    let mut todo: Vec<(KeyId, u32, u32)> = vec![(root, root_off, NONE)];
    let mut offs: Vec<u32> = Vec::new();
    while let Some((id, off, parent)) = todo.pop() {
        let k = h.key(id).ok_or(Error::Corrupt("a subkey list names a deleted key"))?;
        offs.clear();
        offs.try_reserve(k.subkeys.len()).map_err(|_| Error::NoMemory)?;
        for &c in &k.subkeys {
            let ck = h.key(c).ok_or(Error::Corrupt("a subkey list names a deleted key"))?;
            offs.push(w.alloc(nk_payload(ck.name()))?);
        }
        let index = if k.subkeys.is_empty() { NONE } else { write_index(&mut w, h, &k.subkeys, &offs)? };
        let values = if k.values.is_empty() { NONE } else { write_values(&mut w, &k.values)? };
        let class = if k.class.is_empty() {
            NONE
        } else {
            let off = w.alloc(2 * k.class.len())?;
            let c = w.cell(off);
            for (i, &u) in k.class.iter().enumerate() {
                put_u16(c, 2 * i, u);
            }
            off
        };
        let mut fl = k.kept_flags;
        if name::compressible(&k.name) {
            fl |= flags::COMP_NAME;
        }
        if parent == NONE {
            fl |= flags::HIVE_ENTRY | flags::NO_DELETE;
        }
        let n = name::stored_len(&k.name);
        let c = w.cell(off);
        c[0..2].copy_from_slice(b"nk");
        put_u16(c, 2, fl);
        put_u64(c, 0x04, k.last_write);
        put_u32(c, 0x10, if parent == NONE { 0 } else { parent });
        put_u32(c, 0x14, k.subkeys.len() as u32);
        put_u32(c, 0x1C, index);
        put_u32(c, 0x20, NONE);
        put_u32(c, 0x24, k.values.len() as u32);
        put_u32(c, 0x28, values);
        put_u32(c, 0x2C, sk.get(k.security as usize).copied().unwrap_or(NONE));
        put_u32(c, 0x30, class);
        put_u32(c, 0x34, k.maxima.name & 0xFFFF);
        put_u32(c, 0x38, k.maxima.class);
        put_u32(c, 0x3C, k.maxima.value_name);
        put_u32(c, 0x40, k.maxima.value_data);
        put_u16(c, 0x48, n as u16);
        put_u16(c, 0x4A, (2 * k.class.len()) as u16);
        name::store(&k.name, &mut c[NK_FIXED..NK_FIXED + n]);
        todo.try_reserve(k.subkeys.len()).map_err(|_| Error::NoMemory)?;
        for (&c, &o) in k.subkeys.iter().zip(&offs).rev() {
            todo.push((c, o, off));
        }
    }
    w.close_bin();

    let mut out = Vec::new();
    out.try_reserve_exact(BLOCK + w.buf.len()).map_err(|_| Error::NoMemory)?;
    out.resize(BLOCK, 0);
    let b = &mut out[..];
    b[0..4].copy_from_slice(b"regf");
    put_u32(b, 4, h.sequence);
    put_u32(b, 8, h.sequence);
    put_u64(b, 0x0C, time);
    put_u32(b, 0x14, 1);
    put_u32(b, 0x18, MINOR_VERSION);
    put_u32(b, 0x1C, 0); // primary file
    put_u32(b, 0x20, 1); // direct memory load
    put_u32(b, 0x24, root_off);
    put_u32(b, 0x28, w.buf.len() as u32);
    put_u32(b, 0x2C, 1); // clustering factor
    let fname = &h.file_name[h.file_name.len().saturating_sub(31)..];
    for (i, &u) in fname.iter().enumerate() {
        put_u16(b, 0x30 + 2 * i, u);
    }
    let sum = checksum(b);
    put_u32(b, 0x1FC, sum);
    out.extend_from_slice(&w.buf);
    Ok(out)
}
