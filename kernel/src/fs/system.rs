//! The system's own files as programs see them: `C:\Windows\System32\*.dll`
//! and `*.exe`, which are in memory since boot (`initrd`) and on no disk.
//!
//! They form a read-only volume of their own that is in no list; the
//! system-call layer looks here before `C:`. So programs that check whether
//! a DLL is there, or read its version, find what the loader would load. Every change is refused, as Windows refuses it to programs.
//! (A listing of the folder shows the disk's files only.)

use super::*;
use crate::initrd;

/// Where the files are, below the root of `C:`.
const FOLDER: [&str; 2] = ["Windows", "System32"];

/// The rights that change a file: data, attributes, its name, who owns it.
const CHANGES: u32 = WRITE_DATA | APPEND_DATA | DELETE | 0x0010 | 0x0100 | 0x0004_0000 | 0x0008_0000;

static VOLUME: SpinLock<Option<Arc<Volume>>> = SpinLock::new(None);

/// The volume, made when it is first asked for.
pub fn volume() -> Arc<Volume> {
    if let Some(v) = &*VOLUME.lock() {
        return v.clone();
    }
    let made = Arc::new(Volume {
        letter: Some('C'),
        disk: usize::MAX,
        index: 0,
        partition: Guid([0; 16]),
        label: String::new(),
        sector_size: 512,
        fat: false,
        table_bytes: 0,
        fs: Mutex::new(FsKind::System),
        nodes: Mutex::new(BTreeMap::new()),
        watches: super::watch::Watches::new(),
    });
    VOLUME.lock().get_or_insert(made).clone()
}

/// The key of the file that `names` lead to.
pub(super) fn find(names: &[&str]) -> Option<u64> {
    let [windows, system32, name] = names else { return None };
    if !windows.eq_ignore_ascii_case(FOLDER[0]) || !system32.eq_ignore_ascii_case(FOLDER[1]) || !shown(name) {
        return None;
    }
    let i = initrd::files().iter().position(|f| f.name.eq_ignore_ascii_case(name))?;
    Some(i as u64 + 1)
}

/// Whether `path` (below the root of `C:`) is one of the files.
pub fn holds(path: &str) -> bool {
    find(&components(path)).is_some()
}

/// The boot program that `path` (below the root of `C:`) names.
pub fn program(path: &str) -> Option<&'static str> {
    find(&components(path)).map(|key| initrd::files()[key as usize - 1].name)
}

/// Programs and DLLs; the rest of the boot files is OpOS's own.
fn shown(name: &str) -> bool {
    let end = name.len().saturating_sub(4);
    name.get(end..).is_some_and(|e| e.eq_ignore_ascii_case(".dll") || e.eq_ignore_ascii_case(".exe"))
}

fn data(key: u64) -> Result<&'static [u8]> {
    let i = usize::try_from(key).ok().and_then(|k| k.checked_sub(1)).ok_or(Error::NotFound)?;
    initrd::files().get(i).map(|f| f.data).ok_or(Error::NotFound)
}

/// Takes the rights to change the file out of `access`, or refuses it.
pub(super) fn admit(access: &mut Access, truncates: bool) -> Result<()> {
    if truncates || (access.rights & CHANGES != 0 && !access.max_allowed) {
        return Err(Error::AccessDenied);
    }
    access.rights &= !CHANGES;
    Ok(())
}

pub(super) fn read(key: u64, offset: u64, buf: &mut [u8]) -> Result<usize> {
    let data = data(key)?;
    let rest = usize::try_from(offset).ok().and_then(|o| data.get(o..)).unwrap_or(&[]);
    let n = rest.len().min(buf.len());
    buf[..n].copy_from_slice(&rest[..n]);
    Ok(n)
}

pub(super) fn info(key: u64) -> Result<Info> {
    let size = data(key)?.len() as u64;
    Ok(Info { dir: false, size, allocated: size.next_multiple_of(4096), attributes: ATTR_ARCHIVE, created: BUILT, accessed: BUILT, written: BUILT, changed: BUILT, links: 1 })
}

/// The bytes of all files.
pub(super) fn size() -> u64 {
    initrd::files().iter().map(|f| f.data.len() as u64).sum()
}

/// The time of every file (the image keeps none): 1 January 2026, UTC.
const BUILT: u64 = 134_116_992_000_000_000;
