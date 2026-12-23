//! Installing, updating and removing apps, so that an interruption at
//! any point (a power cut, the process ended) never leaves half an app.
//!
//! Everything goes through a [`System`]: the files under the folder apps
//! go in (`C:\Program Files`) and the registry. The store and `oppkg`
//! give it kernel32's files and advapi32's registry; the host tests give
//! it a system in memory that can stop after any operation.
//!
//! The folders are what counts; the registry is made to agree with them:
//!
//! * **Install** writes the package's files into `<root>\.opos-staging\
//!   <name>`, the manifest (`opos-package.txt`) last, and only then
//!   renames that folder to `<root>\<name>` (a rename is one step on
//!   OpFS and FAT: the app is there whole or not at all). Then it writes
//!   the registry: the app's Uninstall key, as Windows lists installed
//!   programs, and the launcher's entry.
//! * **Update** does the same, but first renames the old version's folder
//!   to `<root>\.opos-old\<name>`, then moves the new one in, writes the
//!   registry, and deletes the old folder.
//! * **Remove** renames `<root>\<name>` to `<root>\.opos-removing\<name>`
//!   (the app is gone at once), deletes its registry keys, then the
//!   folder.
//!
//! [`Installer::recover`], run before every operation (and when the
//! store starts), finishes or undoes whatever an interruption left:
//! staging folders are deleted; an old version whose new one never moved
//! in is moved back; an old version whose new one did is deleted; a
//! folder being removed is deleted, and its registry keys with it; and
//! for every app folder the registry's entries are written again from its
//! manifest when they are missing or name another version, and entries
//! whose folder is gone are deleted.
//!
//! An operation that fails without being cut short (the disk is full, a
//! file is open) runs the same recovery before it reports the failure, so
//! nothing half done waits for the next one. The usual case is an app that
//! is running: its folder cannot be moved then ([`MoveError::InUse`]), and
//! an update or removal is refused with the app as it was.
//!
//! What is not the store's is left alone: a folder under Program Files
//! that does not hold the package's own manifest is never replaced or
//! removed, and a launcher entry another program or package made is never
//! taken over (the install is refused). An older version is not installed
//! over a newer one unless [`Installer::allow_downgrade`] says so. One
//! operation runs at a time: each holds [`System::lock`] throughout.

use crate::manifest::{MANIFEST, MAX_MANIFEST, Manifest, Version, check_package_name};
use crate::zip;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// A registry value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Sz(String),
    Dword(u32),
}

/// Why a file or folder was not moved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MoveError {
    /// It, or something in it, is open: a running program's file is.
    InUse,
    /// Anything else; text for the user.
    Other(String),
}

impl From<MoveError> for String {
    fn from(e: MoveError) -> String {
        match e {
            MoveError::InUse => "a file is in use".into(),
            MoveError::Other(s) => s,
        }
    }
}

/// The files and registry the installer works on. Paths are Windows
/// paths; registry keys are under HKEY_LOCAL_MACHINE. Errors are text
/// for the user.
pub trait System {
    /// Whether `path` exists, and whether it is a folder.
    fn exists(&mut self, path: &str) -> Option<bool>;
    /// The names in folder `dir`, and whether each is a folder.
    fn list(&mut self, dir: &str) -> Result<Vec<(String, bool)>, String>;
    fn read(&mut self, path: &str, max: u64) -> Result<Vec<u8>, String>;
    /// Makes folder `path` (its parent exists); fine if it exists.
    fn make_dir(&mut self, path: &str) -> Result<(), String>;
    /// Writes file `path` (new, or replacing one), and flushes it.
    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String>;
    /// Renames a file or folder; fails if `to` exists.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), MoveError>;
    /// Deletes a file, or a folder and all in it; fine if it is missing.
    fn remove_tree(&mut self, path: &str) -> Result<(), String>;
    /// Makes key `key` (and those above it) and sets `values` in it.
    fn reg_write(&mut self, key: &str, values: &[(&str, RegValue)]) -> Result<(), String>;
    /// Value `name` of `key`: None when there is none, Err when there is
    /// one that cannot be read (or is of another type).
    fn reg_query(&mut self, key: &str, name: &str) -> Result<Option<RegValue>, String>;
    /// [`reg_query`](Self::reg_query) where a value that cannot be read is
    /// as good as none.
    fn reg_read(&mut self, key: &str, name: &str) -> Option<RegValue> {
        self.reg_query(key, name).ok().flatten()
    }
    /// Has the registry with `key` in it written to the disk now, not
    /// some seconds later.
    fn reg_flush(&mut self, _key: &str) {}
    /// The subkeys of `key` (none when it is missing).
    fn reg_subkeys(&mut self, key: &str) -> Vec<String>;
    /// The values of `key` (none when it is missing).
    fn reg_values(&mut self, key: &str) -> Vec<(String, RegValue)>;
    /// Deletes `key` and its subkeys; fine if it is missing.
    fn reg_delete(&mut self, key: &str) -> Result<(), String>;
    /// Today's date (year, month, day), for InstallDate.
    fn today(&mut self) -> (u16, u8, u8);
    /// Takes the installer's lock, shared by every process, or fails at
    /// once when another holds it. By default there is no lock.
    fn lock(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Gives the lock back.
    fn unlock(&mut self) {}
    /// Takes the lock of the accepted catalogues' memory (`replay.rs`),
    /// shared by every process, waiting while another holds it. By default
    /// there is no lock.
    fn lock_seen(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Gives that lock back.
    fn unlock_seen(&mut self) {}
}

/// Where Windows lists installed programs (under HKLM).
pub const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
/// Where the launcher finds programs (under HKLM; see the shell's
/// programs.rs).
pub const LAUNCHER: &str = "SOFTWARE\\OpOS\\Shell\\Programs";
/// The folder apps go in.
pub const PROGRAM_FILES: &str = "C:\\Program Files";

const STAGING: &str = ".opos-staging";
const OLD: &str = ".opos-old";
const REMOVING: &str = ".opos-removing";

/// A package checked and unpacked: its manifest and files (paths with
/// `\`, folders ending in `\`), the manifest last.
#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Package {
    /// Unpacks the ZIP archive `bytes` (whose signature the caller has
    /// checked): every entry, the manifest at its root, the command among
    /// the files.
    pub fn unpack(bytes: &[u8]) -> Result<Package, String> {
        let a = zip::read(bytes, &zip::Limits::DEFAULT).map_err(|e| e.to_string())?;
        let mi = a.find(MANIFEST).ok_or("the package has no manifest (opos-package.txt)")?;
        let manifest = Manifest::parse(&a.extract(mi).map_err(|e| e.to_string())?).map_err(|e| format!("its manifest: {e}"))?;
        if a.find(&manifest.command).is_none_or(|i| a.entries[i].dir) {
            return Err(format!("the program {} is not in the package", manifest.command));
        }
        let mut files = Vec::new();
        let mut last = None;
        for i in 0..a.entries.len() {
            let data = a.extract(i).map_err(|e| e.to_string())?;
            let path = a.entries[i].name.replace('/', "\\");
            if i == mi {
                last = Some((path, data));
            } else {
                files.push((path, data));
            }
        }
        files.extend(last);
        Ok(Package { manifest, files })
    }

    /// The bytes of the files.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.1.len() as u64).sum()
    }
}

/// An app the registry lists as installed by the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub version: Version,
    pub display: String,
    pub publisher: String,
    pub folder: String,
    /// The repository it came from (empty for a package file).
    pub repository: String,
}

/// The installer over a [`System`].
pub struct Installer<'a> {
    pub sys: &'a mut dyn System,
    pub root: String,
    /// Whether an older version may replace a newer one.
    pub allow_downgrade: bool,
}

fn sz(s: &str) -> RegValue {
    RegValue::Sz(s.to_string())
}

impl<'a> Installer<'a> {
    pub fn new(sys: &'a mut dyn System) -> Installer<'a> {
        Installer { sys, root: PROGRAM_FILES.to_string(), allow_downgrade: false }
    }

    fn at(&self, parts: &[&str]) -> String {
        let mut p = self.root.clone();
        for x in parts {
            p.push('\\');
            p.push_str(x);
        }
        p
    }

    /// The apps the registry lists, by name.
    pub fn installed(&mut self) -> Vec<Installed> {
        let mut v = Vec::new();
        for k in self.sys.reg_subkeys(UNINSTALL) {
            let key = format!("{UNINSTALL}\\{k}");
            let get = |s: &mut dyn System, n: &str| match s.reg_read(&key, n) {
                Some(RegValue::Sz(t)) => t,
                _ => String::new(),
            };
            if check_package_name(&k).is_err() || !get(self.sys, "OpOSPackage").eq_ignore_ascii_case(&k) {
                continue;
            }
            let Ok(version) = Version::parse(&get(self.sys, "DisplayVersion")) else { continue };
            v.push(Installed {
                version,
                display: get(self.sys, "DisplayName"),
                publisher: get(self.sys, "Publisher"),
                folder: get(self.sys, "InstallLocation"),
                repository: get(self.sys, "OpOSRepository"),
                name: k,
            });
        }
        v.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
        v
    }

    /// Runs `f` holding the lock.
    fn locked<R>(&mut self, f: impl FnOnce(&mut Self) -> Result<R, String>) -> Result<R, String> {
        self.sys.lock()?;
        let r = f(self);
        self.sys.unlock();
        r
    }

    /// Runs operation `f` holding the lock; when it fails, what it had
    /// begun is finished or undone at once. (Should that fail too, the
    /// next recovery does it.)
    fn change(&mut self, f: impl FnOnce(&mut Self) -> Result<(), String>) -> Result<(), String> {
        self.locked(|s| {
            let r = f(s);
            if r.is_err() {
                let _ = s.recover_locked();
            }
            r
        })
    }

    /// Moves app `m`'s folder `live` to `to`: refused while the app runs.
    fn move_away(&mut self, live: &str, to: &str, m: &Manifest) -> Result<(), String> {
        self.sys.rename(live, to).map_err(|e| match e {
            MoveError::InUse => format!("{} is running, or one of its files is open: close it and try again", m.display),
            MoveError::Other(e) => e,
        })
    }

    /// Finishes or undoes what an interrupted operation left (see the
    /// module's description). Returns what it did, one line each.
    pub fn recover(&mut self) -> Result<Vec<String>, String> {
        self.locked(Self::recover_locked)
    }

    fn recover_locked(&mut self) -> Result<Vec<String>, String> {
        let mut did = Vec::new();
        if self.sys.exists(&self.root) != Some(true) {
            return Ok(did);
        }
        let staging = self.at(&[STAGING]);
        if self.sys.exists(&staging).is_some() {
            self.sys.remove_tree(&staging)?;
            did.push("deleted an unfinished installation".into());
        }
        let old = self.at(&[OLD]);
        if self.sys.exists(&old) == Some(true) {
            for (n, _) in self.sys.list(&old)? {
                let (o, live) = (self.at(&[OLD, &n]), self.at(&[&n]));
                if self.sys.exists(&live).is_some() {
                    self.sys.remove_tree(&o)?;
                    did.push(format!("{n}: deleted the version an update replaced"));
                } else {
                    self.sys.rename(&o, &live)?;
                    did.push(format!("{n}: put back the version an unfinished update had moved"));
                }
            }
            self.sys.remove_tree(&old)?;
        }
        let removing = self.at(&[REMOVING]);
        if self.sys.exists(&removing).is_some() {
            self.sys.remove_tree(&removing)?;
            did.push("finished removing an app".into());
        }
        // The registry from the folders.
        for (n, dir) in self.sys.list(&self.root)? {
            if !dir || n.starts_with('.') {
                continue;
            }
            let Some(m) = self.manifest_of(&n) else { continue };
            let key = format!("{UNINSTALL}\\{n}");
            let listed = matches!(self.sys.reg_read(&key, "OpOSPackage"), Some(RegValue::Sz(p)) if p == n);
            let same = matches!(self.sys.reg_read(&key, "DisplayVersion"), Some(RegValue::Sz(v)) if v == m.version.to_string());
            if !listed || !same {
                let repository = match self.sys.reg_read(&key, "OpOSRepository") {
                    Some(RegValue::Sz(r)) => r,
                    _ => String::new(),
                };
                let size = self.folder_size(&self.at(&[&n]));
                self.register(&m, &repository, size)?;
                did.push(format!("{n}: registered {} again", m.version));
            }
        }
        for i in self.installed() {
            if self.sys.exists(&self.at(&[&i.name])) != Some(true) {
                self.unregister(&i.name)?;
                did.push(format!("{}: removed the entries of an app that is gone", i.name));
            }
        }
        Ok(did)
    }

    fn folder_size(&mut self, dir: &str) -> u64 {
        let mut total = 0;
        let mut todo = alloc::vec![dir.to_string()];
        while let Some(d) = todo.pop() {
            for (n, is_dir) in self.sys.list(&d).unwrap_or_default() {
                let p = format!("{d}\\{n}");
                if is_dir {
                    todo.push(p);
                } else {
                    total += self.sys.read(&p, u64::MAX).map_or(0, |b| b.len() as u64);
                }
            }
        }
        total
    }

    /// The manifest in folder `name`, when it is the store's install of
    /// package `name`.
    fn manifest_of(&mut self, name: &str) -> Option<Manifest> {
        let text = self.sys.read(&self.at(&[name, MANIFEST]), MAX_MANIFEST).ok()?;
        Manifest::parse(&text).ok().filter(|m| m.name.eq_ignore_ascii_case(name))
    }

    /// Fails when the launcher has an entry `display` that is not package
    /// `name`'s: a built-in one, another installer's or another package's.
    fn launcher_free(&mut self, display: &str, name: &str) -> Result<(), String> {
        let key = format!("{LAUNCHER}\\{display}");
        let owner = match self.sys.reg_read(&key, "Package") {
            Some(RegValue::Sz(p)) => p,
            _ if self.sys.reg_values(&key).is_empty() && self.sys.reg_subkeys(&key).is_empty() => return Ok(()),
            _ => String::new(),
        };
        if owner.eq_ignore_ascii_case(name) {
            return Ok(());
        }
        let from = if owner.is_empty() { String::new() } else { format!(" (from {owner})") };
        Err(format!("the launcher already has a program called {display}{from}"))
    }

    /// The launcher's entry and the Uninstall key for `m`. Install checks
    /// first that the launcher's name is free; when recovery finds that
    /// another program took it since, the app is listed without an entry.
    fn register(&mut self, m: &Manifest, repository: &str, size: u64) -> Result<(), String> {
        let folder = self.at(&[&m.name]);
        let program = format!("{folder}\\{}", m.command.replace('/', "\\"));
        let (y, mo, d) = self.sys.today();
        let launcher = format!("{LAUNCHER}\\{}", m.display);
        let own = self.launcher_free(&m.display, &m.name).is_ok();
        // An update may change the display name: the old entry goes.
        if let Some(RegValue::Sz(old)) = self.sys.reg_read(&format!("{UNINSTALL}\\{}", m.name), "OpOSLauncher") {
            if old != m.display {
                self.drop_launcher(&old, &m.name)?;
            }
        }
        if own {
            // Package first: an entry cut short is still known as ours.
            self.sys.reg_write(&launcher, &[("Package", sz(&m.name)), ("Command", sz(&format!("\"{program}\"")))])?;
        }
        let uninstall = format!("oppkg.exe remove \"{}\"", m.name);
        self.sys.reg_write(
            &format!("{UNINSTALL}\\{}", m.name),
            &[
                ("DisplayName", sz(&m.display)),
                ("DisplayVersion", sz(&m.version.to_string())),
                ("Publisher", sz(&m.publisher)),
                ("InstallLocation", sz(&folder)),
                ("DisplayIcon", sz(&program)),
                ("UninstallString", sz(&uninstall)),
                ("QuietUninstallString", sz(&uninstall)),
                ("InstallDate", sz(&format!("{y:04}{mo:02}{d:02}"))),
                ("EstimatedSize", RegValue::Dword(size.div_ceil(1024).min(u64::from(u32::MAX)) as u32)),
                ("NoModify", RegValue::Dword(1)),
                ("NoRepair", RegValue::Dword(1)),
                ("OpOSPackage", sz(&m.name)),
                ("OpOSLauncher", sz(if own { &m.display } else { "" })),
                ("OpOSRepository", sz(repository)),
            ],
        )
    }

    fn drop_launcher(&mut self, display: &str, name: &str) -> Result<(), String> {
        if display.is_empty() {
            return Ok(());
        }
        let key = format!("{LAUNCHER}\\{display}");
        if matches!(self.sys.reg_read(&key, "Package"), Some(RegValue::Sz(p)) if p.eq_ignore_ascii_case(name)) {
            self.sys.reg_delete(&key)?;
        }
        Ok(())
    }

    fn unregister(&mut self, name: &str) -> Result<(), String> {
        let key = format!("{UNINSTALL}\\{name}");
        if let Some(RegValue::Sz(display)) = self.sys.reg_read(&key, "OpOSLauncher") {
            self.drop_launcher(&display, name)?;
        }
        self.sys.reg_delete(&key)
    }

    /// Installs `p` (or updates the installed version to it).
    /// `progress` hears the bytes written so far.
    pub fn install(&mut self, p: &Package, repository: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        self.change(|s| s.install_locked(p, repository, progress))
    }

    fn install_locked(&mut self, p: &Package, repository: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        self.recover_locked()?;
        let name = &p.manifest.name;
        // Checked before anything changes: the launcher's name is free,
        // and a folder already there is this package's, not newer.
        self.launcher_free(&p.manifest.display, name)?;
        let live = self.at(&[name]);
        let mut old = None;
        if self.sys.exists(&live).is_some() {
            let Some(m) = self.manifest_of(name) else {
                return Err(format!("{live} was not installed by the store, and is left as it is"));
            };
            if m.version > p.manifest.version && !self.allow_downgrade {
                return Err(format!("version {} is installed, newer than {}", m.version, p.manifest.version));
            }
            old = Some(m);
        }
        self.sys.make_dir(&self.root)?;
        let staging_root = self.at(&[STAGING]);
        self.sys.make_dir(&staging_root)?;
        let staging = self.at(&[STAGING, name]);
        self.sys.make_dir(&staging)?;
        let total = p.size();
        let mut done = 0;
        for (path, data) in &p.files {
            let full = format!("{staging}\\{}", path.trim_end_matches('\\'));
            // Folders above the file, then the file.
            let mut at = staging.clone();
            let parts: Vec<&str> = path.trim_end_matches('\\').split('\\').collect();
            for (i, part) in parts.iter().enumerate() {
                at = format!("{at}\\{part}");
                if i + 1 < parts.len() || path.ends_with('\\') {
                    self.sys.make_dir(&at)?;
                }
            }
            if !path.ends_with('\\') {
                self.sys.write(&full, data)?;
            }
            done += data.len() as u64;
            progress(done, total);
        }
        if let Some(old) = old {
            self.sys.make_dir(&self.at(&[OLD]))?;
            self.move_away(&live, &self.at(&[OLD, name]), &old)?;
            self.sys.rename(&staging, &live)?;
            self.register(&p.manifest, repository, total)?;
            self.sys.remove_tree(&self.at(&[OLD]))?;
        } else {
            self.sys.rename(&staging, &live)?;
            self.register(&p.manifest, repository, total)?;
        }
        self.sys.remove_tree(&staging_root)?;
        Ok(())
    }

    /// Removes app `name`.
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        check_package_name(name)?;
        self.change(|s| s.remove_locked(name))
    }

    fn remove_locked(&mut self, name: &str) -> Result<(), String> {
        self.recover_locked()?;
        let live = self.at(&[name]);
        let known = self.installed().iter().any(|i| i.name.eq_ignore_ascii_case(name));
        let Some(m) = self.manifest_of(name).filter(|_| known && self.sys.exists(&live) == Some(true)) else {
            return Err(format!("{name} is not installed"));
        };
        let gone = self.at(&[REMOVING]);
        self.sys.make_dir(&gone)?;
        self.move_away(&live, &self.at(&[REMOVING, name]), &m)?;
        self.unregister(name)?;
        self.sys.remove_tree(&gone)?;
        Ok(())
    }
}
