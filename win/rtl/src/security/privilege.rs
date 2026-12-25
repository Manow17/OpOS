//! The privileges: their names, numbers and which ones the user has.

/// The first privilege's number; the numbers go on from there.
pub const FIRST: u32 = 2;

/// The names without "Se" and "Privilege", from number 2 on.
const NAMES: [&str; 35] = [
    "CreateToken",
    "AssignPrimaryToken",
    "LockMemory",
    "IncreaseQuota",
    "MachineAccount",
    "Tcb",
    "Security",
    "TakeOwnership",
    "LoadDriver",
    "SystemProfile",
    "Systemtime",
    "ProfileSingleProcess",
    "IncreaseBasePriority",
    "CreatePagefile",
    "CreatePermanent",
    "Backup",
    "Restore",
    "Shutdown",
    "Debug",
    "Audit",
    "SystemEnvironment",
    "ChangeNotify",
    "RemoteShutdown",
    "Undock",
    "SyncAgent",
    "EnableDelegation",
    "ManageVolume",
    "Impersonate",
    "CreateGlobal",
    "TrustedCredManAccess",
    "Relabel",
    "IncreaseWorkingSet",
    "TimeZone",
    "CreateSymbolicLink",
    "DelegateSessionUserImpersonate",
];

/// A set of privileges, a bit for each number.
pub type Set = u64;

const fn set(numbers: &[u32]) -> Set {
    let (mut set, mut i) = (0, 0);
    while i < numbers.len() {
        set |= 1 << numbers[i];
        i += 1;
    }
    set
}

/// What Windows gives an administrator, and what of it is on.
pub const HELD: Set = set(&[5, 8, 9, 10, 11, 12, 13, 14, 15, 17, 18, 19, 20, 22, 23, 24, 25, 28, 29, 30, 33, 34, 35, 36]);
pub const DEFAULT: Set = set(&[23, 29, 30]);

/// The numbers in a set.
pub fn numbers(set: Set) -> impl Iterator<Item = u32> {
    (0..Set::BITS).filter(move |n| set & 1 << n != 0)
}

/// The name in the middle of "Se...Privilege".
pub fn name(number: u32) -> Option<&'static str> {
    NAMES.get(number.checked_sub(FIRST)? as usize).copied()
}

/// The number of `Se...Privilege`, in capitals or not.
pub fn number(name: &str) -> Option<u32> {
    let is = |middle: &str| {
        let parts = [(0, "Se"), (2, middle), (2 + middle.len(), "Privilege")];
        name.len() == middle.len() + 11 && parts.iter().all(|(at, part)| name.get(*at..at + part.len()).is_some_and(|n| n.eq_ignore_ascii_case(part)))
    };
    NAMES.iter().position(|n| is(n)).map(|i| i as u32 + FIRST)
}
