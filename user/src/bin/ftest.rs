//! File system calls from user mode, on drive `arg` (an ASCII letter).
//! Exit status = number of failed checks (0 = all passed).
#![no_std]
#![no_main]

use opos_rt::{file, println, status, *};

opos_rt::entry!(main);

static mut DRIVE: u8 = b'C';

fn drive() -> char {
    // SAFETY: set once at start, single-threaded.
    unsafe { DRIVE as char }
}

/// `X:\ftest\name` in a fixed buffer.
fn path(name: &str) -> PathBuf {
    let mut p = PathBuf { b: [0; 256], n: 0 };
    p.push(&[drive() as u8, b':', b'\\']);
    p.push(b"ftest");
    if !name.is_empty() {
        p.push(b"\\");
        p.push(name.as_bytes());
    }
    p
}

struct PathBuf {
    b: [u8; 256],
    n: usize,
}

impl PathBuf {
    fn push(&mut self, s: &[u8]) {
        self.b[self.n..self.n + s.len()].copy_from_slice(s);
        self.n += s.len();
    }
    fn s(&self) -> &str {
        core::str::from_utf8(&self.b[..self.n]).unwrap()
    }
}

fn main(arg: u64) -> u32 {
    // SAFETY: single-threaded.
    unsafe { DRIVE = if (b'C'..=b'Z').contains(&(arg as u8)) { arg as u8 } else { b'C' } };
    let mut t = Tests { failed: 0 };
    t.run("create_write_read", create_write_read);
    t.run("dispositions_and_errors", dispositions);
    t.run("query_and_set_information", information);
    t.run("append_only_and_access", access);
    t.run("rename", rename);
    t.run("delete", delete);
    t.run("sharing_and_delete_pending", sharing);
    t.run("read_only_and_disposition", read_only);
    t.run("directory_listing", listing);
    t.run("relative_open", relative);
    t.run("bad_arguments", bad_arguments);
    t.run("large_file", large_file);
    // Clean up so the test can run again.
    for name in ["a.txt", ""] {
        if let Ok(h) = open_file(path(name).s(), file::READ | file::DELETE, file::OPEN, 0) {
            if delete_file(h) != status::SUCCESS {
                t.failed += 1;
                println!("  FAIL cleanup of {}", path(name).s());
            }
            close(h);
        }
    }
    println!("ftest {}: {} check(s) failed", drive(), t.failed);
    t.failed
}

struct Tests {
    failed: u32,
}

impl Tests {
    fn run(&mut self, name: &str, f: fn() -> Result<(), &'static str>) {
        match f() {
            Ok(()) => println!("  ok   {name}"),
            Err(e) => {
                self.failed += 1;
                println!("  FAIL {name}: {e}");
            }
        }
    }
}

macro_rules! ensure {
    ($c:expr, $m:expr) => {
        if !$c {
            return Err($m);
        }
    };
}

fn rw() -> u32 {
    file::READ | file::WRITE | file::DELETE
}

fn create_write_read() -> Result<(), &'static str> {
    let dir = create_file_at(0, &Utf16::nt(path("").s()), file::READ, file::OPEN_IF, file::DIRECTORY).map_err(|_| "mkdir failed")?;
    close(dir.0);
    let (h, info) = create_file_at(0, &Utf16::nt(path("a.txt").s()), rw(), file::OVERWRITE_IF, file::NON_DIRECTORY).map_err(|_| "create failed")?;
    ensure!(info == file::CREATED || info == file::OVERWRITTEN, "wrong create result");
    ensure!(write_file(h, b"hello ", None) == Ok(6), "first write");
    ensure!(write_file(h, b"world", None) == Ok(5), "second write (file position)");
    let mut b = [0u8; 32];
    ensure!(read_file(h, &mut b, Some(0)) == Ok(11), "read back");
    ensure!(&b[..11] == b"hello world", "contents");
    ensure!(read_file(h, &mut b, Some(6)) == Ok(5) && &b[..5] == b"world", "read at offset");
    ensure!(read_file(h, &mut b, None) == Ok(0), "no end of file after reading to the end");
    ensure!(file_standard(h) == Ok((11, false)), "size");
    close(h);
    let (h, info) = create_file_at(0, &Utf16::nt(path("A.TXT").s()), file::READ, file::OPEN, 0).map_err(|_| "reopen (case-insensitive) failed")?;
    ensure!(info == file::OPENED, "reopen result");
    close(h);
    Ok(())
}

fn dispositions() -> Result<(), &'static str> {
    ensure!(open_file(path("a.txt").s(), rw(), file::CREATE, 0) == Err(status::OBJECT_NAME_COLLISION), "create over an existing file");
    ensure!(open_file(path("missing.txt").s(), rw(), file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "open a missing file");
    ensure!(open_file(path("nodir\\x.txt").s(), rw(), file::OPEN_IF, 0) == Err(status::OBJECT_PATH_NOT_FOUND), "missing directory");
    ensure!(open_file(path("a.txt").s(), rw(), file::OPEN, file::DIRECTORY) == Err(status::NOT_A_DIRECTORY), "file opened as a directory");
    ensure!(open_file(path("").s(), rw(), file::OPEN, file::NON_DIRECTORY) == Err(status::FILE_IS_A_DIRECTORY), "directory opened as a file");
    let (h, info) = create_file_at(0, &Utf16::nt(path("a.txt").s()), rw(), file::OVERWRITE, 0).map_err(|_| "overwrite failed")?;
    ensure!(info == file::OVERWRITTEN, "overwrite result");
    ensure!(file_standard(h) == Ok((0, false)), "overwrite did not truncate");
    write_file(h, b"again", None).map_err(|_| "write")?;
    close(h);
    let (h, info) = create_file_at(0, &Utf16::nt(path("a.txt").s()), rw(), file::SUPERSEDE, 0).map_err(|_| "supersede failed")?;
    ensure!(info == file::SUPERSEDED && file_standard(h) == Ok((0, false)), "supersede");
    write_file(h, b"hello world", None).map_err(|_| "write")?;
    close(h);
    ensure!(open_file(path("missing.txt").s(), rw(), file::OVERWRITE, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "overwrite a missing file");
    Ok(())
}

fn information() -> Result<(), &'static str> {
    let h = open_file(path("a.txt").s(), rw(), file::OPEN, 0).map_err(|_| "open")?;
    let mut iosb = IoStatusBlock::default();
    let mut b = [0u8; 128];
    // FileBasicInformation: sane times, archive attribute.
    // SAFETY: valid buffers.
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 40, 4) } == status::SUCCESS, "basic");
    let written = i64::from_le_bytes(b[16..24].try_into().unwrap());
    ensure!(written > 130_000_000_000_000_000, "write time is before 2012");
    ensure!(u32::from_le_bytes(b[32..36].try_into().unwrap()) & 0x10 == 0, "file has the directory attribute");
    // FileNameInformation: the path below the drive.
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 128, 9) } == status::SUCCESS, "name");
    let n = u32::from_le_bytes(b[0..4].try_into().unwrap()) as usize;
    let want = Utf16::new("\\ftest\\a.txt");
    ensure!(n == want.units().len() * 2, "name length");
    ensure!((0..n / 2).all(|i| u16::from_le_bytes([b[4 + 2 * i], b[5 + 2 * i]]) == want.units()[i]), "name");
    // A buffer too small for the name.
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 8, 9) } == status::BUFFER_OVERFLOW, "short name buffer");
    // Position.
    ensure!(set_info(h, 14, &4u64.to_le_bytes()) == status::SUCCESS, "set position");
    let mut x = [0u8; 3];
    ensure!(read_file(h, &mut x, None) == Ok(3) && &x == b"o w", "read at the new position");
    // End of file: grow (zeros) and shrink.
    ensure!(set_end_of_file(h, 20) == status::SUCCESS && file_standard(h) == Ok((20, false)), "grow");
    let mut z = [9u8; 9];
    ensure!(read_file(h, &mut z, Some(11)) == Ok(9) && z == [0; 9], "growth is not zeros");
    ensure!(set_end_of_file(h, 5) == status::SUCCESS && file_standard(h) == Ok((5, false)), "shrink");
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 40, 999) } == status::INVALID_INFO_CLASS, "bad class");
    // FileAllInformation: the fixed part, then the name.
    // SAFETY: valid buffers.
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 128, 18) } == status::SUCCESS, "all information");
    ensure!(u64::from_le_bytes(b[48..56].try_into().unwrap()) == 5, "size in all information");
    ensure!(u32::from_le_bytes(b[96..100].try_into().unwrap()) as usize == want.units().len() * 2, "name in all information");
    // SAFETY: valid buffers.
    ensure!(unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 100, 18) } == status::INFO_LENGTH_MISMATCH, "short all-information buffer");
    close(h);
    Ok(())
}

fn access() -> Result<(), &'static str> {
    let h = open_file(path("a.txt").s(), file::READ, file::OPEN, 0).map_err(|_| "open read-only")?;
    ensure!(write_file(h, b"x", None) == Err(status::ACCESS_DENIED), "write through a read-only handle");
    ensure!(delete_file(h) == status::ACCESS_DENIED, "delete without DELETE access");
    close(h);
    let h = open_file(path("a.txt").s(), file::APPEND_DATA | file::READ_DATA, file::OPEN, 0).map_err(|_| "open append-only")?;
    write_file(h, b"!!", Some(0)).map_err(|_| "append")?;
    let mut b = [0u8; 8];
    ensure!(read_file(h, &mut b, Some(0)) == Ok(7) && &b[..7] == b"hello!!", "append-only writes go to the end");
    close(h);
    let d = open_file(path("").s(), file::READ, file::OPEN, file::DIRECTORY).map_err(|_| "open dir")?;
    ensure!(read_file(d, &mut b, Some(0)) == Err(status::INVALID_DEVICE_REQUEST), "read a directory");
    close(d);
    Ok(())
}

fn rename() -> Result<(), &'static str> {
    let h = open_file(path("r1.txt").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create")?;
    write_file(h, b"r1", None).map_err(|_| "write")?;
    ensure!(rename_file(h, &Utf16::new("r2.txt"), false) == status::SUCCESS, "rename in place");
    close(h);
    ensure!(open_file(path("r1.txt").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "old name remains");
    let h = open_file(path("r2.txt").s(), rw(), file::OPEN, 0).map_err(|_| "new name missing")?;
    // Over an existing file: only with ReplaceIfExists.
    let target = Utf16::nt(path("a.txt").s());
    ensure!(rename_file(h, &target, false) == status::OBJECT_NAME_COLLISION, "rename over a file without replace");
    ensure!(rename_file(h, &target, true) == status::SUCCESS, "rename with replace");
    close(h);
    let h = open_file(path("a.txt").s(), file::READ, file::OPEN, 0).map_err(|_| "renamed file missing")?;
    let mut b = [0u8; 4];
    ensure!(read_file(h, &mut b, Some(0)) == Ok(2) && &b[..2] == b"r1", "renamed contents");
    close(h);
    Ok(())
}

fn delete() -> Result<(), &'static str> {
    let h = open_file(path("gone.txt").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create")?;
    ensure!(delete_file(h) == status::SUCCESS, "set delete disposition");
    close(h);
    ensure!(open_file(path("gone.txt").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "file still there");
    let h = open_file(path("doc.tmp").s(), rw(), file::OVERWRITE_IF, file::DELETE_ON_CLOSE).map_err(|_| "create delete-on-close")?;
    close(h);
    ensure!(open_file(path("doc.tmp").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "delete-on-close file remains");
    // A directory that is not empty cannot be deleted.
    let d = open_file(path("").s(), rw(), file::OPEN, file::DIRECTORY).map_err(|_| "open dir")?;
    ensure!(delete_file(d) == status::DIRECTORY_NOT_EMPTY, "full directory marked for deletion");
    close(d);
    Ok(())
}

fn open_shared(p: &str, access: u32, disposition: u32, share: u32) -> Result<Handle, NtStatus> {
    create_file_shared(0, &Utf16::nt(p), access, disposition, 0, share).map(|x| x.0)
}

/// FileStandardInformation.DeletePending.
fn delete_pending(h: Handle) -> Result<bool, NtStatus> {
    let mut b = [0u8; 24];
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointers.
    let s = unsafe { NtQueryInformationFile(h, &mut iosb, b.as_mut_ptr(), 24, 5) };
    if s == status::SUCCESS { Ok(b[20] != 0) } else { Err(s) }
}

fn sharing() -> Result<(), &'static str> {
    let p = path("share.txt");
    let h = open_shared(p.s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create exclusive")?;
    ensure!(open_shared(p.s(), file::READ, file::OPEN, 7) == Err(status::SHARING_VIOLATION), "second open of an exclusive file");
    // Opens for attributes only take no part in sharing.
    let a = open_shared(p.s(), 0x80, file::OPEN, 7).map_err(|_| "attribute open")?;
    close(a);
    close(h);
    // Read sharing only: other readers may open it, writers may not.
    let r = open_shared(p.s(), file::READ, file::OPEN, 1).map_err(|_| "reader")?;
    ensure!(open_shared(p.s(), rw(), file::OPEN, 7) == Err(status::SHARING_VIOLATION), "writer while shared for reading");
    let r2 = open_shared(p.s(), file::READ, file::OPEN, 7).map_err(|_| "second reader")?;
    close(r2);
    close(r);
    // Delete pending is seen through every handle and stops new opens.
    let h1 = open_shared(p.s(), rw(), file::OPEN, 7).map_err(|_| "open 1")?;
    let h2 = open_shared(p.s(), file::READ, file::OPEN, 7).map_err(|_| "open 2")?;
    ensure!(delete_file(h1) == status::SUCCESS, "mark for deletion");
    ensure!(delete_pending(h2) == Ok(true), "delete pending not seen through the other handle");
    ensure!(open_shared(p.s(), file::READ, file::OPEN, 7) == Err(status::DELETE_PENDING), "opened a file being deleted");
    close(h1);
    ensure!(open_shared(p.s(), file::READ, file::OPEN, 7) == Err(status::DELETE_PENDING), "deleted before the last handle closed");
    close(h2);
    ensure!(open_shared(p.s(), file::READ, file::OPEN, 7) == Err(status::OBJECT_NAME_NOT_FOUND), "not deleted at the last close");
    // A rename never replaces a file that is open.
    let target = Utf16::nt(path("target.txt").s());
    let t = open_file(path("target.txt").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "target")?;
    let s = open_file(path("source.txt").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "source")?;
    ensure!(rename_file(s, &target, true) == status::ACCESS_DENIED, "replaced an open file");
    close(t);
    ensure!(rename_file(s, &target, true) == status::SUCCESS, "replace once closed");
    ensure!(delete_file(s) == status::SUCCESS, "delete the renamed file");
    close(s);
    // A directory with a file open below it is not renamed.
    let d = open_file(path("dir1").s(), rw(), file::OPEN_IF, file::DIRECTORY).map_err(|_| "mkdir")?;
    let inner = open_file(path("dir1\\inner.txt").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "inner")?;
    ensure!(rename_file(d, &Utf16::new("dir2"), false) == status::ACCESS_DENIED, "renamed a directory in use");
    ensure!(delete_file(inner) == status::SUCCESS, "delete inner");
    close(inner);
    ensure!(rename_file(d, &Utf16::new("dir2"), false) == status::SUCCESS, "rename the directory");
    ensure!(delete_file(d) == status::SUCCESS, "delete the directory");
    close(d);
    Ok(())
}

/// FileBasicInformation with only the attributes set.
fn set_attributes(h: Handle, attrs: u32) -> NtStatus {
    let mut b = [0u8; 40];
    b[32..36].copy_from_slice(&attrs.to_le_bytes());
    set_info(h, 4, &b)
}

fn read_only() -> Result<(), &'static str> {
    let p = path("ro.txt");
    // Overwriting needs write sharing even when only attributes are asked
    // for: the truncation is a write.
    let h = open_shared(p.s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create")?;
    write_file(h, b"keep", None).map_err(|_| "write")?;
    ensure!(open_shared(p.s(), 0x80, file::OVERWRITE, 7) == Err(status::SHARING_VIOLATION), "overwrote a file opened exclusively");
    close(h);
    ensure!(open_shared(p.s(), 0x80, file::OPEN, 7).map(close).is_ok(), "attribute open");
    // A read-only file: no writing, overwriting or deleting.
    let h = open_file(p.s(), rw(), file::OPEN, 0).map_err(|_| "open")?;
    ensure!(set_attributes(h, 0x01) == status::SUCCESS, "set read-only");
    close(h);
    ensure!(open_file(p.s(), file::WRITE, file::OPEN, 0) == Err(status::ACCESS_DENIED), "write access to a read-only file");
    ensure!(open_file(p.s(), file::READ, file::OVERWRITE, 0) == Err(status::ACCESS_DENIED), "overwrote a read-only file");
    ensure!(open_file(p.s(), file::READ | file::DELETE, file::OPEN, file::DELETE_ON_CLOSE) == Err(status::CANNOT_DELETE), "delete-on-close of a read-only file");
    // MAXIMUM_ALLOWED opens it, without the right to write.
    let m = open_file(p.s(), 0x0200_0000, file::OPEN, 0).map_err(|_| "maximum allowed")?;
    ensure!(write_file(m, b"x", None) == Err(status::ACCESS_DENIED), "wrote through MAXIMUM_ALLOWED");
    close(m);
    let h = open_file(p.s(), file::READ | file::DELETE | 0x100, file::OPEN, 0).map_err(|_| "reopen")?;
    ensure!(delete_file(h) == status::CANNOT_DELETE, "deleted a read-only file");
    ensure!(set_info(h, 64, &0x100u32.to_le_bytes()) == status::INVALID_PARAMETER, "unknown disposition flags");
    // FILE_DISPOSITION_DELETE | IGNORE_READONLY_ATTRIBUTE does it.
    ensure!(set_info(h, 64, &0x11u32.to_le_bytes()) == status::SUCCESS, "delete ignoring read-only");
    close(h);
    ensure!(open_file(p.s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "read-only file not deleted");
    let mut buf = [0u8; 4];
    // FILE_DISPOSITION_ON_CLOSE clears this handle's delete-on-close.
    let h = open_file(path("keep.txt").s(), rw(), file::OVERWRITE_IF, file::DELETE_ON_CLOSE).map_err(|_| "create keep")?;
    ensure!(set_info(h, 64, &0x08u32.to_le_bytes()) == status::SUCCESS, "on-close flag");
    close(h);
    let h = open_file(path("keep.txt").s(), rw(), file::OPEN, 0).map_err(|_| "kept file was deleted")?;
    ensure!(read_file(h, &mut buf, Some(0)) == Ok(0) || read_file(h, &mut buf, Some(0)) == Err(status::END_OF_FILE), "kept file");
    ensure!(delete_file(h) == status::SUCCESS, "delete kept");
    close(h);
    // A directory: not deleted on close while it has something in it, and
    // nothing new may be created in it once it is marked for deletion.
    let d = open_file(path("full").s(), rw(), file::OPEN_IF, file::DIRECTORY).map_err(|_| "mkdir")?;
    let f = open_file(path("full\\x").s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "file in dir")?;
    ensure!(open_file(path("full").s(), rw(), file::OPEN, file::DIRECTORY | file::DELETE_ON_CLOSE) == Err(status::DIRECTORY_NOT_EMPTY), "delete-on-close of a full directory");
    ensure!(delete_file(f) == status::SUCCESS, "delete x");
    close(f);
    ensure!(delete_file(d) == status::SUCCESS, "mark the directory");
    ensure!(open_file(path("full\\y").s(), rw(), file::CREATE, 0) == Err(status::DELETE_PENDING), "created a file in a directory being deleted");
    close(d);
    // A trailing backslash means a directory.
    ensure!(open_file(path("a.txt\\").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_INVALID), "file opened with a trailing backslash");
    ensure!(open_file(path("newdir\\").s(), rw(), file::CREATE, 0) == Err(status::OBJECT_NAME_INVALID), "file created with a trailing backslash");
    let nd = open_file(path("newdir\\").s(), rw(), file::CREATE, file::DIRECTORY).map_err(|_| "directory with a trailing backslash")?;
    ensure!(delete_file(nd) == status::SUCCESS, "delete newdir");
    close(nd);
    let mut root = PathBuf { b: [0; 256], n: 0 };
    root.push(&[drive() as u8, b':', b'\\', b'\\']);
    ensure!(open_file(root.s(), file::READ, file::OPEN, file::DIRECTORY) == Err(status::OBJECT_NAME_INVALID), "an empty name after the root");
    // FILE_DISPOSITION_ON_CLOSE | IGNORE_READONLY_ATTRIBUTE deletes a
    // read-only file when the handle closes.
    let p2 = path("ro2.txt");
    let h = open_file(p2.s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create ro2")?;
    ensure!(set_attributes(h, 0x01) == status::SUCCESS, "set read-only on ro2");
    close(h);
    let h = open_file(p2.s(), file::READ | file::DELETE, file::OPEN, 0).map_err(|_| "open ro2")?;
    ensure!(set_info(h, 64, &0x19u32.to_le_bytes()) == status::SUCCESS, "on-close delete ignoring read-only");
    close(h);
    ensure!(open_file(p2.s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_NOT_FOUND), "read-only file not deleted on close");
    // Listing a directory needs FILE_LIST_DIRECTORY; attributes need
    // FILE_READ_ATTRIBUTES.
    let dh = open_shared(path("").s(), 0x0010_0080, file::OPEN, 7).map_err(|_| "attribute-only directory handle")?;
    let mut lb = [0u8; 256];
    let mut iosb = IoStatusBlock::default();
    let star = Utf16::new("*");
    let star_us = star.unicode();
    // SAFETY: valid pointers.
    ensure!(unsafe { NtQueryDirectoryFile(dh, 0, 0, 0, &mut iosb, lb.as_mut_ptr(), 256, 1, 0, &star_us, 1) } == status::ACCESS_DENIED, "listed without FILE_LIST_DIRECTORY");
    close(dh);
    let sh = open_shared(path("a.txt").s(), 0x0010_0000, file::OPEN, 7).map_err(|_| "synchronize-only handle")?;
    // SAFETY: valid pointers.
    ensure!(unsafe { NtQueryInformationFile(sh, &mut iosb, lb.as_mut_ptr(), 40, 4) } == status::ACCESS_DENIED, "attributes without FILE_READ_ATTRIBUTES");
    ensure!(file_standard(sh).is_ok(), "standard information needs no right");
    close(sh);
    // A rename never replaces a directory, even an empty one.
    let e = open_file(path("emptydir").s(), rw(), file::OPEN_IF, file::DIRECTORY).map_err(|_| "emptydir")?;
    let s = open_file(path("srcdir").s(), rw(), file::OPEN_IF, file::DIRECTORY).map_err(|_| "srcdir")?;
    close(e);
    ensure!(rename_file(s, &Utf16::nt(path("emptydir").s()), true) == status::ACCESS_DENIED, "replaced a directory");
    ensure!(delete_file(s) == status::SUCCESS, "delete srcdir");
    close(s);
    let e = open_file(path("emptydir").s(), rw(), file::OPEN, file::DIRECTORY).map_err(|_| "emptydir gone")?;
    ensure!(delete_file(e) == status::SUCCESS, "delete emptydir");
    close(e);
    // ReOpenFile: an empty name relative to a file handle.
    let a = open_file(path("a.txt").s(), file::READ, file::OPEN, 0).map_err(|_| "open a.txt")?;
    let (again, _) = create_file_at(a, &Utf16::new(""), file::READ, file::OPEN, 0).map_err(|_| "reopen through the handle")?;
    ensure!(read_file(again, &mut buf, Some(0)).is_ok(), "read the reopened file");
    close(again);
    close(a);
    Ok(())
}

fn listing() -> Result<(), &'static str> {
    let sub = path("list");
    let d = open_file(sub.s(), rw(), file::OPEN_IF, file::DIRECTORY).map_err(|_| "mkdir")?;
    for i in 0..30u8 {
        let mut name = PathBuf { b: [0; 256], n: 0 };
        name.push(sub.s().as_bytes());
        name.push(b"\\entry ");
        name.push(&[b'0' + i / 10, b'0' + i % 10]);
        name.push(if i % 3 == 0 { b".dat" } else { b".txt" });
        let h = open_file(name.s(), rw(), file::OVERWRITE_IF, 0).map_err(|_| "create entry")?;
        write_file(h, &[0; 3], None).map_err(|_| "write")?;
        close(h);
    }
    let (mut all, mut dots, mut sized) = (0, 0, 0);
    let n = list_dir(d, "*", |name, attrs, size| {
        all += 1;
        if name == "." || name == ".." {
            dots += 1;
            if attrs & 0x10 == 0 {
                sized += 100;
            }
        } else if size == 3 {
            sized += 1;
        }
    })
    .map_err(|_| "list")?;
    ensure!(n == 32 && all == 32 && dots == 2, "not 30 entries plus . and ..");
    ensure!(sized == 30, "entry sizes or dot attributes wrong");
    let mut dat = 0;
    list_dir(d, "*.DAT", |_, _, _| dat += 1).map_err(|_| "list pattern")?;
    ensure!(dat == 10, "pattern *.DAT");
    let mut q = 0;
    list_dir(d, "entry 1?.txt", |_, _, _| q += 1).map_err(|_| "list ?")?;
    ensure!(q == 7, "pattern with ?"); // entry 10-19, minus 12, 15, 18 (.dat)
    ensure!(list_dir(d, "nothing*", |_, _, _| {}) == Ok(0), "empty match");
    // DOS wildcards, as FindFirstFile sends them.
    let count = |p: &str| list_dir(d, p, |_, _, _| {});
    ensure!(count("<.DAT") == Ok(10), "pattern <.DAT");
    ensure!(count("entry 0>.txt") == Ok(6), "pattern with >");
    ensure!(count("entry 0>>>.txt") == Ok(6), "> matches nothing at a dot");
    ensure!(count("entry 01\"txt") == Ok(1), "pattern with \"");
    ensure!(count("ENTRY 2*") == Ok(10), "case-insensitive pattern");
    // FindFirstFile("*.*.*"): DOS_STAR also matches after the last dot.
    ensure!(count("<\"<\"*") == Ok(32), "pattern <\"<\"*");
    // A restart that fails leaves the enumeration where it was.
    let name_of = |b: &[u8]| -> [u16; 16] { core::array::from_fn(|i| if 12 + 2 * i + 1 < b.len() { u16::from_le_bytes([b[12 + 2 * i], b[13 + 2 * i]]) } else { 0 }) };
    let all = Utf16::new("*");
    let all_us = all.unicode();
    let mut one = [0u8; 128];
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointers; class 12 is FileNamesInformation.
    ensure!(unsafe { NtQueryDirectoryFile(d, 0, 0, 0, &mut iosb, one.as_mut_ptr(), 128, 12, 1, &all_us, 1) } == status::SUCCESS, "first entry");
    let first = name_of(&one);
    let bad = UnicodeString { length: 8, maximum: 8, buffer: 0xFFFF_8000_0000_0000usize as *const u16 };
    // SAFETY: deliberately bad pattern pointer.
    ensure!(unsafe { NtQueryDirectoryFile(d, 0, 0, 0, &mut iosb, one.as_mut_ptr(), 128, 12, 1, &bad, 1) } == status::ACCESS_VIOLATION, "bad restart pattern");
    // SAFETY: valid pointers.
    ensure!(unsafe { NtQueryDirectoryFile(d, 0, 0, 0, &mut iosb, one.as_mut_ptr(), 128, 12, 1, core::ptr::null(), 0) } == status::SUCCESS, "second entry");
    ensure!(name_of(&one) != first, "a failed restart restarted the listing");
    // A pattern that made the old matcher run for ever answers at once.
    ensure!(count("*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*e*x") == Ok(0), "pathological pattern");
    // Thousands of stars are one star; a pattern of 1100 '?' is refused.
    static mut LONG: [u16; 1100] = [b'*' as u16; 1100];
    let us = UnicodeString { length: 2200, maximum: 2200, buffer: (&raw const LONG).cast() };
    let mut buf = [0u8; 2048];
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointers.
    let s = unsafe { NtQueryDirectoryFile(d, 0, 0, 0, &mut iosb, buf.as_mut_ptr(), buf.len() as u32, 1, 0, &us, 1) };
    ensure!(s == status::SUCCESS, "pattern of 1100 stars");
    // SAFETY: single-threaded; only this test touches LONG.
    unsafe { (*(&raw mut LONG)).fill(b'?' as u16) };
    // SAFETY: valid pointers.
    let s = unsafe { NtQueryDirectoryFile(d, 0, 0, 0, &mut iosb, buf.as_mut_ptr(), buf.len() as u32, 1, 0, &us, 1) };
    ensure!(s == status::OBJECT_NAME_INVALID, "pattern of 1100 question marks");
    // Delete everything again, then the directory.
    for i in 0..30u8 {
        let mut name = PathBuf { b: [0; 256], n: 0 };
        name.push(sub.s().as_bytes());
        name.push(b"\\entry ");
        name.push(&[b'0' + i / 10, b'0' + i % 10]);
        name.push(if i % 3 == 0 { b".dat" } else { b".txt" });
        let h = open_file(name.s(), rw(), file::OPEN, 0).map_err(|_| "reopen entry")?;
        delete_file(h);
        close(h);
    }
    ensure!(delete_file(d) == status::SUCCESS, "delete the empty directory");
    close(d);
    Ok(())
}

fn relative() -> Result<(), &'static str> {
    let d = open_file(path("").s(), file::READ, file::OPEN, file::DIRECTORY).map_err(|_| "open dir")?;
    let (h, _) = create_file_at(d, &Utf16::new("a.txt"), file::READ, file::OPEN, 0).map_err(|_| "relative open")?;
    close(h);
    ensure!(create_file_at(d, &Utf16::new("\\a.txt"), file::READ, file::OPEN, 0).err() == Some(status::OBJECT_PATH_SYNTAX_BAD), "absolute name with a root handle");
    close(d);
    Ok(())
}

fn bad_arguments() -> Result<(), &'static str> {
    ensure!(open_file(path("bad:name").s(), rw(), file::OPEN_IF, 0) == Err(status::OBJECT_NAME_INVALID), "colon in a name");
    ensure!(open_file(path("a*b").s(), rw(), file::OPEN_IF, 0) == Err(status::OBJECT_NAME_INVALID), "star in a name");
    ensure!(create_file_at(0, &Utf16::new("C:\\not-nt"), rw(), file::OPEN_IF, 0).err() == Some(status::OBJECT_PATH_SYNTAX_BAD), "DOS path accepted");
    ensure!(open_file("Q:\\x", rw(), file::OPEN_IF, 0) == Err(status::OBJECT_PATH_NOT_FOUND), "missing drive");
    // NT paths have no `..`, no `/` separators and no empty names.
    ensure!(open_file(path("..\\ftest\\a.txt").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_INVALID), "`..` in a path");
    ensure!(open_file(path("sub/a.txt").s(), rw(), file::OPEN_IF, 0) == Err(status::OBJECT_NAME_INVALID), "`/` in a path");
    ensure!(open_file(path("\\a.txt").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_NAME_INVALID), "empty name in a path");
    ensure!(open_file(path("nope\\a.txt").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_PATH_NOT_FOUND), "missing directory");
    ensure!(open_file(path("a.txt\\b").s(), file::READ, file::OPEN, 0) == Err(status::OBJECT_PATH_NOT_FOUND), "file used as a directory");
    let mut h: Handle = 0;
    let mut iosb = IoStatusBlock::default();
    let bad = UnicodeString { length: 16, maximum: 16, buffer: 0xFFFF_8000_0000_0000usize as *const u16 };
    let oa = ObjectAttributes { length: 48, root: 0, name: &bad, attributes: 0, security: 0, qos: 0 };
    // SAFETY: deliberately bad name pointer.
    let s = unsafe { NtCreateFile(&mut h, rw(), &oa, &mut iosb, core::ptr::null(), 0, 0, file::OPEN, 0, core::ptr::null(), 0) };
    ensure!(s == status::ACCESS_VIOLATION, "kernel name pointer");
    let f = open_file(path("a.txt").s(), rw(), file::OPEN, 0).map_err(|_| "open")?;
    let mut iosb = IoStatusBlock::default();
    // SAFETY: deliberately bad buffer.
    let s = unsafe { NtReadFile(f, 0, 0, 0, &mut iosb, 0xFFFF_8000_0000_0000usize as *mut u8, 4, core::ptr::null(), core::ptr::null()) };
    ensure!(s == status::ACCESS_VIOLATION, "kernel read buffer");
    let e = create_event(true, false).map_err(|_| "event")?;
    let s = unsafe { NtReadFile(e, 0, 0, 0, &mut iosb, core::ptr::null_mut(), 0, core::ptr::null(), core::ptr::null()) };
    ensure!(s == status::OBJECT_TYPE_MISMATCH, "read from an event handle");
    close(e);
    close(f);
    Ok(())
}

fn large_file() -> Result<(), &'static str> {
    let h = open_file(path("big.bin").s(), rw(), file::OVERWRITE_IF, file::DELETE_ON_CLOSE).map_err(|_| "create")?;
    let block: [u8; 4096] = core::array::from_fn(|i| (i * 7) as u8);
    for i in 0..768u64 {
        write_file(h, &block, Some(i * 4096 + 1)).map_err(|s| {
            println!("  write {i}: {:#x}", s as u32);
            "write"
        })?;
    }
    ensure!(file_standard(h) == Ok((768 * 4096 + 1, false)), "size");
    let mut iosb = IoStatusBlock::default();
    // SAFETY: valid pointer.
    ensure!(unsafe { NtFlushBuffersFile(h, &mut iosb) } == status::SUCCESS, "flush");
    let mut back = [0u8; 4096];
    for i in (0..768u64).step_by(97) {
        ensure!(read_file(h, &mut back, Some(i * 4096 + 1)) == Ok(4096) && back == block, "contents");
    }
    close(h);
    Ok(())
}
