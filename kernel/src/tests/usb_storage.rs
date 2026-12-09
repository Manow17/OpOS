//! Self-tests of USB mass storage (Phase 5, piece 10). The disk
//! self-tests of Phase 3 run on the USB disk as on the others (it is one
//! of `block::disks()`, and the harness counts it in `opos.expect_disks`);
//! these check what is particular to it.
//!
//! * `usb_storage_commands`: the SCSI encoding on bytes made up here; the
//!   USB disk where the harness put it (SuperSpeed, its bulk pipes, one
//!   unit, what INQUIRY and READ CAPACITY say); commands the unit refuses
//!   (an unknown operation code, a read past the end) with their sense
//!   data; a data stage longer than the data (the residue); bulk transfers
//!   cut at 64 KiB boundaries, ended by short packets on their second and
//!   on their first TRB, and one of 1 MiB in 17 TRBs; a CBW that is not
//!   valid, and a reset recovery between commands; the disk working after
//!   each.
//! * `disk_speeds_compared`: every disk's throughput (4 MiB written and
//!   flushed, then read, in 128 KiB requests) and latency (a 4 KiB read,
//!   256 times; a 4 KiB write and a flush, 32 times), measured the same
//!   way on each (OPOS-METRIC `disk<N>_io`).
//! * `usb_disk_unplugged_and_back`: an OpFS volume on the USB disk with a
//!   file, and a thread reading the disk while the harness unplugs it
//!   (`OPOS-INJECT unplug:usb-storage`): the read in progress fails, later
//!   requests fail at once, the volume leaves the list, and a write to a
//!   file open on it fails when it reaches the disk. Plugged back in, the
//!   disk gets its number again (a new object: the old one stays dead, so
//!   the file open from before cannot write), its volume comes back with
//!   its letter and the files are as they were.

use super::TestResult;
use super::usb::{DEVICES, has_usb};
use crate::arch::cpu;
use crate::drivers::block::{self, BlockDevice, IoError};
use crate::drivers::dma::DmaBuffer;
use crate::drivers::usb::scsi::{self, Capacity, Cdb, Inquiry, Sense};
use crate::drivers::usb::storage::{self, Answer, CBW_SIGNATURE, CSW_SIGNATURE, Data, Transport};
use crate::drivers::usb::{self, Role, Speed, xhci};
use crate::fs::{self as vfs, Disposition};
use crate::sync::SpinLock;
use crate::{sched, time};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use opos_storage::{gpt, opfs};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

/// The size of the harness's blank disks.
const DISK_BYTES: u64 = 256 << 20;
/// Byte offset of the gap between the GPT and the first partition
/// (gpt::write starts partitions at 1 MiB): 512 KiB that no test uses.
const GAP: u64 = 512 << 10;

fn ms_since(t0: u64) -> u64 {
    time::ticks_to_ms(cpu::rdtsc().saturating_sub(t0))
}

// ----------------------------------------------------------- encoding ----

fn scsi_encoding() -> TestResult {
    // READ (10) while the address fits 32 bits and the count 16 bits,
    // READ (16) and WRITE (16) beyond.
    let c = scsi::read_write(false, 0x1234_5678, 0x100);
    check!(c.as_slice() == [0x28, 0, 0x12, 0x34, 0x56, 0x78, 0, 0x01, 0x00, 0], "READ (10): {:02x?}", c.as_slice());
    let c = scsi::read_write(true, 0xFFFF_FFFF, 1);
    check!(c.as_slice() == [0x2A, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 1, 0], "WRITE (10) of the last 32-bit block: {:02x?}", c.as_slice());
    let c = scsi::read_write(true, 0xFFFF_FFFF, 2);
    check!(c.len == 16 && c.bytes[0] == scsi::WRITE_16 && c.bytes[2..10] == 0xFFFF_FFFFu64.to_be_bytes() && c.bytes[10..14] == [0, 0, 0, 2], "WRITE (16) across 2^32: {:02x?}", c.as_slice());
    let c = scsi::read_write(false, 5, 0x1_0000);
    check!(c.len == 16 && c.bytes[0] == scsi::READ_16 && c.bytes[10..14] == [0, 1, 0, 0], "READ (16) of 65536 blocks: {:02x?}", c.as_slice());
    check!(scsi::read_capacity_16(32).as_slice() == [0x9E, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 0], "READ CAPACITY (16)");
    check!(scsi::inquiry(36).as_slice() == [0x12, 0, 0, 0, 36, 0] && scsi::request_sense(18).as_slice() == [0x03, 0, 0, 0, 18, 0], "INQUIRY, REQUEST SENSE");
    check!(scsi::test_unit_ready().as_slice() == [0; 6] && scsi::synchronize_cache().as_slice() == [0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0], "TEST UNIT READY, SYNCHRONIZE CACHE");

    // Sense data in both formats; anything else is refused.
    let mut fixed = [0u8; 18];
    fixed[0] = 0xF0; // valid, current, fixed format
    fixed[2] = 0x05;
    fixed[12] = 0x21;
    check!(Sense::parse(&fixed) == Some(Sense { key: 5, asc: 0x21, ascq: 0 }), "fixed sense {:?}", Sense::parse(&fixed));
    check!(Sense::parse(&[0x72, 0x06, 0x29, 0x01, 0, 0, 0, 0]) == Some(Sense { key: 6, asc: 0x29, ascq: 1 }), "descriptor sense");
    check!(Sense::parse(&fixed[..13]).is_none() && Sense::parse(&[0; 18]).is_none() && Sense::parse(&[]).is_none(), "bad sense data accepted");
    check!(format!("{}", Sense { key: 5, asc: 0x24, ascq: 0 }) == "ILLEGAL REQUEST (5h), ASC 24h/00h", "sense text");

    // INQUIRY data: the type, the removable bit, trimmed text.
    let mut inq = [b' '; 36];
    inq[..8].copy_from_slice(&[0x00, 0x80, 0x06, 0x02, 31, 0, 0, 0]);
    inq[8..12].copy_from_slice(b"OpOS");
    inq[16..21].copy_from_slice(b"Disk\x01");
    inq[32..35].copy_from_slice(b"1.0");
    let i = Inquiry::parse(&inq).ok_or("INQUIRY data refused")?;
    check!(i.is_disk() && i.removable && i.vendor == "OpOS" && i.product == "Disk?" && i.revision == "1.0", "INQUIRY {i:?}");
    inq[0] = 0x05;
    check!(Inquiry::parse(&inq).is_some_and(|i| !i.is_disk()), "a CD-ROM taken for a disk");
    inq[0] = 0x0E;
    check!(Inquiry::parse(&inq).is_some_and(|i| i.is_disk()), "an RBC unit refused");
    inq[0] = 0x7F; // no unit here
    check!(Inquiry::parse(&inq).is_some_and(|i| !i.is_disk()), "a missing unit taken for a disk");
    check!(Inquiry::parse(&inq[..35]).is_none(), "short INQUIRY data accepted");

    // Capacity.
    let c = Capacity::parse_10(&[0, 0x07, 0xFF, 0xFF, 0, 0, 0x02, 0]).ok_or("READ CAPACITY (10) data refused")?;
    check!(c == Capacity { last_lba: 0x7FFFF, block_size: 512 } && c.blocks() == 0x80000 && c.usable(), "capacity {c:?}");
    let c = Capacity::parse_16(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x10, 0, 0, 0]).ok_or("READ CAPACITY (16) data refused")?;
    check!(c == Capacity { last_lba: 1 << 32, block_size: 4096 } && c.usable(), "capacity {c:?}");
    for bad in [520, 256, 0, 1 << 17] {
        check!(!Capacity { last_lba: 9, block_size: bad }.usable(), "{bad}-byte blocks taken");
    }
    check!(Capacity::parse_10(&[0; 7]).is_none() && Capacity::parse_16(&[0; 11]).is_none(), "short capacity data accepted");
    Ok(())
}

// ----------------------------------------------------------- commands ----

/// A command block wrapper.
fn cbw(tag: u32, len: u32, input: bool, cdb: &[u8]) -> [u8; 31] {
    let mut b = [0u8; 31];
    b[0..4].copy_from_slice(&CBW_SIGNATURE.to_le_bytes());
    b[4..8].copy_from_slice(&tag.to_le_bytes());
    b[8..12].copy_from_slice(&len.to_le_bytes());
    b[12] = if input { 0x80 } else { 0 };
    b[14] = cdb.len() as u8;
    b[15..15 + cdb.len()].copy_from_slice(cdb);
    b
}

fn put(buf: &DmaBuffer, at: usize, bytes: &[u8]) {
    for (k, b) in bytes.iter().enumerate() {
        buf.write::<u8>(at + k, *b);
    }
}

/// Checks a CSW at `at` of `buf`: valid, for `tag`, passed, nothing left.
fn check_csw(buf: &DmaBuffer, at: usize, tag: u32) -> TestResult {
    let w = |o: usize| u32::from_le_bytes(core::array::from_fn(|k| buf.read::<u8>(at + o + k)));
    check!(w(0) == CSW_SIGNATURE && w(4) == tag && w(8) == 0 && buf.read::<u8>(at + 12) == 0, "CSW {:08x} {:08x} {:08x} {}", w(0), w(4), w(8), buf.read::<u8>(at + 12));
    Ok(())
}

/// Bulk transfers straight to the device (no command runs meanwhile): a
/// TEST UNIT READY whose CSW is read into 512 bytes crossing a 64 KiB
/// boundary 8 and then 16 bytes in, so the 13 bytes end with a short
/// packet in the TD's second TRB and then in its first; then a READ (10)
/// of 1 MiB into one TD of 17 TRBs, compared with what the disk reads.
fn raw_transfers(t: &Transport, disk: &dyn BlockDevice) -> TestResult {
    let limit = t.dev.ctrl.dma_limit();
    let buf = DmaBuffer::new_below((1 << 20) + (128 << 10), limit).ok_or("no memory")?;
    let boundary = ((buf.phys() + 4096 + 0xFFFF) & !0xFFFF) - buf.phys();
    let e = |what: &str, err: usb::UsbError| format!("{what}: {err:?}");
    for (tag, before) in [(0x7E57_0001u32, 8u64), (0x7E57_0002, 16)] {
        put(&buf, 0, &cbw(tag, 0, false, scsi::test_unit_ready().as_slice()));
        check!(t.dev.bulk(t.bulk_out, buf.phys(), 31, 5000).map_err(|x| e("CBW", x))? == 31, "CBW not taken");
        let at = (boundary - before) as usize;
        let n = t.dev.bulk(t.bulk_in, buf.phys() + at as u64, 512, 5000).map_err(|x| e("CSW", x))?;
        check!(n == 13, "a CSW read {before} bytes before a 64 KiB boundary moved {n} bytes");
        check_csw(&buf, at, tag)?;
    }
    // 1 MiB from 4 KiB past a boundary: 60 KiB, 15 times 64 KiB, 4 KiB.
    let start = boundary + 4096;
    check!(start + (1 << 20) <= buf.len() as u64, "the buffer is too small");
    let tag = 0x7E57_0003;
    put(&buf, 0, &cbw(tag, 1 << 20, true, scsi::read_write(false, 0, (1 << 20) / 512).as_slice()));
    check!(t.dev.bulk(t.bulk_out, buf.phys(), 31, 5000).map_err(|x| e("CBW", x))? == 31, "CBW not taken");
    let n = t.dev.bulk(t.bulk_in, buf.phys() + start, 1 << 20, 30_000).map_err(|x| e("1 MiB of data", x))?;
    check!(n == 1 << 20, "1 MiB read moved {n} bytes");
    check!(t.dev.bulk(t.bulk_in, buf.phys() + 64, 13, 5000).map_err(|x| e("CSW", x))? == 13, "short CSW");
    check_csw(&buf, 64, tag)?;
    let mut want = vec![0u8; 1 << 20];
    disk.read(0, &mut want).map_err(|x| format!("read of 1 MiB: {x:?}"))?;
    let same = (0..1usize << 20).all(|k| buf.read::<u8>(start as usize + k) == want[k]);
    check!(same, "1 MiB in one TD differs from what the disk reads");
    Ok(())
}

pub fn usb_storage_commands() -> TestResult {
    scsi_encoding()?;
    if !has_usb() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let devs = usb::devices();
    let info = devs.iter().find(|d| d.role == Role::Storage).ok_or("no mass storage device")?;
    let c = xhci::controllers()[0];
    check!(info.speed == Some(Speed::Super) && info.depth == 0 && c.port_protocol(info.root_port).is_some_and(|p| p.0 == 3), "the USB disk: {:?} at {}", info.speed, usb::path(info));
    check!(info.serial == "OPOS-USB-1", "serial number {:?}", info.serial);
    let iface = info.interfaces.first().ok_or("no interface")?;
    check!(iface.class == usb::CLASS_MASS_STORAGE && iface.subclass == storage::SUBCLASS_SCSI && iface.protocol == storage::PROTOCOL_BULK_ONLY, "interface {iface:?}");
    let units = storage::disks();
    check!(units.len() == 1, "{} USB disks", units.len());
    let unit = units[0].clone();
    let t = unit.transport().ok_or("the USB disk has no transport")?;
    check!(t.max_lun == 0 && unit.lun == 0, "GET MAX LUN said {}", t.max_lun);
    // SuperSpeed bulk pipes: 1024-byte packets.
    let (pin, pout) = (t.dev.endpoint_max_packet(t.bulk_in), t.dev.endpoint_max_packet(t.bulk_out));
    check!(pin == 1024 && pout == 1024 && t.bulk_in % 2 == 1 && t.bulk_out % 2 == 0, "pipes {} ({pin}) and {} ({pout})", t.bulk_in, t.bulk_out);

    // The disk, and what its unit says.
    let i = unit.index();
    let disk = block::disks().get(i).cloned().ok_or("the USB disk is not in the list")?;
    check!(disk.describe() == "USB QEMU QEMU HARDDISK", "disk{i}: {}", disk.describe());
    check!(disk.sector_size() == 512 && disk.sectors() * 512 == DISK_BYTES, "disk{i}: {} sectors of {} bytes", disk.sectors(), disk.sector_size());
    let mut b = [0u8; 36];
    let inq = match t.scsi(0, &scsi::inquiry(36), Data::In(&mut b)).map_err(|e| format!("INQUIRY: {e:?}"))? {
        Answer::Good { moved, .. } => Inquiry::parse(&b[..moved]).ok_or("short INQUIRY data")?,
        Answer::Check(s) => return Err(format!("INQUIRY: {s}")),
    };
    check!(inq.is_disk() && inq.vendor == "QEMU" && inq.product == "QEMU HARDDISK" && !inq.removable, "INQUIRY: {inq:?}");
    kprintln!("  disk{i}: {} {} revision {}, {} blocks of {} bytes, {:?} on port {}", inq.vendor, inq.product, inq.revision, disk.sectors(), disk.sector_size(), info.speed, info.root_port);

    // Two blocks in the gap, to read back.
    let at = GAP / 512;
    let pattern: Vec<u8> = (0..1024u32).map(|k| (k * 7 + 3) as u8).collect();
    disk.write(at, &pattern).map_err(|e| format!("write: {e:?}"))?;
    let block_at = |lba: u64| -> Result<Vec<u8>, String> {
        let mut v = vec![0u8; 512];
        disk.read(lba, &mut v).map_err(|e| format!("read of block {lba}: {e:?}"))?;
        Ok(v)
    };
    check!(block_at(at)? == pattern[..512], "block {at} differs");

    // Commands the unit refuses: CHECK CONDITION, then the sense data.
    let unknown = Cdb { bytes: [0xE7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], len: 6 };
    match t.scsi(0, &unknown, Data::None) {
        Ok(Answer::Check(s)) if s.key == scsi::ILLEGAL_REQUEST && s.asc == scsi::ASC_INVALID_OPCODE => {}
        other => return Err(format!("an unknown operation code gave {other:?}")),
    }
    let mut one = [0u8; 512];
    match t.scsi(0, &scsi::read_write(false, disk.sectors(), 1), Data::In(&mut one)) {
        Ok(Answer::Check(s)) if s.key == scsi::ILLEGAL_REQUEST && s.asc == scsi::ASC_LBA_OUT_OF_RANGE => {}
        other => return Err(format!("a read past the end gave {other:?}")),
    }
    check!(disk.read(disk.sectors(), &mut one) == Err(IoError::OutOfRange), "the disk read past its end");
    disk.read(disk.sectors() - 1, &mut one).map_err(|e| format!("the last block: {e:?}"))?;

    // A data stage longer than the data: the host takes 4 KiB, the unit
    // has one block. The unit fills the rest or ends early; its CSW tells
    // what was left over.
    let mut big = vec![0xEEu8; 4096];
    let o = t.command(0, scsi::read_write(false, at, 1).as_slice(), Data::In(&mut big)).map_err(|e| format!("READ into 4 KiB: {e:?}"))?;
    check!(o.status == 0 && o.residue == 4096 - 512 && (o.moved == 512 || o.moved == 4096), "READ of a block into 4 KiB: {o:?}");
    check!(big[..512] == pattern[..512], "the block read with a residue differs");

    raw_transfers(&t, &*disk)?;
    check!(block_at(at + 1)? == pattern[512..], "block {} after the raw transfers", at + 1);

    // A CBW that is not valid: the unit stalls it, and the reset recovery
    // (Bulk-Only Mass Storage Reset, both pipes cleared on both sides)
    // brings the transport back.
    let r0 = t.recoveries.load(Ordering::Relaxed);
    let r = t.command_signed(0, scsi::test_unit_ready().as_slice(), Data::None, 0x5555_AAAA);
    check!(r.is_err(), "a CBW with a bad signature gave {r:?}");
    check!(t.recoveries.load(Ordering::Relaxed) == r0 + 1, "{} reset recoveries", t.recoveries.load(Ordering::Relaxed) - r0);
    check!(block_at(at)? == pattern[..512], "block {at} after the recovery");
    // A reset recovery between commands: both pipes are dropped and added
    // again (their sequence numbers start over on both sides).
    t.reset().map_err(|e| format!("reset recovery: {e:?}"))?;
    check!(block_at(at + 1)? == pattern[512..], "block {} after a reset", at + 1);
    check!(disk.flush().is_ok(), "flush");
    kprintln!("OPOS-METRIC usb_disk commands={} recoveries={}", t.commands.load(Ordering::Relaxed), t.recoveries.load(Ordering::Relaxed));
    Ok(())
}

// -------------------------------------------------------------- speeds ----

pub fn disk_speeds_compared() -> TestResult {
    for (i, d) in block::disks().iter().enumerate() {
        let ss = d.sector_size() as usize;
        let kind = d.describe().split_whitespace().next().unwrap_or("?").to_string();
        // Only where the gap is free: partitions from 1 MiB on.
        if let Ok(Some(t)) = gpt::read(&mut vfs::KernelDisk(d.clone())) {
            if t.partitions.iter().any(|p| p.first_lba * (ss as u64) < 1 << 20) {
                kprintln!("  disk{i}: a partition starts below 1 MiB; not measured");
                continue;
            }
        }
        if ss > 4096 || d.describe().ends_with("(unplugged)") {
            continue;
        }
        let e = |what: &str, err: IoError| format!("disk{i} ({kind}): {what}: {err:?}");
        let base = GAP / ss as u64;
        let piece = 128 << 10;
        let per = (piece / ss) as u64;
        let mut chunk: Vec<u8> = (0..piece).map(|k| (k as u32).wrapping_mul(0x9E37_79B9) as u8).collect();
        // 4 MiB: eight passes over the gap's four 128 KiB pieces.
        let t0 = cpu::rdtsc();
        for pass in 0..8u8 {
            for k in 0..4u64 {
                chunk[0] = pass;
                chunk[1] = k as u8;
                d.write(base + k * per, &chunk).map_err(|x| e("write", x))?;
            }
        }
        d.flush().map_err(|x| e("flush", x))?;
        let write_us = time::ticks_to_us(cpu::rdtsc() - t0).max(1);
        let mut back = vec![0u8; piece];
        let t0 = cpu::rdtsc();
        for _ in 0..8 {
            for k in 0..4u64 {
                d.read(base + k * per, &mut back).map_err(|x| e("read", x))?;
            }
        }
        let read_us = time::ticks_to_us(cpu::rdtsc() - t0).max(1);
        chunk[0] = 7;
        chunk[1] = 3;
        check!(back == chunk, "disk{i} ({kind}): the last piece read back differs");
        // Latency: 4 KiB reads spread over the disk; 4 KiB writes, each
        // flushed.
        let mut page = vec![0u8; 4096];
        let pages = d.sectors() / (4096 / ss) as u64;
        let (mut sum, mut max) = (0u64, 0u64);
        for k in 0..256u64 {
            let lba = (k.wrapping_mul(2_654_435_761) % pages) * (4096 / ss) as u64;
            let t0 = cpu::rdtsc();
            d.read(lba, &mut page).map_err(|x| e("4 KiB read", x))?;
            let ns = time::ticks_to_ns(cpu::rdtsc() - t0);
            sum += ns;
            max = max.max(ns);
        }
        let t0 = cpu::rdtsc();
        for k in 0..32u64 {
            d.write(base + k * (4096 / ss) as u64, &page).map_err(|x| e("4 KiB write", x))?;
            d.flush().map_err(|x| e("flush", x))?;
        }
        let sync_us = time::ticks_to_us(cpu::rdtsc() - t0) / 32;
        kprintln!(
            "OPOS-METRIC disk{i}_io kind={kind:?} write_mib_s={} read_mib_s={} read4k_us={} read4k_max_us={} write4k_flush_us={sync_us}",
            4_000_000 / write_us,
            4_000_000 / read_us,
            sum / 256 / 1000,
            max / 1000
        );
    }
    Ok(())
}

// ----------------------------------------------------------- hot plug ----

/// Waits up to `ms` for `f`, looking every millisecond.
fn wait_for(ms: u64, mut f: impl FnMut() -> bool) -> bool {
    let t0 = cpu::rdtsc();
    while !f() {
        if ms_since(t0) > ms {
            return f();
        }
        sched::sleep_ms(1);
    }
    true
}

pub fn usb_disk_unplugged_and_back() -> TestResult {
    if !has_usb() {
        return Ok(());
    }
    check!(usb::wait_idle(20_000), "the USB thread was still busy after 20 s");
    let unit = storage::disks().into_iter().find(|u| u.present()).ok_or("no USB disk")?;
    let i = unit.index();
    let disk = block::disks()[i].clone();
    let count = block::disks().len();
    let e = |what: &str, err: opos_storage::Error| format!("{what}: {err:?}");

    // A volume of its own: one OpFS partition over the disk, two files.
    check!(vfs::unmount_disk(i), "disk{i} is in use");
    let mut seed = 0x05B_D15C;
    let parts = [gpt::NewPartition { type_guid: gpt::OPFS, unique_guid: gpt::Guid::random(&mut seed), sectors: 0, name: "usb" }];
    let laid = gpt::write(&mut vfs::KernelDisk(disk.clone()), gpt::Guid::random(&mut seed), &parts).map_err(|x| e("gpt", x))?;
    let part = opos_storage::Part { disk: vfs::KernelDisk(disk.clone()), start: laid[0].first_lba, len: laid[0].sectors() };
    let opts = opfs::FormatOptions { label: "USBDISK", uuid: parts[0].unique_guid.0, journal_blocks: 0, inodes: 0 };
    opfs::Opfs::format(part, &opts, vfs::clock).and_then(|f| f.unmount()).map_err(|x| e("format", x))?;
    check!(vfs::mount_disk(i) == 1, "the USB disk's volume did not mount");
    let v = vfs::volumes().into_iter().find(|v| v.disk == i).ok_or("no volume on the USB disk")?;
    let letter = v.letter.ok_or("the USB disk's volume has no letter")?;
    let data: Vec<u8> = (0..200_000u32).map(|k| (k ^ (k >> 7)) as u8).collect();
    let (f, _) = vfs::open(&v, "\\kept.bin", Disposition::Create, Some(false), false).map_err(|x| e("create", x))?;
    f.write(0, &data).map_err(|x| e("write", x))?;
    drop(f);
    let (open, _) = vfs::open(&v, "\\open.bin", Disposition::Create, Some(false), false).map_err(|x| e("create", x))?;
    open.write(0, b"before").map_err(|x| e("write", x))?;
    v.flush().map_err(|x| e("flush", x))?;
    drop(v);

    // A thread reading the disk until it fails.
    static READS: AtomicU64 = AtomicU64::new(0);
    static STOP: AtomicBool = AtomicBool::new(false);
    READS.store(0, Ordering::Relaxed);
    STOP.store(false, Ordering::Relaxed);
    let failed: Arc<SpinLock<Option<(IoError, u64)>>> = Arc::new(SpinLock::new(None));
    let reader = {
        let (disk, failed) = (disk.clone(), failed.clone());
        sched::spawn("usb-reader", move || {
            let mut buf = vec![0u8; 64 << 10];
            let mut k = 0u64;
            while !STOP.load(Ordering::Relaxed) {
                match disk.read((k * 128) % (64 << 11), &mut buf) {
                    Ok(()) => READS.fetch_add(1, Ordering::Relaxed),
                    Err(err) => {
                        *failed.lock() = Some((err, cpu::rdtsc()));
                        break;
                    }
                };
                k += 1;
            }
        })
    };
    let busy = wait_for(5_000, || READS.load(Ordering::Relaxed) >= 20);
    if !busy {
        STOP.store(true, Ordering::Relaxed);
        reader.join();
        return Err(format!("the reader made {} reads in 5 s", READS.load(Ordering::Relaxed)));
    }
    let t0 = cpu::rdtsc();
    kprintln!("OPOS-INJECT unplug:usb-storage");
    let went = wait_for(5_000, || !unit.present());
    let gone_at = cpu::rdtsc();
    let ended = wait_for(10_000, || failed.lock().is_some());
    STOP.store(true, Ordering::Relaxed);
    reader.join();
    check!(went, "the USB disk did not go");
    check!(ended, "the reader still reads 10 s after the unplug ({} reads)", READS.load(Ordering::Relaxed));
    let (err, at) = failed.lock().ok_or("the reader did not fail")?;
    check!(err == IoError::Device, "the read in progress ended with {err:?}");
    let unplug_ms = time::ticks_to_ms(gone_at.saturating_sub(t0));
    let fail_ms = time::ticks_to_ms(at.saturating_sub(t0));

    // Gone: requests fail at once; the volume left the list, and the file
    // open on it fails.
    let mut sector = [0u8; 512];
    let t1 = cpu::rdtsc();
    check!(disk.read(0, &mut sector) == Err(IoError::Device), "a read of the unplugged disk");
    check!(disk.write(0, &sector) == Err(IoError::Device), "a write to the unplugged disk");
    check!(disk.flush() == Err(IoError::Device), "a flush of the unplugged disk");
    check!(ms_since(t1) < 100, "failing three requests took {} ms", ms_since(t1));
    check!(disk.describe().ends_with("(unplugged)"), "disk{i}: {}", disk.describe());
    check!(!vfs::volumes().iter().any(|v| v.disk == i) && vfs::volume(letter).is_none(), "the volume stayed");
    // A file open on it may still read what the file system has cached,
    // but a write fails once it reaches the disk.
    check!(open.write(0, b"after!").is_err() || open.volume.flush().is_err(), "a write to a file on the unplugged disk was kept");
    check!(wait_for(5_000, || usb::wait_idle(100) && usb::devices().len() == DEVICES - 1), "{} USB devices after the unplug", usb::devices().len());

    // Back: the same disk number with a new object, the volume with its
    // letter, the files as they were.
    let back0 = storage::CAME_BACK.load(Ordering::Relaxed);
    kprintln!("OPOS-INJECT plug:usb-storage");
    let t2 = cpu::rdtsc();
    let came = wait_for(10_000, || storage::disks().iter().any(|u| u.index() == i && u.present()) && usb::wait_idle(100));
    check!(came, "the USB disk did not come back");
    let replug_ms = ms_since(t2);
    check!(block::disks().len() == count, "{} disks after plugging back, {count} before", block::disks().len());
    check!(storage::CAME_BACK.load(Ordering::Relaxed) == back0 + 1, "the disk did not take its old number");
    let again = block::disks()[i].clone();
    check!(!Arc::ptr_eq(&again, &disk), "the old disk object came back");
    check!(disk.read(0, &mut sector) == Err(IoError::Device), "the old disk object works again");
    let stale = open.write(0, b"stale!").is_err() || open.volume.flush().is_err();
    check!(stale, "a file open from before the unplug wrote to the disk again");
    drop(open);
    let v = vfs::volumes().into_iter().find(|v| v.disk == i).ok_or("the volume did not come back")?;
    check!(v.letter == Some(letter), "the volume came back as {:?}, not {letter}:", v.letter);
    check!(vfs::read_all(&v, "\\kept.bin").map_err(|x| e("read", x))? == data, "the file differs after plugging back");
    check!(vfs::read_all(&v, "\\open.bin").map_err(|x| e("read", x))? == b"before", "the open file differs after plugging back");
    super::fsck_volume(&v)?;
    check!(usb::devices().len() == DEVICES && xhci::controllers()[0].slots_in_use() == DEVICES, "{} USB devices", usb::devices().len());
    kprintln!(
        "OPOS-METRIC usb_disk_hotplug reads={} unplug_ms={unplug_ms} reader_failed_ms={fail_ms} replug_ms={replug_ms}",
        READS.load(Ordering::Relaxed)
    );
    Ok(())
}
