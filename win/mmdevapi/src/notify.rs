//! Telling programs of device changes (IMMNotificationClient).
//!
//! Measured on Windows 11 (`wasnotify.c`): the list of clients belongs to
//! the process; a client may be in it twice and then leaves it twice; its
//! references are its own business: nothing here calls AddRef, Release or
//! QueryInterface, as Microsoft's documentation says. The callbacks follow
//! that documentation: a new default device is told once for each role.
//!
//! One thread, there while somebody is registered, waits for the audio
//! devices' serial to move and compares the endpoints with those it knew.
//! It calls clients without holding the lock, so a callback may register
//! and unregister. As a client can be gone once Unregister returns, that
//! waits for a call in progress.

use crate::endpoint::{E_NOTFOUND, Endpoints};
use crate::os::{Condition, Lock, spawn, thread_id};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::ptr::null;
use opos_audioclient::Control;
use opos_com::{E_OUTOFMEMORY, Guid, S_OK, Unknown};

/// The longest Unregister waits for a callback, in ms. Only a process that
/// ends needs a limit: its other threads are gone, one maybe in a callback.
const PATIENCE: u32 = 2_000;

const E_RENDER: i32 = 0;
/// eConsole, eMultimedia, eCommunications.
const ROLES: [i32; 3] = [0, 1, 2];

/// IMMNotificationClient's table. OnPropertyValueChanged gets its
/// PROPERTYKEY by value, which is by address in the calling convention; no
/// property here ever changes.
#[repr(C)]
struct ClientTable {
    base: Unknown,
    on_device_state_changed: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
    on_device_added: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    on_device_removed: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    on_default_device_changed: unsafe extern "system" fn(*mut c_void, i32, i32, *const u16) -> i32,
    on_property_value_changed: unsafe extern "system" fn(*mut c_void, *const u16, *const (Guid, u32)) -> i32,
}

struct Clients {
    /// Each registration: its number and the client's address.
    list: Vec<(u64, usize)>,
    next: u64,
    /// What the thread waits on, while there is one.
    watch: Option<Arc<Control>>,
    /// The calls in progress: the registration and the thread. A thread
    /// whose clients have all gone may still be in its last one while the
    /// next thread is at work.
    calls: Vec<(u64, u32)>,
}

static CLIENTS: Lock<Clients> = Lock::new(Clients { list: Vec::new(), next: 0, watch: None, calls: Vec::new() });
/// Woken when a call has returned.
static CALLED: Condition = Condition::new();

/// What a new thread starts with.
struct Watch {
    control: Arc<Control>,
    known: Endpoints,
}

/// RegisterEndpointNotificationCallback for a `client` that is not null.
/// Without audio devices to watch it succeeds and is never called.
pub fn register(client: *mut c_void) -> i32 {
    let mut clients = CLIENTS.lock();
    if clients.watch.is_none()
        && let Ok(control) = Control::open()
        && let Ok(known) = Endpoints::read(&control)
    {
        // What changes from here on is told.
        let control = Arc::new(control);
        let watch = Box::into_raw(Box::new(Watch { control: control.clone(), known }));
        if !spawn(watcher, watch as *mut c_void) {
            // SAFETY: no thread has it.
            drop(unsafe { Box::from_raw(watch) });
            return E_OUTOFMEMORY;
        }
        clients.watch = Some(control);
    }
    let number = clients.next;
    clients.next += 1;
    clients.list.push((number, client as usize));
    S_OK
}

/// UnregisterEndpointNotificationCallback for a `client` that is not null.
/// It is not called again for this registration once this returns (or, from
/// inside its callback, once that returns). The last one ends the thread.
pub fn unregister(client: *mut c_void) -> i32 {
    let mut clients = CLIENTS.lock();
    let Some(at) = clients.list.iter().position(|c| c.1 == client as usize) else { return E_NOTFOUND };
    let (number, _) = clients.list.remove(at);
    if clients.list.is_empty()
        && let Some(control) = clients.watch.take()
    {
        control.cancel();
    }
    let me = thread_id();
    while clients.calls.iter().any(|c| c.0 == number && c.1 != me) {
        if !clients.wait(&CALLED, PATIENCE) {
            break;
        }
    }
    S_OK
}

/// The thread: ends when the last client has left.
unsafe extern "system" fn watcher(watch: *mut c_void) -> u32 {
    // SAFETY: `register` gave it to this thread alone.
    let Watch { control, mut known } = *unsafe { Box::from_raw(watch as *mut Watch) };
    while let Ok(serial) = control.wait(known.serial, u32::MAX) {
        match Endpoints::read(&control) {
            Ok(now) => {
                tell(&control, &known, &now);
                known = now;
            }
            Err(_) => known.serial = serial, // the next change may work
        }
    }
    // Cancelled, or the wait broke: then the next client starts another.
    let mut clients = CLIENTS.lock();
    if clients.watch.as_ref().is_some_and(|w| Arc::ptr_eq(w, &control)) {
        clients.watch = None;
    }
    0
}

/// Tells every client what is different: devices that went and came, their
/// states, then the default.
fn tell(watch: &Arc<Control>, before: &Endpoints, now: &Endpoints) {
    for old in before.all.iter().filter(|e| now.find(e.id_text()).is_none()) {
        // SAFETY: `each` gives living clients; the id is NUL-terminated and
        // stays for the call.
        each(watch, |client, table| unsafe { (table.on_device_removed)(client, old.id.as_ptr()) });
    }
    for new in &now.all {
        match before.find(new.id_text()) {
            // SAFETY: as above.
            None => each(watch, |client, table| unsafe { (table.on_device_added)(client, new.id.as_ptr()) }),
            // SAFETY: as above.
            Some(old) if old.state != new.state => each(watch, |client, table| unsafe { (table.on_device_state_changed)(client, new.id.as_ptr(), new.state) }),
            Some(_) => {}
        }
    }
    let default = now.default().map(|e| e.id);
    if default != before.default().map(|e| e.id) {
        let id = default.as_ref().map_or(null(), |id| id.as_ptr());
        for role in ROLES {
            // SAFETY: as above; null says that there is no device.
            each(watch, |client, table| unsafe { (table.on_default_device_changed)(client, E_RENDER, role, id) });
        }
    }
}

/// Calls `f` for each registration there is now, except those that go
/// before their turn; for none once `watch` is no longer the one in use.
/// What a client answers means nothing.
fn each(watch: &Arc<Control>, f: impl Fn(*mut c_void, &ClientTable) -> i32) {
    let me = thread_id();
    let numbers: Vec<u64> = CLIENTS.lock().list.iter().map(|c| c.0).collect();
    for number in numbers {
        let client = {
            let mut clients = CLIENTS.lock();
            if !clients.watch.as_ref().is_some_and(|w| Arc::ptr_eq(w, watch)) {
                return;
            }
            let Some(&(_, client)) = clients.list.iter().find(|c| c.0 == number) else { continue };
            clients.calls.push((number, me));
            client as *mut c_void
        };
        // SAFETY: a program keeps a client while it is registered, and
        // Unregister waits for `calls`.
        f(client, unsafe { &**(client as *const *const ClientTable) });
        CLIENTS.lock().calls.retain(|c| c.1 != me);
        CALLED.wake_all();
    }
}
