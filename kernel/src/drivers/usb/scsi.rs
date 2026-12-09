//! SCSI commands for USB mass storage (written from SPC-4 and SBC-3): the
//! command descriptor blocks the disk driver sends and the data it gets
//! back, as plain functions (the self-tests check them on bytes made up
//! there).
//!
//! Every multi-byte field of a CDB and of the data is big-endian.

use alloc::string::String;

// Operation codes.
pub const TEST_UNIT_READY: u8 = 0x00;
pub const REQUEST_SENSE: u8 = 0x03;
pub const INQUIRY: u8 = 0x12;
pub const READ_CAPACITY_10: u8 = 0x25;
pub const READ_10: u8 = 0x28;
pub const WRITE_10: u8 = 0x2A;
pub const SYNCHRONIZE_CACHE_10: u8 = 0x35;
pub const READ_16: u8 = 0x88;
pub const WRITE_16: u8 = 0x8A;
pub const SERVICE_ACTION_IN_16: u8 = 0x9E;
/// SERVICE ACTION IN (16)'s READ CAPACITY (16).
pub const READ_CAPACITY_16: u8 = 0x10;

// Sense keys.
pub const NO_SENSE: u8 = 0x0;
pub const RECOVERED_ERROR: u8 = 0x1;
pub const NOT_READY: u8 = 0x2;
pub const MEDIUM_ERROR: u8 = 0x3;
pub const HARDWARE_ERROR: u8 = 0x4;
pub const ILLEGAL_REQUEST: u8 = 0x5;
pub const UNIT_ATTENTION: u8 = 0x6;
pub const DATA_PROTECT: u8 = 0x7;

// Additional sense codes.
/// NOT READY: logical unit not ready (ASCQ 01: becoming ready).
pub const ASC_NOT_READY: u8 = 0x04;
pub const ASC_INVALID_OPCODE: u8 = 0x20;
pub const ASC_LBA_OUT_OF_RANGE: u8 = 0x21;
pub const ASC_MEDIUM_NOT_PRESENT: u8 = 0x3A;

/// Peripheral device types (INQUIRY byte 0) the driver takes as disks.
pub const TYPE_DISK: u8 = 0x00;
pub const TYPE_RBC: u8 = 0x0E;

/// Bytes asked of INQUIRY and REQUEST SENSE.
pub const INQUIRY_LEN: usize = 36;
pub const SENSE_LEN: usize = 18;

/// A command descriptor block: 6, 10, 12 or 16 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cdb {
    pub bytes: [u8; 16],
    pub len: u8,
}

impl Cdb {
    fn new(len: u8, op: u8) -> Cdb {
        let mut bytes = [0u8; 16];
        bytes[0] = op;
        Cdb { bytes, len }
    }

    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

pub fn test_unit_ready() -> Cdb {
    Cdb::new(6, TEST_UNIT_READY)
}

pub fn request_sense(len: u8) -> Cdb {
    let mut c = Cdb::new(6, REQUEST_SENSE);
    c.bytes[4] = len;
    c
}

pub fn inquiry(len: u8) -> Cdb {
    let mut c = Cdb::new(6, INQUIRY);
    c.bytes[4] = len;
    c
}

pub fn read_capacity_10() -> Cdb {
    Cdb::new(10, READ_CAPACITY_10)
}

pub fn read_capacity_16(len: u8) -> Cdb {
    let mut c = Cdb::new(16, SERVICE_ACTION_IN_16);
    c.bytes[1] = READ_CAPACITY_16;
    c.bytes[13] = len;
    c
}

pub fn synchronize_cache() -> Cdb {
    Cdb::new(10, SYNCHRONIZE_CACHE_10)
}

/// READ or WRITE of `blocks` blocks at `lba`: the 10-byte form while the
/// address fits 32 bits and the count 16, the 16-byte form beyond.
pub fn read_write(write: bool, lba: u64, blocks: u32) -> Cdb {
    let end = lba.checked_add(u64::from(blocks));
    if end.is_some_and(|e| e <= 1 << 32) && blocks <= 0xFFFF {
        let mut c = Cdb::new(10, if write { WRITE_10 } else { READ_10 });
        c.bytes[2..6].copy_from_slice(&(lba as u32).to_be_bytes());
        c.bytes[7..9].copy_from_slice(&(blocks as u16).to_be_bytes());
        c
    } else {
        let mut c = Cdb::new(16, if write { WRITE_16 } else { READ_16 });
        c.bytes[2..10].copy_from_slice(&lba.to_be_bytes());
        c.bytes[10..14].copy_from_slice(&blocks.to_be_bytes());
        c
    }
}

/// What a CHECK CONDITION was about (REQUEST SENSE).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sense {
    pub key: u8,
    pub asc: u8,
    pub ascq: u8,
}

impl core::fmt::Display for Sense {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{} ({:X}h), ASC {:02X}h/{:02X}h", self.key_name(), self.key, self.asc, self.ascq)
    }
}

impl Sense {
    /// The sense key's name.
    pub fn key_name(&self) -> &'static str {
        match self.key {
            NO_SENSE => "NO SENSE",
            RECOVERED_ERROR => "RECOVERED ERROR",
            NOT_READY => "NOT READY",
            MEDIUM_ERROR => "MEDIUM ERROR",
            HARDWARE_ERROR => "HARDWARE ERROR",
            ILLEGAL_REQUEST => "ILLEGAL REQUEST",
            UNIT_ATTENTION => "UNIT ATTENTION",
            DATA_PROTECT => "DATA PROTECT",
            _ => "other",
        }
    }

    /// Sense data in the fixed (70h, 71h) or descriptor (72h, 73h) format;
    /// None if it is neither or too short.
    pub fn parse(b: &[u8]) -> Option<Sense> {
        match b.first()? & 0x7F {
            0x70 | 0x71 if b.len() >= 14 => Some(Sense { key: b[2] & 0xF, asc: b[12], ascq: b[13] }),
            0x72 | 0x73 if b.len() >= 4 => Some(Sense { key: b[1] & 0xF, asc: b[2], ascq: b[3] }),
            _ => None,
        }
    }
}

/// What INQUIRY says about a logical unit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inquiry {
    /// Peripheral qualifier (0: a unit is connected here).
    pub qualifier: u8,
    pub device_type: u8,
    pub removable: bool,
    pub vendor: String,
    pub product: String,
    pub revision: String,
}

impl Inquiry {
    /// Standard INQUIRY data; None if shorter than its first 36 bytes.
    pub fn parse(b: &[u8]) -> Option<Inquiry> {
        if b.len() < INQUIRY_LEN {
            return None;
        }
        Some(Inquiry {
            qualifier: b[0] >> 5,
            device_type: b[0] & 0x1F,
            removable: b[1] & 0x80 != 0,
            vendor: text(&b[8..16]),
            product: text(&b[16..32]),
            revision: text(&b[32..36]),
        })
    }

    /// A direct-access block device (or a simplified one, RBC) that is
    /// there.
    pub fn is_disk(&self) -> bool {
        self.qualifier == 0 && matches!(self.device_type, TYPE_DISK | TYPE_RBC)
    }
}

/// ASCII text of a fixed-width INQUIRY field, trimmed; other bytes become
/// '?'.
fn text(b: &[u8]) -> String {
    let s: String = b.iter().map(|&c| if (0x20..0x7F).contains(&c) { char::from(c) } else { '?' }).collect();
    String::from(s.trim())
}

/// A logical unit's size: its last block's address and the block size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub last_lba: u64,
    pub block_size: u32,
}

impl Capacity {
    /// READ CAPACITY (10) data (8 bytes). A last address of FFFFFFFFh
    /// means the unit is too large for it: READ CAPACITY (16) tells.
    pub fn parse_10(b: &[u8]) -> Option<Capacity> {
        let b: &[u8; 8] = b.get(..8)?.try_into().ok()?;
        Some(Capacity {
            last_lba: u64::from(u32::from_be_bytes([b[0], b[1], b[2], b[3]])),
            block_size: u32::from_be_bytes([b[4], b[5], b[6], b[7]]),
        })
    }

    /// READ CAPACITY (16) data (its first 12 bytes).
    pub fn parse_16(b: &[u8]) -> Option<Capacity> {
        let b: &[u8; 12] = b.get(..12)?.try_into().ok()?;
        Some(Capacity {
            last_lba: u64::from_be_bytes(b[..8].try_into().ok()?),
            block_size: u32::from_be_bytes([b[8], b[9], b[10], b[11]]),
        })
    }

    pub fn blocks(&self) -> u64 {
        self.last_lba.saturating_add(1)
    }

    /// A block size the driver takes: a power of two from 512 bytes to 64
    /// KiB.
    pub fn usable(&self) -> bool {
        self.block_size.is_power_of_two() && (512..=65536).contains(&self.block_size) && self.last_lba < u64::MAX
    }
}
