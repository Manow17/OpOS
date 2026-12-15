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
//! * `clipboard_limits_and_rendering`: the clipboard refuses data past its
//!   limit and formats past their number, renders only for the thread that
//!   has it open, and a thread that ends stops rendering (Phase 6, piece
//!   10e: the Phase 5 review's findings).
//! * `gui_calls_touch_only_their_own`: w32own.exe calls the window
//!   manager's services as a hostile program could (another thread's
//!   clipboard owner, the user atom table, renderings, notifications
//!   without end); see that program.
//! * `sockets_refuse_hostile_arguments`: w32afd.exe calls the AFD control
//!   codes with hostile arguments (Phase 6 piece 5), see that program;
//!   when it has ended no socket is left and nothing stays charged.

use super::TestResult;
use crate::gui::atom::{self, AtomTable};
use crate::gui::clipboard::Clipboard;
use opos_winabi::user as abi;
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

pub fn clipboard_limits_and_rendering() -> TestResult {
    let mut c = Clipboard::new();
    c.limit = 1000;
    let set = |c: &mut Clipboard, format: u32, len: usize| {
        let s = abi::ClipSet { format, kind: abi::CK_DATA, handle: 1, data: 0, len: len as u64 };
        c.set(&s, alloc::vec![0u8; len], 1)
    };
    check!(c.open(7, 0).is_ok());
    // The limit is on everything held; a format set again is replaced.
    check!(set(&mut c, 0x200, 600).is_ok());
    check!(set(&mut c, 0x201, 400).is_ok());
    check!(set(&mut c, 0x202, 1).is_err());
    check!(set(&mut c, 0x201, 401).is_err());
    check!(set(&mut c, 0x201, 300).is_ok());
    check!(set(&mut c, 0x202, 100).is_ok());
    // The number of formats.
    c.limit = usize::MAX;
    let mut refused = None;
    for f in 0..crate::gui::clipboard::MAX_FORMATS as u32 + 5 {
        if set(&mut c, 0x1_0000 + f, 0).is_err() {
            refused = Some(f);
            break;
        }
    }
    check!(refused == Some(crate::gui::clipboard::MAX_FORMATS as u32 - 3));
    let mut c = Clipboard::new();
    check!(c.open(7, 0).is_ok());
    // Rendering: only the thread that has it open; a set meanwhile leaves
    // the sequence number; the thread's end ends its renderings.
    check!(c.begin_render(8).is_err());
    check!(c.begin_render(7).is_ok());
    let before = c.sequence;
    check!(set(&mut c, 0x203, 1).is_ok());
    check!(c.sequence == before);
    c.thread_gone(7);
    check!(c.open(9, 0).is_ok());
    check!(set(&mut c, 0x203, 2).is_ok());
    check!(c.sequence == before.wrapping_add(1));
    // Ending a rendering one never began changes nothing.
    c.end_render(9);
    check!(c.begin_render(9).is_ok());
    c.end_render(5);
    check!(set(&mut c, 0x203, 3).is_ok());
    check!(c.sequence == before.wrapping_add(1));
    c.end_render(9);
    check!(set(&mut c, 0x203, 4).is_ok());
    check!(c.sequence == before.wrapping_add(2));
    Ok(())
}

pub fn gui_calls_touch_only_their_own() -> TestResult {
    let status = super::run_user("w32own.exe", 0, 120_000)?;
    if status != 0 {
        return Err(format!("w32own.exe: {} check(s) failed (status {:#x})", status, status as u32));
    }
    Ok(())
}

pub fn windows_and_messages_from_user_mode() -> TestResult {
    let status = super::run_user("w32msg.exe", 0, 60_000)?;
    check!(status == 0);
    Ok(())
}

pub fn sockets_refuse_hostile_arguments() -> TestResult {
    let (before, charged) = (crate::net::afd::count(), crate::net::afd::charged_pages());
    let status = super::run_user("w32afd.exe", 0, 120_000)?;
    if status != 0 {
        return Err(format!("w32afd.exe: {} check(s) failed (status {:#x})", status, status as u32));
    }
    // The handles close as the process goes, which may be just after its
    // exit status is known.
    let mut tries = 0;
    let (mut after, mut left) = (crate::net::afd::count(), crate::net::afd::charged_pages());
    let mut draining = crate::net::afd::draining();
    while (after != before || left != charged || draining != 0) && tries < 200 {
        crate::sched::sleep_ms(10);
        tries += 1;
        (after, left, draining) = (crate::net::afd::count(), crate::net::afd::charged_pages(), crate::net::afd::draining());
    }
    if after != before || left != charged || draining != 0 {
        return Err(format!("sockets left: {after} (before {before}), pages charged: {left} (before {charged}), bytes of closed sockets unsent: {draining}"));
    }
    Ok(())
}
