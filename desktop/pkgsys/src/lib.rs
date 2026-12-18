//! What `store.exe` and `oppkg.exe` give `opos-pkg`: the system under it.
//!
//! * [`Win`]: `opos_pkg::install::System` on kernel32's files (written
//!   whole and flushed with FlushFileBuffers before a rename makes them
//!   count) and advapi32's registry (HKEY_LOCAL_MACHINE); the installer's
//!   lock is a named mutex ([`LOCK_NAME`]), which the system gives up for
//!   a process that ends holding it.
//! * [`Winsock`]: `opos_http::Connector` on ws2_32: getaddrinfo for the
//!   host (IPv4 and IPv6), a blocking TCP socket, and SO_RCVTIMEO and
//!   SO_SNDTIMEO on every connection, so a server that stops answering
//!   ends the download with an error instead of a wait without end; the
//!   whole download's deadline is on GetTickCount64.
//! * [`Store`]: the settings (`HKLM\SOFTWARE\OpOS\Store`: `Repository`,
//!   the URL or folder of the repository) and the operations both
//!   programs offer, with what they report.

#![no_std]

extern crate alloc;

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;
use opos_http::{Connection, Connector};
use opos_pkg::install::{Installed, Installer, Package, RegValue, System};
use opos_pkg::manifest::{App, Catalogue};
use opos_pkg::sign::TrustedKey;
use opos_pkg::store::{self, Repository};
use opos_winapp::sys::*;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn FlushFileBuffers(h: usize) -> i32;
    fn GetEnvironmentVariableW(name: *const u16, buf: *mut u16, size: u32) -> u32;
    fn GetLocalTime(st: *mut [u16; 8]);
    fn CreateMutexW(sa: usize, owner: i32, name: *const u16) -> usize;
    fn ReleaseMutex(h: usize) -> i32;
    fn Sleep(ms: u32);
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegEnumKeyExW(key: usize, index: u32, name: *mut u16, len: *mut u32, reserved: usize, class: usize, class_len: usize, time: usize) -> i32;
    fn RegEnumValueW(key: usize, index: u32, name: *mut u16, len: *mut u32, reserved: usize, kind: *mut u32, data: *mut u8, size: *mut u32) -> i32;
    fn RegDeleteTreeW(key: usize, sub: *const u16) -> i32;
}

#[repr(C)]
struct AddrInfo {
    flags: i32,
    family: i32,
    socktype: i32,
    protocol: i32,
    addrlen: usize,
    canonname: *mut u8,
    addr: *const u8,
    next: *mut AddrInfo,
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut u8) -> i32;
    fn getaddrinfo(node: *const u8, service: *const u8, hints: *const AddrInfo, res: *mut *mut AddrInfo) -> i32;
    fn freeaddrinfo(p: *mut AddrInfo);
    fn socket(af: i32, ty: i32, proto: i32) -> usize;
    fn connect(s: usize, addr: *const u8, len: i32) -> i32;
    fn send(s: usize, buf: *const u8, len: i32, flags: i32) -> i32;
    fn recv(s: usize, buf: *mut u8, len: i32, flags: i32) -> i32;
    fn setsockopt(s: usize, level: i32, name: i32, value: *const u8, len: i32) -> i32;
    fn closesocket(s: usize) -> i32;
    fn WSAGetLastError() -> i32;
}

pub const HKEY_LOCAL_MACHINE: usize = 0x8000_0002;
const KEY_READ: u32 = 0x2_0019;
const KEY_ALL_ACCESS: u32 = 0xF_003F;
const REG_SZ: u32 = 1;
const REG_EXPAND_SZ: u32 = 2;
const REG_DWORD: u32 = 4;
const CREATE_ALWAYS: u32 = 2;
const INVALID_ATTRIBUTES: u32 = u32::MAX;
const DIRECTORY: u32 = 0x10;
const ERROR_ALREADY_EXISTS: u32 = 183;
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_SHARING_VIOLATION: u32 = 32;

/// The store's settings key (under HKLM).
pub const STORE_KEY: &str = "SOFTWARE\\OpOS\\Store";
/// How long a receive or send may wait, in milliseconds.
pub const TIMEOUT_MS: u32 = 15_000;
/// The installer's lock: a mutex every process that installs opens.
pub const LOCK_NAME: &str = "OpOS Store installer";
const WAIT_ABANDONED: u32 = 0x80;

fn last_error() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetLastError() }
}

fn error(what: &str, path: &str, e: u32) -> String {
    format!("{what} {path}: {}", opos_winapp::fs::error_text(e))
}

/// kernel32's files and advapi32's registry.
#[derive(Default)]
pub struct Win {
    /// The lock's mutex while held (0 otherwise).
    lock: usize,
}

/// An open registry key, closed when dropped.
struct Key(usize);

impl Key {
    fn open(path: &str) -> Option<Key> {
        let p = wide(path);
        let mut k = 0usize;
        // SAFETY: a terminated path and an out handle.
        let s = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, p.as_ptr(), 0, KEY_READ, &mut k) };
        (s == 0).then_some(Key(k))
    }

    fn create(path: &str) -> Result<Key, String> {
        let p = wide(path);
        let (mut k, mut disposition) = (0usize, 0u32);
        // SAFETY: a terminated path and out values.
        let s = unsafe { RegCreateKeyExW(HKEY_LOCAL_MACHINE, p.as_ptr(), 0, 0, 0, KEY_ALL_ACCESS, 0, &mut k, &mut disposition) };
        if s == 0 { Ok(Key(k)) } else { Err(format!("cannot write HKLM\\{path} (error {s})")) }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: a key of ours.
        unsafe { RegCloseKey(self.0) };
    }
}

fn reg_data(kind: u32, data: &[u8]) -> Option<RegValue> {
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
            Some(RegValue::Sz(String::from_utf16_lossy(&units)))
        }
        REG_DWORD if data.len() >= 4 => Some(RegValue::Dword(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))),
        _ => None,
    }
}

fn attributes(path: &str) -> Option<u32> {
    // A drive's root is asked about with its backslash.
    let p = if path.len() == 2 && path.ends_with(':') { wide(&format!("{path}\\")) } else { wide(path) };
    // SAFETY: a terminated path.
    let a = unsafe { GetFileAttributesW(p.as_ptr()) };
    (a != INVALID_ATTRIBUTES).then_some(a)
}

impl System for Win {
    fn exists(&mut self, path: &str) -> Option<bool> {
        attributes(path).map(|a| a & DIRECTORY != 0)
    }

    fn list(&mut self, dir: &str) -> Result<Vec<(String, bool)>, String> {
        opos_winapp::fs::list(dir).map(|v| v.into_iter().map(|f| (f.name, f.dir)).collect()).map_err(|e| error("cannot list", dir, e))
    }

    fn read(&mut self, path: &str, max: u64) -> Result<Vec<u8>, String> {
        opos_winapp::fs::read(path, max).map_err(|e| if e == 8 { format!("{path} is larger than expected") } else { error("cannot read", path, e) })
    }

    fn make_dir(&mut self, path: &str) -> Result<(), String> {
        match opos_winapp::fs::make_dir(path) {
            Err(ERROR_ALREADY_EXISTS) if attributes(path).is_some_and(|a| a & DIRECTORY != 0) => Ok(()),
            r => r.map_err(|e| error("cannot make", path, e)),
        }
    }

    fn write(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        let p = wide(path);
        // SAFETY: a terminated path; the handle is closed below.
        let h = unsafe { CreateFileW(p.as_ptr(), GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0) };
        if h == INVALID_HANDLE || h == 0 {
            return Err(error("cannot write", path, last_error()));
        }
        let mut r = Ok(());
        for chunk in data.chunks(1 << 20) {
            let mut n = 0u32;
            // SAFETY: our handle and the bytes.
            if unsafe { WriteFile(h, chunk.as_ptr(), chunk.len() as u32, &mut n, 0) } == 0 || n as usize != chunk.len() {
                r = Err(error("cannot write", path, last_error()));
                break;
            }
        }
        // SAFETY: our handle.
        if r.is_ok() && unsafe { FlushFileBuffers(h) } == 0 {
            r = Err(error("cannot write", path, last_error()));
        }
        // SAFETY: our handle.
        unsafe { CloseHandle(h) };
        r
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        // A program that has just ended may hold its files a moment longer
        // (its image until the last handle to its process closes): the
        // move is tried again for up to 5 s while access is denied.
        let mut tries = 0;
        loop {
            match opos_winapp::fs::rename(from, to) {
                Err(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION) if tries < 100 => {
                    tries += 1;
                    // SAFETY: plain call.
                    unsafe { Sleep(50) };
                }
                r => return r.map_err(|e| format!("cannot move {from} to {to}: {}", opos_winapp::fs::error_text(e))),
            }
        }
    }

    fn remove_tree(&mut self, path: &str) -> Result<(), String> {
        if attributes(path).is_none() {
            return Ok(());
        }
        opos_winapp::fs::remove(path).map_err(|e| error("cannot delete", path, e))
    }

    fn reg_write(&mut self, key: &str, values: &[(&str, RegValue)]) -> Result<(), String> {
        let k = Key::create(key)?;
        for (name, v) in values {
            let n = wide(name);
            let (kind, data): (u32, Vec<u8>) = match v {
                RegValue::Sz(s) => (REG_SZ, wide(s).iter().flat_map(|u| u.to_le_bytes()).collect()),
                RegValue::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
            };
            // SAFETY: a terminated name and the data.
            let s = unsafe { RegSetValueExW(k.0, n.as_ptr(), 0, kind, data.as_ptr(), data.len() as u32) };
            if s != 0 {
                return Err(format!("cannot write HKLM\\{key}\\{name} (error {s})"));
            }
        }
        Ok(())
    }

    fn reg_read(&mut self, key: &str, name: &str) -> Option<RegValue> {
        let k = Key::open(key)?;
        let n = wide(name);
        let mut buf = vec![0u8; 4096];
        let (mut kind, mut len) = (0u32, buf.len() as u32);
        // SAFETY: a terminated name, a buffer of `len` bytes.
        let s = unsafe { RegQueryValueExW(k.0, n.as_ptr(), 0, &mut kind, buf.as_mut_ptr(), &mut len) };
        if s != 0 {
            return None;
        }
        buf.truncate((len as usize).min(4096));
        reg_data(kind, &buf)
    }

    fn reg_subkeys(&mut self, key: &str) -> Vec<String> {
        let Some(k) = Key::open(key) else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0.. {
            let mut buf = [0u16; 260];
            let mut len = buf.len() as u32;
            // SAFETY: a buffer of `len` units.
            if unsafe { RegEnumKeyExW(k.0, i, buf.as_mut_ptr(), &mut len, 0, 0, 0, 0) } != 0 {
                break;
            }
            out.push(String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]));
        }
        out
    }

    fn reg_values(&mut self, key: &str) -> Vec<(String, RegValue)> {
        let Some(k) = Key::open(key) else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0..1024 {
            let mut name = [0u16; 260];
            let mut nlen = name.len() as u32;
            let mut data = vec![0u8; 1024];
            let (mut kind, mut dlen) = (0u32, data.len() as u32);
            // SAFETY: buffers of the lengths given.
            if unsafe { RegEnumValueW(k.0, i, name.as_mut_ptr(), &mut nlen, 0, &mut kind, data.as_mut_ptr(), &mut dlen) } != 0 {
                break;
            }
            data.truncate((dlen as usize).min(1024));
            if let Some(v) = reg_data(kind, &data) {
                out.push((String::from_utf16_lossy(&name[..(nlen as usize).min(260)]), v));
            }
        }
        out
    }

    fn reg_delete(&mut self, key: &str) -> Result<(), String> {
        let p = wide(key);
        // SAFETY: a terminated path.
        match unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, p.as_ptr()) } {
            0 | 2 => Ok(()),
            s => Err(format!("cannot delete HKLM\\{key} (error {s})")),
        }
    }

    fn today(&mut self) -> (u16, u8, u8) {
        let mut st = [0u16; 8];
        // SAFETY: a SYSTEMTIME.
        unsafe { GetLocalTime(&mut st) };
        (st[0], st[1] as u8, st[3] as u8)
    }

    fn lock(&mut self) -> Result<(), String> {
        let name = wide(LOCK_NAME);
        // SAFETY: a terminated name.
        let h = unsafe { CreateMutexW(0, 0, name.as_ptr()) };
        if h == 0 {
            return Err(format!("the installer's lock cannot be made: {}", opos_winapp::fs::error_text(last_error())));
        }
        // SAFETY: our handle. A mutex abandoned by a process that ended is
        // ours now; recovery finishes what that process left.
        match unsafe { WaitForSingleObject(h, 0) } {
            0 | WAIT_ABANDONED => {
                self.lock = h;
                Ok(())
            }
            _ => {
                // SAFETY: our handle.
                unsafe { CloseHandle(h) };
                Err("another installation is running; try again when it has finished".into())
            }
        }
    }

    fn unlock(&mut self) {
        if self.lock != 0 {
            // SAFETY: our mutex, held by this thread.
            unsafe {
                ReleaseMutex(self.lock);
                CloseHandle(self.lock);
            }
            self.lock = 0;
        }
    }
}

/// Where apps go: `%ProgramFiles%` (`C:\Program Files` without it).
pub fn program_files() -> String {
    let name = wide("ProgramFiles");
    let mut buf = [0u16; 260];
    // SAFETY: a terminated name and a buffer of 260 units.
    let n = unsafe { GetEnvironmentVariableW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return opos_pkg::install::PROGRAM_FILES.to_string();
    }
    String::from_utf16_lossy(&buf[..n]).trim_end_matches('\\').to_string()
}

fn installer(win: &mut Win) -> Installer<'_> {
    let mut i = Installer::new(win);
    i.root = program_files();
    i
}

/// TCP connections through ws2_32.
pub struct Winsock;

struct Socket(usize);

impl Drop for Socket {
    fn drop(&mut self) {
        // SAFETY: our socket.
        unsafe { closesocket(self.0) };
    }
}

fn wsa_error() -> String {
    // SAFETY: a plain call.
    let e = unsafe { WSAGetLastError() };
    match e {
        10060 => "the server did not answer in time (WSAETIMEDOUT)".into(),
        10061 => "the server refused the connection (WSAECONNREFUSED)".into(),
        10065 => "the server cannot be reached (WSAEHOSTUNREACH)".into(),
        10051 => "the network cannot be reached (WSAENETUNREACH)".into(),
        10054 => "the server reset the connection (WSAECONNRESET)".into(),
        _ => format!("Winsock error {e}"),
    }
}

impl Connector for Winsock {
    fn connect(&mut self, host: &str, port: u16) -> Result<Box<dyn Connection + '_>, String> {
        let mut data = [0u8; 512];
        // SAFETY: a WSADATA-sized buffer.
        if unsafe { WSAStartup(0x0202, data.as_mut_ptr()) } != 0 {
            return Err("Winsock could not start".into());
        }
        let node: Vec<u8> = host.bytes().chain(core::iter::once(0)).collect();
        let service: Vec<u8> = format!("{port}\0").into_bytes();
        let hints = AddrInfo { flags: 0, family: 0, socktype: 1, protocol: 6, addrlen: 0, canonname: core::ptr::null_mut(), addr: core::ptr::null(), next: core::ptr::null_mut() };
        let mut res: *mut AddrInfo = core::ptr::null_mut();
        // SAFETY: terminated strings, hints and an out list.
        let r = unsafe { getaddrinfo(node.as_ptr(), service.as_ptr(), &hints, &mut res) };
        if r != 0 || res.is_null() {
            return Err(format!("{host} cannot be found (error {r})"));
        }
        let mut why = String::from("no address");
        let mut found = None;
        let mut at = res;
        while !at.is_null() {
            // SAFETY: a node of getaddrinfo's list, freed below.
            let ai = unsafe { &*at };
            // SAFETY: plain calls with the node's own address.
            let s = unsafe { socket(ai.family, ai.socktype, ai.protocol) };
            if s != usize::MAX {
                let sock = Socket(s);
                let t = TIMEOUT_MS.to_le_bytes();
                // SAFETY: our socket, a DWORD option.
                unsafe {
                    setsockopt(s, 0xFFFF, 0x1006, t.as_ptr(), 4); // SO_RCVTIMEO
                    setsockopt(s, 0xFFFF, 0x1005, t.as_ptr(), 4); // SO_SNDTIMEO
                }
                // SAFETY: the node's address and length.
                if unsafe { connect(s, ai.addr, ai.addrlen as i32) } == 0 {
                    found = Some(sock);
                    break;
                }
                why = wsa_error();
            } else {
                why = wsa_error();
            }
            at = ai.next;
        }
        // SAFETY: getaddrinfo's list.
        unsafe { freeaddrinfo(res) };
        let s = found.ok_or_else(|| format!("cannot connect to {host} port {port}: {why}"))?;
        Ok(Box::new(Conn(s)))
    }
}

struct Conn(Socket);

impl Connection for Conn {
    fn send(&mut self, mut data: &[u8]) -> Result<(), String> {
        while !data.is_empty() {
            // SAFETY: our socket and the bytes.
            let n = unsafe { send(self.0.0, data.as_ptr(), data.len().min(1 << 20) as i32, 0) };
            if n <= 0 {
                return Err(wsa_error());
            }
            data = &data[n as usize..];
        }
        Ok(())
    }

    fn receive(&mut self, buf: &mut [u8]) -> Result<usize, String> {
        // SAFETY: our socket and buffer.
        let n = unsafe { recv(self.0.0, buf.as_mut_ptr(), buf.len().min(1 << 20) as i32, 0) };
        if n < 0 { Err(wsa_error()) } else { Ok(n as usize) }
    }

    fn now_ms(&mut self) -> u64 {
        // SAFETY: a plain call.
        unsafe { GetTickCount64() }
    }
}

/// The store's state shared by both programs: the repository, the keys,
/// the catalogue once loaded.
pub struct Store {
    pub repository: Option<Repository>,
    pub trusted: Vec<TrustedKey>,
    pub catalogue: Option<Catalogue>,
    /// What the last operation said went wrong.
    pub error: Option<String>,
    /// Whether an older version may replace a newer one (`oppkg /force`).
    pub allow_downgrade: bool,
}

impl Store {
    /// The settings from the registry; `repository` given on the command
    /// line takes the registry's place.
    pub fn new(repository: Option<&str>) -> Store {
        let mut win = Win::default();
        let configured = match repository {
            Some(r) => Some(r.to_string()),
            None => match win.reg_read(STORE_KEY, "Repository") {
                Some(RegValue::Sz(r)) if !r.trim().is_empty() => Some(r),
                _ => None,
            },
        };
        let (repository, error) = match configured.map(|r| Repository::parse(&r)) {
            Some(Ok(r)) => (Some(r), None),
            Some(Err(e)) => (None, Some(format!("The repository is not valid: {e}"))),
            None => (None, Some(format!("No repository is set (HKLM\\{STORE_KEY}, Repository)."))),
        };
        Store { repository, trusted: opos_pkg::trusted_keys(&mut win), catalogue: None, error, allow_downgrade: false }
    }

    /// The settings without the catalogue, for work on another thread.
    pub fn settings(&self) -> Store {
        Store { repository: self.repository.clone(), trusted: self.trusted.clone(), catalogue: None, error: None, allow_downgrade: self.allow_downgrade }
    }

    /// Finishes what an interrupted operation left; what it did.
    pub fn recover(&mut self) -> Vec<String> {
        let mut win = Win::default();
        installer(&mut win).recover().unwrap_or_else(|e| vec![format!("recovery failed: {e}")])
    }

    pub fn installed(&self) -> Vec<Installed> {
        let mut win = Win::default();
        installer(&mut win).installed()
    }

    /// Loads the catalogue; Err holds the message.
    pub fn load(&mut self) -> Result<&Catalogue, String> {
        let Some(repo) = self.repository.clone() else { return Err(self.error.clone().unwrap_or_default()) };
        let (mut sock, mut win) = (Winsock, Win::default());
        let mut f = store::fetcher(&repo, &mut sock, &mut win);
        match store::load_catalogue(&mut *f, &self.trusted) {
            Ok((c, _key)) => {
                self.catalogue = Some(c);
                self.error = None;
                Ok(self.catalogue.as_ref().unwrap())
            }
            Err(e) => {
                self.catalogue = None;
                self.error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Downloads, checks and installs `app` (or updates it to it);
    /// `progress` hears (stage, bytes so far, total): stage 0 while
    /// downloading, 1 while installing.
    pub fn install(&mut self, app: &App, progress: &mut dyn FnMut(u8, u64, u64)) -> Result<(), String> {
        let repo = self.repository.clone().ok_or("No repository is set.")?;
        let package = {
            let (mut sock, mut win) = (Winsock, Win::default());
            let mut f = store::fetcher(&repo, &mut sock, &mut win);
            let size = app.size;
            store::download(&mut *f, app, &self.trusted, &mut |n, t| progress(0, n, t.unwrap_or(size)))?
        };
        self.install_package(&package, &repo.to_string(), progress)
    }

    pub fn install_package(&mut self, p: &Package, repository: &str, progress: &mut dyn FnMut(u8, u64, u64)) -> Result<(), String> {
        let mut win = Win::default();
        let mut i = installer(&mut win);
        i.allow_downgrade = self.allow_downgrade;
        i.install(p, repository, &mut |n, t| progress(1, n, t)).map_err(|e| format!("{} {} could not be installed: {e}", p.manifest.display, p.manifest.version))
    }

    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        let mut win = Win::default();
        installer(&mut win).remove(name)
    }
}
