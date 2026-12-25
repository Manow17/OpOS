//! Game Mode: which program is a game, and who gets less because of it.
//!
//! A program is one while all of this is so:
//!
//! * the window in front is its own, and the chain that shows is of that
//!   window or of one of its own inside it;
//! * the chain's window covers the whole screen, or the user's list says
//!   that the program is always a game;
//! * a picture came within the last [`QUIET_US`];
//! * neither the user's list nor the switch says no.
//!
//! It stays one while the desktop's own windows are in front of it (the
//! launcher, from which Task Manager is started) or Task Manager's, which
//! shows it, and while nobody is, as between those two.
//!
//! The switch is Windows's (`GameBar\AutoGameModeEnabled`, on if missing),
//! the list OpOS's (`OpOS\GameMode\Programs`: the program's path, 1 for
//! always and 0 for never), both of the user, so Settings and any program
//! can change them.
//!
//! What it does: [`crate::sched::favour`] holds back what other programs do
//! in the background, and the compositor and the shell come before every
//! program. What the user starts from the shell may open: it is level with
//! the busiest program until it has used [`OPENS_US`]. [`crate::gpu`] lets the
//! game's jobs go first. A game that is no longer in front is a program in the background
//! itself, for as long as it lives: one that only pretended cannot keep the
//! user from ending it.
//!
//! A thread of its own does the work. Without chains it does not exist,
//! without a game it sleeps, and nothing else asks for more than one atomic
//! ([`newcomer`], when a thread is made, and [`presented`], when a picture
//! shows).

use super::wm::{self, WM, WS_MINIMIZE, WS_VISIBLE, Wm};
use crate::arch::cpu;
use crate::gpu::{chain, pace};
use crate::proc::{self, Process};
use crate::registry::{self, Pick};
use crate::sched::favour::{Favour, LOOK_US, Role};
use crate::sched::{self, SERVICE_PRIORITY, Standing, Thread, WaitQueue};
use crate::sync::SpinLock;
use crate::{audio, time};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use opos_winabi::user::HSHELL_OPOS_FULLSCREEN;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const SWITCH: &str = "\\Registry\\User\\.DEFAULT\\Software\\Microsoft\\GameBar";
const LIST: &str = "\\Registry\\User\\.DEFAULT\\Software\\OpOS\\GameMode\\Programs";
const REG_DWORD: u32 = 4;

/// Without a picture for this long a program is no game any more.
const QUIET_US: u64 = 10_000_000;
/// How soon a program that was found to be no game is looked at again.
const AGAIN_US: u64 = 250_000;
/// How long a program the shell started is new, in FILETIME's units, and how
/// much of the processors' time it may use as such: it is to open over any
/// game, but not to stop one.
const NEW: u64 = 10 * 10_000_000;
const OPENS_US: u64 = 1_000_000;
/// It ends programs, the game too: it is never held back.
const TASK_MANAGER: &str = "C:\\Windows\\System32\\taskmgr.exe";
/// Longest line of parents looked at.
const GENERATIONS: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Game {
    pub pid: u64,
    /// When it began (a FILETIME).
    pub since: u64,
}

/// Who is what, by process, from the last look on.
struct Table {
    game: Option<Game>,
    roles: BTreeMap<u64, Role>,
    /// The role of a process that is not among them, unless its parent is.
    others: Role,
    /// Whose children are the desktop's too (0: nobody's).
    desktop: u64,
}

static TABLE: SpinLock<Table> = SpinLock::new(Table { game: None, roles: BTreeMap::new(), others: Role::Apart, desktop: 0 });
/// Somebody is held back.
static HOLDS: AtomicBool = AtomicBool::new(false);

/// The window in front whose picture showed last, and when (TSC).
static SHOWN: AtomicU64 = AtomicU64::new(0);
static SHOWN_AT: AtomicU64 = AtomicU64::new(0);
/// From when (TSC) on a picture has the thread look for a game.
static LOOK_FROM: AtomicU64 = AtomicU64::new(0);

static WOKEN: AtomicBool = AtomicBool::new(false);
static SLEEPS: WaitQueue = WaitQueue::new();
/// The window the shell was last told covers the screen; above that the
/// window that was the last to register for such messages.
static COVERS: AtomicU64 = AtomicU64::new(0);

/// The program in Game Mode.
pub fn game() -> Option<Game> {
    TABLE.lock().game
}

/// Whether the process belongs to the game: it, or one it started.
pub fn plays(pid: u64) -> bool {
    HOLDS.load(Ordering::Acquire) && {
        let t = TABLE.lock();
        t.game.is_some() && t.roles.get(&pid) == Some(&Role::Apart)
    }
}

/// What the process is to the game, if it is held back or served (for the
/// self-tests).
pub fn role(pid: u64) -> Option<Role> {
    TABLE.lock().roles.get(&pid).copied()
}

/// Starts the thread, with the first chain.
pub fn start() {
    sched::spawn_with("gamemode", SERVICE_PRIORITY, None, run);
}

/// Another picture of `window`'s chain shows.
pub fn presented(wm: &Wm, window: u64) {
    let leads = |window: u64| own_root(wm, window).is_some_and(|r| leading(wm).any(|w| w.hwnd == r.hwnd));
    if !leads(window) {
        return;
    }
    let now = cpu::rdtsc();
    // A small picture beside one that covers the screen does not count: the
    // game is found by the large one, whichever came last.
    let whole = |window: u64| wm.get(window).is_some_and(|w| wm.visible(w.hwnd) && covers(wm.screen_rects(w).1, wm::screen()));
    let before = SHOWN.load(Ordering::Relaxed);
    let stays = before != window && !is_quiet(now) && leads(before) && whole(before) && !whole(window);
    if !stays {
        SHOWN.store(window, Ordering::Relaxed);
        SHOWN_AT.store(now, Ordering::Release);
    }
    if now >= LOOK_FROM.load(Ordering::Relaxed) {
        LOOK_FROM.store(u64::MAX, Ordering::Relaxed);
        WOKEN.store(true, Ordering::Release);
        SLEEPS.wake_all();
    }
}

/// `t` is about to join `p`, whose threads are locked: it is held back from
/// the start where the others are, until a look has seen what it does.
pub fn newcomer(p: &Process, t: &Thread) {
    if !HOLDS.load(Ordering::Acquire) {
        return;
    }
    let manager = is_task_manager(p);
    // (Under the lock, so that nobody is held back after the end.)
    let table = TABLE.lock();
    let served = manager || is_desktop(p, table.desktop);
    let role = table.roles.get(&p.pid).copied().unwrap_or_else(|| match table.roles.get(&p.parent) {
        Some(Role::Served) => Role::Opening,
        // (Or one that starts itself again and again would open for ever.)
        Some(Role::Opening) => Role::Background,
        other => other.copied().unwrap_or(table.others),
    });
    match role {
        _ if served => sched::set_standing(t, Standing::Lifted),
        Role::Apart => {}
        Role::Served => sched::set_standing(t, Standing::Lifted),
        Role::Opening => sched::set_standing(t, Standing::Opening),
        // (It may be the one that feeds the sound.)
        Role::Sounding => sched::set_standing(t, Standing::Light),
        Role::Background => sched::set_standing(t, Standing::Lowered),
    }
}

// --------------------------------------------------- what is a game? ----

/// The window in front and, if it is a dialog, the windows of the same
/// program that it belongs to.
fn leading(wm: &Wm) -> impl Iterator<Item = &wm::Window> {
    let front = wm.get(u64::from(wm.foreground));
    let owner = |w: &&wm::Window| wm.get(u64::from(w.owner)).filter(|o| o.pid == w.pid);
    core::iter::successors(front, move |w| owner(w)).take(GENERATIONS)
}

/// The top-level window that `window` is or is in, if one program has both:
/// what another puts into a program's window makes neither a game.
fn own_root(wm: &Wm, window: u64) -> Option<&wm::Window> {
    let w = wm.get(window)?;
    wm.get(u64::from(wm.root(w.hwnd))).filter(|r| r.pid == w.pid)
}

/// No picture came for long.
fn is_quiet(now: u64) -> bool {
    now.saturating_sub(SHOWN_AT.load(Ordering::Acquire)) > time::us_to_ticks(QUIET_US)
}

/// The process of the window that shows pictures in front, and whether it
/// covers the screen.
fn in_front(now: u64) -> Option<(u64, bool)> {
    let watched = game().is_some() && looked_at();
    if watched {
        // It need not show anything now, nor at once when it is back.
        SHOWN_AT.fetch_max(now, Ordering::Release);
    } else if is_quiet(now) {
        return None;
    }
    let screen = wm::screen();
    let m = WM.lock();
    let w = m.get(SHOWN.load(Ordering::Relaxed))?;
    let top = own_root(&m, SHOWN.load(Ordering::Relaxed))?;
    if !leading(&m).any(|l| l.hwnd == top.hwnd) && !(watched && game().is_some_and(|g| g.pid == w.pid)) {
        return None;
    }
    if w.chains.shown == 0 || top.style & WS_VISIBLE == 0 || top.style & WS_MINIMIZE != 0 {
        return None;
    }
    Some((w.pid, covers(m.screen_rects(w).1, screen)))
}

/// The desktop, Task Manager or nobody is in front: the user looks at what is
/// there, the game among it, and has not gone to another program.
fn looked_at() -> bool {
    let front = {
        let m = WM.lock();
        let Some(w) = m.get(u64::from(m.foreground)) else { return true };
        w.pid
    };
    proc::find(front).is_some_and(|p| is_task_manager(&p) || is_desktop(&p, chain::looker()))
}

fn is_task_manager(p: &Process) -> bool {
    p.image_path().eq_ignore_ascii_case(TASK_MANAGER)
}

/// A DWORD of the user's.
fn dword(key: &str, name: &str) -> Option<u32> {
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let key = registry::open(None, &wide(key), None, registry::KEY_READ).ok()?.0;
    let read = |v: &opos_hive::Value| <[u8; 4]>::try_from(&v.data[..]).ok().filter(|_| v.kind == REG_DWORD);
    registry::with_value(&key, Pick::Name(&wide(name)), read).ok().flatten().map(u32::from_le_bytes)
}

fn switched_on() -> bool {
    dword(SWITCH, "AutoGameModeEnabled") != Some(0)
}

/// The desktop is no game, whatever it shows. (0: nobody has the display.)
fn is_desktop(p: &Process, owner: u64) -> bool {
    owner != 0 && (p.pid == owner || p.parent == owner)
}

/// The process that is a game now.
fn find() -> Option<u64> {
    let (pid, covers) = in_front(cpu::rdtsc())?;
    let p = proc::find(pid).filter(|p| !is_desktop(p, chain::looker()))?;
    let wish = dword(LIST, &p.image_path());
    (switched_on() && wish.map_or(covers, |w| w != 0)).then_some(pid)
}

/// Tells the shell when the window in front (or the one that a dialog in
/// front belongs to), of any program but the shell
/// itself, comes to cover the screen or does so no more: its dock, which
/// lies above all windows, goes away meanwhile. (The compositor's reading of
/// the scene calls this, so a window that grows is seen too.)
pub fn full_screen(wm: &Wm) {
    let screen = wm::screen();
    let shells = |pid: u64| wm.shell_hooks.iter().any(|&k| wm.get(u64::from(k)).is_some_and(|w| w.pid == pid));
    let front = leading(wm).find(|w| {
        let shows = w.parent == wm::DESKTOP && w.style & WS_VISIBLE != 0 && w.style & WS_MINIMIZE == 0;
        shows && covers(w.window, screen) && !shells(w.pid)
    });
    let now = front.map_or(0, |w| w.hwnd);
    // (A shell that has just come knows of none yet.)
    let hook = wm.shell_hooks.last().map_or(0, |&h| u64::from(h));
    let told = hook << 32 | u64::from(now);
    let before = COVERS.swap(told, Ordering::Relaxed);
    if before != told && (before as u32, now) != (0, 0) {
        wm.shell_post(HSHELL_OPOS_FULLSCREEN, now);
    }
}

fn covers([l, t, r, b]: wm::Rect, (width, height): (i32, i32)) -> bool {
    l <= 0 && t <= 0 && r >= width && b >= height
}

// -------------------------------------------------------- who is what ----

/// What the processes are while `game` plays, or while games that `left` the
/// front are held back.
fn roles(game: Option<u64>, left: &[u64]) -> (BTreeMap<u64, Role>, Role) {
    let all = proc::processes();
    let parents: BTreeMap<u64, u64> = all.iter().map(|p| (p.pid, p.parent)).collect();
    let descends = |pid: u64, from: u64| {
        let line = core::iter::successors(Some(pid), |p| parents.get(p).copied());
        line.take(GENERATIONS).any(|p| p == from)
    };
    if game.is_none() {
        let front = {
            let m = WM.lock();
            m.get(u64::from(m.foreground)).map(|w| w.pid)
        };
        // (Nor the program in front, if a game started it, and what that
        // started.)
        let ahead = |pid: u64, l: u64| front.is_some_and(|f| descends(f, l) && descends(pid, f));
        let held = |p: &&Arc<Process>| !is_task_manager(p) && left.iter().any(|&l| descends(p.pid, l) && !ahead(p.pid, l));
        return (all.iter().filter(held).map(|p| (p.pid, Role::Background)).collect(), Role::Apart);
    }
    let owner = chain::looker();
    let mixer = audio::started().map(|p| p.pid);
    let sounding = audio::sounding();
    let now = time::now_filetime();
    let role = |p: &Arc<Process>| {
        if is_task_manager(p) {
            return Role::Served; // even if the game started it
        }
        if game.is_some_and(|g| descends(p.pid, g)) || Some(p.pid) == mixer {
            return Role::Apart;
        }
        let started_by_shell = owner != 0 && parents.get(&p.parent) == Some(&owner);
        let new = started_by_shell && now.saturating_sub(p.created) < NEW;
        if is_desktop(p, owner) {
            Role::Served
        } else if new && opens(p) {
            Role::Opening
        } else if sounding.contains(&(p.pid as u32)) {
            Role::Sounding
        } else {
            Role::Background
        }
    };
    (all.iter().map(|p| (p.pid, role(p))).collect(), Role::Background)
}

/// Whether a new program has not used up what it may use to open.
fn opens(p: &Process) -> bool {
    let used = p.times();
    used.kernel + used.user < time::us_to_ticks(OPENS_US)
}

// --------------------------------------------------------- the thread ----

fn run() {
    let mut favour = Favour::new();
    // Games that are no longer in front.
    let mut left: Vec<u64> = Vec::new();
    loop {
        let next = HOLDS.load(Ordering::Relaxed).then(|| cpu::rdtsc() + time::us_to_ticks(LOOK_US));
        SLEEPS.wait_timeout(|| WOKEN.swap(false, Ordering::AcqRel), next, || false);
        let before = game();
        let now = find();
        if let Some(b) = before.filter(|b| Some(b.pid) != now) {
            left.push(b.pid);
        }
        let on = switched_on();
        left.retain(|&l| on && Some(l) != now && proc::find(l).is_some_and(|p| dword(LIST, &p.image_path()) != Some(0)));
        look(&mut favour, now, &left);
        let again = if now.is_some() { u64::MAX } else { cpu::rdtsc() + time::us_to_ticks(AGAIN_US) };
        LOOK_FROM.store(again, Ordering::Relaxed);
    }
}

fn look(favour: &mut Favour, now: Option<u64>, left: &[u64]) {
    let holds = now.is_some() || !left.is_empty();
    let (roles, others) = if holds { roles(now, left) } else { (BTreeMap::new(), Role::Apart) };
    let changed = {
        let mut t = TABLE.lock();
        let before = t.game;
        if before.map(|g| g.pid) != now {
            t.game = now.map(|pid| Game { pid, since: time::now_filetime() });
        }
        (t.roles, t.others, t.desktop) = (roles.clone(), others, if now.is_some() { chain::looker() } else { 0 });
        HOLDS.store(holds, Ordering::Release);
        before != t.game
    };
    if changed {
        match now.and_then(proc::find) {
            Some(p) => kprintln!("game mode: {} ({})", p.name, p.pid),
            None => kprintln!("game mode: over"),
        }
    }
    if changed || now.is_some() {
        pace::refresh(); // (the game may have started another process)
    }
    if !holds {
        favour.end();
        return;
    }
    favour.look(|t| {
        let Some(u) = t.user.as_ref() else { return (Role::Apart, 0) };
        (roles.get(&u.process.pid).copied().unwrap_or(others), u.process.pid)
    });
}
