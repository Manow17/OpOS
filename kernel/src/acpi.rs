//! ACPI table discovery: RSDP, XSDT/RSDT, MADT (CPUs, IO-APICs, interrupt
//! overrides) and the FADT fields OpOS uses. (No AML interpreter yet.)

use crate::mm::vmm;
use crate::sync::RacyCell;

pub const MAX_TABLES: usize = 48;
pub const MAX_CPUS: usize = 64;
pub const MAX_IOAPICS: usize = 8;
pub const MAX_OVERRIDES: usize = 16;

#[derive(Clone, Copy)]
pub struct TableRef {
    pub signature: [u8; 4],
    pub phys: u64,
    pub len: u32,
    pub checksum_ok: bool,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct IoApic {
    pub phys: u64,
    pub gsi_base: u32,
}

/// MADT interrupt source override: ISA IRQ `source` arrives on `gsi`.
#[derive(Clone, Copy, Default, Debug)]
pub struct IrqOverride {
    pub source: u8,
    pub gsi: u32,
    /// MPS INTI flags: bits 0-1 polarity, bits 2-3 trigger mode.
    pub flags: u16,
}

/// ACPI Generic Address Structure.
#[derive(Clone, Copy, Default, Debug)]
pub struct GenericAddress {
    /// 0 = system memory, 1 = system I/O.
    pub space: u8,
    pub address: u64,
}

pub struct AcpiInfo {
    pub revision: u8,
    pub oem_id: [u8; 6],
    tables: [TableRef; MAX_TABLES],
    pub table_count: usize,
    cpu_apic_ids: [u32; MAX_CPUS],
    /// Enabled processors listed in the MADT.
    pub cpu_count: u32,
    ioapics: [IoApic; MAX_IOAPICS],
    pub ioapic_count: u32,
    overrides: [IrqOverride; MAX_OVERRIDES],
    override_count: usize,
    pub lapic_phys: u64,
    /// FADT IAPC_BOOT_ARCH "8042" bit, if the FADT is new enough to have it.
    pub has_8042: Option<bool>,
    /// FADT reset register and the value to write to it.
    pub reset: Option<(GenericAddress, u8)>,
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

    /// APIC IDs of the enabled processors.
    pub fn cpu_apic_ids(&self) -> &[u32] {
        &self.cpu_apic_ids[..self.cpu_count as usize]
    }

    pub fn ioapics(&self) -> &[IoApic] {
        &self.ioapics[..self.ioapic_count as usize]
    }

    pub fn isa_override(&self, irq: u8) -> Option<IrqOverride> {
        self.overrides[..self.override_count].iter().copied().find(|o| o.source == irq)
    }
}

static INFO: RacyCell<Option<AcpiInfo>> = RacyCell::new(None);

pub fn info() -> Option<&'static AcpiInfo> {
    // SAFETY: written once by `init` during single-threaded boot.
    unsafe { (*INFO.get()).as_ref() }
}

/// The bytes of a table found by [`AcpiInfo::find`].
pub fn table_bytes(t: &TableRef) -> &'static [u8] {
    bytes(t.phys, u64::from(t.len))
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

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes(b[o..o + 2].try_into().unwrap())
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
        cpu_apic_ids: [0; MAX_CPUS],
        cpu_count: 0,
        ioapics: [IoApic::default(); MAX_IOAPICS],
        ioapic_count: 0,
        overrides: [IrqOverride::default(); MAX_OVERRIDES],
        override_count: 0,
        lapic_phys: 0,
        has_8042: None,
        reset: None,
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
        if t.checksum_ok {
            match &t.signature {
                b"APIC" => parse_madt(table, &mut info),
                b"FACP" => parse_fadt(table, &mut info),
                _ => {}
            }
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
    let add_cpu = |info: &mut AcpiInfo, id: u32| {
        let n = info.cpu_count as usize;
        if n < MAX_CPUS && !info.cpu_apic_ids[..n].contains(&id) {
            info.cpu_apic_ids[n] = id;
            info.cpu_count += 1;
        }
    };
    let mut o = 44;
    while o + 2 <= t.len() {
        let (ty, len) = (t[o], t[o + 1] as usize);
        if len < 2 || o + len > t.len() {
            break;
        }
        let e = &t[o..o + len];
        match ty {
            // Processor local APIC; flags bit 0 = enabled. (Online-capable
            // but disabled CPUs are hot-plug slots and are not started.)
            0 if len >= 8 && u32_at(e, 4) & 1 != 0 => add_cpu(info, u32::from(e[3])),
            1 if len >= 12 && (info.ioapic_count as usize) < MAX_IOAPICS => {
                info.ioapics[info.ioapic_count as usize] =
                    IoApic { phys: u64::from(u32_at(e, 4)), gsi_base: u32_at(e, 8) };
                info.ioapic_count += 1;
            }
            2 if len >= 10 && info.override_count < MAX_OVERRIDES => {
                info.overrides[info.override_count] = IrqOverride { source: e[3], gsi: u32_at(e, 4), flags: u16_at(e, 8) };
                info.override_count += 1;
            }
            5 if len >= 12 => info.lapic_phys = u64_at(e, 4),
            // Processor local x2APIC.
            9 if len >= 16 && u32_at(e, 8) & 1 != 0 => add_cpu(info, u32_at(e, 4)),
            _ => {}
        }
        o += len;
    }
}

fn parse_fadt(t: &[u8], info: &mut AcpiInfo) {
    // IAPC_BOOT_ARCH (offset 109), Flags (112), RESET_REG (116), RESET_VALUE (128).
    if t.len() < 129 {
        return;
    }
    info.has_8042 = Some(u16_at(t, 109) & 0b10 != 0);
    let flags = u32_at(t, 112);
    if flags & (1 << 10) != 0 {
        let gas = GenericAddress { space: t[116], address: u64_at(t, 120) };
        info.reset = Some((gas, t[128]));
    }
}
