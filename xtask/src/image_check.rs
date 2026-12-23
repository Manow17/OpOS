//! Checks a disk image written by OpOS from the host: mounts a copy of its
//! OpFS partition with the same file-system code (replaying the journal),
//! runs the consistency check, and verifies the files of the shell's
//! `stress` command, the system sounds and the folder for temporary files
//! the installer put there.

use opos_storage::opfs::{self, Opfs};
use opos_storage::{Disk, Error, Part, Result, gpt};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// A raw image file as a 512-byte-sector disk.
pub struct FileDisk {
    f: File,
    sectors: u64,
}

impl FileDisk {
    pub fn open(path: &Path) -> std::io::Result<FileDisk> {
        let f = fs::OpenOptions::new().read(true).write(true).open(path)?;
        let sectors = f.metadata()?.len() / 512;
        Ok(FileDisk { f, sectors })
    }
}

impl Disk for FileDisk {
    fn sector_size(&self) -> u32 {
        512
    }
    fn sectors(&self) -> u64 {
        self.sectors
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        self.f.seek(SeekFrom::Start(lba * 512)).map_err(|_| Error::Io)?;
        self.f.read_exact(buf).map_err(|_| Error::Io)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        self.f.seek(SeekFrom::Start(lba * 512)).map_err(|_| Error::Io)?;
        self.f.write_all(buf).map_err(|_| Error::Io)
    }
    fn flush(&mut self) -> Result<()> {
        self.f.sync_data().map_err(|_| Error::Io)
    }
}

fn clock() -> u64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    opos_storage::time::UNIX_EPOCH + secs * 10_000_000
}

// Must match `stress_size` and `stress_byte` in kernel/src/shell.rs.
fn stress_size(k: u64) -> u64 {
    4096 * ((k * 37) % 300) + (k * 13) % 4096
}

fn stress_byte(k: u64, o: u64) -> u8 {
    (o.wrapping_mul(31) ^ k.wrapping_mul(7) ^ (o >> 12)) as u8
}

pub struct Report {
    pub replayed: u64,
    pub complete: u64,
    pub partial: u64,
}

/// Mounts a copy of `image`'s OpFS partition and checks it; `synced` is
/// the last stress file the guest reported as durable, `sounds` the files
/// (name, contents) of `\Windows\Media`; `\Temp` must be a folder.
pub fn check_stress(image: &Path, synced: u64, sounds: &[(String, Vec<u8>)]) -> std::result::Result<Report, String> {
    let copy = image.with_extension("check.img");
    fs::copy(image, &copy).map_err(|e| format!("copying {}: {e}", image.display()))?;
    let result = (|| {
        let mut disk = FileDisk::open(&copy).map_err(|e| format!("opening {}: {e}", copy.display()))?;
        let table = gpt::read(&mut disk).map_err(|e| format!("GPT: {e:?}"))?.ok_or("no GPT on the image")?;
        let p = table.partitions.iter().find(|p| p.type_guid == gpt::OPFS).ok_or("no OpFS partition")?;
        let part = Part { disk, start: p.first_lba, len: p.sectors() };
        let mut f = Opfs::mount(part, clock).map_err(|e| format!("mounting OpFS: {e:?}"))?;
        let replayed = f.counters().replayed;
        let errors = f.fsck().map_err(|e| format!("fsck: {e:?}"))?;
        if !errors.is_empty() {
            return Err(format!("fsck found {} problem(s): {}", errors.len(), errors.join("; ")));
        }
        let dir = f.resolve("/stress").map_err(|e| format!("/stress: {e:?}"))?;
        let (mut complete, mut partial) = (0, 0);
        for k in 0.. {
            let ino = match f.lookup(dir, &format!("f{k}")).map_err(|e| format!("{e:?}"))? {
                Some((ino, opfs::Kind::File)) => ino,
                Some(_) => return Err(format!("f{k} is not a file")),
                None if k > synced => break,
                None => return Err(format!("synced file f{k} is missing")),
            };
            let size = f.stat(ino).map_err(|e| format!("{e:?}"))?.size;
            let want = stress_size(k);
            if size > want || (k <= synced && size != want) {
                return Err(format!("f{k} has {size} bytes, should have {want}"));
            }
            let mut buf = vec![0u8; size as usize];
            f.read(ino, 0, &mut buf).map_err(|e| format!("{e:?}"))?;
            if let Some(o) = buf.iter().enumerate().position(|(o, &b)| b != stress_byte(k, o as u64)) {
                return Err(format!("f{k} differs at byte {o}"));
            }
            if size == want { complete += 1 } else { partial += 1 }
        }
        let media = f.resolve("/Windows/Media").map_err(|e| format!("/Windows/Media: {e:?}"))?;
        for (name, data) in sounds {
            let Some((ino, opfs::Kind::File)) = f.lookup(media, name).map_err(|e| format!("{e:?}"))? else { return Err(format!("no {name} in /Windows/Media")) };
            let mut buf = vec![0u8; f.stat(ino).map_err(|e| format!("{e:?}"))?.size as usize];
            f.read(ino, 0, &mut buf).map_err(|e| format!("{e:?}"))?;
            if buf != *data {
                return Err(format!("/Windows/Media/{name} is not the file of the image"));
            }
        }
        if !matches!(f.lookup(opfs::ROOT, "Temp"), Ok(Some((_, opfs::Kind::Dir)))) {
            return Err("no folder /Temp".into());
        }
        Ok(Report { replayed, complete, partial })
    })();
    let _ = fs::remove_file(&copy);
    result
}
