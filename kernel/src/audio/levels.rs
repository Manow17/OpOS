//! `\Device\Audio\Control`: volumes, sessions, and which output plays.
//! Any process may open it, as on Windows any may turn the volume. The
//! mixer applies the levels; [`kept`] has them outlast the system.

use super::state::{self, Key, State};
use super::{CHANGED, Cancel, abi, answer_outputs, bump, fits, get, kept, nothing, outputs, put, put_list, resolve, serial, wake_changed};
use crate::ntstatus::*;
use crate::proc::Process;
use alloc::sync::Arc;
use alloc::vec::Vec;

/// A handle to the device.
pub struct Control {
    waits: Cancel,
}

impl Control {
    pub fn new() -> Control {
        Control { waits: Cancel::default() }
    }

    pub fn ioctl(&self, p: &Arc<Process>, code: u32, data: &[u8], reply: &mut [u8]) -> Result<usize, NtStatus> {
        match code {
            abi::OUTPUTS => answer_outputs(outputs, data, reply),
            abi::LEVELS => {
                nothing(data)?;
                let (levels, sessions) = levels();
                put_list(reply, &levels, &sessions)
            }
            abi::SET_MASTER => {
                nothing(reply)?;
                let level: abi::Level = checked(get(data)?)?;
                change(|st| {
                    let changed = set(&mut st.master, level);
                    st.unsaved.master |= changed;
                    Ok(changed)
                })
            }
            abi::SET_SESSION => {
                nothing(reply)?;
                set_session(p, get(data)?)
            }
            abi::NAME_SESSION => {
                nothing(reply)?;
                name_session(p, get(data)?)
            }
            abi::SET_OUTPUT => {
                nothing(reply)?;
                set_output(get(data)?)
            }
            abi::WAIT_CHANGE => {
                fits::<u32>(reply)?;
                let how: abi::WaitChange = get(data)?;
                self.waits.wait(&CHANGED, how.timeout, || serial() != how.serial)?;
                put(reply, &serial())
            }
            abi::CANCEL => {
                nothing(data)?;
                nothing(reply)?;
                self.waits.cancel();
                CHANGED.wake_all();
                Ok(0)
            }
            _ => Err(INVALID_DEVICE_REQUEST),
        }
    }
}

impl Drop for Control {
    /// The process may be ending, and its sessions with it.
    fn drop(&mut self) {
        state::prune();
    }
}

/// Any process's session; the caller's own is made if there is none.
fn set_session(p: &Arc<Process>, s: abi::SessionLevel) -> Result<usize, NtStatus> {
    let level = checked(s.level)?;
    if s.reserved != 0 {
        return Err(INVALID_PARAMETER);
    }
    let set = |st: &mut State, key: Key, new: bool| {
        let session = st.session(key).ok_or(NOT_FOUND)?;
        let changed = set(&mut session.level, level);
        let program = session.program;
        if changed {
            st.unsaved.set_program(&program, level);
        }
        Ok(changed || new)
    };
    if u64::from(s.process) == p.pid {
        changed(state::enter(p, s.id, |st, key, new| tell(st, |st| set(st, key, new)))??)
    } else {
        change(|st| set(st, Key { id: s.id, process: s.process }, false))
    }
}

/// The caller's session, made if there is none.
fn name_session(p: &Arc<Process>, s: abi::SessionName) -> Result<usize, NtStatus> {
    // Zero-terminated, with nothing behind the end.
    let len = s.name.iter().position(|&c| c == 0).ok_or(INVALID_PARAMETER)?;
    let mut name = [0; 64];
    name[..len].copy_from_slice(&s.name[..len]);
    let named = |st: &mut State, key| -> Result<bool, NtStatus> {
        let session = st.session(key).ok_or(NOT_FOUND)?;
        Ok(core::mem::replace(&mut session.name, name) != name)
    };
    changed(state::enter(p, s.id, |st, key, new| tell(st, |st| Ok(named(st, key)? || new)))??)
}

/// Chooses the output that plays: an id, or DEFAULT.
pub fn set_output(id: u32) -> Result<usize, NtStatus> {
    if id != abi::DEFAULT && !outputs().iter().any(|o| o.id == id) {
        return Err(INVALID_PARAMETER);
    }
    change(|st| {
        let changed = core::mem::replace(&mut st.chosen, id) != id;
        st.unsaved.output |= changed;
        Ok(changed)
    })
}

/// A level whose `muted` is a truth value (the volume is only passed on:
/// see the interface's rule about floats).
fn checked(l: abi::Level) -> Result<abi::Level, NtStatus> {
    if l.muted <= 1 { Ok(l) } else { Err(INVALID_PARAMETER) }
}

/// Sets a level; whether that changed it.
fn set(level: &mut abi::Level, to: abi::Level) -> bool {
    !state::same(&core::mem::replace(level, to), &to)
}

/// Makes a change; if it was one, the serial moves and it is kept.
fn change(make: impl FnOnce(&mut State) -> Result<bool, NtStatus>) -> Result<usize, NtStatus> {
    let made = tell(&mut state::lock(), make)?;
    changed(made)
}

/// The half of [`change`] with the state's lock held.
fn tell(st: &mut State, make: impl FnOnce(&mut State) -> Result<bool, NtStatus>) -> Result<bool, NtStatus> {
    let changed = make(st)?;
    if changed {
        st.unsaved.touch();
        bump();
    }
    Ok(changed)
}

/// The half without it.
fn changed(changed: bool) -> Result<usize, NtStatus> {
    if changed {
        wake_changed();
        kept::wake();
    }
    Ok(0)
}

fn levels() -> (abi::Levels, Vec<abi::Session>) {
    state::prune();
    let serial = serial();
    let outputs = outputs();
    let mut sessions = Vec::with_capacity(abi::MAX_SESSIONS);
    let st = state::lock();
    for s in &st.sessions {
        let (mut active, mut peak) = (0, [0.0; 2]);
        for (stream, _) in st.playable().filter(|(x, m)| x.running && m.session == s.key) {
            active += 1;
            peak = core::array::from_fn(|c| state::louder(peak[c], stream.peak[c]));
        }
        sessions.push(abi::Session { id: s.key.id, process: s.key.process, active, level: s.level, peak, name: s.name, program: s.program });
    }
    let playing = st.mixer.attached() && st.running() > 0;
    let peak = if playing { st.peak } else { [0.0; 2] };
    let levels = abi::Levels { serial, count: sessions.len() as u32, master: st.master, chosen: st.chosen, output: resolve(&outputs, st.chosen), peak };
    (levels, sessions)
}
