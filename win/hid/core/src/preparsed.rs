//! OpOS's preparsed data: what a report descriptor says about one
//! top-level collection, in one flat block.
//!
//! Windows's layout is not documented, so programs treat the block as
//! opaque; this one is OpOS's own. All numbers are little-endian, nothing
//! needs an alignment, and there are no pointers: the block can be copied
//! anywhere (GetRawInputDeviceInfo does).
//!
//! ```text
//! 0   magic "OpOSHidP"
//! 8   version u32, size of the whole block u32
//! 16  usage u16, usage page u16
//! 20  bytes of the longest input, output and feature report, 3 x u16
//! 26  link collections u16
//! 28  for input, output, feature: button caps, value caps, data indices, 9 x u16
//! 46  zero u16
//! 48  the link collections, NODE_BYTES each
//! ..  the fields (Cap), CAP_BYTES each: input's, output's, feature's
//! ```
//!
//! Reports here have the form Windows's programs see: byte 0 is the report
//! ID, or zero if the device has none.
//!
//! A main item of the descriptor becomes one [`Cap`] for every range of
//! usages. Windows lists the usages of one item from the last to the first,
//! gives values their data indices in that order and an array's in the
//! descriptor's; so does this. A `Field` does not say how its usages were
//! declared, so neighbouring buttons count as a range, and values never do
//! (X, Y and Z are neighbours, and are always declared one by one).

use alloc::vec::Vec;
use opos_hid::{Descriptor, Field, Kind};

/// How every block starts.
pub const MAGIC: &[u8; 8] = b"OpOSHidP";
const VERSION: u32 = 1;
/// Bytes before the first link collection.
pub const HEADER_BYTES: usize = 48;
const NODE_BYTES: usize = 16;
const CAP_BYTES: usize = 56;

/// A main item's flags.
const CONSTANT: u16 = 0x01;
const VARIABLE: u16 = 0x02;
const NULL: u16 = 0x40;

/// A link collection. Its children are a list: the last one declared is
/// the first, and `next` leads to the one declared before it (0: none).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Node {
    pub usage: u16,
    pub page: u16,
    pub parent: u16,
    pub children: u16,
    pub next: u16,
    pub first: u16,
    /// 0 physical, 1 application, 2 logical, ...
    pub kind: u8,
}

/// One usage or range of usages of a main item: what HIDP_BUTTON_CAPS and
/// HIDP_VALUE_CAPS tell, and where its bits are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cap {
    pub page: u16,
    pub id: u8,
    /// A button; else a value.
    pub button: bool,
    /// The item's flags.
    pub flags: u16,
    pub collection: u16,
    /// Where the first value is, counted from the report's byte 0.
    pub bit: u32,
    /// Bits of one value, 1 to 32.
    pub bits: u16,
    /// HidP's ReportCount: how many values share the one usage.
    pub count: u16,
    pub usages: (u16, u16),
    pub indices: (u16, u16),
    /// Values in the report: an array's slots, else one a usage or `count`.
    pub values: u16,
    /// An array: the value that stands for the first usage.
    pub base: i32,
    pub logical: (i32, i32),
    pub physical: (i32, i32),
    pub unit: u32,
    pub exponent: i32,
}

impl Cap {
    /// Slots that hold a usage each, instead of a value for each usage.
    pub fn is_array(&self) -> bool {
        self.flags & VARIABLE == 0
    }

    pub fn has_null(&self) -> bool {
        self.flags & NULL != 0
    }

    pub fn is_range(&self) -> bool {
        self.usages.0 != self.usages.1
    }

    /// Whether everything in it stays inside a report of `bytes` bytes, one
    /// of `nodes` collections and `indices` data indices.
    fn fits(&self, bytes: u16, nodes: u16, indices: u16) -> bool {
        let span = |r: (u16, u16)| r.1.checked_sub(r.0);
        let shaped = if self.is_array() {
            self.button
        } else if self.is_range() {
            self.count == 1 && span(self.usages).is_some_and(|n| u32::from(n) + 1 == u32::from(self.values))
        } else {
            self.count == self.values
        };
        shaped
            && (1..=32).contains(&self.bits)
            && self.count != 0
            && self.count <= self.values
            && self.bit >= 8
            && u64::from(self.bit) + u64::from(self.bits) * u64::from(self.values) <= 8 * u64::from(bytes)
            && span(self.usages).is_some()
            && span(self.usages) == span(self.indices)
            && self.indices.1 < indices
            && self.collection < nodes
    }

    fn write(&self, out: &mut Vec<u8>) {
        put16(out, &[self.page, u16::from(self.id) | u16::from(self.button) << 8, self.flags, self.collection]);
        put32(out, &[self.bit]);
        put16(out, &[self.bits, self.count, self.usages.0, self.usages.1, self.indices.0, self.indices.1, self.values, 0]);
        put32(out, &[self.base, self.logical.0, self.logical.1, self.physical.0, self.physical.1].map(|v| v as u32));
        put32(out, &[self.unit, self.exponent as u32]);
    }

    fn read(b: &[u8]) -> Cap {
        let signed = |at| get32(b, at) as i32;
        Cap {
            page: get16(b, 0),
            id: get16(b, 2) as u8,
            button: get16(b, 2) >> 8 != 0,
            flags: get16(b, 4),
            collection: get16(b, 6),
            bit: get32(b, 8),
            bits: get16(b, 12),
            count: get16(b, 14),
            usages: (get16(b, 16), get16(b, 18)),
            indices: (get16(b, 20), get16(b, 22)),
            values: get16(b, 24),
            base: signed(28),
            logical: (signed(32), signed(36)),
            physical: (signed(40), signed(44)),
            unit: get32(b, 48),
            exponent: signed(52),
        }
    }
}

// ------------------------------------------------------------- making ----

/// The preparsed data of `descriptor`'s top-level collection number
/// `collection` (its index in `Descriptor::collections`); of a collection
/// that is not there, a block without fields.
pub fn build(descriptor: &Descriptor, collection: usize) -> Vec<u8> {
    let (nodes, numbers) = tree(descriptor, collection);
    let mut lengths = [0u16; 3];
    let mut counts = [[0u16; 3]; 3];
    let mut caps = Vec::new();
    for (t, kind) in [Kind::Input, Kind::Output, Kind::Feature].into_iter().enumerate() {
        for f in descriptor.fields.iter().filter(|f| f.kind == kind) {
            let Some(&Some(node)) = numbers.get(usize::from(f.collection)) else { continue };
            // The ID's byte is there whether the device has IDs or not.
            let bytes = 1 + (u64::from(f.bit) + u64::from(f.bits) * u64::from(f.count)).div_ceil(8);
            let Ok(bytes) = u16::try_from(bytes) else { continue };
            lengths[t] = lengths[t].max(bytes);
            add_caps(f, node, &mut counts[t], &mut caps);
        }
    }
    let size = HEADER_BYTES + nodes.len() * NODE_BYTES + caps.len() * CAP_BYTES;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(MAGIC);
    put32(&mut out, &[VERSION, size as u32]);
    let top = nodes.first().copied().unwrap_or_default();
    put16(&mut out, &[top.usage, top.page]);
    put16(&mut out, &lengths);
    put16(&mut out, &[nodes.len() as u16]);
    put16(&mut out, counts.as_flattened());
    put16(&mut out, &[0]);
    for n in &nodes {
        put16(&mut out, &[n.usage, n.page, n.parent, n.children, n.next, n.first, u16::from(n.kind), 0]);
    }
    for c in &caps {
        c.write(&mut out);
    }
    out
}

/// The collections inside `top` and itself, and each collection's number
/// among them.
fn tree(descriptor: &Descriptor, top: usize) -> (Vec<Node>, Vec<Option<u16>>) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut numbers: Vec<Option<u16>> = Vec::with_capacity(descriptor.collections.len());
    for (i, c) in descriptor.collections.iter().enumerate() {
        // Parents come before their children.
        let parent = c.parent.and_then(|p| numbers.get(usize::from(p)).copied().flatten());
        let number = match u16::try_from(nodes.len()) {
            Ok(n) if n < u16::MAX && (i == top || parent.is_some()) => n,
            _ => {
                numbers.push(None);
                continue;
            }
        };
        let mut node = Node { usage: c.usage, page: c.page, kind: c.kind, ..Node::default() };
        if let Some(p) = parent {
            let above = &mut nodes[usize::from(p)];
            node.parent = p;
            node.next = above.first;
            above.first = number;
            above.children += 1;
        }
        nodes.push(node);
        numbers.push(Some(number));
    }
    (nodes, numbers)
}

/// Adds the caps of one main item; `counts` are its report type's button
/// caps, value caps and data indices.
fn add_caps(f: &Field, node: u16, counts: &mut [u16; 3], out: &mut Vec<Cap>) {
    let array = f.flags & VARIABLE == 0;
    let button = array || f.bits == 1;
    // Usages beyond the values of a variable item describe nothing.
    let most = if array { f.usages.len() } else { f.usages.len().min(usize::from(f.count)) };
    let usages = &f.usages[..most.min(usize::from(u16::MAX))];
    let total = usages.len() as u16;
    if f.flags & CONSTANT != 0 || total == 0 || f.count == 0 || !(1..=32).contains(&f.bits) {
        return;
    }
    let Some(end) = counts[2].checked_add(total) else { return };
    // An array's value 0 means "nothing", also where the logical minimum is
    // 0 and the first usage is not (measured on such an array).
    let base = if f.logical.0 == 0 && usages[0] != 0 { 1 } else { f.logical.0 };
    let mut last = usize::from(total);
    let mut index = counts[2];
    while last > 0 {
        let mut first = last - 1;
        while button && first > 0 && usages[first - 1].checked_add(1) == Some(usages[first]) {
            first -= 1;
        }
        let (at, n) = (first as u16, (last - first) as u16);
        // The last usage stands for all the values that are left; a range
        // does not.
        let left = if last == usize::from(total) && n == 1 { f.count.saturating_sub(at).max(1) } else { 1 };
        let start = if array { counts[2] + at } else { index };
        out.push(Cap {
            page: f.page,
            id: f.id,
            button,
            flags: f.flags,
            collection: node,
            bit: if array { f.bit + 8 } else { f.bit + 8 + u32::from(at) * u32::from(f.bits) },
            bits: u16::from(f.bits),
            count: left,
            usages: (usages[first], usages[last - 1]),
            indices: (start, start + (n - 1)),
            values: if array { f.count } else { left.max(n) },
            base: base.saturating_add(i32::from(at)),
            logical: f.logical,
            physical: f.physical,
            unit: f.unit,
            exponent: i32::from(f.exponent),
        });
        counts[usize::from(!button)] += 1;
        index += n;
        last = first;
    }
    counts[2] = end;
}

// ------------------------------------------------------------ reading ----

/// Preparsed data that was checked: every cap lies inside its reports, and
/// every number of a collection names one.
#[derive(Clone, Copy)]
pub struct Preparsed<'a> {
    bytes: &'a [u8],
}

impl<'a> Preparsed<'a> {
    /// The size a block says it has, from its first [`HEADER_BYTES`]; None
    /// if this is no preparsed data.
    pub fn size(header: &[u8]) -> Option<usize> {
        let whole = header.len() >= HEADER_BYTES && header.starts_with(MAGIC) && get32(header, 8) == VERSION;
        whole.then(|| get32(header, 12) as usize)
    }

    /// The block at the start of `bytes`; None if anything in it is wrong.
    pub fn from_bytes(bytes: &'a [u8]) -> Option<Preparsed<'a>> {
        let bytes = bytes.get(..Self::size(bytes)?)?;
        if bytes.len() < HEADER_BYTES {
            return None;
        }
        let p = Preparsed { bytes };
        let caps: usize = (0..3).map(|t| p.cap_count(t)).sum();
        if bytes.len() != HEADER_BYTES + usize::from(p.node_count()) * NODE_BYTES + caps * CAP_BYTES {
            return None;
        }
        let n = p.node_count();
        let nodes = p.nodes().all(|c| [c.parent, c.next, c.first].iter().all(|&i| i < n) && c.children < n);
        let fields = (0..3).all(|t| {
            let (length, indices) = (p.report_bytes(t), p.count(t, 2));
            let buttons = p.caps(t).filter(|c| c.button).count();
            buttons == usize::from(p.count(t, 0)) && p.caps(t).all(|c| c.fits(length, n, indices))
        });
        (nodes && fields).then_some(p)
    }

    pub fn usage(&self) -> u16 {
        get16(self.bytes, 16)
    }

    pub fn page(&self) -> u16 {
        get16(self.bytes, 18)
    }

    /// Bytes of the longest report of type `t` (0 input, 1 output, 2
    /// feature), with the ID's; 0 if there is none.
    pub fn report_bytes(&self, t: usize) -> u16 {
        get16(self.bytes, 20 + 2 * t)
    }

    pub fn node_count(&self) -> u16 {
        get16(self.bytes, 26)
    }

    /// Of report type `t`: `what` 0 the button caps, 1 the value caps, 2
    /// the data indices.
    pub fn count(&self, t: usize, what: usize) -> u16 {
        get16(self.bytes, 28 + 6 * t + 2 * what)
    }

    fn cap_count(&self, t: usize) -> usize {
        usize::from(self.count(t, 0)) + usize::from(self.count(t, 1))
    }

    pub fn nodes(&self) -> impl Iterator<Item = Node> + use<'a> {
        let end = HEADER_BYTES + usize::from(self.node_count()) * NODE_BYTES;
        self.bytes[HEADER_BYTES..end].chunks_exact(NODE_BYTES).map(|b| Node {
            usage: get16(b, 0),
            page: get16(b, 2),
            parent: get16(b, 4),
            children: get16(b, 6),
            next: get16(b, 8),
            first: get16(b, 10),
            kind: b[12],
        })
    }

    pub fn node(&self, number: u16) -> Node {
        self.nodes().nth(usize::from(number)).unwrap_or_default()
    }

    /// The caps of report type `t`, buttons and values, in HidP's order.
    pub fn caps(&self, t: usize) -> impl Iterator<Item = Cap> + use<'a> {
        let before: usize = (0..t).map(|t| self.cap_count(t)).sum();
        let at = HEADER_BYTES + usize::from(self.node_count()) * NODE_BYTES + before * CAP_BYTES;
        self.bytes[at..at + self.cap_count(t) * CAP_BYTES].chunks_exact(CAP_BYTES).map(Cap::read)
    }
}

// ------------------------------------------------------------ numbers ----

fn put16(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
}

fn put32(out: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
}

fn get16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
