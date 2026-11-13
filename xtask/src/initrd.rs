//! Writes the OpOS initrd: a flat archive of the boot programs.
//!
//! ```text
//! 0   "OPOSINIT"            magic
//! 8   u32 version (1), u32 file count
//! 16  count x 64-byte entries: name [u8; 48] (NUL-padded), u64 offset, u64 size
//! ..  file data, each file starting on a 4 KiB boundary
//! ```
//! All integers are little endian. The kernel reads it in kernel/src/initrd.rs.

pub const MAGIC: &[u8; 8] = b"OPOSINIT";
const ENTRY: usize = 64;
const NAME: usize = 48;

pub fn build(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let header = 16 + files.len() * ENTRY;
    let mut out = vec![0u8; header.next_multiple_of(4096)];
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&1u32.to_le_bytes());
    out[12..16].copy_from_slice(&(files.len() as u32).to_le_bytes());
    for (i, (name, data)) in files.iter().enumerate() {
        if name.is_empty() || name.len() >= NAME || !name.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!("bad initrd file name {name:?}"));
        }
        let offset = out.len();
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4096), 0);
        let e = 16 + i * ENTRY;
        out[e..e + name.len()].copy_from_slice(name.as_bytes());
        out[e + NAME..e + NAME + 8].copy_from_slice(&(offset as u64).to_le_bytes());
        out[e + NAME + 8..e + NAME + 16].copy_from_slice(&(data.len() as u64).to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        let a = vec![1u8; 5000];
        let img = build(&[("a.exe", &a), ("b.bin", b"xyz")]).unwrap();
        assert_eq!(&img[..8], MAGIC);
        assert_eq!(u32::from_le_bytes(img[12..16].try_into().unwrap()), 2);
        let entry = |i: usize| {
            let e = 16 + i * ENTRY;
            let name = String::from_utf8(img[e..e + NAME].iter().copied().take_while(|&b| b != 0).collect()).unwrap();
            let off = u64::from_le_bytes(img[e + NAME..e + NAME + 8].try_into().unwrap()) as usize;
            let len = u64::from_le_bytes(img[e + NAME + 8..e + NAME + 16].try_into().unwrap()) as usize;
            (name, off, len)
        };
        let (n0, o0, l0) = entry(0);
        let (n1, o1, l1) = entry(1);
        assert_eq!((n0.as_str(), l0, n1.as_str(), l1), ("a.exe", 5000, "b.bin", 3));
        assert_eq!(o0 % 4096, 0);
        assert_eq!(o1 % 4096, 0);
        assert_eq!(&img[o0..o0 + l0], &a[..]);
        assert_eq!(&img[o1..o1 + l1], b"xyz");
    }

    #[test]
    fn rejects_bad_names() {
        assert!(build(&[("", b"")]).is_err());
        assert!(build(&[("has space", b"")]).is_err());
    }
}
