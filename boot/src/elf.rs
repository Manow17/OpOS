//! ELF64 executable parsing (just enough to load the kernel).

pub const PF_W: u32 = 2;
const PT_LOAD: u32 = 1;
const MAX_SEGMENTS: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct Segment {
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    pub flags: u32,
}

pub struct ElfInfo {
    pub entry: u64,
    pub min_vaddr: u64,
    pub max_vaddr: u64,
    segments: [Segment; MAX_SEGMENTS],
    count: usize,
}

impl ElfInfo {
    pub fn segments(&self) -> &[Segment] {
        &self.segments[..self.count]
    }
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}
fn u64_at(d: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(d.get(o..o + 8)?.try_into().ok()?))
}

/// Validates an x86-64 ELF executable whose loadable segments all live in
/// the higher half, and returns its entry point and segments.
pub fn parse(d: &[u8]) -> Result<ElfInfo, &'static str> {
    const TRUNC: &str = "truncated ELF header";
    if d.len() < 64 || d[0..4] != *b"\x7FELF" {
        return Err("not an ELF file");
    }
    if d[4] != 2 || d[5] != 1 {
        return Err("not a little-endian 64-bit ELF");
    }
    if u16_at(d, 16).ok_or(TRUNC)? != 2 {
        return Err("not an executable (ET_EXEC)");
    }
    if u16_at(d, 18).ok_or(TRUNC)? != 0x3E {
        return Err("not an x86-64 binary");
    }
    let entry = u64_at(d, 24).ok_or(TRUNC)?;
    let phoff = u64_at(d, 32).ok_or(TRUNC)? as usize;
    let phentsize = u16_at(d, 54).ok_or(TRUNC)? as usize;
    let phnum = u16_at(d, 56).ok_or(TRUNC)? as usize;
    if phentsize < 56 {
        return Err("bad program header size");
    }

    let mut info = ElfInfo {
        entry,
        min_vaddr: u64::MAX,
        max_vaddr: 0,
        segments: [Segment::default(); MAX_SEGMENTS],
        count: 0,
    };
    for i in 0..phnum {
        const BAD: &str = "program header out of bounds";
        let o = i.checked_mul(phentsize).and_then(|x| x.checked_add(phoff)).ok_or(BAD)?;
        if o.checked_add(56).is_none_or(|end| end > d.len()) {
            return Err(BAD);
        }
        if u32_at(d, o).ok_or(BAD)? != PT_LOAD {
            continue;
        }
        let seg = Segment {
            flags: u32_at(d, o + 4).ok_or(BAD)?,
            offset: u64_at(d, o + 8).ok_or(BAD)?,
            vaddr: u64_at(d, o + 16).ok_or(BAD)?,
            filesz: u64_at(d, o + 32).ok_or(BAD)?,
            memsz: u64_at(d, o + 40).ok_or(BAD)?,
        };
        if seg.memsz == 0 {
            continue;
        }
        if seg.filesz > seg.memsz {
            return Err("segment file size exceeds memory size");
        }
        if seg.offset.checked_add(seg.filesz).is_none_or(|end| end > d.len() as u64) {
            return Err("segment data out of bounds");
        }
        if seg.vaddr < 0xFFFF_8000_0000_0000 {
            return Err("segment is not in the higher half");
        }
        let end = seg.vaddr.checked_add(seg.memsz).ok_or("segment wraps the address space")?;
        if info.count == MAX_SEGMENTS {
            return Err("too many loadable segments");
        }
        info.segments[info.count] = seg;
        info.count += 1;
        info.min_vaddr = info.min_vaddr.min(seg.vaddr);
        info.max_vaddr = info.max_vaddr.max(end);
    }
    if info.count == 0 {
        return Err("no loadable segments");
    }
    if entry < info.min_vaddr || entry >= info.max_vaddr {
        return Err("entry point outside the image");
    }
    Ok(info)
}
