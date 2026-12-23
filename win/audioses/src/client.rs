//! IAudioClient, IAudioClient2 and IAudioClient3: one object and one face.
//!
//! A client is empty until Initialize gives it a stream (`stream.rs`); its
//! services are objects of their own that share the stream, so they go on
//! working when the client is released first. It makes one of each kind and
//! keeps it, since asking twice gives the same pointer.
//!
//! Measured on Windows 11 (`wasinit.c`, `wasrefs.c`, `wasclnt3.c`): every
//! error and which comes first. Different here: a second Initialize is
//! refused and nothing else (on Windows the client is unusable after it),
//! and there is no exclusive mode. The stream plays on the output the user
//! has chosen, whichever device the client was activated on: the kernel has
//! no stream for another one.

use crate::format::{self, AUTOCONVERTPCM, Header, RATEADJUST};
use crate::object::{Theirs, destroy, face, give, new, of};
use crate::os::Lock;
use crate::stream::{EVENTCALLBACK, LOOPBACK};
use crate::{capture, clock, hr, render, session, volume};
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use opos_com::{E_INVALIDARG, E_NOINTERFACE, E_POINTER, Face, Guid, Head, Kind, S_OK, UNKNOWN, Unknown, guid, query, release};
use opos_winabi::audio::PERIOD;

pub use crate::stream::{Inner, Shared};

const IID_CLIENT: Guid = guid("1CB9AD4C-DBFA-4C32-B178-C2F568A703B2");
const IID_CLIENT2: Guid = guid("726778CD-F60A-4EDA-82DE-E47610CD78AA");
const IID_CLIENT3: Guid = guid("7ED4EE07-8E67-4CD4-8C1A-2B7A5987AD42");
const IID_STREAM_VOLUME: Guid = guid("93014887-242D-4068-8A15-CF5E93B90FE3");
/// IAgileObject, which has no methods: any thread may use the object.
pub const IID_AGILE: Guid = guid("94EA2B94-E9CC-49E0-C0FF-EE64CA8F5B90");

/// The mixer's period in 100 ns.
const PERIOD_TIME: i64 = 100_000;

const SHARED: i32 = 0; // AUDCLNT_SHAREMODE_*
const EXCLUSIVE: i32 = 1;

// AUDCLNT_STREAMFLAGS_* and AUDCLNT_SESSIONFLAGS_*, but for those that mean
// something elsewhere.
const CROSSPROCESS: u32 = 0x0001_0000;
const NOPERSIST: u32 = 0x0008_0000;
const SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const SESSION_FLAGS: u32 = 0x7000_0000;
/// Nowhere documented, but taken by Windows.
const UNNAMED: u32 = 0x0720_0000;
const KNOWN: u32 = CROSSPROCESS | LOOPBACK | EVENTCALLBACK | NOPERSIST | RATEADJUST | SRC_DEFAULT_QUALITY | AUTOCONVERTPCM | SESSION_FLAGS | UNNAMED;

#[repr(C)]
struct Client {
    head: Head,
    face: Face<Table>,
    state: Lock<State>,
}

#[derive(Default)]
struct State {
    stream: Option<Shared>,
    /// One of each kind, by `Service`, made when first asked for.
    services: [Option<Theirs>; SERVICES],
}

#[derive(Clone, Copy)]
enum Service {
    Render,
    Capture,
    Clock,
    Adjustment,
    StreamVolume,
    /// The session's control and volumes, faces of one object.
    Session,
}
const SERVICES: usize = Service::Session as usize + 1;

static KIND: Kind = Kind {
    faces: &[
        (IID_CLIENT, offset_of!(Client, face)),
        (IID_CLIENT2, offset_of!(Client, face)),
        (IID_CLIENT3, offset_of!(Client, face)),
        (IID_AGILE, offset_of!(Client, face)),
    ],
    destroy: destroy::<Client>,
};

/// A new audio client, if that is what `iid` asks for; `out` can be written.
pub fn activate(_output: u32, iid: &Guid, out: *mut *mut c_void) -> i32 {
    if ![IID_CLIENT, IID_CLIENT2, IID_CLIENT3].contains(iid) {
        return E_NOINTERFACE;
    }
    let c = new(|head| Client { head: crate::object::head(&KIND), face: face(&TABLE, head), state: Lock::new(State::default()) });
    // SAFETY: a new object; the caller's `out`.
    unsafe { give(&raw mut (*c).face as *mut c_void, iid, out) }
}

/// Keeps a new object by its first face, with the reference its maker had.
fn keep(object: *mut Head) -> Theirs {
    // SAFETY: a living object, whose first face lies where its kind says;
    // the reference taken here replaces its maker's.
    unsafe {
        let first = object.byte_add((*object).kind.faces[0].1) as *mut c_void;
        let kept = Theirs::new(first);
        release(first);
        kept
    }
}

/// The stream of an initialized client.
///
/// # Safety
/// `this` is a client's face.
unsafe fn stream(this: *mut c_void) -> Result<Shared, i32> {
    // SAFETY: the caller's word.
    unsafe { of::<Client>(this) }.state.lock().stream.clone().ok_or(hr::NOT_INITIALIZED)
}

/// Asks the client's stream, and gives the program what it says.
///
/// # Safety
/// `this` is a client's face; `out` is null or can be written.
unsafe fn tell<T>(this: *mut c_void, out: *mut T, ask: impl FnOnce(&Inner) -> Result<T, i32>) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's word; `out` is checked.
    unsafe {
        match stream(this).and_then(|s| ask(&s)) {
            Ok(value) => out.write(value),
            Err(e) => return e,
        }
    }
    S_OK
}

/// Has the client's stream do something.
///
/// # Safety
/// `this` is a client's face.
unsafe fn act(this: *mut c_void, what: impl FnOnce(&Inner) -> i32) -> i32 {
    // SAFETY: the caller's word.
    match unsafe { stream(this) } {
        Ok(s) => what(&s),
        Err(e) => e,
    }
}

/// Gives an empty client its stream, once `check` has found the format.
///
/// # Safety
/// `this` is a client's face; `session` is null or a GUID.
unsafe fn initialize_with(this: *mut c_void, flags: u32, duration: u64, session: *const Guid, check: impl FnOnce() -> Result<format::Format, i32>) -> Result<(), i32> {
    // SAFETY: the caller's word. A GUID is 16 bytes, whatever they are.
    let (client, id) = unsafe { (of::<Client>(this), if session.is_null() { [0; 16] } else { (session as *const [u8; 16]).read_unaligned() }) };
    let mut state = client.state.lock();
    if state.stream.is_some() {
        return Err(hr::ALREADY_INITIALIZED);
    }
    let stream = Inner::open(check()?, flags, duration, id)?;
    let object = keep(session::object(&stream)?);
    // The session's channels may have been turned down before.
    let result = stream.apply_volumes();
    if result < 0 {
        return Err(result);
    }
    state.services[Service::Session as usize] = Some(object);
    state.stream = Some(stream);
    Ok(())
}

fn result(r: Result<(), i32>) -> i32 {
    r.err().unwrap_or(S_OK)
}

// ---------------------------------------------------------- the table ----

#[repr(C)]
struct Table {
    base: Unknown,
    initialize: unsafe extern "system" fn(*mut c_void, i32, u32, i64, i64, *const c_void, *const Guid) -> i32,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_stream_latency: unsafe extern "system" fn(*mut c_void, *mut i64) -> i32,
    get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    is_format_supported: unsafe extern "system" fn(*mut c_void, i32, *const c_void, *mut *mut c_void) -> i32,
    get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    get_device_period: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> i32,
    start: unsafe extern "system" fn(*mut c_void) -> i32,
    stop: unsafe extern "system" fn(*mut c_void) -> i32,
    reset: unsafe extern "system" fn(*mut c_void) -> i32,
    set_event_handle: unsafe extern "system" fn(*mut c_void, usize) -> i32,
    get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    // IAudioClient2
    is_offload_capable: unsafe extern "system" fn(*mut c_void, i32, *mut i32) -> i32,
    set_client_properties: unsafe extern "system" fn(*mut c_void, *const Properties) -> i32,
    get_buffer_size_limits: unsafe extern "system" fn(*mut c_void, *const c_void, i32, *mut i64, *mut i64) -> i32,
    // IAudioClient3
    get_engine_period: unsafe extern "system" fn(*mut c_void, *const c_void, *mut u32, *mut u32, *mut u32, *mut u32) -> i32,
    get_current_engine_period: unsafe extern "system" fn(*mut c_void, *mut *mut c_void, *mut u32) -> i32,
    initialize_shared: unsafe extern "system" fn(*mut c_void, u32, u32, *const c_void, *const Guid) -> i32,
}

static TABLE: Table = Table {
    base: UNKNOWN,
    initialize,
    get_buffer_size,
    get_stream_latency,
    get_current_padding,
    is_format_supported,
    get_mix_format,
    get_device_period,
    start,
    stop,
    reset,
    set_event_handle,
    get_service,
    is_offload_capable,
    set_client_properties,
    get_buffer_size_limits,
    get_engine_period,
    get_current_engine_period,
    initialize_shared,
};

// -------------------------------------------------------- IAudioClient ----

/// The period is not looked at: in shared mode it is the mixer's.
unsafe extern "system" fn initialize(this: *mut c_void, mode: i32, flags: u32, duration: i64, _period: i64, format: *const c_void, session: *const Guid) -> i32 {
    let check = || {
        match mode {
            SHARED => {}
            EXCLUSIVE => return Err(hr::EXCLUSIVE_MODE_NOT_ALLOWED),
            _ => return Err(E_INVALIDARG),
        }
        if duration < 0 {
            return Err(E_INVALIDARG);
        }
        if flags & !KNOWN != 0 {
            return Err(hr::INVALID_STREAM_FLAG);
        }
        if format.is_null() {
            return Err(E_POINTER);
        }
        // Quality is one of a conversion; a session of several programs has
        // nobody to keep its volume for.
        if (flags & SRC_DEFAULT_QUALITY != 0 && flags & AUTOCONVERTPCM == 0) || (flags & CROSSPROCESS != 0 && flags & NOPERSIST != 0) {
            return Err(E_INVALIDARG);
        }
        // SAFETY: a WAVEFORMATEX, by the interface's rules.
        unsafe { Header::read(format) }.taken(flags)
    };
    // SAFETY: a client's face, and null or a GUID, by COM's rules.
    result(unsafe { initialize_with(this, flags, duration.max(0) as u64, session, check) })
}

unsafe extern "system" fn get_buffer_size(this: *mut c_void, out: *mut u32) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { tell(this, out, |s| Ok(s.size())) }
}

/// Windows says 0 for a shared stream.
unsafe extern "system" fn get_stream_latency(this: *mut c_void, out: *mut i64) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { tell(this, out, |_| Ok(0)) }
}

unsafe extern "system" fn get_current_padding(this: *mut c_void, out: *mut u32) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { tell(this, out, Inner::padding) }
}

unsafe extern "system" fn is_format_supported(_this: *mut c_void, mode: i32, format: *const c_void, closest: *mut *mut c_void) -> i32 {
    if mode == SHARED && closest.is_null() {
        return E_POINTER;
    }
    // SAFETY: null or writable, and a WAVEFORMATEX, by the interface's rules.
    unsafe {
        if !closest.is_null() {
            closest.write(null_mut());
        }
        if format.is_null() {
            return E_POINTER;
        }
        match mode {
            SHARED => {}
            EXCLUSIVE => return hr::EXCLUSIVE_MODE_NOT_ALLOWED,
            _ => return E_INVALIDARG,
        }
        match Header::read(format).supported() {
            opos_com::S_FALSE => match format::give_mix(closest) {
                S_OK => opos_com::S_FALSE,
                e => e,
            },
            result => result,
        }
    }
}

unsafe extern "system" fn get_mix_format(_this: *mut c_void, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { format::give_mix(out) }
}

unsafe extern "system" fn get_device_period(_this: *mut c_void, usual: *mut i64, least: *mut i64) -> i32 {
    if usual.is_null() && least.is_null() {
        return E_POINTER;
    }
    for out in [usual, least] {
        if !out.is_null() {
            // SAFETY: checked; by COM's rules it can be written.
            unsafe { out.write(PERIOD_TIME) };
        }
    }
    S_OK
}

unsafe extern "system" fn start(this: *mut c_void) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { act(this, Inner::start) }
}

unsafe extern "system" fn stop(this: *mut c_void) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { act(this, Inner::stop) }
}

unsafe extern "system" fn reset(this: *mut c_void) -> i32 {
    // SAFETY: a client's face, by COM's rules.
    unsafe { act(this, Inner::reset) }
}

unsafe extern "system" fn set_event_handle(this: *mut c_void, event: usize) -> i32 {
    if event == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: a client's face, by COM's rules.
    unsafe { act(this, |s| s.set_event(event)) }
}

/// The service an interface belongs to; None for all that Windows has no
/// service for, such as IAudioClock2, which only IAudioClock leads to.
fn service_of(iid: &Guid) -> Option<Service> {
    [
        (render::IID_RENDER, Service::Render),
        (capture::IID_CAPTURE, Service::Capture),
        (clock::IID_CLOCK, Service::Clock),
        (clock::IID_ADJUSTMENT, Service::Adjustment),
        (IID_STREAM_VOLUME, Service::StreamVolume),
        (session::IID_CONTROL, Service::Session),
        (session::IID_SIMPLE_VOLUME, Service::Session),
        (session::IID_CHANNEL_VOLUME, Service::Session),
    ]
    .into_iter()
    .find_map(|(id, service)| (id == *iid).then_some(service))
}

impl State {
    /// The interface pointer of a service, whose reference stays ours.
    fn service(&mut self, service: Service) -> Result<*mut c_void, i32> {
        let stream = self.stream.as_ref().ok_or(hr::NOT_INITIALIZED)?;
        match service {
            Service::Render if stream.is_loopback() => return Err(hr::WRONG_ENDPOINT_TYPE),
            Service::Capture if !stream.is_loopback() => return Err(hr::WRONG_ENDPOINT_TYPE),
            Service::Adjustment if !stream.is_adjustable() => return Err(E_INVALIDARG),
            _ => {}
        }
        let kept = &mut self.services[service as usize];
        if let Some(object) = kept {
            return Ok(object.raw());
        }
        let stream = stream.clone();
        let object = match service {
            Service::Render => keep(render::service(stream)),
            Service::Capture => keep(capture::service(stream)),
            Service::Clock => keep(clock::service(stream)),
            Service::Adjustment => keep(clock::adjustment(stream)),
            Service::StreamVolume => {
                let mut face = null_mut();
                let result = volume::stream(stream, &mut face);
                if result < 0 {
                    return Err(result);
                }
                // SAFETY: a new object, whose only reference is given up
                // for the one taken.
                unsafe {
                    let object = Theirs::new(face);
                    release(face);
                    object
                }
            }
            Service::Session => keep(session::object(&stream)?), // made by Initialize
        };
        Ok(kept.insert(object).raw())
    }
}

unsafe extern "system" fn get_service(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: a client's face, by COM's rules; `out` is checked, and `iid`
    // is before it is read.
    unsafe {
        out.write(null_mut());
        let Some(service) = iid.as_ref().and_then(service_of) else { return E_NOINTERFACE };
        // Held while it is queried, so that the object stays.
        let mut state = of::<Client>(this).state.lock();
        match state.service(service) {
            Ok(object) => query(object, iid, out),
            Err(e) => e,
        }
    }
}

// ------------------------------------------------------- IAudioClient2 ----

/// AudioClientProperties; the options came with Windows 8.1.
#[repr(C)]
struct Properties {
    bytes: u32,
    offload: i32,
    category: i32,
    options: u32,
}

const WITHOUT_OPTIONS: u32 = 12;
const WITH_OPTIONS: u32 = size_of::<Properties>() as u32;
const KNOWN_OPTIONS: u32 = 0xF;
const POST_VOLUME_LOOPBACK: u32 = 8;

/// Whether it is an AUDIO_STREAM_CATEGORY.
fn is_category(category: i32) -> bool {
    (0..=14).contains(&category)
}

/// No output takes over the mixer's work.
unsafe extern "system" fn is_offload_capable(_this: *mut c_void, category: i32, out: *mut i32) -> i32 {
    if out.is_null() || !is_category(category) {
        return E_INVALIDARG;
    }
    // SAFETY: checked; by COM's rules it can be written.
    unsafe { out.write(0) };
    S_OK
}

/// Checked and not kept: the mixer treats every category alike and has no
/// effects that raw streams could go around.
unsafe extern "system" fn set_client_properties(this: *mut c_void, p: *const Properties) -> i32 {
    if p.is_null() {
        return E_POINTER;
    }
    // SAFETY: a client's face, by COM's rules; `bytes` says how much of the
    // properties there is, and no more is read.
    unsafe {
        if of::<Client>(this).state.lock().stream.is_some() {
            return hr::ALREADY_INITIALIZED;
        }
        let options = match (*p).bytes {
            WITHOUT_OPTIONS => 0,
            WITH_OPTIONS => (*p).options,
            _ => return E_INVALIDARG,
        };
        if !is_category((*p).category) || options & !KNOWN_OPTIONS != 0 {
            return E_INVALIDARG;
        }
        if (*p).offload != 0 {
            return hr::ENDPOINT_OFFLOAD_NOT_CAPABLE;
        }
        if options & POST_VOLUME_LOOPBACK != 0 {
            return hr::POST_VOLUME_LOOPBACK_UNSUPPORTED;
        }
    }
    S_OK
}

/// Only for streams an output takes over.
unsafe extern "system" fn get_buffer_size_limits(_this: *mut c_void, _format: *const c_void, _on_event: i32, _least: *mut i64, _most: *mut i64) -> i32 {
    hr::OFFLOAD_MODE_ONLY
}

// ------------------------------------------------------- IAudioClient3 ----

/// The mixer has one period: the usual one, the step to the next, the
/// shortest and the longest.
unsafe extern "system" fn get_engine_period(
    _this: *mut c_void,
    format: *const c_void,
    usual: *mut u32,
    step: *mut u32,
    least: *mut u32,
    most: *mut u32,
) -> i32 {
    let outs = [usual, step, least, most];
    if format.is_null() || outs.iter().any(|out| out.is_null()) {
        return E_INVALIDARG;
    }
    // SAFETY: a WAVEFORMATEX, by the interface's rules; the others are
    // checked and can be written.
    unsafe {
        let known = Header::read(format).is_paced_as_mix();
        for out in outs {
            out.write(if known { PERIOD } else { 0 });
        }
        if known { S_OK } else { hr::UNSUPPORTED_FORMAT }
    }
}

unsafe extern "system" fn get_current_engine_period(_this: *mut c_void, format: *mut *mut c_void, period: *mut u32) -> i32 {
    if format.is_null() || period.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked; by COM's rules both can be written.
    unsafe {
        period.write(PERIOD);
        format::give_mix(format)
    }
}

/// Of the success only Microsoft's documentation is known (Windows refuses
/// the flag that all our measuring streams have). The buffer is the
/// smallest there is.
unsafe extern "system" fn initialize_shared(this: *mut c_void, flags: u32, period: u32, format: *const c_void, session: *const Guid) -> i32 {
    if flags & !(EVENTCALLBACK | SESSION_FLAGS) != 0 {
        return hr::INVALID_STREAM_FLAG;
    }
    let check = || {
        if format.is_null() {
            return Err(E_POINTER);
        }
        if period != PERIOD {
            return Err(hr::INVALID_DEVICE_PERIOD);
        }
        // SAFETY: a WAVEFORMATEX, by the interface's rules.
        unsafe { Header::read(format) }.taken(0)
    };
    // SAFETY: a client's face, and null or a GUID, by COM's rules.
    result(unsafe { initialize_with(this, flags, 0, session, check) })
}
