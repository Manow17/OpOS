//! Installing OpOS to a disk.
//!
//! The disk gets a new GPT with a 100 MiB EFI system partition (FAT32) and
//! an OpFS partition on the rest. The ESP receives the boot files exactly as
//! the loader found them on the boot medium (`\EFI\BOOT\BOOTX64.EFI`,
//! `\OPOS\KERNEL.ELF`, `\OPOS\INITRD.IMG`), so UEFI firmware can boot the
//! disk. The OpFS volume receives the boot programs in `\OpOS\Programs`
//! and the system sounds in `\Windows\Media`, where the registry names
//! them (`opos_winabi::sounds`), and an empty `\Temp`, which TEMP and TMP
//! name.
//!
//! Everything on the target disk is lost. The disk OpOS is running from
//! is refused.

use super::{KernelDisk, PartDisk, clock, mount_disk, unmount_disk};
use crate::drivers::block;
use crate::mm::phys_to_virt;
use crate::proc::params::TEMP_DIR;
use alloc::format;
use alloc::string::String;
use opos_storage::fat::Fat;
use opos_storage::gpt::{self, Guid, NewPartition};
use opos_storage::opfs::{self, FormatOptions, Opfs};
use opos_storage::{Disk, Part};
use opos_winabi::sounds::{DIR_PARTS, INITRD_PREFIX};

const ESP_BYTES: u64 = 100 << 20;
const MIN_DISK_BYTES: u64 = 192 << 20;

pub struct Report {
    pub esp: Guid,
    pub system: Guid,
    pub programs: usize,
    pub sounds: usize,
    pub bytes_copied: u64,
}

fn phys_slice(phys: u64, len: u64) -> &'static [u8] {
    // SAFETY: the loader's boot files and initrd stay in reserved memory in
    // the direct map for the whole uptime.
    unsafe { core::slice::from_raw_parts(phys_to_virt(phys) as *const u8, len as usize) }
}

/// Some entropy for GUIDs: the kernel's generator.
fn seed() -> u64 {
    crate::random::u64()
}

/// Installs OpOS on `disk`, erasing it.
pub fn install(disk: usize) -> Result<Report, String> {
    let bd = crate::boot::data();
    let dev = block::disks().get(disk).cloned().ok_or_else(|| format!("there is no disk{disk}"))?;
    let bytes = dev.sectors() * u64::from(dev.sector_size());
    if bytes < MIN_DISK_BYTES {
        return Err(format!("disk{disk} is too small ({} MiB, at least {} MiB needed)", bytes >> 20, MIN_DISK_BYTES >> 20));
    }
    let boot = Guid(bd.boot_partition_guid);
    if !boot.is_zero() {
        if let Ok(Some(t)) = gpt::read(&mut KernelDisk(dev.clone())) {
            if t.partitions.iter().any(|p| p.unique_guid == boot) {
                return Err(format!("disk{disk} is the disk OpOS is running from"));
            }
        }
    }
    let (loader, kernel) = (bd.loader_file, bd.kernel_file);
    if loader.1 == 0 || kernel.1 == 0 || bd.initrd_size == 0 {
        return Err(String::from("the loader did not hand over the boot files"));
    }
    if !unmount_disk(disk) {
        return Err(format!("a volume on disk{disk} is in use"));
    }

    let mut s = seed();
    let ss = u64::from(dev.sector_size());
    let esp_guid = Guid::random(&mut s);
    let system_guid = Guid::random(&mut s);
    let parts = [
        NewPartition { type_guid: gpt::ESP, unique_guid: esp_guid, sectors: ESP_BYTES / ss, name: "EFI system partition" },
        NewPartition { type_guid: gpt::OPFS, unique_guid: system_guid, sectors: 0, name: "OpOS" },
    ];
    let mut whole = KernelDisk(dev.clone());
    let laid = gpt::write(&mut whole, Guid::random(&mut s), &parts).map_err(|e| format!("writing the partition table: {e:?}"))?;

    // The EFI system partition.
    let part = |i: usize| -> PartDisk { Part { disk: KernelDisk(dev.clone()), start: laid[i].first_lba, len: laid[i].sectors() } };
    let mut esp = Fat::format(part(0), "OPOS-ESP", s as u32, clock).map_err(|e| format!("formatting the ESP: {e:?}"))?;
    let files = [
        ("EFI/BOOT/BOOTX64.EFI", phys_slice(loader.0, loader.1)),
        ("OPOS/KERNEL.ELF", phys_slice(kernel.0, kernel.1)),
        ("OPOS/INITRD.IMG", phys_slice(bd.initrd_phys, bd.initrd_size)),
    ];
    let mut copied = 0;
    for (path, data) in files {
        esp.put_file(path, data).map_err(|e| format!("writing {path}: {e:?}"))?;
        copied += data.len() as u64;
    }
    esp.unmount().map_err(|e| format!("flushing the ESP: {e:?}"))?;

    // The system volume.
    let opts = FormatOptions { label: "OpOS", uuid: system_guid.0, journal_blocks: 0, inodes: 0 };
    let mut sys = Opfs::format(part(1), &opts, clock).map_err(|e| format!("formatting OpFS: {e:?}"))?;
    let os = sys.create(opfs::ROOT, "OpOS", opfs::Kind::Dir).map_err(|e| format!("{e:?}"))?;
    let programs = sys.create(os, "Programs", opfs::Kind::Dir).map_err(|e| format!("{e:?}"))?;
    sys.create(opfs::ROOT, TEMP_DIR, opfs::Kind::Dir).map_err(|e| format!("{e:?}"))?;
    let mut media = opfs::ROOT;
    for part in DIR_PARTS {
        media = sys.create(media, part, opfs::Kind::Dir).map_err(|e| format!("{e:?}"))?;
    }
    let (mut program_count, mut sound_count) = (0, 0);
    for f in crate::initrd::files() {
        let (dir, name) = match f.name.strip_prefix(INITRD_PREFIX) {
            Some(sound) => {
                sound_count += 1;
                (media, sound.replace('_', " "))
            }
            None => {
                program_count += 1;
                (programs, String::from(f.name))
            }
        };
        let ino = sys.create(dir, &name, opfs::Kind::File).map_err(|e| format!("{}: {e:?}", f.name))?;
        sys.write(ino, 0, f.data).map_err(|e| format!("{}: {e:?}", f.name))?;
        copied += f.data.len() as u64;
    }
    let mut disk_back = sys.unmount().map_err(|e| format!("committing OpFS: {e:?}"))?;
    disk_back.flush().map_err(|e| format!("flushing disk{disk}: {e:?}"))?;

    mount_disk(disk);
    Ok(Report { esp: esp_guid, system: system_guid, programs: program_count, sounds: sound_count, bytes_copied: copied })
}
