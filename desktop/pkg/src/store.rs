//! Repositories: where catalogues and packages come from, and the checks
//! every byte from them passes before anything is installed.
//!
//! A repository is a folder holding `catalog.txt`, `catalog.sig`, and for
//! each app its package and the package's signature (`<file>` and
//! `<file>.sig`). It is reached over HTTP (`http://host[:port]/path/`) or
//! is a folder on a disk or a USB stick (`file:E:\repo`, or
//! `file:///E:/repo/`).
//!
//! * [`load_catalogue`]: the catalogue (at most 1 MiB) and its signature,
//!   which a trusted key must have made, then the catalogue parsed. It is
//!   used only once [`Signed::accept`] has found that it is not older than
//!   one the system accepted before (`replay.rs`).
//! * [`download`]: an app's package, at most the size its catalogue entry
//!   gives and exactly that size, whose SHA-512 must be the catalogue's;
//!   then its own signature (a trusted key's), then the archive unpacked
//!   and checked, its manifest naming the same app and version as the
//!   catalogue.
//! * [`open_file`]: a package file with its signature beside it (`oppkg
//!   install x.zip`), checked the same way without a catalogue.

use crate::install::{Package, System};
use crate::manifest::{App, CATALOGUE, CATALOGUE_SIG, Catalogue, MAX_CATALOGUE};
use crate::replay;
use crate::sign::{self, Kind, TrustedKey};
use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use opos_crypto::ed25519::ct_eq;
use opos_crypto::sha512::sha512;
use opos_http::{Connector, Limits, Url};

/// The longest signature file read.
pub const MAX_SIGNATURE: u64 = 1024;

/// Where a repository is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Repository {
    Http(Url),
    /// A folder (a Windows path, without a trailing `\`).
    Folder(String),
}

impl Repository {
    pub fn parse(s: &str) -> Result<Repository, String> {
        let s = s.trim();
        // `get`: the text may start with characters of several bytes.
        if let Some(mut p) = s.get(..5).filter(|h| h.eq_ignore_ascii_case("file:")).and(s.get(5..)) {
            if let Some(r) = p.strip_prefix("///") {
                p = r;
            }
            let p = p.replace('/', "\\");
            let p = p.trim_end_matches('\\');
            let drive = p.as_bytes();
            if drive.len() < 2 || !drive[0].is_ascii_alphabetic() || drive[1] != b':' {
                return Err(format!("{s:?}: a folder repository needs a full path (file:E:\\repo)"));
            }
            return Ok(Repository::Folder(if p.len() == 2 { format!("{p}\\") } else { p.to_string() }));
        }
        let mut u = Url::parse(s).map_err(|e| format!("{s:?}: {e}"))?;
        if !u.target.ends_with('/') {
            u.target.push('/');
        }
        Ok(Repository::Http(u))
    }

    /// Where file `name` of the repository is (for messages).
    pub fn location(&self, name: &str) -> String {
        match self {
            Repository::Http(u) => format!("{}{name}", u),
            Repository::Folder(d) => format!("{}\\{name}", d.trim_end_matches('\\')),
        }
    }
}

impl core::fmt::Display for Repository {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Repository::Http(u) => write!(f, "{u}"),
            Repository::Folder(d) => write!(f, "file:{d}"),
        }
    }
}

/// Fetches a repository's files.
pub trait Fetcher {
    /// The bytes of file `name`, at most `max` (more is an error);
    /// `progress` hears the bytes so far and the total when known.
    fn fetch(&mut self, name: &str, max: u64, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String>;
}

/// A repository over HTTP through `connector`.
pub struct HttpFetcher<'a> {
    pub connector: &'a mut dyn Connector,
    pub base: Url,
}

impl Fetcher for HttpFetcher<'_> {
    fn fetch(&mut self, name: &str, max: u64, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        let url = self.base.join(name).map_err(|e| e.to_string())?;
        opos_http::get(self.connector, &url, Limits::with_body(max), progress).map_err(|e| format!("{url}: {e}"))
    }
}

/// A repository in a folder, read through `sys`.
pub struct FolderFetcher<'a> {
    pub sys: &'a mut dyn System,
    pub dir: String,
}

impl Fetcher for FolderFetcher<'_> {
    fn fetch(&mut self, name: &str, max: u64, progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
        let path = format!("{}\\{name}", self.dir.trim_end_matches('\\'));
        let data = self.sys.read(&path, max).map_err(|e| format!("{path}: {e}"))?;
        progress(data.len() as u64, Some(data.len() as u64));
        Ok(data)
    }
}

/// A fetcher for `repo`: over HTTP through `connector`, or from a folder
/// through `sys`.
pub fn fetcher<'a>(repo: &Repository, connector: &'a mut dyn Connector, sys: &'a mut dyn System) -> Box<dyn Fetcher + 'a> {
    match repo {
        Repository::Http(u) => Box::new(HttpFetcher { connector, base: u.clone() }),
        Repository::Folder(d) => Box::new(FolderFetcher { sys, dir: d.clone() }),
    }
}

/// A catalogue a trusted key signed, which may still be an old one.
#[derive(Debug)]
pub struct Signed {
    catalogue: Catalogue,
    sha512: [u8; 64],
    /// The name of the key that signed it.
    pub key: String,
}

impl Signed {
    /// The catalogue, once `sys` has found it no older than the last one
    /// it accepted from `repo`, and remembered it.
    pub fn accept(self, repo: &Repository, sys: &mut dyn System) -> Result<Catalogue, String> {
        replay::accept(sys, repo, &self.catalogue, self.sha512).map_err(|e| format!("The catalogue was refused: {e}."))?;
        Ok(self.catalogue)
    }

    /// The catalogue unaccepted, for tools that only look at it.
    pub fn unaccepted(&self) -> &Catalogue {
        &self.catalogue
    }
}

/// The repository's catalogue, checked against `trusted`.
pub fn load_catalogue(f: &mut dyn Fetcher, trusted: &[TrustedKey]) -> Result<Signed, String> {
    let text = f.fetch(CATALOGUE, MAX_CATALOGUE, &mut |_, _| {}).map_err(|e| format!("The catalogue could not be read: {e}"))?;
    let sig = f.fetch(CATALOGUE_SIG, MAX_SIGNATURE, &mut |_, _| {}).map_err(|e| format!("The catalogue's signature could not be read: {e}"))?;
    let key = sign::verify(&sig, Kind::Catalogue, &text, trusted).map_err(|e| format!("The catalogue was refused: {e}."))?;
    let catalogue = Catalogue::parse(&text).map_err(|e| format!("The catalogue was refused: {e}."))?;
    Ok(Signed { catalogue, sha512: sha512(&text), key: key.name.clone() })
}

/// Downloads and checks `app`'s package.
pub fn download(f: &mut dyn Fetcher, app: &App, trusted: &[TrustedKey], progress: &mut dyn FnMut(u64, Option<u64>)) -> Result<Package, String> {
    let what = format!("{} {}", app.display, app.version);
    let bytes = f.fetch(&app.file, app.size, progress).map_err(|e| format!("{what} could not be downloaded: {e}"))?;
    if bytes.len() as u64 != app.size || !ct_eq(&sha512(&bytes), &app.sha512) {
        return Err(format!("{what} was refused: the package is not the one the signed catalogue lists (it was changed or damaged)."));
    }
    let sig = f.fetch(&format!("{}.sig", app.file), MAX_SIGNATURE, &mut |_, _| {}).map_err(|e| format!("{what}: its signature could not be read: {e}"))?;
    sign::verify(&sig, Kind::Package, &bytes, trusted).map_err(|e| format!("{what} was refused: {e}."))?;
    let p = Package::unpack(&bytes).map_err(|e| format!("{what} was refused: {e}."))?;
    if !p.manifest.name.eq_ignore_ascii_case(&app.name) || p.manifest.version != app.version {
        return Err(format!("{what} was refused: the package holds {} {} instead.", p.manifest.name, p.manifest.version));
    }
    Ok(p)
}

/// A package file and its signature file, checked.
pub fn open_file(bytes: &[u8], sig: &[u8], trusted: &[TrustedKey]) -> Result<Package, String> {
    sign::verify(sig, Kind::Package, bytes, trusted).map_err(|e| format!("The package was refused: {e}."))?;
    Package::unpack(bytes).map_err(|e| format!("The package was refused: {e}."))
}

/// What a catalogue's apps are to this system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotInstalled,
    Installed,
    /// Installed, and the catalogue has a newer version.
    UpdateAvailable,
}

/// `app`'s status given what is installed.
pub fn status(app: &App, installed: &[crate::install::Installed]) -> Status {
    match installed.iter().find(|i| i.name.eq_ignore_ascii_case(&app.name)) {
        None => Status::NotInstalled,
        Some(i) if app.version > i.version => Status::UpdateAvailable,
        Some(_) => Status::Installed,
    }
}

/// The apps whose name, display name, publisher or description holds
/// every word of `query` (case ignored), in the catalogue's order.
pub fn search<'c>(c: &'c Catalogue, query: &str) -> Vec<&'c App> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    c.apps
        .iter()
        .filter(|a| {
            let hay = format!("{} {} {} {}", a.name, a.display, a.publisher, a.description).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}
