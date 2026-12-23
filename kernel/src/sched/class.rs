//! Windows's priority classes and levels: which priority a thread has.
//!
//! A process has a class, which gives its base priority; a thread has a
//! level, which is added to that. As measured on Windows 11:
//!
//! | class | base | -15 | -2 | -1 | 0 | 1 | 2 | 15 |
//! |---|---|---|---|---|---|---|---|---|
//! | IDLE | 4 | 1 | 2 | 3 | 4 | 5 | 6 | 15 |
//! | BELOW_NORMAL | 6 | 1 | 4 | 5 | 6 | 7 | 8 | 15 |
//! | NORMAL | 8 | 1 | 6 | 7 | 8 | 9 | 10 | 15 |
//! | ABOVE_NORMAL | 10 | 1 | 8 | 9 | 10 | 11 | 12 | 15 |
//! | HIGH | 13 | 1 | 11 | 12 | 13 | 14 | 15 | 15 |
//!
//! A thread keeps its level when the class changes. REALTIME (16 to 31)
//! needs a privilege that no program has here: SetPriorityClass gives such
//! a process HIGH instead, on Windows too.

/// PROCESS_PRIORITY_CLASS's numbers, NtSetInformationProcess's. (0 is a
/// class too, with NORMAL's priorities.)
pub const IDLE: u8 = 1;
pub const NORMAL: u8 = 2;
pub const HIGH: u8 = 3;
pub const REALTIME: u8 = 4;
pub const BELOW_NORMAL: u8 = 5;
pub const ABOVE_NORMAL: u8 = 6;

/// THREAD_PRIORITY_TIME_CRITICAL: priority 15, whatever the class. Its
/// negative, THREAD_PRIORITY_IDLE, is priority 1.
pub const SATURATED: i32 = 15;

/// The priority of a thread at `level` in a process of `class`.
pub fn base_priority(class: u8, level: i32) -> u8 {
    let base = match class {
        IDLE => 4,
        BELOW_NORMAL => 6,
        ABOVE_NORMAL => 10,
        HIGH | REALTIME => 13,
        _ => 8,
    };
    at_level(base, level)
}

/// The priority of a thread at `level` in a process whose base is `base`:
/// always 1 to 15.
pub fn at_level(base: u8, level: i32) -> u8 {
    if level >= SATURATED {
        15
    } else if level <= -SATURATED {
        1
    } else {
        (i32::from(base) + level).clamp(1, 15) as u8
    }
}

/// The class a child gets when CreateProcess names none: that of an IDLE
/// or BELOW_NORMAL parent, else NORMAL.
pub fn inherited(parent: u8) -> u8 {
    match parent {
        IDLE | BELOW_NORMAL => parent,
        _ => NORMAL,
    }
}
