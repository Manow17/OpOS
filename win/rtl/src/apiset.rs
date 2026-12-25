//! API set names to the DLLs that implement them.
//!
//! Programs import from virtual DLL names such as
//! `api-ms-win-crt-runtime-l1-1-0.dll` or `api-ms-win-core-synch-l1-2-0.dll`.
//! Windows resolves them with a schema; OpOS's loader uses this table. A
//! name matches a prefix up to its version suffix (`-lN-N-N`), so every
//! version of a contract goes to the same DLL.

/// The DLL (lower case, with extension) that implements API set `name`, or
/// None if `name` is not an API set name or is unknown. `name` may carry
/// an extension and any case.
pub fn resolve(name: &str) -> Option<&'static str> {
    let lower = |b: u8| b.to_ascii_lowercase();
    let n = name.as_bytes();
    let starts = |p: &str| n.len() >= p.len() && n.iter().zip(p.bytes()).all(|(&a, b)| lower(a) == b);
    if !(starts("api-") || starts("ext-")) {
        return None;
    }
    TABLE.iter().find(|(prefix, _)| starts(prefix)).map(|&(_, dll)| dll)
}

/// The highest level of a contract that programs find here (`-l2-1-0`).
const LEVEL: u32 = 2;

/// Whether a program that asks for API set `name` before it calls into it
/// (IsApiSetImplemented) may do so: a complete name, extension or not, of a
/// contract in the table.
pub fn implemented(name: &str) -> bool {
    let contract = match name.len().checked_sub(4).and_then(|at| name.split_at_checked(at)) {
        Some((stem, end)) if end.eq_ignore_ascii_case(".dll") => stem,
        _ => name,
    };
    let mut parts = contract.rsplit('-');
    let (Some(patch), Some(minor), Some(level)) = (parts.next(), parts.next(), parts.next()) else { return false };
    let number = |s: &str| s.parse::<u32>().ok();
    let level = level.strip_prefix(['l', 'L']).and_then(number);
    level.is_some_and(|l| l <= LEVEL) && number(minor).is_some_and(|m| m <= 9) && number(patch).is_some() && resolve(contract).is_some()
}

/// Contract prefixes (lower case) and their DLLs. Longest prefixes first
/// where they overlap.
const TABLE: &[(&str, &str)] = &[
    ("api-ms-win-crt-", "ucrtbase.dll"),
    ("api-ms-win-core-registry-", "advapi32.dll"),
    ("api-ms-win-security-", "advapi32.dll"),
    ("api-ms-win-eventing-", "advapi32.dll"),
    ("api-ms-win-core-rtlsupport-", "ntdll.dll"),
    // (Its second level is kernel32's.)
    ("api-ms-win-core-apiquery-l1-", "ntdll.dll"),
    // Windows implements these in kernelbase.dll; here version.dll does.
    ("api-ms-win-core-version-", "version.dll"),
    // Windows implements these in combase.dll; here ole32.dll does.
    ("api-ms-win-core-com-", "ole32.dll"),
    // Windows implements these in combase.dll; here ole32.dll does.
    ("api-ms-win-core-winrt-", "ole32.dll"),
    ("api-ms-win-core-", "kernel32.dll"),
    ("api-ms-win-shcore-", "shcore.dll"),
    // misc, mme, time, playsound, joystick.
    ("api-ms-win-mm-", "winmm.dll"),
    ("api-ms-win-gaming-expandedresources-", "gamemode.dll"),
    ("api-ms-win-power-", "powrprof.dll"),
    // Windows implements these in sechost.dll; here advapi32.dll does.
    ("api-ms-win-service-", "advapi32.dll"),
    // Windows implements these in kernel.appcore.dll; here kernel32.dll does.
    ("api-ms-win-appmodel-runtime-l1-", "kernel32.dll"),
    ("api-ms-win-devices-config-", "cfgmgr32.dll"),
    ("api-ms-win-ntuser-rectangle-", "user32.dll"),
    ("api-ms-win-ntuser-sysparams-", "user32.dll"),
    ("api-ms-win-rtcore-ntuser-", "user32.dll"),
    ("ext-ms-win-rtcore-ntuser-", "user32.dll"),
    ("ext-ms-win-ntuser-windowclass-", "user32.dll"),
    ("ext-ms-win-uiacore-", "uiautomationcore.dll"),
    ("api-ms-win-shell-namespace-", "shell32.dll"),
    ("api-ms-win-shell-shellfolders-", "shell32.dll"),
    ("api-ms-win-downlevel-kernel32-", "kernel32.dll"),
    ("api-ms-win-downlevel-advapi32-", "advapi32.dll"),
    // Windows implements these in combase, kernelbase, shcore and
    // windows.storage.
    ("api-ms-win-downlevel-ole32-", "ole32.dll"),
    ("api-ms-win-downlevel-shlwapi-", "shlwapi.dll"),
    ("api-ms-win-downlevel-shell32-", "shell32.dll"),
];

#[cfg(test)]
mod tests {
    use super::{implemented, resolve};

    #[test]
    fn contracts_resolve_by_prefix() {
        assert_eq!(resolve("api-ms-win-crt-runtime-l1-1-0.dll"), Some("ucrtbase.dll"));
        assert_eq!(resolve("API-MS-WIN-CRT-STDIO-L1-1-0"), Some("ucrtbase.dll"));
        assert_eq!(resolve("api-ms-win-core-synch-l1-2-0.dll"), Some("kernel32.dll"));
        assert_eq!(resolve("api-ms-win-core-registry-l1-1-0.dll"), Some("advapi32.dll"));
        assert_eq!(resolve("api-ms-win-core-rtlsupport-l1-1-0.dll"), Some("ntdll.dll"));
        assert_eq!(resolve("api-ms-win-core-apiquery-l1-1-0.dll"), Some("ntdll.dll"));
        assert_eq!(resolve("api-ms-win-core-apiquery-l2-1-0.dll"), Some("kernel32.dll"));
        assert_eq!(resolve("api-ms-win-core-version-l1-1-0.dll"), Some("version.dll"));
        assert_eq!(resolve("api-ms-win-core-version-private-l1-1-1.dll"), Some("version.dll"));
        assert_eq!(resolve("api-ms-win-core-com-l1-1-0.dll"), Some("ole32.dll"));
        assert_eq!(resolve("api-ms-win-core-com-midlproxystub-l1-1-0.dll"), Some("ole32.dll"));
        assert_eq!(resolve("api-ms-win-core-comm-l1-1-0.dll"), Some("kernel32.dll"));
        for contract in ["misc", "mme", "time", "playsound", "joystick"] {
            assert_eq!(resolve(&format!("api-ms-win-mm-{contract}-l1-1-0.dll")), Some("winmm.dll"));
        }
        assert_eq!(resolve("api-ms-win-core-winrt-string-l1-1-0.dll"), Some("ole32.dll"));
        assert_eq!(resolve("api-ms-win-shcore-scaling-l1-1-1.dll"), Some("shcore.dll"));
        assert_eq!(resolve("api-ms-win-power-base-l1-1-0.dll"), Some("powrprof.dll"));
        assert_eq!(resolve("api-ms-win-power-setting-l1-1-0.dll"), Some("powrprof.dll"));
        assert_eq!(resolve("api-ms-win-service-management-l2-1-0.dll"), Some("advapi32.dll"));
        assert_eq!(resolve("api-ms-win-appmodel-runtime-l1-1-0.dll"), Some("kernel32.dll"));
        assert_eq!(resolve("api-ms-win-appmodel-runtime-internal-l1-1-0.dll"), None);
        assert_eq!(resolve("api-ms-win-ntuser-sysparams-l1-1-0.dll"), Some("user32.dll"));
        assert_eq!(resolve("ext-ms-win-ntuser-window-l1-1-0.dll"), None);
        assert_eq!(resolve("kernel32.dll"), None);
        assert_eq!(resolve("api-ms-win-unknown-l1-1-0.dll"), None);
    }

    #[test]
    fn asked_for_by_a_complete_name() {
        for name in ["api-ms-win-core-file-l1-1-0", "api-ms-win-core-file-l1-1-0.dll", "API-MS-WIN-CORE-FILE-L1-1-0", "api-ms-win-core-winrt-l1-1-0"] {
            assert!(implemented(name), "{name}");
        }
        for name in ["api-ms-win-core-file-l9-9-9", "api-ms-win-none-l1-1-0", "ext-ms-win-none-l1-1-0", "kernel32", "kernel32.dll", "", "api-ms-win-core-file-l1-1", "api-ms-win-core-file-"] {
            assert!(!implemented(name), "{name}");
        }
    }
}
