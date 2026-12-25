//! Version resources (VS_VERSIONINFO): the buffer GetFileVersionInfo fills
//! and what VerQueryValue finds in it.
//!
//! A version resource is a tree of nodes. Each node is a length (of the
//! node with its children), the length of its value (in UTF-16 units for
//! text, bytes otherwise), a type (1 = text), a NUL-terminated UTF-16 key,
//! padding to 4 bytes, the value, padding, then the children. The root's
//! key is `VS_VERSION_INFO` and its value a VS_FIXEDFILEINFO.
//!
//! GetFileVersionInfoSize asks for twice the resource and 4 bytes more:
//! GetFileVersionInfo copies the resource and writes the signature
//! `FE2X` after it, and VerQueryValueA keeps the ANSI forms of text values
//! in the room behind, each at the offset of its Unicode form plus the
//! resource's length plus 4 (elsewhere when the signature is not there:
//! see [`ansi_place`]).

pub mod make;

/// The signature after the copied resource.
pub const SIGNATURE: &[u8; 4] = b"FE2X";

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn align4(x: usize) -> usize {
    (x + 3) & !3
}

/// One node of the tree, at `at` in the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub at: usize,
    /// wLength.
    pub len: usize,
    /// wValueLength.
    pub value_len: u16,
    /// wType is 1: the value is text.
    pub text: bool,
    pub key_at: usize,
    /// The key's length in units, without the NUL.
    pub key_len: usize,
}

impl Node {
    /// The node at `at`, which must lie before `end`.
    pub fn read(b: &[u8], at: usize, end: usize) -> Option<Node> {
        let len = usize::from(u16_at(b, at)?);
        let node_end = at.checked_add(len)?;
        if len < 6 || node_end > end.min(b.len()) {
            return None;
        }
        let key_at = at + 6;
        let mut key_len = 0;
        loop {
            let k = key_at + 2 * key_len;
            if k + 2 > node_end {
                return None;
            }
            if u16_at(b, k)? == 0 {
                break;
            }
            key_len += 1;
        }
        Some(Node { at, len, value_len: u16_at(b, at + 2)?, text: u16_at(b, at + 4)? == 1, key_at, key_len })
    }

    pub fn end(&self) -> usize {
        self.at + self.len
    }

    /// Bytes of the value.
    pub fn value_bytes(&self) -> usize {
        usize::from(self.value_len) * if self.text { 2 } else { 1 }
    }

    /// Where VerQueryValue says the value is: after the key, aligned to 4
    /// bytes; but a value of no unit or a single one is given as the key's
    /// terminator (an empty string), as Windows does.
    pub fn value_at(&self) -> usize {
        let terminator = self.key_at + 2 * self.key_len;
        if self.value_len <= 1 { terminator } else { align4(terminator + 2) }
    }

    /// Where the children start.
    fn children_at(&self) -> usize {
        align4(align4(self.key_at + 2 * self.key_len + 2) + self.value_bytes())
    }

    /// The key compared with `name`, ignoring case.
    fn key_is(&self, b: &[u8], name: &[u16]) -> bool {
        name.len() == self.key_len && name.iter().enumerate().all(|(i, &c)| u16_at(b, self.key_at + 2 * i).is_some_and(|k| crate::nls::upper(k) == crate::nls::upper(c)))
    }

    /// The child whose key is `name`. The children end at the first that
    /// does not fit in this node.
    pub fn child(&self, b: &[u8], name: &[u16]) -> Option<Node> {
        let mut at = self.children_at();
        while at + 6 <= self.end() {
            let c = Node::read(b, at, self.end())?;
            if c.key_is(b, name) {
                return Some(c);
            }
            at = align4(c.end());
        }
        None
    }
}

/// True if the buffer holds a 16-bit (ANSI) version resource: its key
/// starts where a 32-bit one has its type.
pub fn is_16bit(b: &[u8]) -> bool {
    b.get(4).is_some_and(|&c| c >= b' ')
}

/// The node VerQueryValueW finds for `path` in `b` (a buffer from
/// GetFileVersionInfo, as long as the root says): components separated by
/// backslashes, empty ones skipped (so "" and "\" are the root), keys
/// compared without case.
pub fn query(b: &[u8], path: &[u16]) -> Option<Node> {
    if is_16bit(b) {
        return None;
    }
    let root_len = usize::from(u16_at(b, 0)?);
    let mut node = Node::read(b, 0, root_len)?;
    for part in path.split(|&c| c == u16::from(b'\\')).filter(|p| !p.is_empty()) {
        node = node.child(b, part)?;
    }
    // Its value must fit in it (a root cut short by GetFileVersionInfo
    // has none).
    (align4(node.key_at + 2 * node.key_len + 2) + node.value_bytes() <= node.end()).then_some(node)
}

/// Where VerQueryValueA puts the ANSI form of a text value whose Unicode
/// form is at `value_at`, in a buffer whose root is `root_len` bytes, and
/// how many bytes it may take there. `signed`: the signature follows the
/// root (a buffer from GetFileVersionInfo, which made the room behind it):
/// the value's offset plus the root's length plus 4, up to the end of that
/// room. Without it (the resource copied some other way, often into no more
/// than its own size) Windows writes less far: at the root's length plus
/// half the value's offset (measured); the room is taken to end where half
/// the root's length past the root does (on a single-byte code page the
/// value always fits).
pub fn ansi_place(root_len: usize, signed: bool, value_at: usize) -> (usize, usize) {
    if signed { (value_at + root_len + 4, root_len.saturating_sub(value_at)) } else { (root_len + value_at / 2, root_len.saturating_sub(value_at) / 2) }
}

/// How much of resource `res` is the version information: the root's
/// length (the resource may be padded beyond it), at most the resource.
pub fn info_len(res: &[u8]) -> usize {
    u16_at(res, 0).map_or(0, |l| usize::from(l).min(res.len()))
}

/// What GetFileVersionInfoSize reports for version information of `len`
/// bytes (see [`info_len`]).
pub fn info_size(len: u32) -> u32 {
    len.saturating_mul(2).saturating_add(4)
}

/// Why GetFileVersionInfo failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillError {
    /// ERROR_INSUFFICIENT_BUFFER: not even the root and its fixed
    /// information fit; nothing is written.
    TooSmall,
    /// ERROR_INVALID_DATA (GetFileVersionInfo, not the Ex form): the copy
    /// ends inside the fixed information (it is written all the same).
    Truncated,
}

/// GetFileVersionInfoEx's copy of version resource `res` into `out` (the
/// caller's buffer, all of it), as Windows makes it: half the buffer less
/// the signature, rounded down to 4 bytes, at most the version information
/// ([`info_len`]); its length becomes the root's length and the signature
/// follows it. The buffer must hold at least the root's own part (header,
/// key, fixed information).
///
/// `plain` (GetFileVersionInfo): a copy that ends inside the fixed
/// information is then given the whole root part instead, over the
/// signature, when the buffer has room for that and 4 bytes more (else the
/// call fails, the short copy made).
pub fn fill(res: &[u8], out: &mut [u8], plain: bool) -> Result<(), FillError> {
    let res = &res[..info_len(res)];
    let root = Node::read(res, 0, res.len()).ok_or(FillError::TooSmall)?;
    let fixed_end = align4(root.key_at + 2 * root.key_len + 2) + root.value_bytes();
    let n = out.len();
    if n < fixed_end || fixed_end > root.len {
        return Err(FillError::TooSmall);
    }
    let copy = ((n - 4) / 2 & !3).min(res.len());
    out[..copy].copy_from_slice(&res[..copy]);
    out[..2].copy_from_slice(&(copy as u16).to_le_bytes());
    out[copy..copy + 4].copy_from_slice(SIGNATURE);
    if !plain || copy >= fixed_end {
        return Ok(());
    }
    if n < fixed_end + 4 {
        return Err(FillError::Truncated);
    }
    out[2..fixed_end].copy_from_slice(&res[2..fixed_end]);
    Ok(())
}

#[cfg(test)]
mod tests;
