//! Consistency check of a mounted OpFS volume.
//!
//! Walks every directory from the root and the orphan list, and checks:
//! the superblock layout; every entry's inode (allocated, valid checksum,
//! matching kind, directories' parent pointers, link counts, no directory
//! linked twice, no duplicate names); every inode's extents (in order, in
//! the data area, no block owned twice, block counts); that every allocated
//! inode is reachable; and that the bitmaps and free counts match exactly
//! what is in use.

use super::layout::*;
use super::{Ino, Opfs, ROOT, upcase};
use crate::{Disk, Error, Result};
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

const MAX_REPORTED: usize = 64;

struct Check {
    errors: Vec<String>,
    used: Vec<u64>,
}

impl Check {
    fn error(&mut self, e: String) {
        if self.errors.len() < MAX_REPORTED {
            self.errors.push(e);
        }
    }

    fn claim(&mut self, b: u64, what: &str) -> bool {
        let (w, bit) = ((b / 64) as usize, b % 64);
        if self.used[w] & (1 << bit) != 0 {
            self.error(format!("block {b} is used twice ({what})"));
            return false;
        }
        self.used[w] |= 1 << bit;
        true
    }
}

impl<D: Disk> Opfs<D> {
    /// Checks the volume; returns the problems found (empty: consistent).
    pub fn fsck(&mut self) -> Result<Vec<String>> {
        let sb = self.sb.clone();
        if sb.validate().is_err() {
            return Ok(vec![String::from("superblock layout is invalid")]);
        }
        // One bit per block: large for a large volume, so not infallible.
        let words = usize::try_from(sb.blocks.div_ceil(64)).map_err(|_| Error::NoMemory)?;
        let mut used = Vec::new();
        used.try_reserve_exact(words).map_err(|_| Error::NoMemory)?;
        used.resize(words, 0);
        let mut c = Check { errors: Vec::new(), used };
        for b in 0..sb.data_start {
            c.claim(b, "metadata area");
        }
        c.claim(sb.blocks - 1, "backup superblock");

        // Directory tree.
        let mut refs: BTreeMap<Ino, u32> = BTreeMap::new();
        let mut owned: BTreeSet<Ino> = BTreeSet::new();
        let mut dirs_seen: BTreeSet<Ino> = BTreeSet::new();
        refs.insert(ROOT, 1);
        let mut queue = vec![ROOT];
        dirs_seen.insert(ROOT);
        while let Some(dir) = queue.pop() {
            let n = match self.read_inode(dir) {
                Ok(n) => n,
                Err(e) => {
                    c.error(format!("directory {dir}: {e:?}"));
                    continue;
                }
            };
            if n.kind != KIND_DIR {
                c.error(format!("inode {dir} is used as a directory but is not one"));
                continue;
            }
            self.check_extents(dir, &n, &mut c)?;
            owned.insert(dir);
            let mut names: BTreeSet<String> = BTreeSet::new();
            let mut cookie = 0;
            loop {
                let (e, next) = match self.readdir(dir, cookie) {
                    Ok(Some(x)) => x,
                    Ok(None) => break,
                    Err(e) => {
                        c.error(format!("directory {dir}: {e:?}"));
                        break;
                    }
                };
                cookie = next;
                if super::check_name(&e.name).is_err() {
                    c.error(format!("directory {dir}: invalid name {:?}", e.name));
                }
                if !names.insert(e.name.chars().map(upcase).collect()) {
                    c.error(format!("directory {dir}: duplicate name {:?}", e.name));
                }
                if e.ino == 0 || e.ino >= sb.inodes || !self.bit(sb.inode_bitmap, u64::from(e.ino))? {
                    c.error(format!("directory {dir}: {:?} names free or invalid inode {}", e.name, e.ino));
                    continue;
                }
                let child = match self.read_inode(e.ino) {
                    Ok(x) => x,
                    Err(err) => {
                        c.error(format!("inode {} ({:?}): {err:?}", e.ino, e.name));
                        continue;
                    }
                };
                if child.kind != e.kind.code() {
                    c.error(format!("directory {dir}: {:?} has the wrong kind", e.name));
                    continue;
                }
                *refs.entry(e.ino).or_insert(0) += 1;
                if child.kind == KIND_DIR {
                    if !dirs_seen.insert(e.ino) {
                        c.error(format!("directory {} is linked more than once", e.ino));
                        continue;
                    }
                    if child.parent != dir {
                        c.error(format!("directory {} has parent {} but is in {dir}", e.ino, child.parent));
                    }
                    queue.push(e.ino);
                } else if owned.insert(e.ino) {
                    self.check_extents(e.ino, &child, &mut c)?;
                }
            }
        }

        // Orphans.
        let mut orphans = BTreeSet::new();
        let mut o = sb.orphans;
        while o != 0 {
            if !orphans.insert(o) || o <= ROOT || o >= sb.inodes {
                c.error(format!("orphan list loops or is invalid at {o}"));
                break;
            }
            if !self.bit(sb.inode_bitmap, u64::from(o))? {
                c.error(format!("orphan {o} is a free inode"));
                break;
            }
            match self.read_inode(o) {
                Ok(n) => {
                    if n.links != 0 {
                        c.error(format!("orphan {o} still has {} link(s)", n.links));
                    }
                    if refs.contains_key(&o) {
                        c.error(format!("orphan {o} is still in a directory"));
                    }
                    if owned.insert(o) {
                        self.check_extents(o, &n, &mut c)?;
                    }
                    o = n.next_orphan;
                }
                Err(e) => {
                    c.error(format!("orphan {o}: {e:?}"));
                    break;
                }
            }
        }

        // Every allocated inode is reachable, with the right link count.
        let mut used_inodes = 0u32;
        for ino in 1..sb.inodes {
            if !self.bit(sb.inode_bitmap, u64::from(ino))? {
                if refs.contains_key(&ino) {
                    c.error(format!("inode {ino} is in a directory but free in the bitmap"));
                }
                continue;
            }
            used_inodes += 1;
            if orphans.contains(&ino) {
                continue;
            }
            match refs.get(&ino) {
                None => c.error(format!("inode {ino} is allocated but unreachable")),
                Some(&r) => {
                    let n = self.read_inode(ino)?;
                    let want = if n.kind == KIND_DIR { 1 } else { r };
                    if u32::from(n.links) != want {
                        c.error(format!("inode {ino} has {} link(s), {} found", n.links, want));
                    }
                }
            }
        }
        if sb.inodes - 1 - used_inodes != sb.free_inodes {
            c.error(format!("free inode count {} should be {}", sb.free_inodes, sb.inodes - 1 - used_inodes));
        }

        // The block bitmap must match exactly.
        let mut used_blocks = 0u64;
        let mut mismatches = 0u64;
        for b in 0..sb.blocks {
            let owned = c.used[(b / 64) as usize] & (1 << (b % 64)) != 0;
            used_blocks += u64::from(owned);
            if owned != self.bit(sb.block_bitmap, b)? {
                if mismatches < 8 {
                    c.error(format!("block {b} is {} but marked {}", if owned { "in use" } else { "free" }, if owned { "free" } else { "used" }));
                }
                mismatches += 1;
            }
        }
        if mismatches > 8 {
            c.error(format!("{mismatches} block bitmap mismatches in total"));
        }
        if sb.blocks - used_blocks != sb.free_blocks {
            c.error(format!("free block count {} should be {}", sb.free_blocks, sb.blocks - used_blocks));
        }
        Ok(c.errors)
    }

    fn check_extents(&mut self, ino: Ino, n: &Inode, c: &mut Check) -> Result<()> {
        let sb = self.sb.clone();
        let mut count = 0u64;
        if n.depth == 1 {
            for e in &n.entries[..usize::from(n.count)] {
                if e.physical < sb.data_start || e.physical >= sb.blocks - 1 {
                    c.error(format!("inode {ino}: extent block {} outside the data area", e.physical));
                    return Ok(());
                }
                c.claim(e.physical, "extent block");
                count += 1;
            }
        }
        let ext = match self.extents(ino, n) {
            Ok(x) => x,
            Err(e) => {
                c.error(format!("inode {ino}: {e:?}"));
                return Ok(());
            }
        };
        let mut prev_end = 0;
        for e in &ext {
            if e.len == 0 || u64::from(e.logical) < prev_end {
                c.error(format!("inode {ino}: extents out of order or empty"));
                return Ok(());
            }
            if e.physical < sb.data_start || e.physical + u64::from(e.len) > sb.blocks - 1 {
                c.error(format!("inode {ino}: extent outside the data area"));
                return Ok(());
            }
            for b in e.physical..e.physical + u64::from(e.len) {
                c.claim(b, "file data");
            }
            count += u64::from(e.len);
            prev_end = e.end();
        }
        if count != n.blocks {
            c.error(format!("inode {ino}: block count {} should be {count}", n.blocks));
        }
        let mapped_end = ext.last().map_or(0, |e| e.end()) * BLOCK as u64;
        if n.kind == KIND_FILE && mapped_end > n.size.next_multiple_of(BLOCK as u64) {
            c.error(format!("inode {ino}: blocks mapped past the end of the file"));
        }
        if n.kind == KIND_DIR && (n.size % BLOCK as u64 != 0 || mapped_end != n.size) {
            c.error(format!("directory {ino}: size {} does not match its blocks", n.size));
        }
        Ok(())
    }
}
