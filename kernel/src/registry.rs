//! The configuration manager: the registry's hives in memory (`opos-hive`),
//! the `\Registry` namespace above them, and saving hives to disk.
//!
//! ```text
//! \REGISTRY                 the master hive: in memory, read-only to programs
//!   MACHINE
//!     SOFTWARE  -> hive file \OpOS\Config\SOFTWARE
//!     SYSTEM    -> hive file \OpOS\Config\SYSTEM
//!   USER
//!     .DEFAULT  -> hive file \OpOS\Config\DEFAULT (also HKEY_CURRENT_USER)
//! ```
//!
//! On an installed system (booted from a disk whose `C:` holds `\OpOS`) the
//! hives are loaded from `C:\OpOS\Config` at boot and saved there: when a
//! program flushes a key, a few seconds after a change (the lazy writer),
//! and before the shell reboots. A save writes `NAME.new`, commits the
//! volume, renames it over `NAME` and commits again, so there is always a
//! whole file, old or new. Booted from the ISO, nothing is saved.
//!
//! The system sounds' keys (`HKCU\AppEvents`, [`add_sounds`]) are put into
//! DEFAULT at every boot where they are missing, so a system installed
//! before OpOS had sounds gets them too; what is there is never changed.
//! The version (`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`,
//! [`version`]) is put into SOFTWARE the same way, but kept right.
//!
//! A [`KeyObject`] (a key handle) names a hive and a key in it. Once the
//! key is deleted, every operation on the handle fails with
//! STATUS_KEY_DELETED, even if a key of the same name is created again.
//! There is no access control yet; handles still carry the rights they were
//! opened with, and the services check those.

mod notify;
pub mod version;

use crate::fs::{self, Disposition, Volume};
use crate::mm::{PAGE_SIZE, pmm};
use crate::ntstatus::*;
use crate::sched::{self, Mutex, WaitQueue};
use crate::sync::SpinLock;
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_hive::{Error as HiveError, Hive, Key, KeyId, Maxima, Value, name};
use opos_winabi::sounds;

pub use notify::THREAD_AGNOSTIC;

pub const MASTER: usize = 0;
pub const SOFTWARE: usize = 1;
pub const SYSTEM: usize = 2;
pub const DEFAULT: usize = 3;
const HIVES: usize = 4;

/// Directory of the hive files on the system volume.
pub const CONFIG_DIR: &str = "\\OpOS\\Config";
/// Memory one hive may take (keys, values, names and data).
pub const HIVE_BUDGET: usize = 16 << 20;
/// Delay between a change and the lazy writer's save.
const LAZY_MS: u64 = 5000;
const REG_SZ: u32 = 1;

// Access rights.
pub const KEY_QUERY_VALUE: u32 = 0x0001;
pub const KEY_SET_VALUE: u32 = 0x0002;
pub const KEY_ENUMERATE_SUB_KEYS: u32 = 0x0008;
pub const KEY_NOTIFY: u32 = 0x0010;
pub const DELETE: u32 = 0x0001_0000;
pub const KEY_READ: u32 = 0x0002_0019;
pub const KEY_WRITE: u32 = 0x0002_0006;
pub const KEY_ALL_ACCESS: u32 = 0x000F_003F;

/// Expands generic rights (and MAXIMUM_ALLOWED) into key rights, and drops
/// the WOW64 view bits.
pub fn map_access(a: u32) -> u32 {
    let mut m = a & !(0xF000_0000 | 0x0200_0000 | 0x0300);
    if a & (0x1000_0000 | 0x0200_0000) != 0 {
        m |= KEY_ALL_ACCESS;
    }
    if a & (0x8000_0000 | 0x2000_0000) != 0 {
        m |= KEY_READ;
    }
    if a & 0x4000_0000 != 0 {
        m |= KEY_WRITE;
    }
    m
}

struct Slot {
    /// Name of the key the hive is mounted at, and of its file.
    name: &'static str,
    file: &'static str,
    /// Full path of the mount key.
    path: &'static str,
    hive: Mutex<Option<Hive>>,
    /// Serialises saves of the hive.
    save: Mutex<()>,
    dirty: AtomicBool,
}

impl Slot {
    const fn new(name: &'static str, file: &'static str, path: &'static str) -> Slot {
        Slot { name, file, path, hive: Mutex::new(None), save: Mutex::new(()), dirty: AtomicBool::new(false) }
    }
}

static SLOTS: [Slot; HIVES] = [
    Slot::new("REGISTRY", "", "\\REGISTRY"),
    Slot::new("SOFTWARE", "SOFTWARE", "\\REGISTRY\\MACHINE\\SOFTWARE"),
    Slot::new("SYSTEM", "SYSTEM", "\\REGISTRY\\MACHINE\\SYSTEM"),
    Slot::new(".DEFAULT", "DEFAULT", "\\REGISTRY\\USER\\.DEFAULT"),
];

/// The master hive's keys where the other hives are mounted (by hive).
static MOUNTS: SpinLock<[Option<KeyId>; HIVES]> = SpinLock::new([None; HIVES]);
/// Where hives are saved: the system volume of an installed system.
static SYSTEM_VOLUME: SpinLock<Option<Arc<Volume>>> = SpinLock::new(None);
/// A change is waiting for the lazy writer.
static PENDING: AtomicBool = AtomicBool::new(false);
static WRITER: WaitQueue = WaitQueue::new();

/// An open key (the object behind a key handle).
pub struct KeyObject {
    pub hive: usize,
    pub id: KeyId,
    /// Rights the handle was opened with.
    pub access: u32,
    /// Who waits for changes, once somebody has.
    watch: SpinLock<Option<Arc<notify::Watch>>>,
}

impl KeyObject {
    fn new(hive: usize, id: KeyId, access: u32) -> KeyObject {
        KeyObject { hive, id, access, watch: SpinLock::new(None) }
    }

    pub fn allows(&self, rights: u32) -> Result<(), NtStatus> {
        if self.access & rights == rights { Ok(()) } else { Err(ACCESS_DENIED) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opened {
    Created,
    Existing,
}

/// What NtCreateKey gives a key it creates.
pub struct Create<'a> {
    pub class: &'a [u16],
    pub volatile: bool,
}

/// What NtQueryKey and NtEnumerateKey report about a key.
pub struct KeyInfo {
    pub name: Vec<u16>,
    pub class: Vec<u16>,
    pub last_write: u64,
    pub subkeys: u32,
    pub values: u32,
    pub maxima: Maxima,
}

fn status_of(e: HiveError) -> NtStatus {
    match e {
        HiveError::NotFound => KEY_DELETED,
        HiveError::Exists => OBJECT_NAME_COLLISION,
        HiveError::HasSubkeys | HiveError::CannotDelete => CANNOT_DELETE,
        HiveError::ChildMustBeVolatile => CHILD_MUST_BE_VOLATILE,
        HiveError::InvalidName | HiveError::TooDeep => INVALID_PARAMETER,
        HiveError::NoMemory | HiveError::TooLarge => INSUFFICIENT_RESOURCES,
        HiveError::Corrupt(_) => REGISTRY_CORRUPT,
    }
}

fn utf16(s: &str) -> Vec<u16> {
    name::utf16(s)
}

/// Fails unless `extra` more bytes fit the hive's budget and the kernel's
/// free memory (never the kernel's reserve).
fn budget(h: &Hive, extra: usize) -> Result<(), NtStatus> {
    if h.bytes().saturating_add(extra) > HIVE_BUDGET || !pmm::user_headroom(extra.div_ceil(PAGE_SIZE as usize) + 1) {
        return Err(INSUFFICIENT_RESOURCES);
    }
    Ok(())
}

/// Runs `f` on a hive, locked.
fn with_hive<R>(hive: usize, f: impl FnOnce(&mut Hive) -> R) -> R {
    let mut g = SLOTS[hive].hive.lock();
    f(g.as_mut().expect("registry used before registry::init"))
}

/// The hive mounted at master key `id`, if it is a mount point.
fn mounted(id: KeyId) -> Option<usize> {
    MOUNTS.lock().iter().position(|m| *m == Some(id))
}

/// A key of the master hive stands for the root of the hive mounted there.
fn translate(hive: usize, id: KeyId) -> (usize, KeyId) {
    if hive == MASTER {
        if let Some(h) = mounted(id) {
            return (h, with_hive(h, |h| h.root()));
        }
    }
    (hive, id)
}

/// Records a change: the lazy writer saves the hive in a few seconds.
fn changed(hive: usize) {
    if hive == MASTER {
        return;
    }
    SLOTS[hive].dirty.store(true, Ordering::Release);
    if SYSTEM_VOLUME.lock().is_some() && !PENDING.swap(true, Ordering::AcqRel) {
        WRITER.wake_one();
    }
}

fn is_sep(c: u16) -> bool {
    c == b'\\' as u16
}

/// Opens (or with `create`, creates) the key at `path`: absolute
/// (`\Registry\...`) when `root` is None, else relative to `root`. Runs of
/// `\` count as one, as in Windows; a relative path must not start with one.
pub fn open(root: Option<&KeyObject>, path: &[u16], create: Option<Create>, access: u32) -> Result<(KeyObject, Opened), NtStatus> {
    let access = map_access(access);
    let (mut hive, mut id, rest) = match root {
        Some(r) => {
            if path.first().is_some_and(|&c| is_sep(c)) {
                return Err(OBJECT_PATH_SYNTAX_BAD);
            }
            if with_hive(r.hive, |h| h.key(r.id).is_none()) {
                return Err(KEY_DELETED);
            }
            (r.hive, r.id, path)
        }
        None => {
            if !path.first().is_some_and(|&c| is_sep(c)) {
                return Err(OBJECT_PATH_SYNTAX_BAD);
            }
            let first = path[1..].split(|&c| is_sep(c)).next().unwrap_or(&[]);
            if !name::same(first, &utf16("REGISTRY")) {
                return Err(OBJECT_NAME_NOT_FOUND);
            }
            (MASTER, with_hive(MASTER, |h| h.root()), &path[1 + first.len()..])
        }
    };
    let names: Vec<&[u16]> = rest.split(|&c| is_sep(c)).filter(|n| !n.is_empty()).collect();
    for (i, n) in names.iter().enumerate() {
        if n.len() > opos_hive::MAX_KEY_NAME {
            return Err(INVALID_PARAMETER);
        }
        let last = i + 1 == names.len();
        let mut above = Vec::new();
        let step = with_hive(hive, |h| -> Result<Result<KeyId, Opened>, NtStatus> {
            if h.key(id).is_none() {
                return Err(OBJECT_NAME_NOT_FOUND);
            }
            if let Some(child) = h.find(id, n) {
                return Ok(Ok(child));
            }
            let Some(c) = create.as_ref().filter(|_| last) else { return Err(OBJECT_NAME_NOT_FOUND) };
            if hive == MASTER {
                return Err(ACCESS_DENIED);
            }
            budget(h, 256 + 2 * (n.len() + c.class.len()))?;
            let parent = id;
            id = h.create(parent, n, c.class, c.volatile, fs::clock()).map_err(status_of)?;
            above = notify::path_of(hive, h, parent);
            Ok(Err(Opened::Created))
        })?;
        match step {
            Ok(child) => (hive, id) = translate(hive, child),
            Err(created) => {
                changed(hive);
                notify::told(&above, notify::NAME);
                return Ok((KeyObject::new(hive, id, access), created));
            }
        }
    }
    Ok((KeyObject::new(hive, id, access), Opened::Existing))
}

/// Deletes a key with no subkeys.
pub fn delete(k: &KeyObject) -> Result<(), NtStatus> {
    k.allows(DELETE)?;
    if k.hive == MASTER {
        return Err(if with_hive(MASTER, |h| h.key(k.id).is_some()) { ACCESS_DENIED } else { KEY_DELETED });
    }
    let path = with_hive(k.hive, |h| {
        let path = notify::path_of(k.hive, h, k.id);
        h.delete(k.id, fs::clock()).map(|_| path)
    })
    .map_err(status_of)?;
    changed(k.hive);
    notify::gone(&path);
    Ok(())
}

/// Sets a value (an empty name is the default value).
pub fn set_value(k: &KeyObject, name: &[u16], kind: u32, data: &[u8]) -> Result<(), NtStatus> {
    k.allows(KEY_SET_VALUE)?;
    if k.hive == MASTER {
        return Err(ACCESS_DENIED);
    }
    let path = with_hive(k.hive, |h| {
        let old = h.key(k.id).ok_or(KEY_DELETED)?.value(name);
        let same = old.is_some_and(|v| v.kind == kind && v.data[..] == *data);
        if name.len() > opos_hive::MAX_VALUE_NAME {
            return Err(INVALID_PARAMETER);
        }
        budget(h, 64 + 2 * name.len() + data.len())?;
        h.set_value(k.id, name, kind, data, fs::clock()).map_err(status_of)?;
        Ok(if same { Vec::new() } else { notify::path_of(k.hive, h, k.id) })
    })?;
    changed(k.hive);
    notify::told(&path, notify::VALUE);
    Ok(())
}

pub fn delete_value(k: &KeyObject, name: &[u16]) -> Result<(), NtStatus> {
    k.allows(KEY_SET_VALUE)?;
    if k.hive == MASTER {
        return Err(ACCESS_DENIED);
    }
    let path = with_hive(k.hive, |h| {
        if h.key(k.id).is_none() {
            return Err(KEY_DELETED);
        }
        h.delete_value(k.id, name, fs::clock()).map_err(|_| OBJECT_NAME_NOT_FOUND)?;
        Ok(notify::path_of(k.hive, h, k.id))
    })?;
    changed(k.hive);
    notify::told(&path, notify::VALUE);
    Ok(())
}

/// Which value a query names.
pub enum Pick<'a> {
    Name(&'a [u16]),
    Index(usize),
}

/// Runs `f` on a value of the key: by name (STATUS_OBJECT_NAME_NOT_FOUND
/// if missing) or by index (STATUS_NO_MORE_ENTRIES past the end).
pub fn with_value<R>(k: &KeyObject, pick: Pick, f: impl FnOnce(&Value) -> R) -> Result<R, NtStatus> {
    k.allows(KEY_QUERY_VALUE)?;
    with_hive(k.hive, |h| {
        let key = h.key(k.id).ok_or(KEY_DELETED)?;
        let v = match pick {
            Pick::Name(n) => key.value(n).ok_or(OBJECT_NAME_NOT_FOUND)?,
            Pick::Index(i) => key.values().get(i).ok_or(NO_MORE_ENTRIES)?,
        };
        Ok(f(v))
    })
}

fn info(key: &Key, name: Vec<u16>) -> KeyInfo {
    KeyInfo {
        name,
        class: key.class().to_vec(),
        last_write: key.last_write,
        subkeys: key.subkey_count() as u32,
        values: key.values().len() as u32,
        maxima: key.maxima(),
    }
}

/// The name a key shows: its own, or for a hive's root the name of the key
/// it is mounted at.
fn shown_name(hive: usize, h: &Hive, id: KeyId, key: &Key) -> Vec<u16> {
    if hive != MASTER && id == h.root() { utf16(SLOTS[hive].name) } else { key.name().to_vec() }
}

/// NtQueryKey's facts about the key itself.
pub fn query_key(k: &KeyObject) -> Result<KeyInfo, NtStatus> {
    with_hive(k.hive, |h| {
        let key = h.key(k.id).ok_or(KEY_DELETED)?;
        Ok(info(key, shown_name(k.hive, h, k.id, key)))
    })
}

/// NtEnumerateKey: subkey `index` (STATUS_NO_MORE_ENTRIES past the end).
pub fn enumerate_key(k: &KeyObject, index: usize) -> Result<KeyInfo, NtStatus> {
    k.allows(KEY_ENUMERATE_SUB_KEYS)?;
    let (child, child_name) = with_hive(k.hive, |h| {
        let key = h.key(k.id).ok_or(KEY_DELETED)?;
        let c = key.subkey_at(index).ok_or(NO_MORE_ENTRIES)?;
        Ok::<_, NtStatus>((c, h.key(c).map(|c| c.name().to_vec()).unwrap_or_default()))
    })?;
    let (hive, id) = translate(k.hive, child);
    with_hive(hive, |h| {
        let key = h.key(id).ok_or(KEY_DELETED)?;
        Ok(info(key, child_name))
    })
}

/// The key's full name (`\REGISTRY\MACHINE\SOFTWARE\...`).
pub fn path(k: &KeyObject) -> Result<Vec<u16>, NtStatus> {
    with_hive(k.hive, |h| {
        h.key(k.id).ok_or(KEY_DELETED)?;
        let mut names: Vec<&[u16]> = Vec::new();
        let mut id = k.id;
        while let Some(key) = h.key(id) {
            let Some(p) = key.parent() else { break };
            names.push(key.name());
            id = p;
        }
        let mut out = if k.hive == MASTER { utf16("\\REGISTRY") } else { utf16(SLOTS[k.hive].path) };
        for n in names.iter().rev() {
            out.push(b'\\' as u16);
            out.extend_from_slice(n);
        }
        Ok(out)
    })
}

/// Hive files: `name` in `dir` on `vol` --------------------------------

/// Creates each directory of `dir` that is missing.
fn make_dirs(vol: &Arc<Volume>, dir: &str) -> Result<(), opos_storage::Error> {
    let mut path = String::new();
    for c in dir.split('\\').filter(|c| !c.is_empty()) {
        path.push('\\');
        path.push_str(c);
        fs::open(vol, &path, Disposition::OpenIf, Some(true), true)?;
    }
    Ok(())
}

/// Saves `bytes` as `dir\name`: written to `dir\name.new`, committed,
/// renamed over `dir\name` and committed again.
pub fn save_file(vol: &Arc<Volume>, dir: &str, name: &str, bytes: &[u8]) -> Result<(), opos_storage::Error> {
    make_dirs(vol, dir)?;
    let (f, _) = fs::open(vol, &format!("{dir}\\{name}.new"), Disposition::OverwriteIf, Some(false), false)?;
    if f.write(0, bytes)? != bytes.len() {
        return Err(opos_storage::Error::Io);
    }
    vol.flush()?;
    f.rename(&format!("{dir}\\{name}"), true)?;
    drop(f);
    vol.flush()
}

/// Loads hive file `dir\name`: Ok(None) if there is none.
pub fn load_file(vol: &Arc<Volume>, dir: &str, name: &str) -> Result<Option<Hive>, String> {
    match fs::read_all(vol, &format!("{dir}\\{name}")) {
        Ok(b) => Hive::read(&b).map(Some).map_err(|e| format!("{e:?}")),
        Err(opos_storage::Error::NotFound | opos_storage::Error::PathNotFound) => Ok(None),
        Err(e) => Err(format!("{e:?}")),
    }
}

/// Saves one hive if it changed since it was last saved.
fn save(hive: usize) -> Result<(), NtStatus> {
    let Some(vol) = SYSTEM_VOLUME.lock().clone() else { return Ok(()) };
    let s = &SLOTS[hive];
    let _one_at_a_time = s.save.lock();
    if !s.dirty.swap(false, Ordering::AcqRel) {
        return Ok(());
    }
    let bytes = with_hive(hive, |h| {
        // The file takes about as much memory as the hive: never from the
        // kernel's reserve.
        if !pmm::user_headroom(h.bytes().div_ceil(PAGE_SIZE as usize) + 16) {
            return Err(HiveError::NoMemory);
        }
        h.sequence = h.sequence.wrapping_add(1);
        h.write(fs::clock())
    });
    let result = match bytes {
        Ok(b) => save_file(&vol, CONFIG_DIR, s.file, &b).map_err(|e| {
            kwarn!("Registry: saving {} failed: {:?}", s.file, e);
            REGISTRY_IO_FAILED
        }),
        Err(e) => Err(status_of(e)),
    };
    if result.is_err() {
        s.dirty.store(true, Ordering::Release);
    }
    result
}

/// NtFlushKey: saves the key's hive now (nothing to do when volatile).
pub fn flush(k: &KeyObject) -> Result<(), NtStatus> {
    if with_hive(k.hive, |h| h.key(k.id).is_none()) {
        return Err(KEY_DELETED);
    }
    if k.hive == MASTER { Ok(()) } else { save(k.hive) }
}

/// Saves every changed hive (before a reboot).
pub fn flush_all() {
    for h in SOFTWARE..HIVES {
        let _ = save(h);
    }
}

/// True if hives are saved to disk.
pub fn persistent() -> bool {
    SYSTEM_VOLUME.lock().is_some()
}

fn lazy_writer() {
    loop {
        WRITER.wait_until(|| PENDING.load(Ordering::Acquire));
        sched::sleep_ms(LAZY_MS);
        PENDING.store(false, Ordering::Release);
        flush_all();
    }
}

/// The volume hives are saved on: `C:` of a system booted from a disk,
/// when it is OpFS and holds `\OpOS`.
fn system_volume() -> Option<Arc<Volume>> {
    if opos_storage::gpt::Guid(crate::boot::data().boot_partition_guid).is_zero() {
        return None;
    }
    let v = fs::volume('C')?;
    if v.kind_name() != "OpFS" {
        return None;
    }
    fs::open(&v, "\\OpOS", Disposition::Open, Some(true), false).ok()?;
    Some(v)
}

/// Keys a new hive starts with.
fn skeleton(hive: usize, h: &mut Hive) {
    // HKEY_CLASSES_ROOT and HKEY_CURRENT_CONFIG open keys here.
    let paths: &[&str] = match hive {
        SOFTWARE => &["Classes", "Microsoft"],
        SYSTEM => &["CurrentControlSet\\Control", "CurrentControlSet\\Hardware Profiles\\Current"],
        DEFAULT => &["Software", "Environment"],
        _ => &[],
    };
    for p in paths {
        let _ = make_key(h, p);
    }
}

/// The key at `path` in the hive, made (with those above it) if it is
/// missing.
fn make_key(h: &mut Hive, path: &str) -> Result<KeyId, HiveError> {
    let mut k = h.root();
    for n in path.split('\\') {
        let n = utf16(n);
        k = match h.find(k, &n) {
            Some(c) => c,
            None => h.create(k, &n, &[], false, fs::clock())?,
        };
    }
    Ok(k)
}

/// The system sounds' defaults (`opos_winabi::sounds`), for HKEY_CURRENT_USER:
/// the scheme if none is named, and for each event without a key the file
/// it plays (none while the user has sounds off) and the one OpOS came
/// with. What is there stays as it is.
pub fn add_sounds(h: &mut Hive) -> Result<(), HiveError> {
    let now = fs::clock();
    let sz = |s: &str| -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    let schemes = make_key(h, sounds::SCHEMES)?;
    let scheme: Option<Vec<u16>> = h.key(schemes).and_then(|k| k.value(&[])).map(|v| {
        v.data.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&c| c != 0).collect()
    });
    if scheme.is_none() {
        h.set_value(schemes, &[], REG_SZ, &sz(sounds::SCHEME_ON), now)?;
    }
    let off = scheme.is_some_and(|s| name::same(&s, &utf16(sounds::SCHEME_OFF)));
    let events = make_key(h, sounds::EVENTS_KEY)?;
    for e in &sounds::EVENTS {
        if h.find(events, &utf16(e.alias)).is_some() {
            continue;
        }
        let event = h.create(events, &utf16(e.alias), &[], false, now)?;
        let file = format!("{}\\{}", sounds::DIR, e.file);
        for (sub, text) in [(sounds::CURRENT, if off { "" } else { file.as_str() }), (sounds::ORIGINAL, file.as_str())] {
            let k = h.create(event, &utf16(sub), &[], false, now)?;
            h.set_value(k, &[], REG_SZ, &sz(text), now)?;
        }
    }
    Ok(())
}

/// Builds the namespace and loads (or creates) the hives.
pub fn init() {
    let now = fs::clock();
    let mut m = Hive::new(&utf16("REGISTRY"), now);
    let root = m.root();
    let mut mounts = [None; HIVES];
    let machine = m.create(root, &utf16("MACHINE"), &[], true, now).expect("master hive");
    let user = m.create(root, &utf16("USER"), &[], true, now).expect("master hive");
    for (hive, parent) in [(SOFTWARE, machine), (SYSTEM, machine), (DEFAULT, user)] {
        mounts[hive] = Some(m.create(parent, &utf16(SLOTS[hive].name), &[], true, now).expect("master hive"));
    }
    *SLOTS[MASTER].hive.lock() = Some(m);
    *MOUNTS.lock() = mounts;

    let vol = system_volume();
    let mut loaded = 0;
    let mut added = [false; HIVES];
    for hive in SOFTWARE..HIVES {
        let s = &SLOTS[hive];
        let mut h = match vol.as_ref().map(|v| load_file(v, CONFIG_DIR, s.file)) {
            Some(Ok(Some(h))) => {
                loaded += 1;
                h
            }
            Some(Err(e)) => {
                kwarn!("Registry: {CONFIG_DIR}\\{} cannot be read ({e}); starting it empty", s.file);
                if let Some(v) = &vol {
                    if let Ok((f, _)) = fs::open(v, &format!("{CONFIG_DIR}\\{}", s.file), Disposition::Open, Some(false), false) {
                        let _ = f.rename(&format!("{CONFIG_DIR}\\{}.bad", s.file), true);
                    }
                }
                Hive::new(&utf16(s.name), now)
            }
            _ => Hive::new(&utf16(s.name), now),
        };
        if h.key(h.root()).is_some_and(|r| r.subkey_count() == 0 && r.values().is_empty()) {
            skeleton(hive, &mut h);
        }
        let before = h.bytes();
        let put = match hive {
            SOFTWARE => version::add(&mut h),
            DEFAULT => add_sounds(&mut h).map(|()| false),
            _ => Ok(false),
        };
        if let Err(e) = &put {
            kwarn!("Registry: the keys OpOS adds to {}: {e:?}", s.name);
        }
        added[hive] = put.unwrap_or(false) || h.bytes() != before;
        h.file_name = utf16(&format!("\\??\\C:{CONFIG_DIR}\\{}", s.file));
        *s.hive.lock() = Some(h);
    }
    match vol {
        Some(v) => {
            *SYSTEM_VOLUME.lock() = Some(v);
            sched::spawn("registry", lazy_writer);
            kok!("Registry: hives in C:{CONFIG_DIR} ({loaded} of 3 loaded)");
        }
        None => kok!("Registry: in memory only (not booted from an installed disk)"),
    }
    // (Only now that there is a volume does this wake the lazy writer.)
    (SOFTWARE..HIVES).filter(|&hive| added[hive]).for_each(changed);
}
