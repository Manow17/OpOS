//! ACPI table discovery: RSDP, XSDT/RSDT, and the MADT CPU list.
//! (No AML interpreter yet.)

use crate::mm::vmm;
use crate::sync::RacyCell;

pub const MAX_TABLES: usize = 48;

#[derive(Clone, Copy)]
pub struct TableRef {
    pub signature: [u8; 4],
    pub phys: u64,
    pub len: u32,
    pub checksum_ok: bool,
}

pub struct AcpiInfo {
    pub revision: u8,
    pub oem_id: [u8; 6],
    pub tables: [TableRef; MAX_TABLES],
    pub table_count: usize,
    /// Enabled (or online-capable) processors listed in the MADT.
    pub cpu_count: u32,
    pub ioapic_count: u32,
    pub lapic_phys: u64,
}

impl AcpiInfo {
    pub fn tables(&self) -> &[TableRef] {
        &self.tables[..self.table_count]
    }

    pub fn find(&self, sig: &[u8; 4]) -> Option<&TableRef> {
        self.tables().iter().find(|t| &t.signature == sig)
    }

    pub fn oem_id(&self) -> &str {
        core::str::from_utf8(&self.oem_id).unwrap_or("?").trim_end()
    }
}

static INFO: RacyCell<Option<AcpiInfo>> = RacyCell::new(None);

pub fn info() -> Option<&'static AcpiInfo> {
    // SAFETY: written once by `init` during single-threaded boot.
    unsafe { (*INFO.get()).as_ref() }
}

/// True if the firmware tables were built by QEMU.
pub fn is_qemu() -> bool {
    info().is_some_and(|i| &i.oem_id == b"BOCHS ")
}

fn bytes(phys: u64, len: u64) -> &'static [u8] {
    // SAFETY: firmware tables are never freed (ACPI-reclaimable memory is
    // not reclaimed yet).
    unsafe { core::slice::from_raw_parts(vmm::phys_ptr(phys, len), len as usize) }
}

fn checksum_ok(b: &[u8]) -> bool {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x)) == 0
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

pub fn init(rsdp_phys: u64) -> Result<&'static AcpiInfo, &'static str> {
    if rsdp_phys == 0 {
        return Err("the firmware did not provide an RSDP");
    }
    let rsdp = bytes(rsdp_phys, 20);
    if &rsdp[0..8] != b"RSD PTR " || !checksum_ok(rsdp) {
        return Err("invalid RSDP");
    }
    let revision = rsdp[15];
    let mut info = AcpiInfo {
        revision,
        oem_id: rsdp[9..15].try_into().unwrap(),
        tables: [TableRef { signature: [0; 4], phys: 0, len: 0, checksum_ok: false }; MAX_TABLES],
        table_count: 0,
        cpu_count: 0,
        ioapic_count: 0,
        lapic_phys: 0,
    };
    let (root_phys, entry_size) = if revision >= 2 {
        let len = u32_at(bytes(rsdp_phys, 36), 20).clamp(36, 4096);
        let full = bytes(rsdp_phys, u64::from(len));
        if !checksum_ok(full) {
            return Err("invalid extended RSDP checksum");
        }
        (u64_at(full, 24), 8)
    } else {
        (u64::from(u32_at(rsdp, 16)), 4)
    };
    let root_hdr = bytes(root_phys, 36);
    let root_len = u32_at(root_hdr, 4) as u64;
    if root_len < 36 {
        return Err("invalid root table length");
    }
    let root = bytes(root_phys, root_len);
    let expected: &[u8; 4] = if entry_size == 8 { b"XSDT" } else { b"RSDT" };
    if &root[0..4] != expected || !checksum_ok(root) {
        return Err("invalid XSDT/RSDT");
    }
    let entries = (root_len as usize - 36) / entry_size;
    for i in 0..entries {
        let o = 36 + i * entry_size;
        let phys = if entry_size == 8 { u64_at(root, o) } else { u64::from(u32_at(root, o)) };
        if phys == 0 || info.table_count == MAX_TABLES {
            continue;
        }
        let hdr = bytes(phys, 36);
        let len = u32_at(hdr, 4);
        let table = bytes(phys, u64::from(len.max(36)));
        let t = TableRef { signature: hdr[0..4].try_into().unwrap(), phys, len, checksum_ok: checksum_ok(table) };
        if &t.signature == b"APIC" && t.checksum_ok {
            parse_madt(table, &mut info);
        }
        info.tables[info.table_count] = t;
        info.table_count += 1;
    }
    // SAFETY: single-threaded boot; nothing borrowed INFO yet.
    unsafe { *INFO.get() = Some(info) };
    Ok(self::info().unwrap())
}

fn parse_madt(t: &[u8], info: &mut AcpiInfo) {
    if t.len() < 44 {
        return;
    }
    info.lapic_phys = u64::from(u32_at(t, 36));
    let mut o = 44;
    while o + 2 <= t.len() {
        let (ty, len) = (t[o], t[o + 1] as usize);
        if len < 2 || o + len > t.len() {
            break;
        }
        let e = &t[o..o + len];
        match ty {
            // Processor local APIC: flags bit 0 = enabled, bit 1 = online capable.
            0 if len >= 8 && u32_at(e, 4) & 0b11 != 0 => info.cpu_count += 1,
            1 => info.ioapic_count += 1,
            5 if len >= 12 => info.lapic_phys = u64_at(e, 4),
            // Processor local x2APIC.
            9 if len >= 16 && u32_at(e, 8) & 0b11 != 0 => info.cpu_count += 1,
            _ => {}
        }
        o += len;
    }
}
