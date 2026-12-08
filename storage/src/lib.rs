//! Disk formats shared by the OpOS kernel and its host tools.
//!
//! * [`gpt`]: GUID partition tables (and reading MBRs).
//! * [`opfs`]: OpFS, OpOS's own journaling file system.
//! * [`fat`]: FAT12/16/32 with long file names, for EFI system partitions.
//!
//! Everything works on a [`Disk`]: the kernel implements it over its block
//! drivers, the host tools over image files, and the tests over memory
//! (including a disk that simulates power loss at any point).
#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod crc;
pub mod disk;
pub mod fat;
pub mod gpt;
pub mod opfs;
pub mod time;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fat;
#[cfg(test)]
mod tests_opfs;

pub use disk::{Disk, MemDisk, Part};

/// Errors from every module of this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The disk reported an error.
    Io,
    /// On-disk structures are damaged (the text says which).
    Corrupt(&'static str),
    NotFound,
    /// A directory on the way to the named file does not exist.
    PathNotFound,
    AlreadyExists,
    NotADirectory,
    IsADirectory,
    DirectoryNotEmpty,
    /// No free blocks, inodes or directory space.
    NoSpace,
    NameTooLong,
    InvalidName,
    /// A file would exceed what the format can describe.
    TooLarge,
    InvalidArgument,
    /// The format or a feature of it is not supported.
    Unsupported,
    /// The operation is not allowed on this object (for example replacing
    /// a directory, or renaming one that has files open below it).
    AccessDenied,
    /// The file is open in a way that excludes this open.
    SharingViolation,
    /// The file is marked for deletion and can no longer be opened.
    DeletePending,
    /// The file cannot be deleted (it is read-only, or a volume's root).
    CannotDelete,
    /// Not enough memory for the operation.
    NoMemory,
    /// The volume stopped accepting changes after a failed write; it must
    /// be mounted again.
    ReadOnly,
    /// The file is mapped into memory by a section, so it may not be cut
    /// short (the kernel's file layer reports this; the formats never do).
    Mapped,
}

pub type Result<T> = core::result::Result<T, Error>;
