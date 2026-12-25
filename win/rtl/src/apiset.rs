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

/// Contract prefixes (lower case) and their DLLs. Longest prefixes first
/// where they overlap.
const TABLE: &[(&str, &str)] = &[
    ("api-ms-win-crt-", "ucrtbase.dll"),
    ("api-ms-win-core-registry-", "advapi32.dll"),
    ("api-ms-win-security-", "advapi32.dll"),
    ("api-ms-win-eventing-", "advapi32.dll"),
    ("api-ms-win-core-rtlsupport-", "ntdll.dll"),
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
    ("api-ms-win-downlevel-kernel32-", "kernel32.dll"),
    ("api-ms-win-downlevel-advapi32-", "advapi32.dll"),
];

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn contracts_resolve_by_prefix() {
        assert_eq!(resolve("api-ms-win-crt-runtime-l1-1-0.dll"), Some("ucrtbase.dll"));
        assert_eq!(resolve("API-MS-WIN-CRT-STDIO-L1-1-0"), Some("ucrtbase.dll"));
        assert_eq!(resolve("api-ms-win-core-synch-l1-2-0.dll"), Some("kernel32.dll"));
        assert_eq!(resolve("api-ms-win-core-registry-l1-1-0.dll"), Some("advapi32.dll"));
        assert_eq!(resolve("api-ms-win-core-rtlsupport-l1-1-0.dll"), Some("ntdll.dll"));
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
        assert_eq!(resolve("kernel32.dll"), None);
        assert_eq!(resolve("api-ms-win-unknown-l1-1-0.dll"), None);
    }
}
