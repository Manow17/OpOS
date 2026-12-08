//! Self-tests of the window manager (Phase 5, piece 3).
//!
//! * `atom_tables_count_and_compare`: the atom tables behind class names,
//!   registered messages and property names: numbering from 0xC000, names
//!   compared without case and kept as first spelled, references, integer
//!   atoms ("#123"), the longest name.
//! * `windows_and_messages_from_user_mode`: w32msg.exe (win/samples) makes
//!   windows and sends and posts messages within a thread and between two;
//!   it checks the results and prints what each costs (an OPOS-METRIC
//!   line). The behaviour itself is compared with Windows by the C tests
//!   (win/tests/c/wnd*.c and msg*.c).

use super::TestResult;
use crate::gui::atom::{self, AtomTable};
use alloc::format;
use alloc::vec::Vec;

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(format!("check failed: {}", stringify!($cond)));
        }
    };
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub fn atom_tables_count_and_compare() -> TestResult {
    let mut t = AtomTable::new();
    let a = t.add(&w("Button")).map_err(|e| format!("add: {e:#x}"))?;
    check!(a == atom::FIRST);
    check!(t.add(&w("BUTTON")) == Ok(a));
    check!(t.find(&w("button")) == Some(a));
    check!(t.name(a) == Some(&w("Button")[..]));
    let b = t.add(&w("Edit")).map_err(|e| format!("add: {e:#x}"))?;
    check!(b == atom::FIRST + 1);
    // Two references to "Button": it survives one delete.
    check!(t.delete(a));
    check!(t.find(&w("Button")) == Some(a));
    check!(t.delete(a));
    check!(t.find(&w("Button")).is_none());
    check!(!t.delete(a));
    // The free number is used again.
    check!(t.add(&w("Static")) == Ok(a));
    // Integer atoms need no entry.
    check!(t.add(&w("#123")) == Ok(123));
    check!(t.find(&w("#123")) == Some(123));
    check!(t.delete(123));
    // Latin-1 letters compare without case too.
    let e = t.add(&w("\u{e9}t\u{e9}")).map_err(|e| format!("add: {e:#x}"))?;
    check!(t.find(&w("\u{c9}T\u{c9}")) == Some(e));
    check!(t.add(&[]).is_err());
    check!(t.add(&[u16::from(b'x'); atom::MAX_NAME]).is_ok());
    check!(t.add(&[u16::from(b'y'); atom::MAX_NAME + 1]).is_err());
    Ok(())
}

pub fn windows_and_messages_from_user_mode() -> TestResult {
    let status = super::run_user("w32msg.exe", 0, 60_000)?;
    check!(status == 0);
    Ok(())
}
