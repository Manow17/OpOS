//! The disk interface, partition views and an in-memory disk.

use crate::{Error, Result};
use alloc::vec;
use alloc::vec::Vec;

/// A device of fixed-size sectors.
pub trait Disk {
    /// Bytes per sector: a power of two from 512 to 4096.
    fn sector_size(&self) -> u32;
    fn sectors(&self) -> u64;
    /// Reads `buf.len() / sector_size()` sectors at `lba`.
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()>;
    /// Writes `buf.len() / sector_size()` sectors at `lba`. The write may be
    /// lost or reordered with other writes until the next [`flush`].
    ///
    /// [`flush`]: Disk::flush
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()>;
    /// Makes every completed write durable.
    fn flush(&mut self) -> Result<()>;
}

impl<D: Disk + ?Sized> Disk for &mut D {
    fn sector_size(&self) -> u32 {
        (**self).sector_size()
    }
    fn sectors(&self) -> u64 {
        (**self).sectors()
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        (**self).read(lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        (**self).write(lba, buf)
    }
    fn flush(&mut self) -> Result<()> {
        (**self).flush()
    }
}

fn check(sector_size: u32, sectors: u64, lba: u64, len: usize) -> Result<()> {
    let ss = sector_size as usize;
    if len % ss != 0 {
        return Err(Error::InvalidArgument);
    }
    match lba.checked_add((len / ss) as u64) {
        Some(end) if end <= sectors => Ok(()),
        _ => Err(Error::InvalidArgument),
    }
}

/// `len` sectors of `disk` starting at sector `start` (a partition).
pub struct Part<D> {
    pub disk: D,
    pub start: u64,
    pub len: u64,
}

impl<D: Disk> Disk for Part<D> {
    fn sector_size(&self) -> u32 {
        self.disk.sector_size()
    }
    fn sectors(&self) -> u64 {
        self.len
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        check(self.sector_size(), self.len, lba, buf.len())?;
        self.disk.read(self.start + lba, buf)
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        check(self.sector_size(), self.len, lba, buf.len())?;
        self.disk.write(self.start + lba, buf)
    }
    fn flush(&mut self) -> Result<()> {
        self.disk.flush()
    }
}

/// A disk in memory. Counts writes and flushes, which the tests use.
pub struct MemDisk {
    pub data: Vec<u8>,
    sector_size: u32,
    pub writes: u64,
    pub flushes: u64,
}

impl MemDisk {
    pub fn new(bytes: usize, sector_size: u32) -> Self {
        Self { data: vec![0; bytes - bytes % sector_size as usize], sector_size, writes: 0, flushes: 0 }
    }

    pub fn from_vec(data: Vec<u8>, sector_size: u32) -> Self {
        Self { data, sector_size, writes: 0, flushes: 0 }
    }
}

impl Disk for MemDisk {
    fn sector_size(&self) -> u32 {
        self.sector_size
    }
    fn sectors(&self) -> u64 {
        (self.data.len() / self.sector_size as usize) as u64
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> Result<()> {
        check(self.sector_size, self.sectors(), lba, buf.len())?;
        let o = lba as usize * self.sector_size as usize;
        buf.copy_from_slice(&self.data[o..o + buf.len()]);
        Ok(())
    }
    fn write(&mut self, lba: u64, buf: &[u8]) -> Result<()> {
        check(self.sector_size, self.sectors(), lba, buf.len())?;
        let o = lba as usize * self.sector_size as usize;
        self.data[o..o + buf.len()].copy_from_slice(buf);
        self.writes += 1;
        Ok(())
    }
    fn flush(&mut self) -> Result<()> {
        self.flushes += 1;
        Ok(())
    }
}
