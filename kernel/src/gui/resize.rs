//! Changing the screen's size: the calls behind user32's display settings,
//! and what the window manager does when the size has changed (Phase 8
//! piece 23).
//!
//! * **Who changes it.** A program ([`set_mode`]) or the host (virtio-gpu's
//!   display event); both end in `display::set_mode`, which has [`changed`]
//!   called under the window manager's lock.
//! * **What follows here.** The work area is cut to the new screen (the
//!   shell, which keeps its dock's place free, sets it anew), and so is
//!   ClipCursor's rectangle; the cursor stays on the screen; every
//!   top-level window is sent WM_DISPLAYCHANGE, for which nobody waits.
//!   Moving the windows is their own processes' work: user32 does it as it
//!   takes that message.
//! * **A mode for a while** ([`TEMPORARY`], CDS_FULLSCREEN): when the
//!   program that set it ends, the mode before it comes back, unless the
//!   screen has another size by then.

use super::display;
use super::queue::{self, Sent, SentKind};
use super::screen::ScreenMode;
use super::wm::{self, DESKTOP, Wm};
use super::router;
use crate::arch::idt::InterruptFrame;
use crate::mm::uaccess;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::handle::Object;
use crate::sched;
use crate::sync::SpinLock;
use crate::syscall::SysResult;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// `Mode::flags`: the screen's own choice; the size it has now; until the
/// caller ends (`OpSetMode`); the size that comes back when a loan ends.
const PREFERRED: u32 = 1;
const CURRENT: u32 = 2;
pub const TEMPORARY: u32 = 4;
const RETURNS: u32 = 8;

pub const WM_DISPLAYCHANGE: u32 = 0x007E;
const BITS_PER_PIXEL: u64 = 32;
/// `opos_winabi::gui::Mode` in memory.
const MODE_SIZE: usize = 16;

/// A mode a program set for as long as it runs.
#[derive(Clone, Copy)]
struct Loan {
    pid: u64,
    set: ScreenMode,
    before: ScreenMode,
}

struct Loans {
    now: Option<Loan>,
    /// The programs whose end a thread waits for.
    watched: Vec<u64>,
}

static LOANS: SpinLock<Loans> = SpinLock::new(Loans { now: None, watched: Vec::new() });

/// The call's four arguments, which win32u.dll passes in registers.
fn args(f: &InterruptFrame) -> [u64; 4] {
    [f.r10, f.r9, f.rsi, f.rdi]
}

/// `h` must be a display (an owner's or any other).
fn check_display(p: &Process, h: u64) -> Result<(), NtStatus> {
    match p.handles.lock().get(h).ok_or(INVALID_HANDLE)? {
        Object::Display(_) => Ok(()),
        _ => Err(OBJECT_TYPE_MISMATCH),
    }
}

fn same_size(a: ScreenMode, b: ScreenMode) -> bool {
    (a.width, a.height) == (b.width, b.height)
}

/// OpListModes(display, out Mode*, room, out count*).
pub fn list_modes(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let [h, out, room, count] = args(f);
    check_display(p, h)?;
    let now = display::get().ok_or(NO_SUCH_DEVICE)?.screen().mode();
    let modes = display::modes();
    let returns = LOANS.lock().now.filter(|l| same_size(l.set, now)).map(|l| l.before);
    uaccess::write::<u32>(count, modes.len() as u32)?;
    if (room as u32 as usize) < modes.len() {
        return Err(BUFFER_TOO_SMALL);
    }
    let mut bytes = Vec::with_capacity(modes.len() * MODE_SIZE);
    for (i, &m) in modes.iter().enumerate() {
        let flag = |yes: bool, flag: u32| if yes { flag } else { 0 };
        let flags = flag(i == 0, PREFERRED) | flag(same_size(m, now), CURRENT) | flag(returns.is_some_and(|r| same_size(m, r)), RETURNS);
        for v in [m.width, m.height, m.refresh_mhz, flags] {
            bytes.extend(v.to_le_bytes());
        }
    }
    uaccess::copy_to_user(out, &bytes)?;
    Ok(SUCCESS)
}

/// OpSetMode(display, Mode*).
pub fn set_mode(f: &InterruptFrame, p: &Arc<Process>) -> SysResult {
    let [h, mode, ..] = args(f);
    check_display(p, h)?;
    let mut bytes = [0; MODE_SIZE];
    uaccess::copy_from_user(&mut bytes, mode)?;
    let field = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let mode = ScreenMode { width: field(0), height: field(4), refresh_mhz: field(8) };
    set(mode, (field(12) & TEMPORARY != 0).then_some(p))?;
    Ok(SUCCESS)
}

/// Changes the mode, for good or for as long as `lender` runs.
pub fn set(mode: ScreenMode, lender: Option<&Arc<Process>>) -> Result<(), NtStatus> {
    let before = display::get().ok_or(NO_SUCH_DEVICE)?.screen().mode();
    display::set_mode(mode)?;
    let mut loans = LOANS.lock();
    let Some(p) = lender else {
        loans.now = None;
        return Ok(());
    };
    // A loan of a size that is no longer there has nothing to bring back.
    let before = loans.now.filter(|l| same_size(l.set, before)).map_or(before, |l| l.before);
    loans.now = Some(Loan { pid: p.pid, set: mode, before });
    if !loans.watched.contains(&p.pid) {
        loans.watched.push(p.pid);
        drop(loans);
        let p = p.clone();
        sched::spawn("mode loan", move || give_back(&p));
    }
    Ok(())
}

/// Waits for the end of `p`; the mode before its own comes back.
fn give_back(p: &Process) {
    p.exit_waiters.wait_timeout(|| p.has_exited(), None, || false);
    let loan = {
        let mut loans = LOANS.lock();
        loans.watched.retain(|&pid| pid != p.pid);
        loans.now.take_if(|l| l.pid == p.pid)
    };
    let Some(loan) = loan else { return };
    if display::get().is_some_and(|d| same_size(d.screen().mode(), loan.set))
        && let Err(e) = display::set_mode(loan.before)
    {
        kwarn!("Display: going back to {}x{}: {}", loan.before.width, loan.before.height, name(e));
    }
}

/// The screen has another size (`wm::screen_changed` calls it): the work
/// area and the cursor follow, and WM_DISPLAYCHANGE goes out.
pub fn changed(wm: &mut Wm) {
    let (w, h) = wm::screen();
    wm.work_area = wm.work_area.map(|a| [a[0].min(w), a[1].min(h), a[2].min(w), a[3].min(h)]).filter(|a| a[0] < a[2] && a[1] < a[3] && *a != [0, 0, w, h]);
    router::screen_changed(wm);
    let size = u64::from(w as u16) | u64::from(h as u16) << 16;
    for w in wm.children(DESKTOP).into_iter().flatten().filter_map(|&h| wm.get(u64::from(h))) {
        let q = &w.queue;
        let s = Sent::new(w.hwnd, WM_DISPLAYCHANGE, BITS_PER_PIXEL, size, SentKind::Notify, false, None, q.clone(), q.clone());
        // A thread that no longer takes its messages misses this one.
        let _ = queue::send(q, s, None, false, 0);
    }
}
