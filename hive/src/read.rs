//! Reading a hive file (format versions 1.3 to 1.6).
//!
//! Nothing in the file is trusted. The bins are walked once first, checking
//! every cell size, and every offset followed later must name the start of
//! a cell in use. Every cell other than a security cell may be reached only
//! once: that rules out loops in the key tree and keeps what is read in
//! proportion to the file's size (a file cannot make one big data cell
//! count a thousand times).

use crate::write::{BIG_SEGMENT, BLOCK, BIN_HEADER, NK_FIXED, NONE, SK_FIXED, VALUE_COMP_NAME, VK_FIXED, checksum, get_u16, get_u32, get_u64};
use crate::{Error, Hive, Key, KeyId, MAX_DEPTH, MAX_KEY_NAME, MAX_VALUE_NAME, Maxima, Result, Slot, Value, default_security, flags, name, room, try_copy, value_cost};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;

fn corrupt<T>(what: &'static str) -> Result<T> {
    Err(Error::Corrupt(what))
}

/// A bit per 8 bytes of the hive bins.
struct Bits(Vec<u64>);

impl Bits {
    fn new(bytes: usize) -> Result<Bits> {
        let words = (bytes / 8).div_ceil(64);
        let mut v = Vec::new();
        v.try_reserve_exact(words).map_err(|_| Error::NoMemory)?;
        v.resize(words, 0);
        Ok(Bits(v))
    }
    fn get(&self, off: usize) -> bool {
        let i = off / 8;
        self.0.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }
    fn set(&mut self, off: usize) {
        let i = off / 8;
        self.0[i / 64] |= 1 << (i % 64);
    }
}

struct Cells<'a> {
    bins: &'a [u8],
    /// Cells in use, by their offset.
    allocated: Bits,
    /// Cells already reached.
    taken: Bits,
}

impl<'a> Cells<'a> {
    /// Walks the bins, checking each one and every cell size in it.
    fn scan(bins: &'a [u8]) -> Result<Cells<'a>> {
        let mut allocated = Bits::new(bins.len())?;
        let mut pos = 0;
        while pos < bins.len() {
            if pos + BIN_HEADER > bins.len() || &bins[pos..pos + 4] != b"hbin" {
                return corrupt("a hive bin has no signature");
            }
            let size = get_u32(bins, pos + 8) as usize;
            if get_u32(bins, pos + 4) as usize != pos || size < BLOCK || size % BLOCK != 0 || size > bins.len() - pos {
                return corrupt("a hive bin has a bad offset or size");
            }
            let end = pos + size;
            let mut c = pos + BIN_HEADER;
            while c < end {
                if end - c < 4 {
                    return corrupt("a cell crosses the end of its bin");
                }
                let s = get_u32(bins, c) as i32;
                let len = s.unsigned_abs() as usize;
                if len < 8 || len % 8 != 0 || len > end - c {
                    return corrupt("a cell has a bad size");
                }
                if s < 0 {
                    allocated.set(c);
                }
                c += len;
            }
            pos = end;
        }
        let taken = Bits::new(bins.len())?;
        Ok(Cells { bins, allocated, taken })
    }

    /// The payload of the cell in use at `off`.
    fn cell(&self, off: u32) -> Result<&'a [u8]> {
        let o = off as usize;
        if o % 8 != 0 || o >= self.bins.len() || !self.allocated.get(o) {
            return corrupt("an offset does not name a cell in use");
        }
        let len = (get_u32(self.bins, o) as i32).unsigned_abs() as usize;
        Ok(&self.bins[o + 4..o + len])
    }

    /// [`cell`](Self::cell), for a cell that may be reached only once.
    fn take(&mut self, off: u32) -> Result<&'a [u8]> {
        let c = self.cell(off)?;
        if self.taken.get(off as usize) {
            return corrupt("a cell is used twice");
        }
        self.taken.set(off as usize);
        Ok(c)
    }
}

/// A name as stored: one byte per character, or UTF-16.
fn decode_name(b: &[u8], compressed: bool) -> Result<Vec<u16>> {
    let mut v = Vec::new();
    if compressed {
        v.try_reserve_exact(b.len()).map_err(|_| Error::NoMemory)?;
        v.extend(b.iter().map(|&c| u16::from(c)));
    } else {
        if b.len() % 2 != 0 {
            return corrupt("a UTF-16 name has an odd length");
        }
        v.try_reserve_exact(b.len() / 2).map_err(|_| Error::NoMemory)?;
        v.extend(b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])));
    }
    Ok(v)
}

/// Appends the nk offsets of an `li`, `lf` or `lh` list.
fn leaf(c: &[u8], out: &mut Vec<u32>) -> Result<()> {
    let n = usize::from(get_u16(c, 2));
    let step = match &c[0..2] {
        b"li" => 4,
        b"lf" | b"lh" => 8,
        _ => return corrupt("a subkey list has no signature"),
    };
    if (c.len() - 4) / step < n {
        return corrupt("a subkey list is shorter than its count");
    }
    out.try_reserve(n).map_err(|_| Error::NoMemory)?;
    out.extend((0..n).map(|i| get_u32(c, 4 + step * i)));
    Ok(())
}

struct Reader<'a> {
    cells: Cells<'a>,
    minor: u32,
    securities: Vec<Vec<u8>>,
    security_at: BTreeMap<u32, u32>,
    /// Index of the default descriptor, once a key without one needed it.
    default_security: Option<u32>,
}

/// What an nk cell says besides its subkeys.
struct Node {
    key: Key,
    index: u32,
    count: u32,
}

impl<'a> Reader<'a> {
    fn security(&mut self, off: u32) -> Result<u32> {
        if off == NONE {
            if let Some(i) = self.default_security {
                return Ok(i);
            }
            room(&mut self.securities)?;
            self.securities.push(default_security());
            let i = (self.securities.len() - 1) as u32;
            self.default_security = Some(i);
            return Ok(i);
        }
        if let Some(&i) = self.security_at.get(&off) {
            return Ok(i);
        }
        let c = self.cells.cell(off)?;
        if c.len() < SK_FIXED || &c[0..2] != b"sk" {
            return corrupt("a security cell has no signature");
        }
        let len = get_u32(c, 0x10) as usize;
        if len < 20 || len > c.len() - SK_FIXED {
            return corrupt("a security descriptor has a bad size");
        }
        room(&mut self.securities)?;
        self.securities.push(try_copy(&c[SK_FIXED..SK_FIXED + len])?);
        let i = (self.securities.len() - 1) as u32;
        self.security_at.insert(off, i);
        Ok(i)
    }

    fn data(&mut self, size: u32, off: u32) -> Result<Vec<u8>> {
        if size & 0x8000_0000 != 0 {
            let len = (size & 0x7FFF_FFFF) as usize;
            if len > 4 {
                return corrupt("resident value data is longer than 4 bytes");
            }
            return try_copy(&off.to_le_bytes()[..len]);
        }
        let len = size as usize;
        if len == 0 {
            return Ok(Vec::new());
        }
        if len <= BIG_SEGMENT || self.minor < 4 {
            let c = self.cells.take(off)?;
            if c.len() < len {
                return corrupt("value data is longer than its cell");
            }
            return try_copy(&c[..len]);
        }
        let db = self.cells.take(off)?;
        if db.len() < 8 || &db[0..2] != b"db" {
            return corrupt("a big-data cell has no signature");
        }
        let count = usize::from(get_u16(db, 2));
        if count != len.div_ceil(BIG_SEGMENT) {
            return corrupt("a big-data cell has the wrong number of segments");
        }
        let list = self.cells.take(get_u32(db, 4))?;
        if list.len() < 4 * count {
            return corrupt("a big-data segment list is too short");
        }
        // The size comes from the file: allocate it only once the segments
        // are known to hold that much.
        for i in 0..count {
            let n = (len - i * BIG_SEGMENT).min(BIG_SEGMENT);
            if self.cells.cell(get_u32(list, 4 * i))?.len() < n {
                return corrupt("a big-data segment is too short");
            }
        }
        let mut out = Vec::new();
        out.try_reserve_exact(len).map_err(|_| Error::NoMemory)?;
        for i in 0..count {
            let seg = self.cells.take(get_u32(list, 4 * i))?;
            let n = (len - out.len()).min(BIG_SEGMENT);
            if seg.len() < n {
                return corrupt("a big-data segment is too short");
            }
            out.extend_from_slice(&seg[..n]);
        }
        Ok(out)
    }

    fn values(&mut self, count: u32, off: u32) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        if count == 0 {
            return Ok(out);
        }
        let list = self.cells.take(off)?;
        let count = count as usize;
        if list.len() / 4 < count {
            return corrupt("a value list is shorter than its count");
        }
        for i in 0..count {
            // The count comes from the file: grow as the values are found.
            room(&mut out)?;
            let vk = self.cells.take(get_u32(list, 4 * i))?;
            if vk.len() < VK_FIXED || &vk[0..2] != b"vk" {
                return corrupt("a value cell has no signature");
            }
            let n = usize::from(get_u16(vk, 2));
            if n > vk.len() - VK_FIXED {
                return corrupt("a value name is longer than its cell");
            }
            let name = decode_name(&vk[VK_FIXED..VK_FIXED + n], get_u16(vk, 0x10) & VALUE_COMP_NAME != 0)?;
            if name.len() > MAX_VALUE_NAME {
                return corrupt("a value name is too long");
            }
            let data = self.data(get_u32(vk, 4), get_u32(vk, 8))?;
            out.push(Value { name, kind: get_u32(vk, 0x0C), data });
        }
        // No two values of a key may have the same name.
        let mut order: Vec<usize> = Vec::new();
        order.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        order.extend(0..count);
        order.sort_unstable_by(|&a, &b| name::compare(&out[a].name, &out[b].name));
        if order.windows(2).any(|w| name::same(&out[w[0]].name, &out[w[1]].name)) {
            return corrupt("two values of a key have the same name");
        }
        Ok(out)
    }

    fn node(&mut self, off: u32, parent: Option<KeyId>) -> Result<Node> {
        let c = self.cells.take(off)?;
        if c.len() < NK_FIXED || &c[0..2] != b"nk" {
            return corrupt("a key cell has no signature");
        }
        let fl = get_u16(c, 2);
        let n = usize::from(get_u16(c, 0x48));
        if n > c.len() - NK_FIXED {
            return corrupt("a key name is longer than its cell");
        }
        let name = decode_name(&c[NK_FIXED..NK_FIXED + n], fl & flags::COMP_NAME != 0)?;
        if parent.is_some() && (name.is_empty() || name.len() > MAX_KEY_NAME || name.contains(&(b'\\' as u16))) {
            return corrupt("a key has an invalid name");
        }
        let class_len = usize::from(get_u16(c, 0x4A)) / 2;
        let class_off = get_u32(c, 0x30);
        let class = if class_len == 0 || class_off == NONE {
            Vec::new()
        } else {
            let cc = self.cells.take(class_off)?;
            if cc.len() < 2 * class_len {
                return corrupt("a class name is longer than its cell");
            }
            decode_name(&cc[..2 * class_len], false)?
        };
        let security = self.security(get_u32(c, 0x2C))?;
        let values = self.values(get_u32(c, 0x24), get_u32(c, 0x28))?;
        let maxima = Maxima { name: get_u32(c, 0x34) & 0xFFFF, class: get_u32(c, 0x38), value_name: get_u32(c, 0x3C), value_data: get_u32(c, 0x40) };
        let key = Key {
            name,
            class,
            parent,
            subkeys: Vec::new(),
            volatile_subkeys: Vec::new(),
            values,
            last_write: get_u64(c, 0x04),
            volatile: false,
            kept_flags: fl & flags::KEPT,
            security,
            maxima,
        };
        Ok(Node { key, index: get_u32(c, 0x1C), count: get_u32(c, 0x14) })
    }

    /// The nk offsets in a subkey index (an `li`, `lf` or `lh` list, or an
    /// `ri` root of such lists).
    fn subkeys(&mut self, off: u32, count: u32, out: &mut Vec<u32>) -> Result<()> {
        out.clear();
        if count == 0 {
            return Ok(());
        }
        let root = self.cells.take(off)?;
        if root.len() < 4 {
            return corrupt("a subkey list is too short");
        }
        if &root[0..2] == b"ri" {
            let n = usize::from(get_u16(root, 2));
            if (root.len() - 4) / 4 < n {
                return corrupt("an index root is shorter than its count");
            }
            for i in 0..n {
                let l = self.cells.take(get_u32(root, 4 + 4 * i))?;
                if l.len() < 4 || &l[0..2] == b"ri" {
                    return corrupt("an index root holds something other than subkey lists");
                }
                leaf(l, out)?;
                if out.len() > count as usize {
                    break;
                }
            }
        } else {
            leaf(root, out)?;
        }
        if out.len() != count as usize {
            return corrupt("a subkey list does not match the key's count");
        }
        Ok(())
    }
}

pub(crate) fn read(data: &[u8]) -> Result<Hive> {
    if data.len() < BLOCK || &data[0..4] != b"regf" {
        return corrupt("not a hive file");
    }
    let base = &data[..BLOCK];
    if checksum(base) != get_u32(base, 0x1FC) {
        return corrupt("the base block checksum is wrong");
    }
    let minor = get_u32(base, 0x18);
    if get_u32(base, 0x14) != 1 || !(3..=6).contains(&minor) {
        return corrupt("unsupported format version");
    }
    if get_u32(base, 0x1C) != 0 || get_u32(base, 0x20) != 1 {
        return corrupt("not a primary hive file");
    }
    let (seq1, seq2) = (get_u32(base, 4), get_u32(base, 8));
    if seq1 != seq2 {
        return corrupt("the file was not completely written (it needs its log)");
    }
    let size = get_u32(base, 0x28) as usize;
    if size == 0 || size % BLOCK != 0 || size > data.len() - BLOCK {
        return corrupt("the hive bins size is wrong");
    }
    let mut r = Reader { cells: Cells::scan(&data[BLOCK..BLOCK + size])?, minor, securities: Vec::new(), security_at: BTreeMap::new(), default_security: None };
    let mut file_name = Vec::new();
    for i in 0..32 {
        match get_u16(base, 0x30 + 2 * i) {
            0 => break,
            u => file_name.push(u),
        }
    }

    let mut slots: Vec<Slot> = Vec::new();
    let mut bytes = 0usize;
    let mut add = |slots: &mut Vec<Slot>, key: Key| -> Result<KeyId> {
        bytes += key.cost() + key.values.iter().map(|v| value_cost(&v.name, &v.data)).sum::<usize>();
        room(slots)?;
        slots.push(Slot { generation: 0, key: Some(key) });
        Ok(KeyId { index: (slots.len() - 1) as u32, generation: 0 })
    };
    let root_node = r.node(get_u32(base, 0x24), None)?;
    let mut todo: Vec<(KeyId, u32, u32, usize)> = Vec::new();
    let (index, count) = (root_node.index, root_node.count);
    let root = add(&mut slots, root_node.key)?;
    todo.push((root, index, count, 0));
    let mut offs = Vec::new();
    while let Some((id, index, count, depth)) = todo.pop() {
        r.subkeys(index, count, &mut offs)?;
        if !offs.is_empty() && depth >= MAX_DEPTH {
            return corrupt("keys are nested too deeply");
        }
        let mut children = Vec::new();
        children.try_reserve_exact(offs.len()).map_err(|_| Error::NoMemory)?;
        for &o in &offs {
            let n = r.node(o, Some(id))?;
            let (ci, cc) = (n.index, n.count);
            let c = add(&mut slots, n.key)?;
            children.push(c);
            room(&mut todo)?;
            todo.push((c, ci, cc, depth + 1));
        }
        let name_of = |k: &KeyId| slots[k.index as usize].key.as_ref().map_or(&[][..], |k| &k.name[..]);
        children.sort_unstable_by(|a, b| name::compare(name_of(a), name_of(b)));
        if children.windows(2).any(|w| name::same(name_of(&w[0]), name_of(&w[1]))) {
            return corrupt("two subkeys of a key have the same name");
        }
        if let Some(k) = slots[id.index as usize].key.as_mut() {
            k.subkeys = children;
        }
    }
    let keys = slots.len();
    let securities = if r.securities.is_empty() { alloc::vec![default_security()] } else { r.securities };
    Ok(Hive { slots, free: Vec::new(), root, securities, sequence: seq1, file_name, bytes, keys })
}
