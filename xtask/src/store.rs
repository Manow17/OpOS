//! The App Store's tools on the build host, and the GUI test's
//! repositories.
//!
//! * `cargo xtask store-key new FILE`: makes an Ed25519 key pair from the
//!   host's random numbers (RtlGenRandom on Windows, /dev/urandom
//!   elsewhere), writes its private half (the seed) to FILE, which must be
//!   outside the repository and must not exist, and prints the public
//!   half: the line that goes in `desktop/pkg/keys/release.pub`.
//! * `cargo xtask store-key public FILE`: the public half of a seed file.
//! * `cargo xtask store-pack FOLDER OUT.zip`: a package of a folder (its
//!   manifest, `opos-package.txt`, at its root; checked).
//! * `cargo xtask store-sign REPO KEYFILE [--name NAME] [--serial N]`:
//!   signs every package in folder REPO (`<file>.sig`), and writes and
//!   signs its catalogue from the packages' manifests (`catalog.txt`,
//!   `catalog.sig`). The name is the repository's (needed the first time,
//!   then kept); the serial must be higher than the folder's last
//!   catalogue's, and is by default the time in seconds since 1970, or one
//!   more than the last when that is higher ([`next_header`]).
//!
//! The GUI test's repositories ([`test_repositories`]) are signed with
//! the test key (`desktop/pkg/keys/TEST-KEY-NOT-SECRET.seed`), all but
//! `badkey`, which another key signs.

use opos_crypto::ed25519::Keypair;
use opos_crypto::sha512::sha512;
use opos_pkg::manifest::{App, CATALOGUE, Catalogue, MANIFEST, Manifest, check_repository_name, parse_serial};
use opos_pkg::sign::{self, Kind};
use opos_pkg::zip;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The test key's seed.
pub fn test_seed() -> [u8; 32] {
    sign::key_in_file(include_str!("../../desktop/pkg/keys/TEST-KEY-NOT-SECRET.seed")).expect("the test key's seed")
}

/// Another key, trusted by nothing: the refused catalogue's.
pub fn other_seed() -> [u8; 32] {
    sha512(b"OpOS store tests: another key, trusted by nothing")[..32].try_into().unwrap()
}

/// The test key's public half in hex.
pub fn test_public_hex() -> String {
    hex(&Keypair::from_seed(&test_seed()).public())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// 32 random bytes from the host.
fn random_seed() -> Result<[u8; 32], String> {
    let mut b = [0u8; 32];
    #[cfg(windows)]
    {
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn SystemFunction036(buf: *mut u8, len: u32) -> u8;
        }
        // SAFETY: a buffer of 32 bytes.
        if unsafe { SystemFunction036(b.as_mut_ptr(), 32) } == 0 {
            return Err("RtlGenRandom failed".into());
        }
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| format!("/dev/urandom: {e}"))?;
    }
    if b == [0; 32] {
        return Err("the host gave no random bytes".into());
    }
    Ok(b)
}

fn read_seed(path: &Path) -> Result<[u8; 32], String> {
    let text = fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    sign::key_in_file(&text).ok_or(format!("{} holds no key (64 hex digits)", path.display()))
}

/// `store-key new FILE` and `store-key public FILE`.
pub fn key_command(args: &[String]) -> Result<(), String> {
    match args {
        [cmd, file] if cmd == "new" => {
            let path = Path::new(file);
            let abs = std::path::absolute(path).map_err(|e| e.to_string())?;
            let root = std::path::absolute(crate::root()).map_err(|e| e.to_string())?;
            if abs.starts_with(&root) {
                return Err(format!("{} is inside the repository: a private key must never be where it could be committed", abs.display()));
            }
            if path.exists() {
                return Err(format!("{} exists already", path.display()));
            }
            let seed = random_seed()?;
            let public = hex(&Keypair::from_seed(&seed).public());
            let text = format!(
                "# An OpOS store signing key: its PRIVATE half (the Ed25519 seed). Keep it secret,\n# offline, and backed up; never commit it. Its public half:\n# {public}\n{}\n",
                hex(&seed)
            );
            fs::OpenOptions::new().write(true).create_new(true).open(path).and_then(|mut f| std::io::Write::write_all(&mut f, text.as_bytes())).map_err(|e| format!("writing {}: {e}", path.display()))?;
            println!("private key written to {}", path.display());
            println!("public key (for desktop/pkg/keys/release.pub, or the registry's HKLM\\SOFTWARE\\OpOS\\Store\\TrustedKeys):");
            println!("{public}");
            Ok(())
        }
        [cmd, file] if cmd == "public" => {
            println!("{}", hex(&Keypair::from_seed(&read_seed(Path::new(file))?).public()));
            Ok(())
        }
        _ => Err("usage: cargo xtask store-key new FILE | store-key public FILE".into()),
    }
}

/// A package of `files` (name, data); the manifest must be among them.
pub fn pack_files(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let m = files.iter().find(|(n, _)| n == MANIFEST).ok_or(format!("no {MANIFEST} at the package's root"))?;
    let manifest = Manifest::parse(&m.1).map_err(|e| format!("{MANIFEST}: {e}"))?;
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    let bytes = zip::write(&refs);
    // What it says it holds, it holds.
    let p = opos_pkg::install::Package::unpack(&bytes)?;
    if p.manifest != manifest {
        return Err("the package does not read back as written".into());
    }
    Ok(bytes)
}

/// `store-pack FOLDER OUT.zip`.
pub fn pack_command(args: &[String]) -> Result<(), String> {
    let [folder, out] = args else { return Err("usage: cargo xtask store-pack FOLDER OUT.zip".into()) };
    let root = Path::new(folder);
    let mut files = Vec::new();
    let mut todo = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = todo.pop() {
        let mut entries: Vec<_> = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                files.push((format!("{name}/"), Vec::new()));
                todo.push((e.path(), format!("{name}/")));
            } else {
                files.push((name, crate::read(&e.path())?));
            }
        }
    }
    // The manifest last, as the installer writes it.
    files.sort_by_key(|(n, _)| n == MANIFEST);
    let bytes = pack_files(&files)?;
    crate::write(Path::new(out), &bytes)?;
    println!("{out}: {} files, {} bytes", files.len(), bytes.len());
    Ok(())
}

/// The catalogue entry of a package.
fn entry(bytes: &[u8], file: &str) -> Result<App, String> {
    let p = opos_pkg::install::Package::unpack(bytes)?;
    let m = p.manifest;
    Ok(App { name: m.name, version: m.version, display: m.display, publisher: m.publisher, description: m.description, file: file.to_string(), size: bytes.len() as u64, sha512: sha512(bytes) })
}

/// The files (name, bytes) of repository `name` for `packages`, its
/// catalogue numbered `serial`, signed with `seed`.
fn repository(name: &str, serial: u64, packages: &[(String, Vec<u8>)], seed: &[u8; 32]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut out = BTreeMap::new();
    let mut apps = Vec::new();
    for (file, bytes) in packages {
        apps.push(entry(bytes, file)?);
        out.insert(format!("{file}.sig"), sign::sign(seed, Kind::Package, bytes).into_bytes());
        out.insert(file.clone(), bytes.clone());
    }
    let cat = Catalogue { repository: name.to_string(), serial, apps }.write();
    out.insert("catalog.sig".into(), sign::sign(seed, Kind::Catalogue, cat.as_bytes()).into_bytes());
    out.insert("catalog.txt".into(), cat.into_bytes());
    Ok(out)
}

/// The name and serial of a folder's next catalogue, from its last one
/// (None: the first), what the command line gives, and the time `now` (in
/// seconds since 1970). Systems refuse a serial that does not rise and a
/// name that changes, so both are refused here first.
fn next_header(last: Option<&Catalogue>, name: Option<&str>, serial: Option<&str>, now: u64) -> Result<(String, u64), String> {
    let name = match (last, name) {
        (Some(l), Some(n)) if l.repository != n => return Err(format!("this repository is called {:?}: systems that know it would refuse the name {n:?}", l.repository)),
        (Some(l), _) => l.repository.clone(),
        (None, Some(n)) => n.to_string(),
        (None, None) => return Err("the folder has no catalogue yet: name the repository with --name NAME".into()),
    };
    check_repository_name(&name)?;
    let least = match last {
        Some(l) => l.serial.checked_add(1).ok_or("the last catalogue has the highest serial there is")?,
        None => 0,
    };
    let serial = match serial {
        Some(s) => parse_serial(s).ok_or(format!("{s:?} is not a serial number"))?,
        None => now.max(least),
    };
    if serial < least {
        return Err(format!("the serial must be at least {least}: systems refuse a catalogue numbered lower than one they have seen"));
    }
    Ok((name, serial))
}

/// `store-sign REPO KEYFILE [--name NAME] [--serial N]`.
pub fn sign_command(args: &[String]) -> Result<(), String> {
    const USAGE: &str = "usage: cargo xtask store-sign REPO KEYFILE [--name NAME] [--serial N]";
    let [repo, key, options @ ..] = args else { return Err(USAGE.into()) };
    let (mut name, mut serial) = (None, None);
    for o in options.chunks(2) {
        match o {
            [k, v] if k == "--name" && name.is_none() => name = Some(v.as_str()),
            [k, v] if k == "--serial" && serial.is_none() => serial = Some(v.as_str()),
            _ => return Err(USAGE.into()),
        }
    }
    let seed = read_seed(Path::new(key))?;
    let dir = Path::new(repo);
    let last = dir.join(CATALOGUE);
    let last = if last.exists() {
        Some(Catalogue::parse(&crate::read(&last)?).map_err(|e| format!("{}: {e} (without it the last serial is not known)", last.display()))?)
    } else {
        None
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let (name, serial) = next_header(last.as_ref(), name, serial, now)?;
    let mut packages = Vec::new();
    for e in fs::read_dir(dir).map_err(|e| format!("{repo}: {e}"))?.filter_map(Result::ok) {
        let name = e.file_name().to_string_lossy().to_string();
        if name.to_ascii_lowercase().ends_with(".zip") {
            packages.push((name, crate::read(&e.path())?));
        }
    }
    packages.sort();
    let files = repository(&name, serial, &packages, &seed)?;
    for (file, data) in &files {
        if file.ends_with(".sig") || file.starts_with("catalog") {
            crate::write(&dir.join(file), data)?;
        }
    }
    println!("{repo}: {name}, serial {serial}, {} packages signed by {}", packages.len(), hex(&Keypair::from_seed(&seed).public()));
    Ok(())
}

/// The test app's package: `helloapp.exe` under the manifest of `name`
/// `version` (Hello App, Tampered App).
fn test_package(name: &str, display: &str, version: &str, exe: &[u8], extra: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let manifest = format!("name={name}\nversion={version}\ndisplay={display}\npublisher=OpOS tests\ncommand=helloapp.exe\ndescription=The App Store's test app.\n");
    let mut files: Vec<(String, Vec<u8>)> = vec![("helloapp.exe".into(), exe.to_vec()), ("readme.txt".into(), format!("{display} {version}\r\n").repeat(20).into_bytes())];
    files.extend(extra.iter().map(|(n, d)| (n.to_string(), d.to_vec())));
    files.push((MANIFEST.into(), manifest.into_bytes()));
    pack_files(&files)
}

/// The GUI test's repositories, as URL paths and bytes:
///
/// * `/main/`: Hello App 1.0 and Tampered App 1.0, whose package was
///   changed (one byte) after the catalogue was signed;
/// * `/update/`: Hello App 1.1 and the same Tampered App; its catalogue
///   comes through a redirect (`catalog.txt` to `catalog-now.txt`);
/// * `/badkey/`: Hello App 1.0, everything signed by another key;
/// * `/replay/`: Hello App 1.1 in catalogue 2, and `/replay-old/`: the
///   same repository's catalogue 1, with Hello App 1.0, which the server
///   answers `/replay/` with after the first time.
///
/// The test key signs `main` and `update` both, and `update`'s serial is
/// the lower one: neither may keep the other from loading.
pub fn test_repositories(exe: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let hello10 = ("Hello-1.0.zip".to_string(), test_package("Hello", "Hello App", "1.0", exe, &[])?);
    let hello11 = ("Hello-1.1.zip".to_string(), test_package("Hello", "Hello App", "1.1", exe, &[("whatsnew.txt", b"Version 1.1: a new file.\r\n")])?);
    let tampered = ("Tampered-1.0.zip".to_string(), test_package("Tampered", "Tampered App", "1.0", exe, &[])?);
    let mut out = BTreeMap::new();
    for (repo, title, serial, packages, seed) in [
        ("main", "OpOS test main", 5, vec![hello10.clone(), tampered.clone()], test_seed()),
        ("update", "OpOS test update", 3, vec![hello11.clone(), tampered.clone()], test_seed()),
        ("badkey", "OpOS test badkey", 1, vec![hello10.clone()], other_seed()),
        ("replay", "OpOS test replay", 2, vec![hello11], test_seed()),
        ("replay-old", "OpOS test replay", 1, vec![hello10], test_seed()),
    ] {
        for (name, data) in repository(title, serial, &packages, &seed)? {
            out.insert(format!("/{repo}/{name}"), data);
        }
    }
    // The tampered package: one byte changed after it was signed and
    // listed.
    for repo in ["main", "update"] {
        let p = out.get_mut(&format!("/{repo}/{}", tampered.0)).unwrap();
        let n = p.len() / 2;
        p[n] ^= 0x20;
    }
    let cat = out.remove("/update/catalog.txt").unwrap();
    out.insert("/update/catalog-now.txt".into(), cat);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The repositories check out as the store checks them: the main one's
    /// Hello installs, Tampered is refused, badkey's catalogue is refused.
    #[test]
    fn test_repositories_check_out() {
        let repos = test_repositories(b"MZ not really a program").unwrap();
        let trusted = vec![sign::TrustedKey { name: "test".into(), public: Keypair::from_seed(&test_seed()).public() }];
        struct R<'a>(&'a BTreeMap<String, Vec<u8>>, &'a str);
        impl opos_pkg::store::Fetcher for R<'_> {
            fn fetch(&mut self, name: &str, _max: u64, _p: &mut dyn FnMut(u64, Option<u64>)) -> Result<Vec<u8>, String> {
                let name = if self.1 == "update" && name == "catalog.txt" { "catalog-now.txt" } else { name };
                self.0.get(&format!("/{}/{name}", self.1)).cloned().ok_or("404".into())
            }
        }
        let main = opos_pkg::store::load_catalogue(&mut R(&repos, "main"), &trusted).unwrap();
        let c = main.unaccepted();
        assert!(opos_pkg::store::download(&mut R(&repos, "main"), c.find("Hello").unwrap(), &trusted, &mut |_, _| {}).is_ok());
        assert!(opos_pkg::store::download(&mut R(&repos, "main"), c.find("Tampered").unwrap(), &trusted, &mut |_, _| {}).is_err());
        let u = opos_pkg::store::load_catalogue(&mut R(&repos, "update"), &trusted).unwrap();
        assert_eq!(u.unaccepted().find("Hello").unwrap().version.to_string(), "1.1");
        assert!(opos_pkg::store::load_catalogue(&mut R(&repos, "badkey"), &trusted).unwrap_err().contains("not trust"));
        assert_eq!(test_public_hex(), sign::key_in_file(sign::TEST_PUBLIC_KEY).map(|k| hex(&k)).unwrap());
    }

    /// A folder's catalogues keep its name and their serials rise, with
    /// the clock or without it.
    #[test]
    fn serials_rise() {
        let last = |serial| Catalogue { repository: "Apps".into(), serial, apps: Vec::new() };
        let ok = |name: &str, serial| Ok((name.to_string(), serial));
        assert_eq!(next_header(None, Some("Apps"), None, 1000), ok("Apps", 1000));
        assert_eq!(next_header(None, Some("Apps"), Some("1"), 1000), ok("Apps", 1));
        assert!(next_header(None, None, None, 1000).is_err());
        assert!(next_header(None, Some("a/b"), None, 1000).is_err());
        assert_eq!(next_header(Some(&last(900)), None, None, 1000), ok("Apps", 1000));
        // Two catalogues in one second, and a clock that was ahead.
        assert_eq!(next_header(Some(&last(1000)), None, None, 1000), ok("Apps", 1001));
        assert_eq!(next_header(Some(&last(5000)), Some("Apps"), None, 1000), ok("Apps", 5001));
        assert_eq!(next_header(Some(&last(5)), None, Some("6"), 1000), ok("Apps", 6));
        for bad in ["5", "4", "-1", "06", "x", ""] {
            assert!(next_header(Some(&last(5)), None, Some(bad), 1000).is_err(), "{bad:?}");
        }
        assert!(next_header(Some(&last(5)), Some("Other"), None, 1000).is_err());
        assert!(next_header(Some(&last(u64::MAX)), None, None, 1000).is_err());
    }

    /// `store-sign` on a folder: the name is asked for the first time only,
    /// and each catalogue is numbered higher than the last.
    #[test]
    fn store_sign_numbers_its_catalogues() {
        let dir = std::env::temp_dir().join(format!("opos-store-sign-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Hello-1.0.zip"), test_package("Hello", "Hello App", "1.0", b"MZ", &[]).unwrap()).unwrap();
        let key = crate::root().join("desktop/pkg/keys/TEST-KEY-NOT-SECRET.seed");
        let sign = |options: &[&str]| {
            let args: Vec<String> = [dir.to_str().unwrap(), key.to_str().unwrap()].iter().chain(options).map(|s| s.to_string()).collect();
            sign_command(&args)
        };
        let read = || Catalogue::parse(&fs::read(dir.join(CATALOGUE)).unwrap()).unwrap();
        assert!(sign(&[]).unwrap_err().contains("--name"));
        sign(&["--name", "Test apps", "--serial", "3"]).unwrap();
        assert_eq!((read().repository.as_str(), read().serial, read().apps.len()), ("Test apps", 3, 1));
        assert!(sign(&["--serial", "3"]).is_err());
        assert!(sign(&["--serial"]).is_err());
        sign(&[]).unwrap();
        let first = read().serial;
        assert!(first > 1_700_000_000);
        sign(&[]).unwrap();
        assert!(read().serial > first && read().repository == "Test apps");
        fs::remove_dir_all(&dir).unwrap();
    }
}
