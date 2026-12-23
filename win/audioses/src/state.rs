//! What this process knows about sessions and volumes, under one lock.
//!
//! The kernel (`Control`) has every session of every process with its
//! level, its name and how many of its streams run, and is asked each time.
//! Naming a session makes it, so one a program only has a control of is
//! seen by other programs too; it lasts until the process ends. Kept here for this process's
//! sessions is what the kernel has no place for: a name of more than 63
//! units, the icon, the grouping and the channels' volumes.
//!
//! Every change this process makes is told from here, with its context
//! (`events.rs`). First what others changed is told, and the kernel's state
//! as last told is moved along, so that nothing is told twice.

use crate::client::{Inner, Shared};
use crate::events::{Events, Source, What};
use crate::os::{self, Lock};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_audioclient::Control;
use opos_com::{E_ACCESSDENIED, Guid};
use opos_winabi::audio::{Level, Levels, MAX_CHANNELS, MAX_SESSIONS, Session};
use opos_winabi::plain::Plain;

/// The mix's channels, which are also a session's and the device's.
pub const CHANNELS: u32 = 2;
/// What OnChannelVolumeChanged calls a change of more than one channel.
const ALL_CHANNELS: u32 = u32::MAX;
/// The units of a name the kernel keeps.
const KERNEL_NAME: usize = 63;

pub static STATE: Lock<State> = Lock::new(State { control: None, own: Vec::new(), events: Events::new() });

/// A session: a GUID (zeros: the default one) within a process.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub id: [u8; 16],
    pub process: u32,
}

impl Key {
    pub fn of(s: &Session) -> Key {
        Key { id: s.id, process: s.process }
    }

    pub fn is_own(&self) -> bool {
        self.process == os::process_id()
    }
}

pub struct State {
    control: Option<Arc<Control>>,
    own: Vec<Own>,
    pub events: Events,
}

/// What only this process knows of one of its sessions.
struct Own {
    id: [u8; 16],
    /// The whole name, of which the kernel has the beginning.
    name: Vec<u16>,
    icon: Vec<u16>,
    grouping: Guid,
    channels: [f32; MAX_CHANNELS],
    clients: Vec<Weak<Inner>>,
}

impl Own {
    fn new(id: [u8; 16]) -> Own {
        let grouping = default_grouping(Key { id, process: os::process_id() });
        Own { id, name: Vec::new(), icon: Vec::new(), grouping, channels: [1.0; MAX_CHANNELS], clients: Vec::new() }
    }
}

/// Windows gives each session a random grouping of its own; here it is made
/// from what names the session, so every process sees the same one.
fn default_grouping(key: Key) -> Guid {
    let g = guid_of(&key.id);
    Guid { a: g.a ^ key.process, b: g.b ^ 0x704F, c: g.c ^ 0x534F, d: g.d }
}

pub fn guid_of(id: &[u8; 16]) -> Guid {
    let [a0, a1, a2, a3, b0, b1, c0, c1, d @ ..] = *id;
    Guid { a: u32::from_le_bytes([a0, a1, a2, a3]), b: u16::from_le_bytes([b0, b1]), c: u16::from_le_bytes([c0, c1]), d }
}

/// A session's name as the kernel has it: up to the zero.
fn kernel_name(s: &Session) -> &[u16] {
    let end = s.name.iter().position(|&c| c == 0).unwrap_or(s.name.len());
    &s.name[..end]
}

impl State {
    fn control(&mut self) -> Result<Arc<Control>, i32> {
        if let Some(c) = &self.control {
            return Ok(c.clone());
        }
        let c = Arc::new(Control::open().map_err(crate::hresult)?);
        self.control = Some(c.clone());
        Ok(c)
    }

    /// Every volume and session there is now.
    pub fn levels(&mut self) -> Result<(Levels, Vec<Session>), i32> {
        let mut sessions = alloc::vec![Session::zeroed(); MAX_SESSIONS];
        let levels = self.control()?.levels(&mut sessions).map_err(crate::hresult)?;
        sessions.truncate(levels.count as usize);
        Ok((levels, sessions))
    }

    fn find(&mut self, key: Key) -> Result<Option<Session>, i32> {
        Ok(self.levels()?.1.into_iter().find(|s| Key::of(s) == key))
    }

    /// A session that is only missing when its process has ended.
    fn known(&mut self, key: Key) -> Result<Session, i32> {
        self.find(key)?.ok_or(crate::hresult(NOT_FOUND))
    }

    /// This process's session `id`, as far as it is kept here.
    fn own(&mut self, id: [u8; 16]) -> &mut Own {
        let k = self.own.iter().position(|o| o.id == id).unwrap_or_else(|| {
            self.own.push(Own::new(id));
            self.own.len() - 1
        });
        &mut self.own[k]
    }

    /// Makes this process's session `id` known to the kernel, if it is not.
    fn enter(&mut self, id: [u8; 16]) -> Result<Session, i32> {
        let key = Key { id, process: os::process_id() };
        if let Some(s) = self.find(key)? {
            return Ok(s);
        }
        self.control()?.name_session(id, &[]).map_err(crate::hresult)?;
        self.look()?;
        self.known(key)
    }

    /// The whole name of session `s`.
    pub fn name(&mut self, s: &Session) -> Vec<u16> {
        let short = kernel_name(s);
        if Key::of(s).is_own() {
            let whole = &self.own(s.id).name;
            if whole.len() > KERNEL_NAME && whole[..KERNEL_NAME] == *short {
                return whole.clone();
            }
        }
        short.to_vec()
    }

    /// Sets a session's level. `context` goes with the event, which there
    /// is only if something changes.
    fn set_level(&mut self, key: Key, change: impl FnOnce(&mut Level), context: Guid) -> Result<(), i32> {
        self.look()?;
        let old = self.known(key)?.level;
        let mut level = old;
        change(&mut level);
        if same(&level, &old) {
            return Ok(());
        }
        self.control()?.set_session(key.id, key.process, level).map_err(crate::hresult)?;
        self.events.heard(key, |s| s.level = level);
        self.events.tell(Source::Session(key), &What::Volume(level, context));
        Ok(())
    }
}

/// STATUS_NOT_FOUND: the session's process has ended.
const NOT_FOUND: i32 = 0xC000_0225_u32 as i32;

pub fn same(a: &Level, b: &Level) -> bool {
    a.volume.to_bits() == b.volume.to_bits() && a.muted == b.muted
}

/// This process's session `id`, made if there is none.
pub fn open(id: [u8; 16]) -> Result<Session, i32> {
    STATE.lock().enter(id)
}

/// A client has been initialized in session `id`: the session's channel
/// volumes are applied to it from now on.
pub fn joined(id: [u8; 16], client: &Shared) {
    let mut st = STATE.lock();
    let own = st.own(id);
    own.clients.retain(|c| c.strong_count() != 0);
    own.clients.push(Arc::downgrade(client));
}

/// Whether session `id` of this process has a client.
pub fn has_clients(id: [u8; 16]) -> bool {
    STATE.lock().own(id).clients.iter().any(|c| c.strong_count() != 0)
}

/// Every volume and session there is now.
pub fn all() -> Result<(Levels, Vec<Session>), i32> {
    STATE.lock().levels()
}

/// The session now; None once its process has ended.
pub fn find(key: Key) -> Result<Option<Session>, i32> {
    STATE.lock().find(key)
}

pub fn name(s: &Session) -> Vec<u16> {
    STATE.lock().name(s)
}

/// Names a session. Only a session's own process can: the kernel keeps
/// names by the caller.
pub fn set_name(key: Key, name: Vec<u16>, context: Guid) -> Result<(), i32> {
    if !key.is_own() {
        return Err(E_ACCESSDENIED);
    }
    let mut st = STATE.lock();
    st.look()?;
    let s = st.known(key)?;
    if st.name(&s) == name {
        return Ok(());
    }
    st.control()?.name_session(key.id, &name).map_err(crate::hresult)?;
    st.events.heard(key, |s| {
        s.name = [0; 64];
        for (to, from) in s.name[..KERNEL_NAME].iter_mut().zip(&name) {
            *to = *from;
        }
    });
    st.own(key.id).name = name.clone();
    st.events.tell(Source::Session(key), &What::Name(name, context));
    Ok(())
}

/// The icon's path; other processes' are not known.
pub fn icon(key: Key) -> Vec<u16> {
    if key.is_own() { STATE.lock().own(key.id).icon.clone() } else { Vec::new() }
}

pub fn set_icon(key: Key, icon: Vec<u16>, context: Guid) -> Result<(), i32> {
    if !key.is_own() {
        return Err(E_ACCESSDENIED);
    }
    let mut st = STATE.lock();
    let own = st.own(key.id);
    if own.icon != icon {
        own.icon = icon.clone();
        st.events.tell(Source::Session(key), &What::Icon(icon, context));
    }
    Ok(())
}

pub fn grouping(key: Key) -> Guid {
    if key.is_own() { STATE.lock().own(key.id).grouping } else { default_grouping(key) }
}

pub fn set_grouping(key: Key, grouping: Guid, context: Guid) -> Result<(), i32> {
    if !key.is_own() {
        return Err(E_ACCESSDENIED);
    }
    let mut st = STATE.lock();
    let own = st.own(key.id);
    if own.grouping != grouping {
        own.grouping = grouping;
        st.events.tell(Source::Session(key), &What::Grouping(grouping, context));
    }
    Ok(())
}

pub fn set_level(key: Key, change: impl FnOnce(&mut Level), context: Guid) -> Result<(), i32> {
    STATE.lock().set_level(key, change, context)
}

/// The channels' volumes of session `key`; other processes' are not known.
pub fn channels(key: Key) -> [f32; MAX_CHANNELS] {
    if key.is_own() { STATE.lock().own(key.id).channels } else { [1.0; MAX_CHANNELS] }
}

/// Sets the volume of channel `only`, or those of all channels (None), from
/// `volumes`, and applies them to the session's streams.
pub fn set_channels(key: Key, only: Option<u32>, volumes: &[f32], context: Guid) -> Result<(), i32> {
    if !key.is_own() {
        return Err(E_ACCESSDENIED);
    }
    // Applied, and let go of, without the lock: a client asks for these
    // volumes, and the last reference to one ends its stream.
    let clients: Vec<Shared> = {
        let mut st = STATE.lock();
        let own = st.own(key.id);
        let first = only.unwrap_or(0) as usize;
        own.channels[first..first + volumes.len()].copy_from_slice(volumes);
        let (channels, clients) = (own.channels, own.clients.iter().filter_map(Weak::upgrade).collect());
        st.events.tell(Source::Session(key), &What::Channels(channels, only.unwrap_or(ALL_CHANNELS), context));
        clients
    };
    // Each is asked, whatever another said; the first failure is told.
    clients.iter().map(|c| c.apply_volumes()).fold(Ok(()), |all, r| if all.is_ok() && r < 0 { Err(r) } else { all })
}

/// Changes the master volume; whether that changed anything. `context` goes
/// with the event, which there is only if it did.
pub fn set_master(change: impl FnOnce(&mut Level), context: Guid) -> Result<bool, i32> {
    let mut st = STATE.lock();
    st.look()?;
    let old = st.levels()?.0.master;
    let mut level = old;
    change(&mut level);
    if same(&level, &old) {
        return Ok(false);
    }
    st.control()?.set_master(level).map_err(crate::hresult)?;
    st.events.heard_master(level);
    st.events.tell(Source::Master, &What::Master(level, context));
    Ok(true)
}
