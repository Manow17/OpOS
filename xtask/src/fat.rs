//! Writes FAT16 images (used for the EFI system partition).
//!
//! Supports a tree of directories and files with 8.3 names, which is all
//! the boot partition needs. Timestamps are fixed so builds are reproducible.

use std::collections::BTreeMap;

const SECTOR: usize = 512;
const RESERVED_SECTORS: usize = 1;
const FAT_COUNT: usize = 2;
const ROOT_ENTRIES: usize = 512;
const MIN_IMAGE: usize = 16 << 20;
/// 2026-01-01 in FAT date format.
const FAT_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

pub struct File<'a> {
    /// Path such as `EFI/BOOT/BOOTX64.EFI`.
    pub path: &'a str,
    pub data: &'a [u8],
}

#[derive(Default)]
struct Dir<'a> {
    dirs: BTreeMap<[u8; 11], Dir<'a>>,
    files: BTreeMap<[u8; 11], &'a [u8]>,
    cluster: u16,
}

/// Converts `NAME.EXT` to the 11-byte on-disk form.
pub fn short_name(name: &str) -> Result<[u8; 11], String> {
    let (base, ext) = name.split_once('.').unwrap_or((name, ""));
    let valid = |s: &str| s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_-~".contains(&b));
    if base.is_empty() || base.len() > 8 || ext.len() > 3 || !valid(base) || !valid(ext) {
        return Err(format!("`{name}` is not a valid upper-case 8.3 name"));
    }
    let mut out = [b' '; 11];
    out[..base.len()].copy_from_slice(base.as_bytes());
    out[8..8 + ext.len()].copy_from_slice(ext.as_bytes());
    Ok(out)
}

struct Geometry {
    total_sectors: usize,
    sectors_per_cluster: usize,
    fat_sectors: usize,
    clusters: usize,
}

impl Geometry {
    fn for_size(bytes: usize) -> Option<Self> {
        let total_sectors = bytes / SECTOR;
        let root_sectors = ROOT_ENTRIES * 32 / SECTOR;
        for spc in [1, 2, 4, 8, 16, 32, 64] {
            // Over-estimate the FAT size from the cluster count before the FATs.
            let rough = (total_sectors - RESERVED_SECTORS - root_sectors) / spc;
            let fat_sectors = ((rough + 2) * 2).div_ceil(SECTOR);
            let data = total_sectors.checked_sub(RESERVED_SECTORS + FAT_COUNT * fat_sectors + root_sectors)?;
            let clusters = data / spc;
            // FAT16 is defined by its cluster count.
            if (4085..=65524).contains(&clusters) {
                return Some(Self { total_sectors, sectors_per_cluster: spc, fat_sectors, clusters });
            }
        }
        None
    }

    fn cluster_bytes(&self) -> usize {
        self.sectors_per_cluster * SECTOR
    }

    fn data_start(&self) -> usize {
        (RESERVED_SECTORS + FAT_COUNT * self.fat_sectors + ROOT_ENTRIES * 32 / SECTOR) * SECTOR
    }

    fn cluster_offset(&self, cluster: u16) -> usize {
        self.data_start() + (usize::from(cluster) - 2) * self.cluster_bytes()
    }
}

fn dir_entry(name: &[u8; 11], attr: u8, cluster: u16, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..11].copy_from_slice(name);
    e[11] = attr;
    e[16..18].copy_from_slice(&FAT_DATE.to_le_bytes()); // creation date
    e[18..20].copy_from_slice(&FAT_DATE.to_le_bytes()); // last access
    e[24..26].copy_from_slice(&FAT_DATE.to_le_bytes()); // last write
    e[26..28].copy_from_slice(&cluster.to_le_bytes());
    e[28..32].copy_from_slice(&size.to_le_bytes());
    e
}

fn entries_in(dir: &Dir, is_root: bool) -> usize {
    dir.dirs.len() + dir.files.len() + if is_root { 1 } else { 2 }
}

/// Builds a FAT16 image holding `files`.
pub fn build_image(files: &[File], label: &str) -> Result<Vec<u8>, String> {
    let mut root = Dir::default();
    for f in files {
        let parts: Vec<&str> = f.path.split('/').collect();
        let (file_name, dirs) = parts.split_last().ok_or("empty path")?;
        let mut d = &mut root;
        for part in dirs {
            d = d.dirs.entry(short_name(part)?).or_default();
        }
        if d.files.insert(short_name(file_name)?, f.data).is_some() {
            return Err(format!("duplicate file {}", f.path));
        }
    }
    if entries_in(&root, true) > ROOT_ENTRIES {
        return Err("too many entries in the root directory".into());
    }

    let payload: usize = files.iter().map(|f| f.data.len()).sum();
    let mut size = (payload + payload / 4 + (1 << 20)).max(MIN_IMAGE).next_multiple_of(1 << 20);
    loop {
        let geo = Geometry::for_size(size).ok_or("cannot pick a FAT16 geometry")?;
        if let Some(img) = try_build(&mut root, &geo, label)? {
            return Ok(img);
        }
        size *= 2; // did not fit; try a bigger image
    }
}

fn try_build(root: &mut Dir, geo: &Geometry, label: &str) -> Result<Option<Vec<u8>>, String> {
    let cb = geo.cluster_bytes();
    let mut fat = vec![0u16; geo.clusters + 2];
    fat[0] = 0xFFF8;
    fat[1] = 0xFFFF;
    let mut next: usize = 2;
    let mut alloc = |bytes: usize, fat: &mut Vec<u16>| -> Option<u16> {
        let n = bytes.div_ceil(cb).max(1);
        if next + n > geo.clusters + 2 {
            return None;
        }
        let first = next;
        for c in first..first + n {
            fat[c] = if c + 1 < first + n { (c + 1) as u16 } else { 0xFFFF };
        }
        next += n;
        Some(first as u16)
    };

    // Assign clusters to every directory except the root.
    fn assign<'a>(
        d: &mut Dir<'a>,
        is_root: bool,
        alloc: &mut dyn FnMut(usize, &mut Vec<u16>) -> Option<u16>,
        fat: &mut Vec<u16>,
    ) -> Option<()> {
        if !is_root {
            d.cluster = alloc(entries_in(d, false) * 32, fat)?;
        }
        for sub in d.dirs.values_mut() {
            assign(sub, false, alloc, fat)?;
        }
        Some(())
    }
    if assign(root, true, &mut alloc, &mut fat).is_none() {
        return Ok(None);
    }

    let mut img = vec![0u8; geo.total_sectors * SECTOR];
    // Directory contents and file data.
    fn write_dir(
        d: &Dir,
        parent: u16,
        is_root: bool,
        geo: &Geometry,
        img: &mut [u8],
        alloc: &mut dyn FnMut(usize, &mut Vec<u16>) -> Option<u16>,
        fat: &mut Vec<u16>,
        label: &[u8; 11],
    ) -> Option<()> {
        let mut entries: Vec<[u8; 32]> = Vec::new();
        if is_root {
            entries.push(dir_entry(label, 0x08, 0, 0));
        } else {
            entries.push(dir_entry(b".          ", 0x10, d.cluster, 0));
            entries.push(dir_entry(b"..         ", 0x10, parent, 0));
        }
        for (name, sub) in &d.dirs {
            entries.push(dir_entry(name, 0x10, sub.cluster, 0));
        }
        for (name, data) in &d.files {
            let cluster = if data.is_empty() { 0 } else { alloc(data.len(), fat)? };
            if cluster != 0 {
                // Clusters are allocated contiguously, so the data is one run.
                let off = geo.cluster_offset(cluster);
                img[off..off + data.len()].copy_from_slice(data);
            }
            entries.push(dir_entry(name, 0x20, cluster, data.len() as u32));
        }
        let start = if is_root {
            (RESERVED_SECTORS + FAT_COUNT * geo.fat_sectors) * SECTOR
        } else {
            geo.cluster_offset(d.cluster)
        };
        for (i, e) in entries.iter().enumerate() {
            img[start + i * 32..start + i * 32 + 32].copy_from_slice(e);
        }
        for sub in d.dirs.values() {
            let parent = if is_root { 0 } else { d.cluster };
            write_dir(sub, parent, false, geo, img, alloc, fat, label)?;
        }
        Some(())
    }
    let mut label11 = [b' '; 11];
    for (i, b) in label.bytes().take(11).enumerate() {
        label11[i] = b.to_ascii_uppercase();
    }
    if write_dir(root, 0, true, geo, &mut img, &mut alloc, &mut fat, &label11).is_none() {
        return Ok(None);
    }

    // Boot sector / BIOS parameter block.
    let b = &mut img[..SECTOR];
    b[0..3].copy_from_slice(&[0xEB, 0x3C, 0x90]);
    b[3..11].copy_from_slice(b"OPOS    ");
    b[11..13].copy_from_slice(&(SECTOR as u16).to_le_bytes());
    b[13] = geo.sectors_per_cluster as u8;
    b[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
    b[16] = FAT_COUNT as u8;
    b[17..19].copy_from_slice(&(ROOT_ENTRIES as u16).to_le_bytes());
    if geo.total_sectors < 0x10000 {
        b[19..21].copy_from_slice(&(geo.total_sectors as u16).to_le_bytes());
    } else {
        b[32..36].copy_from_slice(&(geo.total_sectors as u32).to_le_bytes());
    }
    b[21] = 0xF8; // fixed disk
    b[22..24].copy_from_slice(&(geo.fat_sectors as u16).to_le_bytes());
    b[24..26].copy_from_slice(&32u16.to_le_bytes()); // sectors per track
    b[26..28].copy_from_slice(&64u16.to_le_bytes()); // heads
    b[36] = 0x80; // drive number
    b[38] = 0x29; // extended boot signature
    b[39..43].copy_from_slice(&0x4F50_4F53u32.to_le_bytes()); // volume id
    b[43..54].copy_from_slice(&label11);
    b[54..62].copy_from_slice(b"FAT16   ");
    b[510] = 0x55;
    b[511] = 0xAA;

    // Both FAT copies.
    for copy in 0..FAT_COUNT {
        let off = (RESERVED_SECTORS + copy * geo.fat_sectors) * SECTOR;
        for (i, v) in fat.iter().enumerate() {
            img[off + i * 2..off + i * 2 + 2].copy_from_slice(&v.to_le_bytes());
        }
    }
    Ok(Some(img))
}

#[cfg(test)]
pub mod reader {
    //! A minimal FAT16 reader used to verify images in tests.

    fn u16_at(d: &[u8], o: usize) -> usize {
        usize::from(u16::from_le_bytes([d[o], d[o + 1]]))
    }

    pub struct Fat16<'a> {
        img: &'a [u8],
        spc: usize,
        fat_off: usize,
        root_off: usize,
        root_entries: usize,
        data_off: usize,
        pub clusters: usize,
    }

    impl<'a> Fat16<'a> {
        pub fn open(img: &'a [u8]) -> Self {
            assert_eq!(&img[510..512], &[0x55, 0xAA]);
            let bps = u16_at(img, 11);
            let spc = usize::from(img[13]);
            let reserved = u16_at(img, 14);
            let fats = usize::from(img[16]);
            let root_entries = u16_at(img, 17);
            let total = match u16_at(img, 19) {
                0 => u32::from_le_bytes(img[32..36].try_into().unwrap()) as usize,
                n => n,
            };
            let fat_sz = u16_at(img, 22);
            let root_sectors = (root_entries * 32).div_ceil(bps);
            let data_sectors = total - (reserved + fats * fat_sz + root_sectors);
            Self {
                img,
                spc,
                fat_off: reserved * bps,
                root_off: (reserved + fats * fat_sz) * bps,
                root_entries,
                data_off: (reserved + fats * fat_sz + root_sectors) * bps,
                clusters: data_sectors / spc,
            }
        }

        fn chain(&self, first: usize) -> Vec<usize> {
            let mut v = Vec::new();
            let mut c = first;
            while (2..0xFFF8).contains(&c) {
                v.push(c);
                c = u16_at(self.img, self.fat_off + c * 2);
            }
            v
        }

        fn read_chain(&self, first: usize, len: Option<usize>) -> Vec<u8> {
            let cb = self.spc * 512;
            let mut out = Vec::new();
            for c in self.chain(first) {
                let o = self.data_off + (c - 2) * cb;
                out.extend_from_slice(&self.img[o..o + cb]);
            }
            if let Some(n) = len {
                out.truncate(n);
            }
            out
        }

        fn lookup(&self, entries: &[u8], name: &[u8; 11]) -> Option<(u8, usize, usize)> {
            for e in entries.chunks(32) {
                if e[0] == 0 {
                    break;
                }
                if &e[..11] == name {
                    let size = u32::from_le_bytes(e[28..32].try_into().unwrap()) as usize;
                    return Some((e[11], u16_at(e, 26), size));
                }
            }
            None
        }

        pub fn read(&self, path: &str) -> Option<Vec<u8>> {
            let mut dir = self.img[self.root_off..self.root_off + self.root_entries * 32].to_vec();
            let parts: Vec<&str> = path.split('/').collect();
            for (i, part) in parts.iter().enumerate() {
                let name = super::short_name(part).ok()?;
                let (attr, cluster, size) = self.lookup(&dir, &name)?;
                if i + 1 == parts.len() {
                    return (attr & 0x10 == 0).then(|| self.read_chain(cluster, Some(size)));
                }
                if attr & 0x10 == 0 {
                    return None;
                }
                dir = self.read_chain(cluster, None);
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names() {
        assert_eq!(&short_name("BOOTX64.EFI").unwrap(), b"BOOTX64 EFI");
        assert_eq!(&short_name("EFI").unwrap(), b"EFI        ");
        assert!(short_name("lower.efi").is_err());
        assert!(short_name("TOOLONGNAME.EFI").is_err());
    }

    #[test]
    fn round_trip_nested_files() {
        let big: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let small = b"hello OpOS".to_vec();
        let img = build_image(
            &[
                File { path: "EFI/BOOT/BOOTX64.EFI", data: &big },
                File { path: "OPOS/KERNEL.ELF", data: &small },
                File { path: "README.TXT", data: b"" },
            ],
            "OPOS-ESP",
        )
        .unwrap();
        let fs = reader::Fat16::open(&img);
        assert!((4085..=65524).contains(&fs.clusters), "not FAT16: {} clusters", fs.clusters);
        assert_eq!(fs.read("EFI/BOOT/BOOTX64.EFI").unwrap(), big);
        assert_eq!(fs.read("OPOS/KERNEL.ELF").unwrap(), small);
        assert_eq!(fs.read("README.TXT").unwrap(), Vec::<u8>::new());
        assert!(fs.read("OPOS/MISSING.BIN").is_none());
    }

    #[test]
    fn grows_for_large_payloads() {
        let big = vec![0xA5u8; 40 << 20];
        let img = build_image(&[File { path: "BIG.BIN", data: &big }], "T").unwrap();
        let fs = reader::Fat16::open(&img);
        assert_eq!(fs.read("BIG.BIN").unwrap().len(), big.len());
    }

    #[test]
    fn rejects_duplicates() {
        assert!(build_image(&[File { path: "A.TXT", data: b"1" }, File { path: "A.TXT", data: b"2" }], "T").is_err());
    }
}

#[cfg(test)]
mod cross_check {
    use super::*;

    fn clock() -> u64 {
        opos_storage::time::UNIX_EPOCH
    }

    /// The kernel's FAT driver reads what this writer produces.
    #[test]
    fn kernel_fat_driver_reads_the_esp_image() {
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let files = [File { path: "EFI/BOOT/BOOTX64.EFI", data: b"loader" }, File { path: "OPOS/KERNEL.ELF", data: &big }];
        let img = build_image(&files, "OPOS-ESP").unwrap();
        let disk = opos_storage::MemDisk::from_vec(img, 512);
        let mut fs = opos_storage::fat::Fat::mount(disk, clock).unwrap();
        assert_eq!(fs.label, "OPOS-ESP");
        let n = fs.resolve("/efi/boot/bootx64.efi").unwrap();
        let mut b = [0u8; 6];
        fs.read(&n, 0, &mut b).unwrap();
        assert_eq!(&b, b"loader");
        let k = fs.resolve("/OPOS/KERNEL.ELF").unwrap();
        let mut back = vec![0u8; big.len()];
        assert_eq!(fs.read(&k, 0, &mut back).unwrap(), big.len());
        assert!(back == big);
    }
}
