//! Writes a UEFI-bootable ISO 9660 image with an El Torito boot catalog.
//!
//! Layout (2048-byte sectors):
//! ```text
//! 0-15  system area; sector 0 holds an MBR whose single partition (type
//!       0xEF) covers the ESP image, so the same file can be written to a
//!       USB stick
//! 16    primary volume descriptor
//! 17    El Torito boot record
//! 18    volume descriptor set terminator
//! 19    path table (little endian)
//! 20    path table (big endian)
//! 21    root directory
//! 22    boot catalog
//! 23..  EFIBOOT.IMG (the FAT EFI system partition)
//! ```

use opos_storage::MemDisk;
use opos_storage::fat::Fat;

const SECTOR: usize = 2048;
const PVD_LBA: usize = 16;
const BOOT_RECORD_LBA: usize = 17;
const TERMINATOR_LBA: usize = 18;
const PATH_L_LBA: usize = 19;
const PATH_M_LBA: usize = 20;
const ROOT_LBA: usize = 21;
const CATALOG_LBA: usize = 22;
const ESP_LBA: usize = 23;
const ESP_NAME: &[u8] = b"EFIBOOT.IMG;1";
/// 17-byte ISO date: 2026-01-01 00:00:00.00, GMT.
const ISO_DATE: &[u8; 17] = b"2026010100000000\0";
/// 7-byte directory record date: years since 1900, month, day, h, m, s, tz.
const DIR_DATE: [u8; 7] = [126, 1, 1, 0, 0, 0, 0];

fn both16(v: u16) -> [u8; 4] {
    let [a, b] = v.to_le_bytes();
    [a, b, b, a]
}

fn both32(v: u32) -> [u8; 8] {
    let l = v.to_le_bytes();
    let b = v.to_be_bytes();
    [l[0], l[1], l[2], l[3], b[0], b[1], b[2], b[3]]
}

fn pad(dst: &mut [u8], s: &[u8]) {
    dst.fill(b' ');
    dst[..s.len()].copy_from_slice(s);
}

fn dir_record(name: &[u8], lba: usize, size: usize, is_dir: bool) -> Vec<u8> {
    let len = 33 + name.len() + usize::from(name.len() % 2 == 0);
    let mut r = vec![0u8; len];
    r[0] = len as u8;
    r[2..10].copy_from_slice(&both32(lba as u32));
    r[10..18].copy_from_slice(&both32(size as u32));
    r[18..25].copy_from_slice(&DIR_DATE);
    r[25] = if is_dir { 2 } else { 0 };
    r[28..32].copy_from_slice(&both16(1));
    r[32] = name.len() as u8;
    r[33..33 + name.len()].copy_from_slice(name);
    r
}

/// The boot catalog's count of the image's 512-byte sectors. It has 16 bits;
/// for a larger image it is 0, which UEFI takes for "to the end of the disc"
/// (UEFI specification, "ISO-9660 and El Torito"). The image is the last
/// thing on ours.
fn catalog_sectors(sectors_512: usize) -> u16 {
    u16::try_from(sectors_512).unwrap_or(0)
}

/// Builds the ISO around `esp`, a FAT image containing `\EFI\BOOT\BOOTX64.EFI`.
pub fn build(esp: &[u8], volume_id: &str) -> Result<Vec<u8>, String> {
    let esp_sectors_512 = esp.len().div_ceil(512);
    let partition_sectors = u32::try_from(esp_sectors_512).map_err(|_| format!("ESP image too large ({} bytes, max 2 TiB)", esp.len()))?;
    let esp_iso_sectors = esp.len().div_ceil(SECTOR);
    let total = ESP_LBA + esp_iso_sectors;
    let mut iso = vec![0u8; total * SECTOR];
    let at = |lba: usize| lba * SECTOR;

    // Hybrid MBR: one EFI system partition covering the ESP image.
    {
        let mbr = &mut iso[0..512];
        let p = &mut mbr[446..462];
        p[0] = 0x00;
        p[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        p[4] = 0xEF;
        p[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
        p[8..12].copy_from_slice(&((ESP_LBA * 4) as u32).to_le_bytes());
        p[12..16].copy_from_slice(&partition_sectors.to_le_bytes());
        mbr[510] = 0x55;
        mbr[511] = 0xAA;
    }

    // Root directory.
    let mut root = Vec::new();
    root.extend(dir_record(&[0], ROOT_LBA, SECTOR, true));
    root.extend(dir_record(&[1], ROOT_LBA, SECTOR, true));
    root.extend(dir_record(ESP_NAME, ESP_LBA, esp.len(), false));
    iso[at(ROOT_LBA)..at(ROOT_LBA) + root.len()].copy_from_slice(&root);

    // Path tables: one entry for the root directory.
    let path_entry = |lba: u32, big_endian: bool| {
        let mut e = vec![1u8, 0];
        e.extend(if big_endian { lba.to_be_bytes() } else { lba.to_le_bytes() });
        e.extend(if big_endian { 1u16.to_be_bytes() } else { 1u16.to_le_bytes() });
        e.extend([0u8, 0]); // name "\0" + padding
        e
    };
    let pl = path_entry(ROOT_LBA as u32, false);
    let pm = path_entry(ROOT_LBA as u32, true);
    iso[at(PATH_L_LBA)..at(PATH_L_LBA) + pl.len()].copy_from_slice(&pl);
    iso[at(PATH_M_LBA)..at(PATH_M_LBA) + pm.len()].copy_from_slice(&pm);

    // Primary volume descriptor.
    {
        let d = &mut iso[at(PVD_LBA)..at(PVD_LBA + 1)];
        d[0] = 1;
        d[1..6].copy_from_slice(b"CD001");
        d[6] = 1;
        pad(&mut d[8..40], b"OPOS");
        pad(&mut d[40..72], volume_id.to_ascii_uppercase().as_bytes());
        d[80..88].copy_from_slice(&both32(total as u32));
        d[120..124].copy_from_slice(&both16(1));
        d[124..128].copy_from_slice(&both16(1));
        d[128..132].copy_from_slice(&both16(SECTOR as u16));
        d[132..140].copy_from_slice(&both32(pl.len() as u32));
        d[140..144].copy_from_slice(&(PATH_L_LBA as u32).to_le_bytes());
        d[148..152].copy_from_slice(&(PATH_M_LBA as u32).to_be_bytes());
        d[156..190].copy_from_slice(&dir_record(&[0], ROOT_LBA, SECTOR, true));
        pad(&mut d[190..318], b"");
        pad(&mut d[318..446], b"OPOS");
        pad(&mut d[446..574], b"OPOS XTASK");
        pad(&mut d[574..702], b"OPOS");
        pad(&mut d[702..813], b"");
        d[813..830].copy_from_slice(ISO_DATE);
        d[830..847].copy_from_slice(ISO_DATE);
        d[847..864].copy_from_slice(b"0000000000000000\0");
        d[864..881].copy_from_slice(ISO_DATE);
        d[881] = 1;
    }

    // El Torito boot record.
    {
        let d = &mut iso[at(BOOT_RECORD_LBA)..at(BOOT_RECORD_LBA + 1)];
        d[0] = 0;
        d[1..6].copy_from_slice(b"CD001");
        d[6] = 1;
        d[7..30].copy_from_slice(b"EL TORITO SPECIFICATION");
        d[0x47..0x4B].copy_from_slice(&(CATALOG_LBA as u32).to_le_bytes());
    }

    // Terminator.
    {
        let d = &mut iso[at(TERMINATOR_LBA)..at(TERMINATOR_LBA + 1)];
        d[0] = 255;
        d[1..6].copy_from_slice(b"CD001");
        d[6] = 1;
    }

    // Boot catalog: validation entry (platform EFI) + default entry.
    {
        let c = &mut iso[at(CATALOG_LBA)..at(CATALOG_LBA) + 64];
        c[0] = 1; // header id
        c[1] = 0xEF; // platform: EFI
        c[4..8].copy_from_slice(b"OpOS");
        c[30] = 0x55;
        c[31] = 0xAA;
        let sum = c[..32]
            .chunks(2)
            .fold(0u16, |a, w| a.wrapping_add(u16::from_le_bytes([w[0], w[1]])));
        c[28..30].copy_from_slice(&0u16.wrapping_sub(sum).to_le_bytes());
        c[32] = 0x88; // bootable
        c[33] = 0; // no emulation
        c[38..40].copy_from_slice(&catalog_sectors(esp_sectors_512).to_le_bytes());
        c[40..44].copy_from_slice(&(ESP_LBA as u32).to_le_bytes());
    }

    iso[at(ESP_LBA)..at(ESP_LBA) + esp.len()].copy_from_slice(esp);
    Ok(iso)
}

type Partition = Fat<MemDisk>;

/// The EFI system partition of an ISO made by [`build`].
fn partition(iso: &[u8]) -> Result<Partition, String> {
    let esp = iso.get(ESP_LBA * SECTOR..).ok_or("the ISO is too short")?;
    Fat::mount(MemDisk::from_vec(esp.to_vec(), 512), || opos_storage::time::UNIX_EPOCH).map_err(|e| format!("the ISO's partition: {e:?}"))
}

/// A file on the EFI system partition of an ISO made by [`build`].
pub fn file(iso: &[u8], path: &str) -> Result<Vec<u8>, String> {
    let mut fat = partition(iso)?;
    let node = fat.resolve(path).map_err(|e| format!("{path} on the ISO: {e:?}"))?;
    let mut data = vec![0; node.size as usize];
    let mut done = 0;
    while done < data.len() {
        match fat.read(&node, done as u64, &mut data[done..]) {
            Ok(n) if n > 0 => done += n,
            other => return Err(format!("reading {path} on the ISO: {other:?}")),
        }
    }
    Ok(data)
}

/// Puts a file on the EFI system partition of an ISO made by [`build`].
pub fn put_file(iso: &mut [u8], path: &str, data: &[u8]) -> Result<(), String> {
    let mut fat = partition(iso)?;
    fat.put_file(path, data).map_err(|e| format!("writing {path}: {e:?}"))?;
    let disk = fat.unmount().map_err(|e| format!("writing {path}: {e:?}"))?;
    iso[ESP_LBA * SECTOR..].copy_from_slice(&disk.data);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fat;

    fn u32le(d: &[u8], o: usize) -> usize {
        u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize
    }

    #[test]
    fn el_torito_points_at_the_esp() {
        let loader = vec![0x4Du8; 70_000];
        let esp = fat::build_image(&[fat::File { path: "EFI/BOOT/BOOTX64.EFI", data: &loader }], "ESP").unwrap();
        let iso = build(&esp, "OPOS").unwrap();
        assert_eq!(iso.len() % SECTOR, 0);

        let pvd = &iso[16 * SECTOR..17 * SECTOR];
        assert_eq!(&pvd[1..6], b"CD001");
        assert_eq!(pvd[0], 1);
        assert_eq!(u32le(pvd, 80) * SECTOR, iso.len());

        let br = &iso[17 * SECTOR..18 * SECTOR];
        assert_eq!(&br[7..30], b"EL TORITO SPECIFICATION");
        let cat = &iso[u32le(br, 0x47) * SECTOR..];
        let sum = cat[..32].chunks(2).fold(0u16, |a, w| a.wrapping_add(u16::from_le_bytes([w[0], w[1]])));
        assert_eq!(sum, 0, "validation entry checksum");
        assert_eq!((cat[30], cat[31]), (0x55, 0xAA));
        assert_eq!(cat[32], 0x88);
        let count = usize::from(u16::from_le_bytes([cat[38], cat[39]]));
        let lba = u32le(cat, 40);
        let image = &iso[lba * SECTOR..lba * SECTOR + count * 512];
        assert_eq!(image, &esp[..]);
        let fs = fat::reader::Fat16::open(image);
        assert_eq!(fs.read("EFI/BOOT/BOOTX64.EFI").unwrap(), loader);

        // Hybrid MBR partition covers the same bytes.
        assert_eq!(iso[446 + 4], 0xEF);
        assert_eq!(u32le(&iso, 446 + 8) * 512, lba * SECTOR);
    }

    /// More than 65535 sectors: the catalog says "to the end".
    #[test]
    fn a_large_image_reaches_the_end() {
        assert_eq!((catalog_sectors(0xFFFF), catalog_sectors(0x1_0000)), (0xFFFF, 0));
        let esp = vec![7u8; 33 << 20];
        let iso = build(&esp, "OPOS").unwrap();
        let entry = &iso[CATALOG_LBA * SECTOR + 32..];
        assert_eq!((entry[0], entry[6], entry[7]), (0x88, 0, 0));
        assert_eq!(iso[u32le(entry, 8) * SECTOR..], esp);
        assert_eq!(u32le(&iso, 446 + 12), esp.len() / 512);
    }

    #[test]
    fn a_file_is_added_and_the_rest_stays() {
        let loader = vec![0x4Du8; 70_000];
        let esp = fat::build_image(&[fat::File { path: "EFI/BOOT/BOOTX64.EFI", data: &loader }], "ESP").unwrap();
        let before = build(&esp, "OPOS").unwrap();
        let mut iso = before.clone();
        put_file(&mut iso, "OPOS/CMDLINE.TXT", b"opos.probe").unwrap();
        assert_eq!(iso[..ESP_LBA * SECTOR], before[..ESP_LBA * SECTOR]);
        let fs = fat::reader::Fat16::open(&iso[ESP_LBA * SECTOR..]);
        assert_eq!(fs.read("OPOS/CMDLINE.TXT").unwrap(), b"opos.probe");
        assert_eq!(file(&iso, "EFI/BOOT/BOOTX64.EFI").unwrap(), loader);
        assert!(file(&iso, "OPOS/KERNEL.ELF").is_err());
        assert_eq!(fs.read("EFI/BOOT/BOOTX64.EFI").unwrap(), loader);
    }

    #[test]
    fn root_directory_lists_the_esp() {
        let esp = fat::build_image(&[fat::File { path: "A.TXT", data: b"x" }], "ESP").unwrap();
        let iso = build(&esp, "OPOS").unwrap();
        let root = &iso[ROOT_LBA * SECTOR..(ROOT_LBA + 1) * SECTOR];
        let mut o = 0;
        let mut names = Vec::new();
        while root[o] != 0 {
            let len = usize::from(root[o]);
            names.push(root[o + 33..o + 33 + usize::from(root[o + 32])].to_vec());
            o += len;
        }
        assert_eq!(names, vec![vec![0], vec![1], ESP_NAME.to_vec()]);
    }
}
