//! XInput's calls: which arguments are refused and in what order, as
//! Windows's DLLs do with no controller connected (measured), and what each
//! does with one.
//!
//! Each DLL has its own copy of the state here, so XInputEnable in one
//! says nothing to another, as on Windows.

use crate::keys::Keys;
use crate::state::{NEUTRAL, View, battery, capabilities};
use crate::{Battery, Capabilities, Gamepad, Keystroke, State, Vibration, button};
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_winabi::pads::{CAN_RUMBLE, PadState};
use opos_winabi::teb;

const ERROR_SUCCESS: u32 = 0;
const ERROR_BAD_ARGUMENTS: u32 = 160;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
const ERROR_EMPTY: u32 = 4306;

/// `XUSER_MAX_COUNT`.
const USERS: u32 = 4;
/// `XUSER_INDEX_ANY`.
const ANY: u32 = 0xFF;
/// `XINPUT_FLAG_GAMEPAD`.
const FLAG_GAMEPAD: u32 = 1;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlAcquireSRWLockExclusive(lock: *mut usize);
    fn RtlTryAcquireSRWLockExclusive(lock: *mut usize) -> u8;
    fn RtlReleaseSRWLockExclusive(lock: *mut usize);
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetTickCount64() -> u64;
}

/// What this DLL keeps for one user.
struct User {
    view: View,
    keys: Keys,
    /// What the program last asked the motors for, sent or not.
    motors: Vibration,
}

/// A user behind its lock, which is held while the kernel is asked: two
/// threads' states come out in the order they were read.
struct Locked {
    lock: UnsafeCell<usize>,
    user: UnsafeCell<User>,
}

// SAFETY: `user` is only reached with `lock` held.
unsafe impl Sync for Locked {}

impl Locked {
    const fn new() -> Self {
        Self { lock: UnsafeCell::new(0), user: UnsafeCell::new(User { view: View::new(), keys: Keys::new(), motors: Vibration { left: 0, right: 0 } }) }
    }

    fn with<T>(&self, f: impl FnOnce(&mut User) -> T) -> T {
        // SAFETY: a zeroed SRW lock that never moves.
        unsafe { RtlAcquireSRWLockExclusive(self.lock.get()) };
        // SAFETY: the lock is held, and `f` takes no other one.
        let r = f(unsafe { &mut *self.user.get() });
        // SAFETY: held since above.
        unsafe { RtlReleaseSRWLockExclusive(self.lock.get()) };
        r
    }

    /// As [`Self::with`], or nothing if another thread is inside (or ended
    /// there, when the process exits).
    fn try_with(&self, f: impl FnOnce(&mut User)) {
        // SAFETY: as in `with`.
        unsafe {
            if RtlTryAcquireSRWLockExclusive(self.lock.get()) != 0 {
                f(&mut *self.user.get());
                RtlReleaseSRWLockExclusive(self.lock.get());
            }
        }
    }
}

static USER: [Locked; USERS as usize] = [const { Locked::new() }; USERS as usize];
static ENABLED: AtomicBool = AtomicBool::new(true);

/// The state of `user`'s controller, or None without one. Looking clears
/// the last error, unless XInput is disabled: Windows's DLLs do that.
fn look(user: u32) -> Option<PadState> {
    if ENABLED.load(Ordering::Acquire) {
        // SAFETY: GS points at this thread's TEB, whose field this is.
        unsafe { core::arch::asm!("mov dword ptr gs:[{}], 0", const teb::LAST_ERROR_VALUE, options(nostack, preserves_flags)) };
    }
    opos_pads::state(user).ok()
}

/// Sets the motors. A controller that has none, or left since it was looked
/// at, is no error of the program's.
fn turn(user: u32, motors: Vibration) {
    let _ = opos_pads::rumble(user, motors.left, motors.right);
}

fn gamepad(s: &PadState) -> Gamepad {
    Gamepad {
        buttons: s.buttons,
        left_trigger: s.left_trigger,
        right_trigger: s.right_trigger,
        left_x: s.left_x,
        left_y: s.left_y,
        right_x: s.right_x,
        right_y: s.right_y,
    }
}

/// XInputGetState, or ordinal 100, which shows the `guide` button too. The
/// packet number counts that button's changes in both.
///
/// # Safety
/// `out` is null or writable.
pub unsafe fn get_state(user: u32, out: *mut State, guide: bool) -> u32 {
    if user >= USERS || out.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    let seen = USER[user as usize].with(|u| match look(user) {
        Some(s) => Some(u.view.look(s.packet, gamepad(&s), ENABLED.load(Ordering::Acquire))),
        None => {
            // The next controller here starts with its motors still.
            u.motors = Vibration::default();
            None
        }
    });
    let Some(mut state) = seen else { return ERROR_DEVICE_NOT_CONNECTED };
    if !guide {
        state.gamepad.buttons &= !button::GUIDE;
    }
    // SAFETY: the caller's structure, aligned or not.
    unsafe { out.write_unaligned(state) };
    ERROR_SUCCESS
}

/// XInputSetState. While XInput is disabled the motors stand still and the
/// values wait for XInputEnable(TRUE).
///
/// # Safety
/// `vibration` is null or readable.
pub unsafe fn set_state(user: u32, vibration: *const Vibration) -> u32 {
    if user >= USERS || vibration.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    USER[user as usize].with(|u| {
        if look(user).is_none() {
            return ERROR_DEVICE_NOT_CONNECTED;
        }
        // SAFETY: the caller's structure, read only with a controller there,
        // as on Windows.
        u.motors = unsafe { vibration.read_unaligned() };
        if ENABLED.load(Ordering::Acquire) {
            turn(user, u.motors);
        }
        ERROR_SUCCESS
    })
}

/// XInputEnable.
pub fn enable(on: bool) {
    if ENABLED.swap(on, Ordering::AcqRel) == on {
        return;
    }
    for (i, user) in USER.iter().enumerate() {
        user.with(|u| {
            if u.motors != Vibration::default() {
                turn(i as u32, if on { u.motors } else { Vibration::default() });
            }
        });
    }
}

/// The DLL goes (with its process, perhaps): motors this program left
/// running stop.
pub fn detach() {
    for (i, user) in USER.iter().enumerate() {
        user.try_with(|u| {
            if u.motors != Vibration::default() {
                u.motors = Vibration::default();
                turn(i as u32, u.motors);
            }
        });
    }
}

/// XInputGetCapabilities. `tells_rumble`: see [`capabilities`].
///
/// # Safety
/// `out` is null or writable.
pub unsafe fn get_capabilities(user: u32, flags: u32, out: *mut Capabilities, tells_rumble: bool) -> u32 {
    if user >= USERS || flags & !FLAG_GAMEPAD != 0 || out.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    if look(user).is_none() {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    let pads = opos_pads::list().ok().filter(|p| p.present >> user & 1 != 0);
    let Some(pad) = pads.map(|p| p.pads[user as usize]) else { return ERROR_DEVICE_NOT_CONNECTED };
    // SAFETY: the caller's structure.
    unsafe { out.write_unaligned(capabilities(pad.subtype, pad.flags & CAN_RUMBLE != 0, tells_rumble)) };
    ERROR_SUCCESS
}

/// XInputGetKeystroke. With XUSER_INDEX_ANY a controller that went away
/// lets go of its keys first. `old`: xinput1_3 answers for a user without a
/// controller with success and only the user's number written.
///
/// # Safety
/// `out` is null or writable.
pub unsafe fn get_keystroke(user: u32, out: *mut Keystroke, old: bool) -> u32 {
    if (user >= USERS && user != ANY) || out.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    // SAFETY: a plain call.
    let now = unsafe { GetTickCount64() };
    let users = if user == ANY { 0..USERS } else { user..user + 1 };
    for i in users {
        let (there, event) = USER[i as usize].with(|u| {
            let s = look(i);
            let held = s.as_ref().filter(|_| ENABLED.load(Ordering::Acquire)).map_or(NEUTRAL, gamepad);
            let event = if s.is_some() || user == ANY { u.keys.next(&held, now) } else { None };
            (s.is_some(), event)
        });
        if let Some((virtual_key, flags)) = event {
            // SAFETY: the caller's structure.
            unsafe { out.write_unaligned(Keystroke { virtual_key, unicode: 0, flags, user: i as u8, hid_code: 0 }) };
            return ERROR_SUCCESS;
        }
        if user != ANY && !there {
            if !old {
                return ERROR_DEVICE_NOT_CONNECTED;
            }
            // SAFETY: the caller's structure; one byte of it.
            unsafe { (&raw mut (*out).user).write(i as u8) };
            return ERROR_SUCCESS;
        }
    }
    ERROR_EMPTY
}

/// XInputGetBatteryInformation; without a controller the answer is written
/// as "disconnected" besides the error.
///
/// # Safety
/// `out` is null or writable.
pub unsafe fn get_battery(user: u32, device: u8, out: *mut Battery) -> u32 {
    if user >= USERS || out.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    let there = look(user).is_some();
    // SAFETY: the caller's structure, of bytes.
    unsafe { out.write(if there { battery(device) } else { Battery::default() }) };
    if there { ERROR_SUCCESS } else { ERROR_DEVICE_NOT_CONNECTED }
}

/// XInputGetAudioDeviceIds: no controller has a headset, so the names are
/// empty.
///
/// # Safety
/// Each pointer is null or writable, a name for as many units as its count
/// says.
pub unsafe fn get_audio_ids(user: u32, render: *mut u16, render_count: *mut u32, capture: *mut u16, capture_count: *mut u32) -> u32 {
    let pairs = [(render, render_count), (capture, capture_count)];
    let nameless = pairs.iter().any(|(name, count)| !name.is_null() && count.is_null());
    if user >= USERS || nameless || (render_count.is_null() && capture_count.is_null()) {
        return ERROR_BAD_ARGUMENTS;
    }
    if look(user).is_none() {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    for (name, count) in pairs.into_iter().filter(|(_, count)| !count.is_null()) {
        // SAFETY: the caller's count, and its name when it has room.
        unsafe {
            if !name.is_null() && count.read_unaligned() > 0 {
                name.write_unaligned(0);
            }
            count.write_unaligned(0);
        }
    }
    ERROR_SUCCESS
}

/// XInputGetDSoundAudioDeviceGuids: GUID_NULL twice, as no controller has a
/// headset. `clears`: xinput9_1_0 writes them before it looks at the user.
///
/// # Safety
/// Both pointers are null or writable for 16 bytes.
pub unsafe fn get_dsound_guids(user: u32, render: *mut u128, capture: *mut u128, clears: bool) -> u32 {
    if render.is_null() || capture.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    // SAFETY: two GUIDs of the caller's.
    let clear = || unsafe {
        render.write_unaligned(0);
        capture.write_unaligned(0);
    };
    if clears {
        clear();
    }
    if user >= USERS {
        return ERROR_BAD_ARGUMENTS;
    }
    if look(user).is_none() {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    clear();
    ERROR_SUCCESS
}
