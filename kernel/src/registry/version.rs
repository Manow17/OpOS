//! What Windows writes about itself when it is installed, for programs that
//! read it instead of asking: the name and numbers of the version that
//! RtlGetVersion gives, and where Windows is.
//!
//! The version belongs to OpOS and not to the hive: at every boot a value
//! that differs is set, so a system installed before gets it too.

use super::{HiveError, REG_SZ, make_key, utf16};
use crate::fs;
use alloc::string::ToString;
use alloc::vec::Vec;
use opos_hive::Hive;
use opos_winabi::peb::{OS_BUILD, OS_MAJOR, OS_MINOR};

/// In HKEY_LOCAL_MACHINE\SOFTWARE.
pub const KEY: &str = "Microsoft\\Windows NT\\CurrentVersion";

const REG_DWORD: u32 = 4;

/// The texts, beside the build number. The edition is the one GetProductInfo
/// gives; CurrentVersion has stayed at 6.3 since Windows 8.1.
const TEXTS: [(&str, &str); 9] = [
    ("SystemRoot", "C:\\Windows"),
    ("ProductName", "Windows 10 Pro"),
    ("CurrentVersion", "6.3"),
    ("CurrentType", "Multiprocessor Free"),
    ("DisplayVersion", "22H2"),
    ("ReleaseId", "2009"),
    ("EditionID", "Professional"),
    ("InstallationType", "Client"),
    ("SoftwareType", "System"),
];

/// Puts the values into the hive of HKEY_LOCAL_MACHINE\SOFTWARE; whether one
/// was missing or another.
pub fn add(h: &mut Hive) -> Result<bool, HiveError> {
    let key = make_key(h, KEY)?;
    let mut changed = false;
    let mut set = |name: &str, kind: u32, data: &[u8]| -> Result<(), HiveError> {
        let name = utf16(name);
        if h.key(key).and_then(|k| k.value(&name)).is_none_or(|v| v.kind != kind || v.data != data) {
            h.set_value(key, &name, kind, data, fs::clock())?;
            changed = true;
        }
        Ok(())
    };
    let sz = |s: &str| -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() };
    for (name, text) in TEXTS {
        set(name, REG_SZ, &sz(text))?;
    }
    for name in ["CurrentBuild", "CurrentBuildNumber"] {
        set(name, REG_SZ, &sz(&OS_BUILD.to_string()))?;
    }
    // UBR, the revision, is 0 as in the versions of OpOS's DLLs.
    for (name, number) in [("CurrentMajorVersionNumber", OS_MAJOR), ("CurrentMinorVersionNumber", OS_MINOR), ("UBR", 0)] {
        set(name, REG_DWORD, &number.to_le_bytes())?;
    }
    Ok(changed)
}
