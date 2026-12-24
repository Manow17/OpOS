//! The raw input thread: the one reader of the raw input queue that
//! matters (Windows's RIT). It takes the drivers' events and the events
//! programs make with SendInput in order, keeps the cursor and the
//! keyboard's state, and posts each event as an input message to the
//! thread that should get it.
//!
//! * **Keys** are turned from set 1 scan codes into virtual keys (the US
//!   layout, `opos_winabi::kbd`), change the asynchronous key state
//!   (GetAsyncKeyState) and go to the foreground thread: to its focus
//!   window as WM_KEYDOWN/WM_KEYUP, or WM_SYSKEYDOWN/WM_SYSKEYUP while Alt
//!   is held without Ctrl and for F10; with no focus window, to its active
//!   window as WM_SYS* messages. lParam carries the repeat count (1), the
//!   scan code, the extended bit (E0), the context bit (Alt held), the
//!   previous state and the transition, as on Windows.
//! * **The pointer** moves one pixel per count for relative devices
//!   (Windows's default speed without "enhance pointer precision"; there
//!   is no acceleration curve), absolute positions (0-65535) scale to the
//!   screen as Windows scales them (`v * size >> 16`), and the hot spot
//!   stays on the screen, or in the rectangle ClipCursor set. A move, each
//!   button transition and the wheel become a mouse message for the window that has captured the mouse,
//!   else for the window under the cursor ([`Wm::window_at`]). The
//!   receiving thread's user32 hit-tests it (WM_NCHITTEST), activates on a
//!   click (WM_MOUSEACTIVATE), sets the cursor (WM_SETCURSOR) and turns it
//!   into a client or non-client message when it takes it: the kernel
//!   never calls into user mode.
//! * **Mouse tracking** (TrackMouseEvent): a window that asked is told
//!   when the cursor leaves it (WM_MOUSELEAVE, WM_NCMOUSELEAVE) or rests
//!   on it for the hover time (WM_MOUSEHOVER, from its thread's queue).
//! * **Raw input** (`super::rawinput`): programs that registered for it
//!   get each event as the device reported it, whatever becomes of the
//!   cursor, before the key or mouse message made of it.
//! * **The cursor's shape** is that of the thread whose window the pointer
//!   is over (or that captured the mouse): each thread has the shape it
//!   set last and a show count, so no other program can show a cursor that
//!   the program under it hid.
//! * **The compositor** waits for the cursor's serial to move
//!   (`OpReadCursor`) and draws the cursor where this thread put it; it
//!   no longer reads the raw queue itself.
//! * **Hot keys** (RegisterHotKey): a key going down with exactly the
//!   modifiers of a hot key posts WM_HOTKEY to its window (or thread)
//!   instead of reaching the foreground thread; its release still does.
//!   A hot key of the Win key alone (no modifiers) fires when the Win key
//!   goes up with no other key pressed since it went down (the shell's
//!   launcher; OpOS's own rule).
//!
//! The state lives in the window manager's table (`Wm::input`, under its
//! lock), so that routing sees windows, capture and focus as one
//! consistent picture.

use super::input::{self, Reader};
use super::queue::{self, Input, Queue};
use super::rawinput::{self, Legacy};
use super::wm::{self, WM, Wm};
use crate::sched::{WaitQueue, WaitResult};
use crate::sync::SpinLock;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use opos_winabi::gui::{self as gabi, CursorInfo, InputEvent};
use opos_winabi::rawinput::{CURSOR_SHOWING, USAGE_KEYBOARD, USAGE_MOUSE};
use opos_winabi::user as abi;

use opos_winabi::kbd::{
    VK_CONTROL, VK_F10, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_MBUTTON, VK_MENU, VK_NUMLOCK, VK_PACKET, VK_PAUSE, VK_RBUTTON,
    VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_SHIFT, VK_TAB, VK_XBUTTON1, VK_XBUTTON2, generic, numpad, sided, vk_of,
};

// Messages.
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
pub const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_XBUTTONUP: u32 = 0x020C;
const WM_MOUSEHWHEEL: u32 = 0x020E;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const VK_LWIN: u8 = 0x5B;
const VK_RWIN: u8 = 0x5C;

// MK_* bits of mouse messages' wParam.
const MK_LBUTTON: u32 = 0x01;
const MK_RBUTTON: u32 = 0x02;
const MK_SHIFT: u32 = 0x04;
const MK_CONTROL: u32 = 0x08;
const MK_MBUTTON: u32 = 0x10;
const MK_XBUTTON1: u32 = 0x20;
const MK_XBUTTON2: u32 = 0x40;

/// The size of the rectangle the cursor must stay in to hover
/// (SM_CXMOUSEHOVER).
pub const HOVER_SIZE: i32 = 4;

/// Kernel-made pointer events (SetCursorPos): a mouse move for the
/// window under the cursor where it is now (it was put there when the call
/// was made).
const MOUSE_SYNTHETIC: u16 = 0x1000;

// ChildWindowFromPointEx's CWP_* flags.
const CWP_SKIPINVISIBLE: u32 = 1;
const CWP_SKIPDISABLED: u32 = 2;
const CWP_SKIPTRANSPARENT: u32 = 4;
const WS_EX_TRANSPARENT: u32 = 0x20;

/// Key `vk` went down or up in key state `keys` (bit 0x80 down, bit 1
/// toggled each time it goes down); a sided key also changes its generic
/// key, and a generic one (from SendInput) stands for its left key.
pub fn update_keys(keys: &mut [u8; 256], vk: u8, down: bool) {
    let set = |keys: &mut [u8; 256], v: u8, down: bool| {
        let k = &mut keys[usize::from(v)];
        if down {
            if *k & 0x80 == 0 {
                *k ^= 1;
            }
            *k |= 0x80;
        } else {
            *k &= !0x80;
        }
    };
    let vk = match vk {
        VK_SHIFT => VK_LSHIFT,
        VK_CONTROL => VK_LCONTROL,
        VK_MENU => VK_LMENU,
        v => v,
    };
    set(keys, vk, down);
    let g = generic(vk);
    if g != vk {
        let (l, r) = match g {
            VK_SHIFT => (VK_LSHIFT, VK_RSHIFT),
            VK_CONTROL => (VK_LCONTROL, VK_RCONTROL),
            _ => (VK_LMENU, VK_RMENU),
        };
        let held = (keys[usize::from(l)] | keys[usize::from(r)]) & 0x80 != 0;
        set(keys, g, held);
    }
}

/// The lParam of a key message.
pub fn key_lparam(scan: u8, ext: bool, alt: bool, prev: bool, up: bool) -> u64 {
    1 | u64::from(scan) << 16 | u64::from(ext) << 24 | u64::from(alt) << 29 | u64::from(prev) << 30 | u64::from(up) << 31
}

/// A window that asked to be told when the cursor leaves it.
pub struct Track {
    pub queue: Arc<Queue>,
    pub tid: u64,
    pub hwnd: u32,
    /// `abi::TME_LEAVE`, `TME_HOVER`, `TME_NONCLIENT`.
    pub flags: u32,
}

/// What ClipCursor asked for.
#[derive(Clone, Copy)]
struct Clip {
    /// On the screen, perhaps empty.
    rect: wm::Rect,
    /// The thread that was in front then ([`set_front`]).
    front: u64,
}

/// The raw input thread's state.
pub struct State {
    pub x: i32,
    pub y: i32,
    /// `gabi::BUTTON_*` held.
    buttons: u32,
    /// Asynchronous key state: bit 0x80 down, bit 1 toggled.
    pub keys: [u8; 256],
    /// Keys pressed since GetAsyncKeyState last asked about them.
    pressed: [u64; 4],
    /// An E1 1D (the first half of Pause) came.
    pause: bool,
    /// A Win key is down and no other key went down since it did.
    win_alone: bool,
    /// The key that fired a hot key as it went down: no program saw it go
    /// down, so its WM_KEYUP does not say that it was. 0: none.
    hot_key: u8,
    pub tracking: Vec<Track>,
    /// The shape shown (0: none), and the thread whose it is (0: nobody's,
    /// the arrow).
    shape: u32,
    owner: u64,
    /// ClipCursor's rectangle, if the cursor may not go everywhere.
    clip: Option<Clip>,
    info: CursorInfo,
}

impl State {
    pub const fn new() -> State {
        State {
            x: 0,
            y: 0,
            buttons: 0,
            keys: [0; 256],
            pressed: [0; 4],
            pause: false,
            win_alone: false,
            hot_key: 0,
            tracking: Vec::new(),
            shape: gabi::CURSOR_ARROW,
            owner: 0,
            clip: None,
            info: CursorInfo { serial: 0, x: 0, y: 0, buttons: 0, shape: 0, time: 0, routed: 0, motion_x: 0, motion_y: 0, wheel: 0, events: 0, keys: 0 },
        }
    }

    /// The MK_* bits of the buttons and modifiers held now.
    fn mk(&self) -> u32 {
        let mut k = 0;
        for (b, m) in [
            (gabi::BUTTON_LEFT, MK_LBUTTON),
            (gabi::BUTTON_RIGHT, MK_RBUTTON),
            (gabi::BUTTON_MIDDLE, MK_MBUTTON),
            (gabi::BUTTON_4, MK_XBUTTON1),
            (gabi::BUTTON_5, MK_XBUTTON2),
        ] {
            if self.buttons & b != 0 {
                k |= m;
            }
        }
        if self.down(VK_SHIFT) {
            k |= MK_SHIFT;
        }
        if self.down(VK_CONTROL) {
            k |= MK_CONTROL;
        }
        k
    }

    fn down(&self, vk: u8) -> bool {
        self.keys[usize::from(vk)] & 0x80 != 0
    }

    /// Records key `vk` going down or up.
    fn set_key(&mut self, vk: u8, down: bool) {
        update_keys(&mut self.keys, vk, down);
        if down {
            for v in [vk, generic(vk)] {
                let v = usize::from(v);
                self.pressed[v / 64] |= 1 << (v % 64);
            }
        }
    }

    /// GetAsyncKeyState: down now, and pressed since the last call.
    pub fn async_state(&mut self, vk: u8) -> u16 {
        let v = usize::from(vk);
        let was = self.pressed[v / 64] & (1 << (v % 64)) != 0;
        self.pressed[v / 64] &= !(1 << (v % 64));
        (if self.down(vk) { 0x8000 } else { 0 }) | u16::from(was)
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

/// The cursor as readers see it (a leaf lock).
static CURSOR: SpinLock<CursorInfo> = SpinLock::new(CursorInfo { serial: 0, x: 0, y: 0, buttons: 0, shape: 0, time: 0, routed: 0, motion_x: 0, motion_y: 0, wheel: 0, events: 0, keys: 0 });
static CURSOR_SERIAL: AtomicU64 = AtomicU64::new(0);
static CURSOR_WAITERS: WaitQueue = WaitQueue::new();
/// Raw events routed so far (as a sequence number, [`input::head`]'s), and
/// who waits for one ([`settle`]).
static ROUTED: AtomicU64 = AtomicU64::new(0);
static ROUTED_WAITERS: WaitQueue = WaitQueue::new();
/// The cursor's position (x in the low 32 bits, y in the high 32), read
/// without a lock (the point of posted messages).
static POS: AtomicU64 = AtomicU64::new(0);
/// The MK_* bits held now.
static MK: AtomicU32 = AtomicU32::new(0);
/// Milliseconds (GetTickCount's clock) of the last input event.
static LAST_INPUT: AtomicU32 = AtomicU32::new(0);

/// The cursor's position.
pub fn position() -> (i32, i32) {
    let p = POS.load(Ordering::Acquire);
    (p as u32 as i32, (p >> 32) as u32 as i32)
}

/// The MK_* bits of the buttons and modifiers held now.
pub fn mk() -> u32 {
    MK.load(Ordering::Acquire)
}

/// GetLastInputInfo's tick count.
pub fn last_input_ms() -> u32 {
    LAST_INPUT.load(Ordering::Relaxed)
}

/// The cursor as the raw input thread left it.
pub fn cursor() -> CursorInfo {
    *CURSOR.lock()
}

/// The cursor's serial (it moves whenever the cursor changes).
pub fn cursor_serial() -> u64 {
    CURSOR_SERIAL.load(Ordering::Acquire)
}

/// Waits until the cursor's serial passes `after`, `deadline` (TSC)
/// passes or `interrupted()`; returns whether it changed.
pub fn wait_cursor(after: u64, deadline: Option<u64>, interrupted: impl Fn() -> bool) -> bool {
    CURSOR_WAITERS.wait_timeout(|| CURSOR_SERIAL.load(Ordering::Acquire) > after, deadline, interrupted) == WaitResult::Satisfied
}

/// Publishes the cursor in `s` to its readers; `time` is the raw event's
/// time stamp (0: none).
fn publish(s: &mut State, time: u64) {
    s.info.serial += 1;
    s.info.x = s.x;
    s.info.y = s.y;
    s.info.buttons = s.buttons;
    s.info.shape = s.shape;
    if time != 0 {
        s.info.time = time;
    }
    s.info.routed = crate::arch::cpu::rdtsc();
    *CURSOR.lock() = s.info;
    POS.store(u64::from(s.x as u32) | (u64::from(s.y as u32) << 32), Ordering::Release);
    MK.store(s.mk(), Ordering::Release);
    CURSOR_SERIAL.store(s.info.serial, Ordering::Release);
    CURSOR_WAITERS.wake_all();
    super::paint::DESKTOP_WAITERS.wake_all();
    // The hardware cursor follows, if the compositor uses it.
    crate::gui::display::cursor_changed(s.x, s.y, s.shape != 0);
}

/// Starts the raw input thread, with the cursor at the screen's centre.
/// The thread reads every event pushed from now on.
pub fn start() {
    let mut reader = Reader::new();
    ROUTED.store(reader.next, Ordering::Release);
    {
        let mut m = WM.lock();
        let (w, h) = wm::screen();
        let s = &mut m.input;
        s.x = w / 2;
        s.y = h / 2;
        publish(s, 0);
    }
    crate::sched::spawn_with("raw input", crate::sched::SERVICE_PRIORITY, None, move || {
        let mut buf = [input::EMPTY; 32];
        loop {
            let n = reader.wait_read(&mut buf, None, || false);
            for e in &buf[..n] {
                route(e);
            }
            ROUTED.store(reader.next, Ordering::Release);
            ROUTED_WAITERS.wake_all();
        }
    });
}

/// Waits until what is in the raw input queue now has been routed (1 s at
/// most, for a PC too busy to run the raw input thread): SendInput returns
/// with the cursor and the keys as they are after it, and what it sent in
/// the queues, where events of one call may still merge.
pub fn settle() {
    let head = input::head();
    let end = crate::arch::cpu::rdtsc() + crate::time::us_to_ticks(1_000_000);
    ROUTED_WAITERS.wait_timeout(|| ROUTED.load(Ordering::Acquire) >= head, Some(end), || false);
}

/// Routes one raw event.
fn route(e: &InputEvent) {
    // Where SetCursorPos put the cursor is nobody's input.
    let synthetic = e.kind == gabi::INPUT_MOUSE && e.flags & MOUSE_SYNTHETIC != 0;
    if e.kind != gabi::INPUT_DEVICE && !synthetic {
        LAST_INPUT.store(queue::ms_now(), Ordering::Relaxed);
    }
    let mut m = WM.lock();
    match e.kind {
        gabi::INPUT_KEYBOARD => key(&mut m, e),
        gabi::INPUT_MOUSE => pointer(&mut m, e),
        gabi::INPUT_DEVICE => rawinput::device_changed(&m, e),
        _ => {}
    }
}

/// The GetTickCount time of a raw event's time stamp.
fn time_of(tsc: u64) -> u32 {
    if tsc == 0 { queue::ms_now() } else { crate::time::ticks_to_ms_fast(tsc) as u32 }
}

pub fn key(m: &mut Wm, e: &InputEvent) {
    route_key(m, e);
    m.input.info.keys += 1;
    publish(&mut m.input, e.time);
}

fn route_key(m: &mut Wm, e: &InputEvent) {
    let up = e.flags & gabi::KEY_BREAK != 0;
    let e0 = e.flags & gabi::KEY_E0 != 0;
    let scan = e.code as u8;
    let s = &mut m.input;
    let (vk, ch) = if e.flags & gabi::KEY_UNICODE != 0 {
        (VK_PACKET, e.y as u32 & 0xFFFF)
    } else if e.flags & gabi::KEY_VK != 0 {
        (e.x as u8, 0)
    } else if e.flags & gabi::KEY_E1 != 0 {
        // E1 1D 45 is Pause: the 45 that follows is its key (raw input
        // has the key with the first half).
        s.pause = scan == 0x1D;
        raw_key(m, e, if scan == 0x1D { VK_PAUSE } else { VK_NONE }, false);
        return;
    } else if s.pause && scan == 0x45 {
        s.pause = false;
        raw_key(m, e, VK_NONE, false);
        (VK_PAUSE, 0)
    } else {
        let v = vk_of(scan, e0);
        let v = if !e0 && s.keys[usize::from(VK_NUMLOCK)] & 1 != 0 && !s.down(VK_SHIFT) { numpad(v) } else { v };
        (v, 0)
    };
    if vk == 0 {
        raw_key(m, e, VK_NONE, false);
        return;
    }
    let s = &mut m.input;
    let side = if e.flags & gabi::KEY_VK != 0 { vk } else { sided(vk, scan, e0) };
    let was = s.down(side);
    // WM_SYS* while Alt is held without Ctrl (as they were before a key
    // goes up, so that releasing Alt is WM_SYSKEYUP), and for F10.
    let alt_before = s.down(VK_MENU);
    let ctrl_before = s.down(VK_CONTROL);
    if vk != VK_PACKET {
        s.set_key(side, !up);
    }
    MK.store(s.mk(), Ordering::Release);
    let (alt, ctrl) = if up { (alt_before, ctrl_before) } else { (s.down(VK_MENU), s.down(VK_CONTROL)) };
    match if vk == VK_PACKET { Hot::No } else { hot_key(m, vk, up, was) } {
        Hot::Taken => {
            m.input.hot_key = side;
            return;
        }
        // The Win key alone fired as it went up: the hot key's thread got
        // the last input (it may take the foreground, as on Windows), and
        // the key-up still goes to the foreground thread.
        Hot::Fired => {}
        // The key goes to the foreground thread: the last input is its. A
        // release is no new input: that of a hot key's keys must not take
        // from its thread the right to the foreground before it used it.
        Hot::No if !up => m.input_thread = m.fg_thread,
        Hot::No => {}
    }
    let sys = (alt && !ctrl) || vk == VK_F10;
    // (Pause's was given with the first half of its code; characters are no
    // key of a device.)
    if vk != VK_PACKET && (vk != VK_PAUSE || e.flags & gabi::KEY_VK != 0) {
        raw_key(m, e, vk, sys);
    }
    let s = &mut m.input;
    let context = s.down(VK_MENU) && !s.down(VK_CONTROL);
    let seen = s.hot_key != side;
    if !seen {
        s.hot_key = 0;
    }
    let lparam = key_lparam(scan, e0, context, (was || up) && seen, up);
    let (x, y) = (s.x, s.y);
    // The foreground thread's focus window, else its active window (as
    // WM_SYS* messages).
    let tid = m.fg_thread;
    if tid == 0 {
        return;
    }
    let ui = m.thread_ui(tid);
    let (hwnd, sys) = if ui.focus != 0 { (ui.focus, sys) } else { (ui.active, true) };
    let Some(w) = m.get(u64::from(hwnd)) else { return };
    if !rawinput::legacy(m, hwnd, Legacy::Key) {
        return;
    }
    let q = w.queue.clone();
    let msg = key_message(sys, up);
    let wparam = u64::from(generic(vk)) | (u64::from(ch) << 16);
    let vk_state = if vk == VK_PACKET { 0 } else { side };
    queue::post_input(&q, Input { hwnd, msg, wparam, lparam, x, y, time: time_of(e.time), flags: 0, coalesce: false, vk: vk_state, leave: 0, leave_nc: false });
}

fn key_message(sys: bool, up: bool) -> u32 {
    match (sys, up) {
        (false, false) => WM_KEYDOWN,
        (false, true) => WM_KEYUP,
        (true, false) => WM_SYSKEYDOWN,
        (true, true) => WM_SYSKEYUP,
    }
}

/// The virtual key raw input gives for scan codes that are no key of
/// their own (the halves of Pause, Print Screen's fake shifts).
const VK_NONE: u8 = 0xFF;

/// Key event `e`, which is virtual key `vk`, as raw input.
fn raw_key(m: &Wm, e: &InputEvent, vk: u8, sys: bool) {
    if rawinput::wanted(m) {
        let msg = key_message(sys, e.flags & gabi::KEY_BREAK != 0);
        rawinput::deliver(m, USAGE_KEYBOARD, &rawinput::key_bytes(e, generic(vk), msg), time_of(e.time));
    }
}

/// The modifiers held now, as RegisterHotKey's MOD_* bits.
fn mods(s: &State) -> u32 {
    let mut m = 0;
    if s.down(VK_MENU) {
        m |= abi::MOD_ALT;
    }
    if s.down(VK_CONTROL) {
        m |= abi::MOD_CONTROL;
    }
    if s.down(VK_SHIFT) {
        m |= abi::MOD_SHIFT;
    }
    if s.down(VK_LWIN) || s.down(VK_RWIN) {
        m |= abi::MOD_WIN;
    }
    m
}

/// What a key did as a hot key.
enum Hot {
    /// It is none.
    No,
    /// It fired, and the key goes no further.
    Taken,
    /// The Win key alone fired as it went up; the key-up goes on.
    Fired,
}

/// Key `vk` went down (`up` false; `was` down already: a repeat) or up:
/// if that is a hot key, posts its WM_HOTKEY and notes its thread as the
/// one that got the last input.
fn hot_key(m: &mut Wm, vk: u8, up: bool, was: bool) -> Hot {
    let win = vk == VK_LWIN || vk == VK_RWIN;
    // The program in front may turn hot keys off, but for the desktop's
    // own: the Win key's and Alt+Tab.
    let off = rawinput::no_hot_keys(m);
    let fire = |m: &Wm, mods: u32, key: u8| -> bool {
        let desktop = key == VK_LWIN || mods & abi::MOD_WIN != 0 || (key == VK_TAB && mods & abi::MOD_ALT != 0);
        if off && !desktop {
            return false;
        }
        let Some(k) = m.hotkeys.iter().find(|k| k.vk == key && k.mods & 0xF == mods && !(was && !up && k.mods & abi::MOD_NOREPEAT != 0)) else {
            return false;
        };
        let lparam = u64::from(mods) | (u64::from(key) << 16);
        let _ = queue::post(&k.queue, k.hwnd, abi::WM_HOTKEY, k.id as i64 as u64, lparam);
        true
    };
    // (`fire` borrows the hot keys; the thread is noted after.)
    let note = |m: &mut Wm, mods: u32, key: u8| {
        if let Some(t) = m.hotkeys.iter().find(|k| k.vk == key && k.mods & 0xF == mods).map(|k| k.tid) {
            m.input_thread = t;
        }
    };
    if up {
        // The Win key alone: its hot key fires as it goes up.
        if win && m.input.win_alone {
            m.input.win_alone = false;
            if fire(m, 0, VK_LWIN) {
                note(m, 0, VK_LWIN);
                return Hot::Fired;
            }
        }
        return Hot::No;
    }
    if win {
        m.input.win_alone = !was || m.input.win_alone;
        return Hot::No;
    }
    m.input.win_alone = false;
    let k = generic(vk);
    let mods = mods(&m.input);
    if fire(m, mods, k) {
        note(m, mods, k);
        return Hot::Taken;
    }
    Hot::No
}

/// Button transitions in the order they are reported: (transition bit,
/// button bit, down, message, VK, XBUTTON number).
const TRANSITIONS: [(u16, u32, bool, u32, u8, u32); 10] = [
    (gabi::MOUSE_LEFT_DOWN, gabi::BUTTON_LEFT, true, WM_LBUTTONDOWN, VK_LBUTTON, 0),
    (gabi::MOUSE_LEFT_UP, gabi::BUTTON_LEFT, false, WM_LBUTTONUP, VK_LBUTTON, 0),
    (gabi::MOUSE_RIGHT_DOWN, gabi::BUTTON_RIGHT, true, WM_RBUTTONDOWN, VK_RBUTTON, 0),
    (gabi::MOUSE_RIGHT_UP, gabi::BUTTON_RIGHT, false, WM_RBUTTONUP, VK_RBUTTON, 0),
    (gabi::MOUSE_MIDDLE_DOWN, gabi::BUTTON_MIDDLE, true, WM_MBUTTONDOWN, VK_MBUTTON, 0),
    (gabi::MOUSE_MIDDLE_UP, gabi::BUTTON_MIDDLE, false, WM_MBUTTONUP, VK_MBUTTON, 0),
    (gabi::MOUSE_BUTTON_4_DOWN, gabi::BUTTON_4, true, WM_XBUTTONDOWN, VK_XBUTTON1, 1),
    (gabi::MOUSE_BUTTON_4_UP, gabi::BUTTON_4, false, WM_XBUTTONUP, VK_XBUTTON1, 1),
    (gabi::MOUSE_BUTTON_5_DOWN, gabi::BUTTON_5, true, WM_XBUTTONDOWN, VK_XBUTTON2, 2),
    (gabi::MOUSE_BUTTON_5_UP, gabi::BUTTON_5, false, WM_XBUTTONUP, VK_XBUTTON2, 2),
];

fn pointer(m: &mut Wm, e: &InputEvent) {
    if rawinput::wanted(m) && e.flags & MOUSE_SYNTHETIC == 0 {
        rawinput::deliver(m, USAGE_MOUSE, &rawinput::mouse_bytes(e), time_of(e.time));
    }
    let (w, h) = wm::screen();
    let bounds = clip(m).0;
    let s = &mut m.input;
    let old = (s.x, s.y);
    let injected = e.device == gabi::DEVICE_INJECTED;
    let synthetic = e.flags & MOUSE_SYNTHETIC != 0;
    if !synthetic && (!injected || e.flags & gabi::MOUSE_MOVED != 0) {
        let (x, y) = if e.flags & gabi::MOUSE_MOVE_ABSOLUTE != 0 {
            let scale = |v: i32, n: i32| ((i64::from(v.clamp(0, 65535)) * i64::from(n)) >> 16) as i32;
            (scale(e.x, w), scale(e.y, h))
        } else {
            s.info.motion_x += i64::from(e.x);
            s.info.motion_y += i64::from(e.y);
            (s.x.saturating_add(e.x), s.y.saturating_add(e.y))
        };
        (s.x, s.y) = inside(bounds, x, y);
    }
    s.info.events += 1;
    let (x, y) = (s.x, s.y);
    let time = time_of(e.time);
    if (x, y) != old || synthetic {
        let coalesce = e.flags & gabi::MOUSE_NOCOALESCE == 0;
        let mk = u64::from(m.input.mk());
        let mut i = Input { hwnd: 0, msg: WM_MOUSEMOVE, wparam: mk, lparam: 0, x, y, time, flags: 0, coalesce, vk: 0, leave: 0, leave_nc: false };
        let q = aim(m, &mut i);
        let wanted = rawinput::legacy(m, i.hwnd, Legacy::Move);
        track(m, x, y, q.as_ref(), wanted, &mut i);
        own(m, q.as_ref().map_or(0, |q| q.tid));
        if let Some(q) = q.filter(|_| wanted) {
            queue::post_input(&q, i);
        }
    }
    for (bit, button, down, msg, vk, xb) in TRANSITIONS {
        if e.code & bit == 0 {
            continue;
        }
        let s = &mut m.input;
        if down {
            s.buttons |= button;
        } else {
            s.buttons &= !button;
        }
        s.set_key(vk, down);
        let wparam = u64::from(s.mk()) | (u64::from(xb) << 16);
        deliver(m, Input { hwnd: 0, msg, wparam, lparam: 0, x, y, time, flags: 0, coalesce: false, vk, leave: 0, leave_nc: false });
    }
    if e.code & gabi::MOUSE_WHEEL != 0 && e.wheel != 0 {
        let msg = if e.flags & gabi::MOUSE_HWHEEL != 0 { WM_MOUSEHWHEEL } else { WM_MOUSEWHEEL };
        m.input.info.wheel += i64::from(e.wheel);
        let wparam = u64::from(m.input.mk()) | (u64::from(e.wheel as u16) << 16);
        deliver(m, Input { hwnd: 0, msg, wparam, lparam: 0, x, y, time, flags: 0, coalesce: false, vk: 0, leave: 0, leave_nc: false });
    }
    publish(&mut m.input, e.time);
}

/// Aims mouse message `i` at the capture window, else at the window under
/// its point; returns that window's queue (None: no window there).
fn aim(m: &Wm, i: &mut Input) -> Option<Arc<Queue>> {
    let under = m.window_at(i.x, i.y, None);
    (i.hwnd, i.flags) = match m.capture_target(under) {
        Some(c) => (c, abi::INPUT_MOUSE | abi::INPUT_CAPTURED),
        None => (under?, abi::INPUT_MOUSE),
    };
    m.get(u64::from(i.hwnd)).map(|w| w.queue.clone())
}

/// Posts mouse message `i` to the capture window, else to the window
/// under its point (nowhere if there is none).
fn deliver(m: &mut Wm, mut i: Input) {
    if let Some(q) = aim(m, &mut i) {
        if !rawinput::legacy(m, i.hwnd, if i.vk != 0 { Legacy::Button } else { Legacy::Wheel }) {
            return;
        }
        if let Some(t) = m.get(u64::from(i.hwnd)).map(|w| w.tid) {
            m.input_thread = t;
        }
        queue::post_input(&q, i);
    }
}

/// HTTRANSPARENT: the mouse message `i` goes to the window below `skip`
/// at its point; false if there is none.
pub fn pass_down(m: &Wm, mut i: Input, skip: u32) -> bool {
    let Some(h) = m.window_at(i.x, i.y, Some(skip)) else { return false };
    let Some(w) = m.get(u64::from(h)) else { return false };
    i.hwnd = h;
    i.flags = abi::INPUT_MOUSE;
    i.vk = 0;
    i.leave = 0;
    queue::post_input(&w.queue.clone(), i);
    true
}

impl Wm {
    /// The window that gets mouse input: the foreground thread's capture
    /// window, else the capture window of the thread whose window `under`
    /// is under the cursor.
    pub fn capture_target(&self, under: Option<u32>) -> Option<u32> {
        let fg = self.thread_ui(self.fg_thread).capture;
        if self.fg_thread != 0 && fg != 0 && self.get(u64::from(fg)).is_some() {
            return Some(fg);
        }
        let tid = self.get(u64::from(under?))?.tid;
        let c = self.thread_ui(tid).capture;
        (c != 0 && self.get(u64::from(c)).is_some()).then_some(c)
    }

    /// The window under screen point (x, y): the top-level window highest
    /// in the z-order that is visible and contains the point, then down
    /// through its visible, enabled children that contain it. `skip` (and
    /// what is inside it) is passed over (HTTRANSPARENT).
    pub fn window_at(&self, x: i32, y: i32, skip: Option<u32>) -> Option<u32> {
        let inside = |r: wm::Rect| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
        let top = self.children(wm::DESKTOP)?.iter().copied().find(|&h| {
            Some(h) != skip && self.get(u64::from(h)).is_some_and(|w| w.style & wm::WS_VISIBLE != 0 && inside(self.screen_rects(w).0))
        })?;
        let mut cur = top;
        loop {
            let w = self.get(u64::from(cur))?;
            if !inside(self.screen_rects(w).1) {
                return Some(cur);
            }
            let next = w.children.iter().copied().find(|&c| {
                Some(c) != skip
                    && self.get(u64::from(c)).is_some_and(|c| c.style & (wm::WS_VISIBLE | wm::WS_DISABLED) == wm::WS_VISIBLE && inside(self.screen_rects(c).0))
            });
            match next {
                Some(c) => cur = c,
                None => return Some(cur),
            }
        }
    }

    /// ChildWindowFromPointEx: the child of `parent` at screen point
    /// (x, y), `parent` itself if none, 0 if the point is outside it.
    pub fn child_at(&self, parent: u32, x: i32, y: i32, flags: u32) -> u32 {
        let inside = |r: wm::Rect| x >= r[0] && x < r[2] && y >= r[1] && y < r[3];
        let Some(p) = self.get(u64::from(parent)) else { return 0 };
        if !inside(self.screen_rects(p).0) {
            return 0;
        }
        let found = p.children.iter().copied().find(|&c| {
            self.get(u64::from(c)).is_some_and(|c| {
                (flags & CWP_SKIPINVISIBLE == 0 || c.style & wm::WS_VISIBLE != 0)
                    && (flags & CWP_SKIPDISABLED == 0 || c.style & wm::WS_DISABLED == 0)
                    && (flags & CWP_SKIPTRANSPARENT == 0 || c.ex_style & WS_EX_TRANSPARENT == 0)
                    && inside(self.screen_rects(c).0)
            })
        });
        found.unwrap_or(parent)
    }
}

/// Where the cursor is: the window under it and whether in its client
/// area.
fn under(m: &Wm, x: i32, y: i32) -> (u32, bool) {
    match m.window_at(x, y, None) {
        Some(h) => {
            let client = m.get(u64::from(h)).is_some_and(|w| {
                let (_, c) = m.screen_rects(w);
                x >= c[0] && x < c[2] && y >= c[1] && y < c[3]
            });
            (h, client)
        }
        None => (0, false),
    }
}

/// Mouse tracking after the cursor moved to (x, y), with `mv` the move
/// about to be posted to queue `to` (or, if not `posted`, kept from it by
/// RIDEV_NOLEGACY): windows it left are told (and no longer tracked); a
/// hover timer starts again where the cursor left its rectangle. A window
/// of the thread that gets the move is told when the thread takes the move
/// (Windows posts the leave as it reads the move, so the leave comes after
/// it: win/tests/c/insend.c); others at once.
/// Without the move the window stays tracked and is told with the next one
/// that is posted, as on Windows (win/tests/c/rawinput.c).
fn track(m: &mut Wm, x: i32, y: i32, to: Option<&Arc<Queue>>, posted: bool, mv: &mut Input) {
    if m.input.tracking.is_empty() {
        return;
    }
    let (h, client) = under(m, x, y);
    let now = crate::arch::cpu::rdtsc();
    let list = core::mem::take(&mut m.input.tracking);
    let mut keep = Vec::new();
    for t in list {
        let nc = t.flags & abi::TME_NONCLIENT != 0;
        if t.hwnd != h || client == nc {
            queue::cancel_hover(&t.queue, t.hwnd);
            if t.flags & abi::TME_LEAVE != 0 {
                if to.is_some_and(|q| Arc::ptr_eq(q, &t.queue)) && mv.leave == 0 {
                    if posted {
                        (mv.leave, mv.leave_nc) = (t.hwnd, nc);
                    } else {
                        keep.push(t);
                    }
                } else {
                    let _ = queue::post(&t.queue, t.hwnd, if nc { WM_NCMOUSELEAVE } else { WM_MOUSELEAVE }, 0, 0);
                }
            }
            continue;
        }
        queue::hover_moved(&t.queue, t.hwnd, x, y, now);
        keep.push(t);
    }
    m.input.tracking = keep;
}

/// TrackMouseEvent for window `hwnd` of thread `tid` (queue `q`) with
/// TME_LEAVE, TME_HOVER, TME_NONCLIENT, TME_CANCEL in `flags`.
pub fn track_mouse(m: &mut Wm, q: &Arc<Queue>, tid: u64, hwnd: u32, flags: u32, hover_ms: u32) {
    let nc = flags & abi::TME_NONCLIENT;
    let what = flags & (abi::TME_LEAVE | abi::TME_HOVER);
    if flags & abi::TME_CANCEL != 0 {
        for t in &mut m.input.tracking {
            if t.hwnd == hwnd && t.flags & abi::TME_NONCLIENT == nc {
                t.flags &= !what;
            }
        }
        if what & abi::TME_HOVER != 0 {
            queue::cancel_hover(q, hwnd);
        }
        m.input.tracking.retain(|t| t.flags & abi::TME_LEAVE != 0 || queue::hover_of(&t.queue, t.hwnd).is_some());
        return;
    }
    let (x, y) = (m.input.x, m.input.y);
    let (h, client) = under(m, x, y);
    if h != hwnd || client == (nc != 0) {
        // Not where the cursor is: told at once that it left.
        if what & abi::TME_LEAVE != 0 {
            let _ = queue::post(q, hwnd, if nc != 0 { WM_NCMOUSELEAVE } else { WM_MOUSELEAVE }, 0, 0);
        }
        return;
    }
    if what & abi::TME_HOVER != 0 {
        let origin = if nc != 0 { (0, 0) } else { m.origin(hwnd) };
        queue::arm_hover(q, hwnd, x, y, origin, hover_ms, nc != 0);
    }
    // A thread tracks one window: another one it tracked is forgotten.
    m.input.tracking.retain(|t| t.tid != tid || t.hwnd == hwnd);
    match m.input.tracking.iter_mut().find(|t| t.hwnd == hwnd) {
        Some(t) => t.flags = (t.flags & abi::TME_LEAVE) | what | nc,
        None => m.input.tracking.push(Track { queue: q.clone(), tid, hwnd, flags: what | nc }),
    }
}

/// TrackMouseEvent(TME_QUERY): the window thread `tid` tracks, its
/// TME_* flags and hover time.
pub fn track_query(m: &Wm, tid: u64) -> Option<(u32, u32, u32)> {
    let t = m.input.tracking.iter().find(|t| t.tid == tid)?;
    let hover = queue::hover_of(&t.queue, t.hwnd);
    let flags = (t.flags & !abi::TME_HOVER) | if hover.is_some() { abi::TME_HOVER } else { 0 };
    Some((t.hwnd, flags, hover.unwrap_or(0)))
}

/// SetCursorPos: the cursor is there at once; a mouse move for the window
/// there follows through the raw input queue.
pub fn set_position(m: &mut Wm, x: i32, y: i32) {
    let bounds = clip(m).0;
    let s = &mut m.input;
    (s.x, s.y) = inside(bounds, x, y);
    publish(s, 0);
    input::push(InputEvent { time: crate::arch::cpu::rdtsc(), kind: gabi::INPUT_MOUSE, device: gabi::DEVICE_INJECTED, flags: MOUSE_SYNTHETIC, ..input::EMPTY });
}

// -------------------------------------------------------------- clip ----

fn whole_screen() -> wm::Rect {
    let (w, h) = wm::screen();
    [0, 0, w.max(1), h.max(1)]
}

/// The point of rectangle `r` nearest to (x, y). (ClipCursor's may be
/// empty: Windows then puts the cursor beside it.)
fn inside(r: wm::Rect, x: i32, y: i32) -> (i32, i32) {
    let axis = |v: i32, lo: i32, hi: i32| if v >= hi { (hi - 1).max(0) } else { v.max(lo) };
    (axis(x, r[0], r[2]), axis(y, r[1], r[3]))
}

/// GetClipCursor: where the cursor may be, and whether ClipCursor said so.
pub fn clip(m: &Wm) -> (wm::Rect, bool) {
    m.input.clip.map_or((whole_screen(), false), |c| (c.rect, true))
}

/// The part of `r` on the screen; None if that keeps the cursor from
/// nothing, or `r` lies outside the screen or is turned inside out.
fn cut(r: wm::Rect) -> Option<wm::Rect> {
    let s = whole_screen();
    let cut = [r[0].max(s[0]), r[1].max(s[1]), r[2].min(s[2]), r[3].min(s[3])];
    let ordered = |r: &wm::Rect| r[0] <= r[2] && r[1] <= r[3];
    let some = |r: &wm::Rect| r[0] < r[2] && r[1] < r[3];
    let on_screen = ordered(&r) && ordered(&cut) && (some(&cut) || !some(&r));
    (on_screen && cut != s).then_some(cut)
}

/// ClipCursor: keeps the cursor in the part of `r` that is on the screen
/// and puts it there. None, a rectangle outside the screen and one turned
/// inside out let it go anywhere. A mouse move follows even if the cursor
/// stays where it is, as on Windows (win/tests/c/clipcur.c).
pub fn set_clip(m: &mut Wm, r: Option<wm::Rect>) {
    let was = m.input.clip.is_some();
    let front = m.fg_thread;
    m.input.clip = r.and_then(cut).map(|rect| Clip { rect, front });
    if r.is_some() || was {
        let (x, y) = (m.input.x, m.input.y);
        set_position(m, x, y);
    }
}

/// The screen has another size: ClipCursor's rectangle is cut to it, and
/// the cursor stays on it.
pub fn screen_changed(m: &mut Wm) {
    m.input.clip = m.input.clip.and_then(|c| Some(Clip { rect: cut(c.rect)?, ..c }));
    let (x, y) = (m.input.x, m.input.y);
    set_position(m, x, y);
}

/// Thread `tid` comes to the front (0: none is). ClipCursor's rectangle
/// lasts while the thread that was in front when it was set stays there.
/// (It ends too when that thread's last window goes and nobody is in front:
/// Windows then puts another program there, OpOS does not.)
pub fn set_front(m: &mut Wm, tid: u64) {
    m.fg_thread = tid;
    if m.input.clip.is_some_and(|c| c.front != tid) {
        m.input.clip = None;
    }
}

// ------------------------------------------------- the cursor's shape ----

/// GetCursor: the shape thread `tid` chose last (as on Windows the wait
/// cursor before it chose one).
pub fn shape_of(m: &Wm, tid: u64) -> u32 {
    m.thread_ui(tid).cursor.unwrap_or(gabi::CURSOR_WAIT)
}

/// The cursor becomes that of thread `tid` (0: nobody's). Before the
/// thread chose one it is the arrow: nothing asks it to (WM_SETCURSOR)
/// before the mouse moves over its window.
fn own(m: &mut Wm, tid: u64) {
    let ui = m.thread_ui(tid);
    let shape = if ui.show < 0 { 0 } else { ui.cursor.unwrap_or(gabi::CURSOR_ARROW) };
    m.input.owner = tid;
    if m.input.shape != shape {
        m.input.shape = shape;
        publish(&mut m.input, 0);
    }
}

/// Finds whose cursor it is again: that of the thread whose window the
/// mouse would go to now.
pub fn cursor_owner(m: &mut Wm) {
    let h = m.window_at(m.input.x, m.input.y, None);
    let h = m.capture_target(h).or(h);
    let tid = h.and_then(|h| m.get(u64::from(h))).map_or(0, |w| w.tid);
    own(m, tid);
}

/// SetCursor by thread `tid`; returns the shape it had.
pub fn set_shape(m: &mut Wm, tid: u64, shape: u32) -> u32 {
    let old = shape_of(m, tid);
    m.set_thread_ui(tid, |t| t.cursor = Some(shape));
    // (Mostly it answers WM_SETCURSOR, and the cursor is its already.)
    if m.input.owner == tid {
        own(m, tid);
    } else {
        cursor_owner(m);
    }
    old
}

/// ShowCursor by thread `tid`: `by` more to its show count, which it
/// returns.
pub fn show_cursor(m: &mut Wm, tid: u64, by: i32) -> i32 {
    let n = m.thread_ui(tid).show.saturating_add(by);
    m.set_thread_ui(tid, |t| t.show = n);
    cursor_owner(m);
    n
}

/// GetCursorInfo ([`opos_winabi::rawinput::IN_CURSOR_INFO`]).
pub fn cursor_shown(m: &mut Wm) -> u64 {
    cursor_owner(m);
    match m.input.shape {
        0 => 0,
        shape => u64::from(shape) | CURSOR_SHOWING << 32,
    }
}

/// Thread `tid` ended: its cursor and its show count end with it, and the
/// clip if it was in front.
pub fn thread_gone(m: &mut Wm, tid: u64) {
    m.threads.remove(&tid);
    if m.input.clip.is_some_and(|c| c.front == tid) {
        m.input.clip = None;
    }
    if m.input.owner == tid {
        cursor_owner(m);
    }
}

/// Forgets what refers to a window that is going.
pub fn forget(m: &mut Wm, h: u32) {
    m.input.tracking.retain(|t| t.hwnd != h);
}

/// The self-test of the pure parts: the layout's scan codes and virtual
/// keys, key state and lParams. Returns what is wrong.
pub fn selftest() -> Option<&'static str> {
    use opos_winabi::kbd::scan_of;
    let mut k = [0u8; 256];
    let checks: [(&'static str, fn(&mut [u8; 256]) -> bool); 10] = [
        ("vk of A", |_| vk_of(0x1E, false) == 0x41),
        ("vk of right ctrl", |_| vk_of(0x1D, true) == VK_CONTROL && sided(VK_CONTROL, 0x1D, true) == VK_RCONTROL),
        ("keypad 8", |_| vk_of(0x48, false) == 0x26 && numpad(0x26) == 0x68 && vk_of(0x48, true) == 0x26),
        ("scan of A", |_| scan_of(0x41) == 0x1E && scan_of(0xBA) == 0x27 && scan_of(0x2C) == 0x54),
        ("scan of right alt", |_| scan_of(VK_RMENU) == 0xE038 && scan_of(0x2E) == 0x53 && scan_of(0x6F) == 0xE035 && scan_of(0x5B) == 0xE05B),
        ("scan of numpad 0", |_| scan_of(0x60) == 0x52 && scan_of(VK_PAUSE) == 0xE11D),
        ("shift down", |k| {
            update_keys(k, VK_RSHIFT, true);
            k[usize::from(VK_SHIFT)] == 0x81 && k[usize::from(VK_RSHIFT)] == 0x81 && k[usize::from(VK_LSHIFT)] == 0
        }),
        ("shift up", |k| {
            update_keys(k, VK_RSHIFT, false);
            k[usize::from(VK_SHIFT)] == 1 && k[usize::from(VK_RSHIFT)] == 1
        }),
        ("lparam a down", |_| key_lparam(0x1E, false, false, false, false) == 0x001E_0001),
        ("lparam alt a up", |_| key_lparam(0x1E, false, true, true, true) == 0xE01E_0001),
    ];
    checks.iter().find(|(_, f)| !f(&mut k)).map(|(what, _)| *what)
}
