//! Class objects: where a class comes from, and when its DLL goes.
//!
//! A class is looked for among the objects the caller's apartment
//! registered (CoRegisterClassObject), the newest first; then, after its
//! TreatAs keys, in the DLLs loaded already, which stay a class's server
//! while they are loaded, whatever becomes of its key; in the registry, the
//! user's part before the machine's; among ole32's own classes
//! (`marshal.rs`) and OpOS's (`opos_com::CLASSES`). Measured on Windows 11
//! (`win/tests/c/com{class,reg,unload,aggr}.c`):
//!
//! * ThreadingModel says where a class lives: none, "" and Single in the
//!   main STA, Apartment in any STA, Free in the MTA, Both everywhere,
//!   Neutral nowhere a thread is. Other text is an error, also for a class
//!   that is loaded or gets registered. A handler lives everywhere, whatever
//!   its ThreadingModel says;
//! * a DLL is asked (DllCanUnloadNow) at CoFreeUnusedLibraries and when the
//!   last apartment that used it ends. It goes once no apartment uses it, 10
//!   minutes after it first agreed to if its first class was Both or Free.
//!   The process's last CoUninitialize unloads what is left;
//! * the first activation of a class with CoCreateInstanceEx tries one
//!   interface after another until the class factory makes one; later ones
//!   only try the first;
//! * where the first activation fails, or the DLL has no class object, the
//!   class's handler (InprocHandler32) is tried, if the caller allows one
//!   (CLSCTX_ALL does), and its error is the caller's: "not registered" if
//!   there is none.
//!
//! **Different from Windows:**
//!
//! * Where Windows makes an object in another apartment and gives a proxy,
//!   we have none and say E_NOINTERFACE, as Windows does for an interface
//!   without a proxy. So IUnknown and IClassFactory fail too, and the DLL's
//!   own errors do not show;
//! * Windows takes and gives back a few more references in a class's first
//!   activation, and asks a registered object for IMarshal when it goes. The
//!   counts in between and after are the same;
//! * DLLs that go in one call go in the order they were loaded (Windows:
//!   the order of its hash table);
//! * registered objects are for this process only: there is no service that
//!   would hand them to others.

use crate::apartment::{self, Apartment};
use crate::registry::{self, ERROR_FILE_NOT_FOUND, KEY_READ, MACHINE, ROOTS};
use crate::sys::*;
use crate::{marshal, names};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::mem::{take, transmute};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::{CLASSES, FactoryTable, Guid, IID_ICLASSFACTORY};

// CLSCTX: where a class may run.
const INPROC_SERVER: u32 = 1;
const INPROC_HANDLER: u32 = 2;
/// What CoRegisterClassObject takes: INPROC_SERVER, LOCAL_SERVER,
/// INPROC_SERVER16 and REMOTE_SERVER.
const REGISTERED: u32 = 0x1D;
/// LOCAL_SERVER and REMOTE_SERVER: for other processes.
const ELSEWHERE: u32 = 0x14;
const NO_CUSTOM_MARSHAL: u32 = 0x1000;
/// The servers for another processor: no new DLL is loaded with these.
const PROCESSORS: u32 = 0x030C_0000;
/// CoCreateInstanceFromApp: only classes of the system.
const APPCONTAINER: u32 = 0x40_0000;
const INVALID: u32 = 0x7820_0BE0;

// REGCLS.
const MULTIPLEUSE: u32 = 1;
const MULTI_SEPARATE: u32 = 2;
const SUSPENDED: u32 = 4;

const KEY_WRITE: u32 = 0x2_0006;
const REG_SZ: u32 = 1;

const LOAD_WITH_ALTERED_SEARCH_PATH: u32 = 8;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;

const NO_CLASS: Guid = Guid { a: 0, b: 0, c: 0, d: [0; 8] };
/// TreatAs keys followed before it counts as a circle.
const MOST_TREAT_AS: usize = 1000;
/// CoFreeUnusedLibraries: how long an unused DLL stays.
const UNLOAD_DELAY: u32 = 600_000;

type DllGetClassObject = unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut c_void) -> i32;
type DllCanUnloadNow = unsafe extern "system" fn() -> i32;

// --------------------------------------------------------- registry ----

/// Where a class's objects may live.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Main,
    Apartment,
    Both,
    Free,
    Neutral,
}

impl Model {
    fn read(text: &[u16]) -> Option<Model> {
        const NAMES: [(&str, Model); 6] = [("", Model::Main), ("Single", Model::Main), ("Apartment", Model::Apartment), ("Both", Model::Both), ("Free", Model::Free), ("Neutral", Model::Neutral)];
        let text = trim(text, b' ');
        let same = |name: &str| name.len() == text.len() && name.bytes().zip(text).all(|(a, &b)| u8::try_from(b).is_ok_and(|b| a.eq_ignore_ascii_case(&b)));
        NAMES.iter().find(|(name, _)| same(name)).map(|&(_, model)| model)
    }

    fn lives_in(self, apartment: Apartment) -> bool {
        match self {
            Model::Main => apartment::main() == Some(apartment),
            Model::Apartment => apartment != Apartment::Mta,
            Model::Both => true,
            Model::Free => apartment == Apartment::Mta,
            Model::Neutral => false,
        }
    }
}

/// `text` without `c` at its ends.
fn trim(mut text: &[u16], c: u8) -> &[u16] {
    while let [first, rest @ ..] = text
        && *first == u16::from(c)
    {
        text = rest;
    }
    while let [rest @ .., last] = text
        && *last == u16::from(c)
    {
        text = rest;
    }
    text
}

/// What the registry says of a class's DLL.
struct Entry {
    file: Vec<u16>,
    model: Model,
    /// INPROC_SERVER or INPROC_HANDLER.
    kind: u32,
}

/// What it says of `kind`, INPROC_SERVER or INPROC_HANDLER.
fn entry(clsid: &Guid, kind: u32) -> Result<Option<Entry>, i32> {
    let key = registry::key("CLSID", clsid, if kind == INPROC_SERVER { "\\InprocServer32" } else { "\\InprocHandler32" });
    for root in ROOTS {
        let Some(Ok(file)) = registry::value(root, &key, "", true) else { continue };
        let file = trim(trim(&file, b' '), b'"');
        if file.is_empty() {
            continue;
        }
        let model = match registry::value(root, &key, "ThreadingModel", true) {
            _ if kind == INPROC_HANDLER => Model::Both,
            Some(Ok(text)) => Model::read(&text).ok_or(REGDB_E_BADTHREADINGMODEL)?,
            Some(Err(e)) if e != ERROR_FILE_NOT_FOUND => return Err(from_win32(e)),
            _ => Model::Main,
        };
        return Ok(Some(Entry { file: file.iter().copied().chain([0]).collect(), model, kind }));
    }
    Ok(None)
}

/// The class that the default value of a key names, the user's before the
/// machine's. Err if that is no GUID.
fn class_in(branch: &str, id: &Guid, below: &str) -> Result<Option<Guid>, ()> {
    let Some(Ok(text)) = registry::default(&registry::key(branch, id, below), true) else { return Ok(None) };
    let mut class = NO_CLASS;
    if names::parse(&text, &mut class) { Ok(Some(class)) } else { Err(()) }
}

/// The class a class's TreatAs key names.
fn treat_as(clsid: &Guid) -> Result<Option<Guid>, ()> {
    class_in("CLSID", clsid, "\\TreatAs")
}

/// The class that carries interface `iid` between apartments.
pub fn registered_proxy(iid: &Guid) -> Option<Guid> {
    class_in("Interface", iid, "\\ProxyStubClsid32").ok().flatten()
}

/// Where a class's TreatAs keys lead.
fn stand_in(clsid: &Guid) -> Result<Guid, i32> {
    let mut class = *clsid;
    for _ in 0..MOST_TREAT_AS {
        match treat_as(&class) {
            Ok(None) => return Ok(class),
            Ok(Some(next)) if next != class => class = next,
            _ => break,
        }
    }
    Err(REGDB_E_INVALIDVALUE)
}

/// CoGetTreatAsClass: S_FALSE and the class itself if no other stands in.
///
/// # Safety
/// `clsid` points to a GUID, `out` is null or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetTreatAsClass(clsid: *const Guid, out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let (class, status) = match treat_as(&*clsid) {
            Ok(Some(other)) => (other, S_OK),
            Ok(None) => (*clsid, S_FALSE),
            Err(()) => (NO_CLASS, CO_E_CLASSSTRING),
        };
        out.write(class);
        status
    }
}

/// CoTreatAsClass: writes the machine's TreatAs key; `new` as GUID_NULL or
/// `old` itself takes it away.
///
/// # Safety
/// `old` and `new` point to GUIDs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoTreatAsClass(old: *const Guid, new: *const Guid) -> i32 {
    // SAFETY: the caller's contract; NUL-terminated names and places for keys.
    unsafe {
        let (old, new) = (&*old, &*new);
        let name = registry::path(&registry::key("CLSID", old, ""));
        let mut key = 0;
        let mut opened = |root, access| RegOpenKeyExW(root, name.as_ptr(), 0, access, &mut key) == 0;
        if !opened(MACHINE, KEY_WRITE) {
            for root in ROOTS {
                if opened(root, KEY_READ) {
                    RegCloseKey(key);
                    return REGDB_E_WRITEREGDB;
                }
            }
            return REGDB_E_CLASSNOTREG;
        }
        let below = wide_z("TreatAs");
        let error = if *new == NO_CLASS || new == old {
            Some(RegDeleteKeyW(key, below.as_ptr())).filter(|&e| e != ERROR_FILE_NOT_FOUND).unwrap_or(0)
        } else {
            let mut sub = 0;
            let mut e = RegCreateKeyExW(key, below.as_ptr(), 0, null(), 0, KEY_WRITE, 0, &mut sub, null_mut());
            if e == 0 {
                let text = names::guid_text(new);
                e = RegSetValueExW(sub, null(), 0, REG_SZ, text.as_ptr().cast(), size_of_val(&text) as u32);
                RegCloseKey(sub);
            }
            e
        };
        RegCloseKey(key);
        if error == 0 { S_OK } else { REGDB_E_WRITEREGDB }
    }
}

// ---------------------------------------------------- loaded servers ----

struct Dll {
    /// As the registry has it (another spelling is another entry).
    file: Vec<u16>,
    module: usize,
    get: DllGetClassObject,
    can_unload: Option<DllCanUnloadNow>,
    classes: Vec<Class>,
    /// Apartments that got a class object from it.
    users: Vec<Apartment>,
    /// It stays for a while when it has become unused.
    lasting: bool,
    /// It agreed to go; from this time on (GetTickCount64) it does.
    goes: Option<u64>,
    /// Threads that ask it right now: it cannot go.
    asking: u32,
}

struct Class {
    clsid: Guid,
    kind: u32,
    model: Model,
}

static DLLS: Lock<Vec<Dll>> = Lock::new(Vec::new());

/// A class's server for the caller; `fresh` if it was not used before.
struct Server {
    get: DllGetClassObject,
    fresh: bool,
}

impl Dll {
    /// What tells the entry from others while it is there (one module can
    /// have two entries).
    fn id(&self) -> usize {
        self.file.as_ptr() as usize
    }

    /// `apartment` uses class `class` of it.
    fn used(&mut self, class: usize, apartment: Apartment, fresh: bool) -> Result<Server, i32> {
        if !self.classes[class].model.lives_in(apartment) {
            return Err(E_NOINTERFACE);
        }
        if !self.users.contains(&apartment) {
            self.users.push(apartment);
        }
        self.goes = None;
        Ok(Server { get: self.get, fresh })
    }
}

/// The server (or handler: `kind`) of a class that is loaded already.
fn loaded(clsid: &Guid, kind: u32, apartment: Apartment) -> Option<Result<Server, i32>> {
    DLLS.lock().iter_mut().find_map(|dll| {
        let class = dll.classes.iter().position(|c| c.clsid == *clsid && c.kind == kind)?;
        Some(dll.used(class, apartment, false))
    })
}

/// Loads a class's DLL, if it is not loaded.
fn load(clsid: &Guid, entry: Entry, flags: u32, apartment: Apartment) -> Result<Server, i32> {
    let Entry { file, model, kind } = entry;
    // SAFETY: a NUL-terminated name; the DLL's entry points have the types
    // that COM gives them.
    let (module, get, can_unload) = unsafe {
        let module = LoadLibraryExW(file.as_ptr(), 0, flags);
        if module == 0 {
            return Err(from_win32(GetLastError()));
        }
        let get = GetProcAddress(module, c"DllGetClassObject".as_ptr().cast());
        if get == 0 || !model.lives_in(apartment) {
            FreeLibrary(module);
            return Err(if get == 0 { CO_E_ERRORINDLL } else { E_NOINTERFACE });
        }
        let can_unload = GetProcAddress(module, c"DllCanUnloadNow".as_ptr().cast());
        (module, transmute::<usize, DllGetClassObject>(get), transmute::<usize, Option<DllCanUnloadNow>>(can_unload))
    };
    let mut dlls = DLLS.lock();
    let known = dlls.iter().position(|d| d.file == file);
    let at = known.unwrap_or(dlls.len());
    if known.is_none() {
        let lasting = matches!(model, Model::Both | Model::Free);
        dlls.push(Dll { file, module, get, can_unload, classes: Vec::new(), users: Vec::new(), lasting, goes: None, asking: 0 });
    }
    let dll = &mut dlls[at];
    dll.classes.push(Class { clsid: *clsid, kind, model });
    let server = dll.used(dll.classes.len() - 1, apartment, true);
    drop(dlls);
    if known.is_some() {
        // SAFETY: loaded above; the entry has a reference of its own.
        unsafe { FreeLibrary(module) };
    }
    server
}

/// Asks the DLLs that `chosen` picks whether they can go. Those that agree
/// are no longer used by `apartment`, once their time has come, and go when
/// nobody uses them.
fn unload(apartment: Apartment, delay: u32, mut chosen: impl FnMut(&mut Dll) -> bool) {
    let mut asked = Vec::new();
    for d in DLLS.lock().iter_mut().filter_map(|d| chosen(d).then_some(d)) {
        if let Some(can_unload) = d.can_unload {
            d.asking += 1;
            asked.push((d.id(), can_unload));
        }
    }
    // SAFETY: the DLLs' entry points; `asking` keeps them loaded.
    let answers: Vec<(usize, bool)> = asked.into_iter().map(|(id, can_unload)| (id, unsafe { can_unload() } == S_OK)).collect();
    // SAFETY: a plain call.
    let now = unsafe { GetTickCount64() };
    let mut gone = Vec::new();
    DLLS.lock().retain_mut(|d| {
        let Some(&(_, agreed)) = answers.iter().find(|(id, _)| *id == d.id()) else { return true };
        d.asking -= 1;
        if !agreed {
            d.goes = None;
            return true;
        }
        let goes = d.goes.unwrap_or(u64::MAX).min(now + u64::from(delay));
        d.goes = Some(goes);
        if d.lasting && now < goes {
            return true;
        }
        d.users.retain(|&a| a != apartment);
        let stays = !d.users.is_empty() || d.asking > 0;
        if !stays {
            gone.push(d.module);
        }
        stays
    });
    free(gone);
}

/// Gives back the references of DLLs whose entries are gone.
fn free(modules: Vec<usize>) {
    for module in modules {
        // SAFETY: the entry's reference.
        unsafe { FreeLibrary(module) };
    }
}

/// An apartment has no thread left.
pub fn apartment_ends(apartment: Apartment) {
    let mut left = Vec::new();
    OBJECTS.lock().retain_mut(|o| {
        let stays = o.apartment != apartment;
        if !stays {
            left.push(o.object.clone());
        }
        stays
    });
    drop(left); // the references, without the lock
    unload(apartment, UNLOAD_DELAY, |d| {
        let before = d.users.len();
        d.users.retain(|&a| a != apartment);
        before > 0 && d.users.is_empty()
    });
}

/// No thread of the process is in an apartment any more.
pub fn process_ends() {
    let mut gone = Vec::new();
    DLLS.lock().retain(|d| {
        let stays = !d.users.is_empty() || d.asking > 0; // a thread came in just now
        if !stays {
            gone.push(d.module);
        }
        stays
    });
    free(gone);
}

#[unsafe(no_mangle)]
pub extern "system" fn CoFreeUnusedLibraries() {
    CoFreeUnusedLibrariesEx(u32::MAX, 0);
}

/// CoFreeUnusedLibrariesEx: `delay` in milliseconds, or INFINITE for the
/// usual one.
#[unsafe(no_mangle)]
pub extern "system" fn CoFreeUnusedLibrariesEx(delay: u32, _reserved: u32) {
    if let Some(apartment) = apartment::current() {
        unload(apartment, if delay == u32::MAX { UNLOAD_DELAY } else { delay }, |_| true);
    }
}

/// CoLoadLibrary: COM never frees it by itself, whatever `_auto_free` says.
///
/// # Safety
/// `name` is null or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoLoadLibrary(name: *const u16, _auto_free: i32) -> usize {
    // SAFETY: the caller's contract.
    unsafe { LoadLibraryExW(name, 0, LOAD_WITH_ALTERED_SEARCH_PATH) }
}

/// CoFreeLibrary.
///
/// # Safety
/// `module` is from CoLoadLibrary, and nobody runs its code any more.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoFreeLibrary(module: usize) {
    // SAFETY: the caller's contract.
    unsafe { FreeLibrary(module) };
}

/// CoFreeAllLibraries: nothing, as on Windows (CoUninitialize does it).
#[unsafe(no_mangle)]
pub extern "system" fn CoFreeAllLibraries() {}

// ------------------------------------------------- registered objects ----

struct Object {
    cookie: u32,
    clsid: Guid,
    /// Shared with a CoGetClassObject under way on another thread. (AddRef
    /// is the program's code: not for when the lock is held.)
    object: Arc<Com>,
    apartment: Apartment,
    /// This process may use it.
    here: bool,
    /// Others may, as far as it is concerned.
    elsewhere: bool,
    /// Who uses it takes it away.
    single: bool,
    suspended: bool,
    /// CoResumeClassObjects has not been there yet.
    unannounced: bool,
}

static OBJECTS: Lock<Vec<Object>> = Lock::new(Vec::new());
static LAST_COOKIE: AtomicU32 = AtomicU32::new(0);
/// CoAddRefServerProcess's count.
static SERVER_USES: AtomicU32 = AtomicU32::new(0);

/// The newest object registered for a class in this apartment.
fn registered(clsid: &Guid, apartment: Apartment) -> Option<Arc<Com>> {
    let mut objects = OBJECTS.lock();
    let o = objects.iter_mut().rev().find(|o| o.clsid == *clsid && o.apartment == apartment && o.here && !o.suspended)?;
    o.here = !o.single;
    Some(o.object.clone())
}

/// CoRegisterClassObject.
///
/// # Safety
/// `clsid` points to a GUID, `object` is null or an interface, `cookie` is
/// null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoRegisterClassObject(clsid: *const Guid, object: *mut c_void, context: u32, flags: u32, cookie: *mut u32) -> i32 {
    if object.is_null() || cookie.is_null() {
        return E_INVALIDARG;
    }
    let Some(apartment) = apartment::current() else { return CO_E_NOTINITIALIZED };
    // SAFETY: the caller's contract.
    unsafe {
        cookie.write(0);
        if context & !REGISTERED != 0 || flags & !(MULTIPLEUSE | MULTI_SEPARATE | SUSPENDED) != 0 {
            return E_INVALIDARG;
        }
        let clsid = *clsid;
        if let Err(e) = entry(&clsid, INPROC_SERVER) {
            return e;
        }
        let Some(object) = Com::share(object) else { return E_INVALIDARG };
        let number = LAST_COOKIE.fetch_add(1, Ordering::Relaxed) + 1;
        let elsewhere = context & ELSEWHERE != 0;
        let suspended = flags & SUSPENDED != 0;
        OBJECTS.lock().push(Object {
            cookie: number,
            clsid,
            object: Arc::new(object),
            apartment,
            here: context & INPROC_SERVER != 0 || flags & MULTIPLEUSE != 0,
            elsewhere,
            single: flags & (MULTIPLEUSE | MULTI_SEPARATE) == 0,
            suspended,
            unannounced: elsewhere && suspended,
        });
        cookie.write(number);
    }
    S_OK
}

/// CoRevokeClassObject: S_OK also for a cookie that is not this apartment's.
#[unsafe(no_mangle)]
pub extern "system" fn CoRevokeClassObject(cookie: u32) -> i32 {
    let Some(apartment) = apartment::current() else { return CO_E_NOTINITIALIZED };
    let mut objects = OBJECTS.lock();
    let gone = objects.iter().position(|o| o.cookie == cookie && o.apartment == apartment).map(|i| objects.remove(i));
    drop(objects);
    drop(gone); // the reference, without the lock
    S_OK
}

/// CoSuspendClassObjects: what other processes could use is not to be had.
#[unsafe(no_mangle)]
pub extern "system" fn CoSuspendClassObjects() -> i32 {
    for o in OBJECTS.lock().iter_mut() {
        o.suspended |= o.elsewhere;
    }
    S_OK
}

/// CoResumeClassObjects: an error if it has nothing new to tell.
#[unsafe(no_mangle)]
pub extern "system" fn CoResumeClassObjects() -> i32 {
    if apartment::current().is_none() {
        return S_OK;
    }
    let mut new = false;
    for o in OBJECTS.lock().iter_mut().filter(|o| o.elsewhere) {
        o.suspended = false;
        new |= take(&mut o.unannounced);
    }
    if new { S_OK } else { RPC_S_INVALID_BOUND }
}

#[unsafe(no_mangle)]
pub extern "system" fn CoAddRefServerProcess() -> u32 {
    SERVER_USES.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// CoReleaseServerProcess: the last use suspends the class objects.
#[unsafe(no_mangle)]
pub extern "system" fn CoReleaseServerProcess() -> u32 {
    let left = SERVER_USES.fetch_sub(1, Ordering::Relaxed).wrapping_sub(1);
    if left == 0 {
        CoSuspendClassObjects();
    }
    left
}

// ------------------------------------------------------- activation ----

/// What a class gave for its class object, or why its DLL is not there;
/// Ok(None): no error, but no object.
struct Found {
    object: Result<Option<Com>, i32>,
    /// It is a DLL's class that was not used before.
    fresh: bool,
}

/// Whether COM can be used here, and with this context.
fn check(context: u32) -> Result<Apartment, i32> {
    let apartment = apartment::current().ok_or(CO_E_NOTINITIALIZED)?;
    match context {
        c if c & INVALID != 0 => Err(E_INVALIDARG),
        c if c & NO_CUSTOM_MARSHAL != 0 => Err(E_ACCESSDENIED),
        _ => Ok(apartment),
    }
}

/// What a class gave for its class object: ours, also with an error.
unsafe fn given(status: i32, object: *mut c_void, fresh: bool) -> Found {
    // SAFETY: the caller's contract.
    let object = unsafe { Com::own(object) };
    Found { object: if status < 0 { Err(status) } else { Ok(object) }, fresh }
}

/// The server of a class that is loaded or in the registry, or else its
/// handler. A server that says nonsense there counts whatever is asked for.
fn installed(clsid: &Guid, context: u32, apartment: Apartment) -> Result<Option<Result<Server, i32>>, i32> {
    if context & APPCONTAINER != 0 {
        return Ok(None);
    }
    let server = entry(clsid, INPROC_SERVER)?;
    let handler = if context & INPROC_HANDLER != 0 { entry(clsid, INPROC_HANDLER)? } else { None };
    for (kind, entry) in [(INPROC_SERVER, server), (INPROC_HANDLER, handler)] {
        if context & kind == 0 {
            continue;
        }
        if let Some(server) = loaded(clsid, kind, apartment) {
            return Ok(Some(server));
        }
        if let Some(entry) = entry.filter(|_| context & PROCESSORS == 0) {
            let path = entry.file.contains(&u16::from(b'\\'));
            return Ok(Some(load(clsid, entry, if path { LOAD_WITH_ALTERED_SEARCH_PATH } else { 0 }, apartment)));
        }
    }
    Ok(None)
}

/// The interface `iid` of a class's class object.
fn class_object(clsid: &Guid, context: u32, iid: &Guid, apartment: Apartment) -> Result<Found, i32> {
    if context & (INPROC_SERVER | APPCONTAINER) == INPROC_SERVER {
        if let Some(object) = registered(clsid, apartment) {
            return Ok(Found { object: object.query(iid).map(Some), fresh: false });
        }
    }
    let clsid = &stand_in(clsid)?;
    let mut object = null_mut();
    let server = if let Some(server) = installed(clsid, context, apartment)? {
        server
    } else if context & INPROC_SERVER == 0 {
        return Err(REGDB_E_CLASSNOTREG);
    // SAFETY: GUIDs and a place for a pointer.
    } else if let Some(status) = unsafe { marshal::own_class(clsid, iid, &mut object) } {
        // SAFETY: what ole32's class gave.
        return Ok(unsafe { given(status, object, false) });
    } else if let Some((_, file)) = CLASSES.iter().find(|(c, _)| c == clsid) {
        load(clsid, Entry { file: wide_z(file), model: Model::Both, kind: INPROC_SERVER }, LOAD_LIBRARY_SEARCH_SYSTEM32, apartment)
    } else {
        return Err(REGDB_E_CLASSNOTREG);
    };
    let server = match server {
        Ok(server) => server,
        Err(E_NOINTERFACE) => return Err(E_NOINTERFACE), // it lives elsewhere: no proxy
        Err(e) => return Ok(Found { object: Err(e), fresh: true }),
    };
    // SAFETY: the DLL's entry point, GUIDs and a place for a pointer.
    unsafe {
        let status = (server.get)(clsid, iid, &mut object);
        Ok(given(status, object, server.fresh))
    }
}

/// Gets the interface `iid` of a class's class object and does `work` with
/// it (`fresh`: see [`Found`]); without one, the error is `none`. If that
/// fails, the class's handler may get its turn.
fn activate<T>(clsid: &Guid, context: u32, iid: &Guid, apartment: Apartment, none: i32, work: &mut dyn FnMut(Com, bool) -> Result<T, i32>) -> Result<T, i32> {
    let Found { object, fresh } = class_object(clsid, context, iid, apartment)?;
    let again = fresh || matches!(object, Ok(None));
    let error = match object.and_then(|object| work(object.ok_or(none)?, fresh)) {
        Err(e) if again && context & (INPROC_SERVER | INPROC_HANDLER) == INPROC_SERVER | INPROC_HANDLER => e,
        done => return done,
    };
    match activate(clsid, context & !INPROC_SERVER, iid, apartment, none, work) {
        Err(REGDB_E_CLASSNOTREG) if error == CLASS_E_CLASSNOTAVAILABLE => Err(error),
        done => done,
    }
}

/// CoGetClassObject: `_server` (another computer) does not matter in-process.
///
/// # Safety
/// COM's: `clsid` points to a GUID, `iid` is null or does, `out` is null or
/// takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetClassObject(clsid: *const Guid, context: u32, _server: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        out.write(null_mut());
        let apartment = match check(context) {
            Ok(_) if iid.is_null() => return E_INVALIDARG,
            Ok(apartment) => apartment,
            Err(e) => return e,
        };
        match activate(&*clsid, context, &*iid, apartment, E_FAIL, &mut |object, _| Ok(object)) {
            Ok(object) => {
                out.write(object.give());
                S_OK
            }
            Err(e) => e,
        }
    }
}

/// MULTI_QI: an interface wanted of a new object, and what came of it.
#[repr(C)]
pub struct Wanted {
    iid: *const Guid,
    object: *mut c_void,
    status: i32,
}

/// Makes an object and gets the wanted interfaces of it.
unsafe fn create(clsid: *const Guid, outer: *mut c_void, context: u32, wanted: &mut [Wanted]) -> i32 {
    let apartment = match check(context) {
        Ok(apartment) => apartment,
        Err(e) => return e,
    };
    if wanted.is_empty() {
        return E_INVALIDARG;
    }
    for w in wanted.iter_mut() {
        if w.iid.is_null() || !w.object.is_null() {
            return E_INVALIDARG;
        }
        w.status = E_NOINTERFACE;
    }
    // SAFETY: the caller's contract; an IClassFactory of the program's, and
    // its object, of which the caller gets the references.
    let made = unsafe {
        activate(&*clsid, context, &IID_ICLASSFACTORY, apartment, E_UNEXPECTED, &mut |factory, fresh| {
            let new = factory.table::<FactoryTable>().create_instance;
            let tries = if fresh { wanted.len() } else { 1 };
            let mut first = 0;
            loop {
                let w = &mut wanted[first];
                w.status = new(factory.raw(), outer, w.iid, &mut w.object);
                if w.status >= 0 {
                    break;
                }
                w.object = null_mut();
                first += 1;
                if first == tries {
                    return Err(w.status);
                }
            }
            let object = wanted[first].object;
            for (_, w) in wanted.iter_mut().enumerate().filter(|&(i, _)| i != first && !object.is_null()) {
                match Com::ask(object, &*w.iid) {
                    Ok(other) => (w.status, w.object) = (S_OK, other.give()),
                    Err(e) => w.status = e,
                }
            }
            Ok(())
        })
    };
    match made {
        Err(e) => {
            wanted.iter_mut().for_each(|w| w.status = e);
            e
        }
        Ok(()) if wanted.iter().all(|w| w.status >= 0) => S_OK,
        Ok(()) => CO_S_NOTALLINTERFACES,
    }
}

/// CoCreateInstance.
///
/// # Safety
/// As CoGetClassObject; `outer` is null or the IUnknown of the object that
/// the new one is to be a part of.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, context: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let mut wanted = [Wanted { iid, object: null_mut(), status: S_OK }];
    // SAFETY: the caller's contract.
    unsafe {
        let status = create(clsid, outer, context, &mut wanted);
        out.write(wanted[0].object);
        status
    }
}

/// CoCreateInstanceEx: several interfaces of one new object.
///
/// # Safety
/// As CoCreateInstance; `wanted` is null or has `count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstanceEx(clsid: *const Guid, outer: *mut c_void, context: u32, _server: *mut c_void, count: u32, wanted: *mut Wanted) -> i32 {
    // SAFETY: the caller's contract.
    unsafe {
        let wanted = if wanted.is_null() { &mut [] } else { core::slice::from_raw_parts_mut(wanted, count as usize) };
        create(clsid, outer, context, wanted)
    }
}

/// CoCreateInstanceFromApp: the same, for the system's classes only.
///
/// # Safety
/// As CoCreateInstanceEx.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCreateInstanceFromApp(clsid: *const Guid, outer: *mut c_void, context: u32, reserved: *mut c_void, count: u32, wanted: *mut Wanted) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { CoCreateInstanceEx(clsid, outer, context | APPCONTAINER, reserved, count, wanted) }
}
