//! The object an apartment is seen as (CoGetObjectContext), and what COM
//! keeps for calls between apartments: security and cancelling.
//!
//! OpOS has no calls between apartments but one: ContextCallback of the
//! MTA's context from an STA, which runs on a thread made for it, as on
//! Windows. The rest answers what Windows 11 answers when there is no proxy
//! and no call (win/tests/c/comapart.c, comcall.c):
//!
//! * an apartment has one context; the token is its address, without a
//!   reference;
//! * CoInitializeSecurity counts once until the last CoUninitialize of the
//!   process, and checks its arguments first;
//! * the blankets of an object that is no proxy are E_NOINTERFACE, those of a
//!   client that did not call RPC_E_CALL_COMPLETE.
//!
//! Different from Windows: ContextCallback into another STA is
//! RPC_E_WRONG_THREAD; there is no neutral apartment (CO_E_NOT_SUPPORTED);
//! contexts keep no properties (E_NOTIMPL).

use crate::apartment::{self, APTTYPE_MAINSTA, APTTYPE_MTA, Apartment, CoInitializeEx, CoUninitialize, known, thread};
use crate::marshal::{IID_IMARSHAL, MARSHAL, MarshalTable};
use crate::sys::*;
use alloc::boxed::Box;
use alloc::rc::Rc;
use core::ffi::c_void;
use core::mem::offset_of;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use opos_com::{Face, Guid, Head, Kind, UNKNOWN, Unknown, guid};

const IID_ICONTEXT: Guid = guid("000001C0-0000-0000-C000-000000000046");
const IID_IOBJCONTEXT: Guid = guid("000001C6-0000-0000-C000-000000000046");
const IID_ICONTEXTCALLBACK: Guid = guid("000001DA-0000-0000-C000-000000000046");
const IID_ICOMTHREADINGINFO: Guid = guid("000001CE-0000-0000-C000-000000000046");
const IID_ICANCELMETHODCALLS: Guid = guid("00000029-0000-0000-C000-000000000046");
const IID_ICLIENTSECURITY: Guid = guid("0000013D-0000-0000-C000-000000000046");
const IID_ISERVERSECURITY: Guid = guid("0000013E-0000-0000-C000-000000000046");

// -------------------------------------------------------- contexts ----

/// An apartment's context object, made when somebody asks for it.
pub struct Context(Option<Com>);

/// IObjContext's table: IContext and seven reserved functions.
#[repr(C)]
struct ContextTable {
    unknown: Unknown,
    set_property: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut c_void) -> i32,
    remove_property: unsafe extern "system" fn(*mut c_void, *const Guid) -> i32,
    get_property: unsafe extern "system" fn(*mut c_void, *const Guid, *mut u32, *mut *mut c_void) -> i32,
    enum_properties: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    reserved: [unsafe extern "system" fn(*mut c_void); 7],
}

#[repr(C)]
struct CallbackTable {
    unknown: Unknown,
    callback: unsafe extern "system" fn(*mut c_void, Option<Callback>, *mut c_void, *const Guid, i32, *mut c_void) -> i32,
}

type Callback = unsafe extern "system" fn(*mut c_void) -> i32;

/// IComThreadingInfo's table.
#[repr(C)]
struct InfoTable {
    unknown: Unknown,
    apartment_type: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    thread_type: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32,
    logical_thread: unsafe extern "system" fn(*mut c_void, *mut Guid) -> i32,
    set_logical_thread: unsafe extern "system" fn(*mut c_void, *const Guid) -> i32,
}

#[repr(C)]
struct ContextObject {
    head: Head,
    context: Face<ContextTable>,
    callback: Face<CallbackTable>,
    info: Face<InfoTable>,
    marshal: Face<MarshalTable>,
    apartment: Apartment,
}

static CONTEXT: ContextTable = ContextTable { unknown: UNKNOWN, set_property, remove_property, get_property, enum_properties, reserved: [reserved; 7] };
static CALLBACK: CallbackTable = CallbackTable { unknown: UNKNOWN, callback };
static INFO: InfoTable = InfoTable { unknown: UNKNOWN, apartment_type, thread_type, logical_thread, set_logical_thread };
static KIND: Kind = Kind {
    faces: &[
        (IID_IOBJCONTEXT, offset_of!(ContextObject, context)),
        (IID_ICONTEXT, offset_of!(ContextObject, context)),
        (IID_ICONTEXTCALLBACK, offset_of!(ContextObject, callback)),
        (IID_ICOMTHREADINGINFO, offset_of!(ContextObject, info)),
        (IID_IMARSHAL, offset_of!(ContextObject, marshal)),
    ],
    destroy,
};

unsafe fn destroy(object: *mut Head) {
    // SAFETY: a ContextObject's box, and its last reference is gone.
    drop(unsafe { Box::from_raw(object.cast::<ContextObject>()) });
}

impl Context {
    pub const NONE: Context = Context(None);

    /// The context object of `apartment`, whose field this is.
    fn get(&mut self, apartment: Apartment) -> &Com {
        self.0.get_or_insert_with(|| {
            let object = Box::into_raw(Box::new(ContextObject {
                head: Head { refs: AtomicU32::new(1), kind: &KIND },
                context: Face { table: &CONTEXT, object: null_mut() },
                callback: Face { table: &CALLBACK, object: null_mut() },
                info: Face { table: &INFO, object: null_mut() },
                marshal: Face { table: &MARSHAL, object: null_mut() },
                apartment,
            }));
            // SAFETY: just made, with one reference.
            unsafe {
                (*object).context.object = object.cast();
                (*object).callback.object = object.cast();
                (*object).info.object = object.cast();
                (*object).marshal.object = object.cast();
                Com::own((&raw mut (*object).context).cast()).unwrap_unchecked()
            }
        })
    }
}

unsafe extern "system" fn set_property(_this: *mut c_void, _policy: *const Guid, _flags: u32, _value: *mut c_void) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn remove_property(_this: *mut c_void, _policy: *const Guid) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn get_property(_this: *mut c_void, _policy: *const Guid, _flags: *mut u32, _value: *mut *mut c_void) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn enum_properties(_this: *mut c_void, _out: *mut *mut c_void) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn reserved(_this: *mut c_void) {}

/// IContextCallback::ContextCallback: calls `f` in the context's apartment.
unsafe extern "system" fn callback(this: *mut c_void, f: Option<Callback>, data: *mut c_void, _iid: *const Guid, _method: i32, _unknown: *mut c_void) -> i32 {
    let Some(f) = f else { return E_INVALIDARG };
    // SAFETY: `this` is a ContextObject's face.
    let target = unsafe { (*(*this.cast::<Face<CallbackTable>>()).object.cast::<ContextObject>()).apartment };
    match apartment::current() {
        None => CO_E_NOTINITIALIZED,
        // SAFETY: the caller's function and what it wants to give it.
        Some(here) if here == target => unsafe { f(data) },
        Some(_) if apartment::with_context(target, |_| ()).is_none() => RPC_E_DISCONNECTED,
        Some(_) if target == Apartment::Mta => call_in_mta(f, data),
        Some(_) => RPC_E_WRONG_THREAD,
    }
}

struct MtaCall {
    f: Callback,
    data: *mut c_void,
    status: i32,
}

/// Calls `f` on a thread in the MTA, for a thread that is in an STA.
fn call_in_mta(f: Callback, data: *mut c_void) -> i32 {
    unsafe extern "system" fn run(call: *mut c_void) -> u32 {
        // SAFETY: `call_in_mta`'s MtaCall, which it leaves alone until this
        // thread is gone.
        let call = unsafe { &mut *call.cast::<MtaCall>() };
        CoInitializeEx(null_mut(), 0);
        // SAFETY: the caller's function and what it wants to give it.
        call.status = unsafe { (call.f)(call.data) };
        CoUninitialize();
        0
    }
    let mut call = MtaCall { f, data, status: E_UNEXPECTED };
    // SAFETY: `call` outlives the thread, which is waited for.
    unsafe {
        let worker = CreateThread(0, 0, run, (&raw mut call).cast(), 0, null_mut());
        if worker == 0 {
            return from_win32(GetLastError());
        }
        crate::wait::wait(0, u32::MAX, 1, &worker, &mut 0);
        CloseHandle(worker);
    }
    call.status
}

unsafe extern "system" fn apartment_type(_this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let Some(a) = apartment::current() else { return E_FAIL };
    // SAFETY: the caller's pointer.
    unsafe { out.write(apartment::kind(a)) };
    S_OK
}

/// THDTYPE_PROCESSMESSAGES (1) in an STA, THDTYPE_BLOCKMESSAGES (0) else.
unsafe extern "system" fn thread_type(_this: *mut c_void, out: *mut i32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    let Some(a) = apartment::current() else { return E_FAIL };
    // SAFETY: the caller's pointer.
    unsafe { out.write(i32::from(a != Apartment::Mta)) };
    S_OK
}

unsafe extern "system" fn logical_thread(_this: *mut c_void, out: *mut Guid) -> i32 {
    // SAFETY: the caller's pointer.
    unsafe { CoGetCurrentLogicalThreadId(out) }
}

unsafe extern "system" fn set_logical_thread(_this: *mut c_void, id: *const Guid) -> i32 {
    if id.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's pointer.
    thread().logical.set(unsafe { *id });
    S_OK
}

/// CoGetContextToken: the address of the apartment's context, without a
/// reference.
///
/// # Safety
/// `token` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetContextToken(token: *mut usize) -> i32 {
    if token.is_null() {
        return E_POINTER;
    }
    let Some(address) = apartment::current().and_then(|a| apartment::with_context(a, |c| c.get(a).raw() as usize)) else { return CO_E_NOTINITIALIZED };
    // SAFETY: the caller's contract.
    unsafe { token.write(address) };
    S_OK
}

/// CoGetObjectContext.
///
/// # Safety
/// `iid` points to a GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetObjectContext(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    // SAFETY: the caller's contract.
    unsafe { give_context(apartment::current(), iid, out) }
}

/// # Safety
/// As CoGetObjectContext.
unsafe fn give_context(apartment: Option<Apartment>, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { out.write(null_mut()) };
    let Some(context) = apartment.and_then(|a| apartment::with_context(a, |c| c.get(a).clone())) else { return CO_E_NOTINITIALIZED };
    // SAFETY: as above.
    match context.query(unsafe { &*iid }) {
        Ok(asked) => {
            // SAFETY: as above.
            unsafe { out.write(asked.give()) };
            S_OK
        }
        Err(status) => status,
    }
}

/// CoGetDefaultContext: the context of an apartment by its APTTYPE.
///
/// # Safety
/// As CoGetObjectContext.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetDefaultContext(kind: i32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    const APTTYPE_CURRENT: i32 = -1;
    const APTTYPE_STA: i32 = 0;
    const APTTYPE_NA: i32 = 2;
    let here = apartment::current();
    let (apartment, refused) = match kind {
        APTTYPE_STA => (None, E_INVALIDARG),
        _ if here.is_none() => (None, CO_E_NOTINITIALIZED),
        APTTYPE_CURRENT => (here, S_OK),
        APTTYPE_MTA => (Some(Apartment::Mta), S_OK),
        APTTYPE_NA => (None, CO_E_NOT_SUPPORTED),
        APTTYPE_MAINSTA => (apartment::main(), S_OK),
        _ => (None, E_INVALIDARG),
    };
    // SAFETY: the caller's contract; without an apartment this only writes
    // the null.
    let status = unsafe { give_context(apartment, iid, out) };
    if refused < 0 { refused } else { status }
}

/// CoGetCurrentLogicalThreadId.
///
/// # Safety
/// `out` is null or takes a GUID.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCurrentLogicalThreadId(out: *mut Guid) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { out.write(thread().logical.get()) };
    S_OK
}

/// CoGetCurrentProcess: a number no other process has, and as on Windows not
/// the process ID (those are multiples of 4).
#[unsafe(no_mangle)]
pub extern "system" fn CoGetCurrentProcess() -> u32 {
    // SAFETY: a plain call.
    unsafe { GetCurrentProcessId() | 1 }
}

/// CoGetCallerTID: nobody calls from another apartment.
///
/// # Safety
/// `out` is null or takes a number.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCallerTID(out: *mut u32) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { out.write(0) };
    S_OK
}

// -------------------------------------------------------- security ----

const EOAC_APPID: u32 = 8;
/// The capabilities CoInitializeSecurity takes.
const EOAC_KNOWN: u32 = 0x737B;
const RPC_C_AUTHN_LEVEL_NONE: u32 = 1;
const RPC_C_AUTHN_LEVEL_PKT_PRIVACY: u32 = 6;

/// CoInitializeSecurity has succeeded.
static SECURED: AtomicBool = AtomicBool::new(false);

/// No thread of the process is in an apartment any more.
pub fn process_ends() {
    SECURED.store(false, Ordering::Relaxed);
}

/// CoInitializeSecurity: accepted, once; there are no other processes to
/// guard against.
///
/// # Safety
/// `descriptor` is null or, unless the capabilities say that it is something
/// else, a security descriptor.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoInitializeSecurity(
    descriptor: *const c_void,
    services: i32,
    service_list: *const c_void,
    reserved: *const c_void,
    authentication: u32,
    impersonation: u32,
    _authentication_list: *const c_void,
    capabilities: u32,
    reserved3: *const c_void,
) -> i32 {
    if apartment::current().is_none() {
        return CO_E_NOTINITIALIZED;
    }
    let from_registry = capabilities & EOAC_APPID != 0;
    let good = reserved.is_null()
        && reserved3.is_null()
        && capabilities & !EOAC_KNOWN == 0
        && services >= -1
        && services != 0
        && (services == -1 || !service_list.is_null())
        && (from_registry || authentication <= RPC_C_AUTHN_LEVEL_PKT_PRIVACY && (1..=4).contains(&impersonation));
    if !good {
        return E_INVALIDARG;
    }
    if SECURED.load(Ordering::Relaxed) {
        return RPC_E_TOO_LATE;
    }
    // SAFETY: the caller's contract.
    if !from_registry && !descriptor.is_null() && (authentication == RPC_C_AUTHN_LEVEL_NONE || unsafe { !has_owner_and_group(descriptor) }) {
        return E_INVALIDARG;
    }
    SECURED.store(true, Ordering::Relaxed);
    S_OK
}

/// Whether a security descriptor names an owner and a group, as COM wants.
///
/// # Safety
/// `descriptor` is a security descriptor, or at least 20 bytes.
unsafe fn has_owner_and_group(descriptor: *const c_void) -> bool {
    const SE_SELF_RELATIVE: u16 = 0x8000;
    let p = descriptor.cast::<u8>();
    // SAFETY: the caller's contract: the revision, the control bits, then
    // two offsets, or in an absolute descriptor two pointers.
    unsafe {
        p.read() == 1
            && if p.add(2).cast::<u16>().read_unaligned() & SE_SELF_RELATIVE != 0 {
                p.add(4).cast::<[u32; 2]>().read_unaligned().iter().all(|offset| *offset != 0)
            } else {
                p.add(8).cast::<[usize; 2]>().read_unaligned().iter().all(|sid| *sid != 0)
            }
    }
}

/// CoQueryAuthenticationServices: none are registered.
///
/// # Safety
/// `count` and `services` are null or take a number and a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoQueryAuthenticationServices(count: *mut u32, services: *mut *mut c_void) -> i32 {
    if count.is_null() || services.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe {
        count.write(0);
        services.write(null_mut());
    }
    S_OK
}

/// IClientSecurity's table: a proxy's.
#[repr(C)]
struct ClientSecurityTable {
    unknown: Unknown,
    query_blanket: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32, *mut u32, *mut *mut u16, *mut u32, *mut u32, *mut *mut c_void, *mut u32) -> i32,
    set_blanket: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, *mut u16, u32, u32, *mut c_void, u32) -> i32,
    copy_proxy: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32,
}

/// IServerSecurity's table: a call's.
#[repr(C)]
struct ServerSecurityTable {
    unknown: Unknown,
    query_blanket: unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32, *mut *mut u16, *mut u32, *mut u32, *mut *mut c_void, *mut u32) -> i32,
    impersonate: unsafe extern "system" fn(*mut c_void) -> i32,
    revert: unsafe extern "system" fn(*mut c_void) -> i32,
}

/// Uses the IClientSecurity of `proxy`, if it has one.
///
/// # Safety
/// `proxy` is null or an interface pointer.
unsafe fn client_security(proxy: *mut c_void, use_it: impl FnOnce(*mut c_void, &ClientSecurityTable) -> i32) -> i32 {
    if proxy.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract, and IClientSecurity's own table.
    match unsafe { Com::ask(proxy, &IID_ICLIENTSECURITY) } {
        Ok(security) => use_it(security.raw(), unsafe { security.table() }),
        Err(status) => status,
    }
}

/// CoQueryProxyBlanket.
///
/// # Safety
/// `proxy` is null or an interface pointer; the others are null or take
/// their values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoQueryProxyBlanket(
    proxy: *mut c_void,
    authentication_service: *mut u32,
    authorization_service: *mut u32,
    principal: *mut *mut u16,
    authentication: *mut u32,
    impersonation: *mut u32,
    identity: *mut *mut c_void,
    capabilities: *mut u32,
) -> i32 {
    // SAFETY: the caller's contract, passed on.
    unsafe {
        client_security(proxy, |security, table| {
            (table.query_blanket)(security, proxy, authentication_service, authorization_service, principal, authentication, impersonation, identity, capabilities)
        })
    }
}

/// CoSetProxyBlanket.
///
/// # Safety
/// `proxy` is null or an interface pointer; the others are what
/// IClientSecurity::SetBlanket takes.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoSetProxyBlanket(
    proxy: *mut c_void,
    authentication_service: u32,
    authorization_service: u32,
    principal: *mut u16,
    authentication: u32,
    impersonation: u32,
    identity: *mut c_void,
    capabilities: u32,
) -> i32 {
    // SAFETY: the caller's contract, passed on.
    unsafe {
        client_security(proxy, |security, table| {
            (table.set_blanket)(security, proxy, authentication_service, authorization_service, principal, authentication, impersonation, identity, capabilities)
        })
    }
}

/// CoCopyProxy.
///
/// # Safety
/// `proxy` is null or an interface pointer; `copy` is null or takes one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoCopyProxy(proxy: *mut c_void, copy: *mut *mut c_void) -> i32 {
    if copy.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract, passed on.
    unsafe { client_security(proxy, |security, table| (table.copy_proxy)(security, proxy, copy)) }
}

/// An interface of the context of the call being served.
fn call_context(iid: &Guid) -> Result<Com, i32> {
    let context = known().map_or(null_mut(), |t| t.call.get());
    if context.is_null() {
        return Err(RPC_E_CALL_COMPLETE);
    }
    // SAFETY: what the program gave CoSwitchCallContext, which it keeps
    // alive until it takes it back.
    unsafe { Com::ask(context, iid) }
}

fn server_security(use_it: impl FnOnce(*mut c_void, &ServerSecurityTable) -> i32) -> i32 {
    match call_context(&IID_ISERVERSECURITY) {
        // SAFETY: IServerSecurity's own table.
        Ok(security) => use_it(security.raw(), unsafe { security.table() }),
        Err(status) => status,
    }
}

/// CoQueryClientBlanket.
///
/// # Safety
/// The pointers are null or take their values.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoQueryClientBlanket(
    authentication_service: *mut u32,
    authorization_service: *mut u32,
    principal: *mut *mut u16,
    authentication: *mut u32,
    impersonation: *mut u32,
    privileges: *mut *mut c_void,
    capabilities: *mut u32,
) -> i32 {
    // SAFETY: the caller's contract, passed on.
    server_security(|security, table| unsafe {
        (table.query_blanket)(security, authentication_service, authorization_service, principal, authentication, impersonation, privileges, capabilities)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn CoImpersonateClient() -> i32 {
    // SAFETY: the interface's own function.
    server_security(|security, table| unsafe { (table.impersonate)(security) })
}

#[unsafe(no_mangle)]
pub extern "system" fn CoRevertToSelf() -> i32 {
    // SAFETY: the interface's own function.
    server_security(|security, table| unsafe { (table.revert)(security) })
}

/// CoGetCallContext.
///
/// # Safety
/// `iid` points to a GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCallContext(iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    let (asked, status) = match call_context(unsafe { &*iid }) {
        Err(RPC_E_CALL_COMPLETE) => return RPC_E_CALL_COMPLETE,
        Err(status) => (null_mut(), status),
        Ok(context) => (context.give(), S_OK),
    };
    // SAFETY: as above.
    unsafe { out.write(asked) };
    status
}

/// CoSwitchCallContext: no references change hands.
///
/// # Safety
/// `new` is null or an object that lives until it is switched away; `old` is
/// null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoSwitchCallContext(new: *mut c_void, old: *mut *mut c_void) -> i32 {
    if old.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    unsafe { old.write(thread().call.replace(new)) };
    S_OK
}

// ------------------------------------------------------ cancelling ----

/// ICancelMethodCalls's table.
#[repr(C)]
struct CancelTable {
    unknown: Unknown,
    cancel: unsafe extern "system" fn(*mut c_void, u32) -> i32,
    test: unsafe extern "system" fn(*mut c_void) -> i32,
}

#[unsafe(no_mangle)]
pub extern "system" fn CoEnableCallCancellation(reserved: *mut c_void) -> i32 {
    if !reserved.is_null() {
        return E_INVALIDARG;
    }
    let enabled = &thread().cancellable;
    enabled.set(enabled.get() + 1);
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoDisableCallCancellation(reserved: *mut c_void) -> i32 {
    if !reserved.is_null() {
        return E_INVALIDARG;
    }
    let enabled = &thread().cancellable;
    if enabled.get() == 0 {
        return CO_E_CANCEL_DISABLED;
    }
    enabled.set(enabled.get() - 1);
    S_OK
}

/// CoTestCancel: no call is being served that could have been cancelled.
#[unsafe(no_mangle)]
pub extern "system" fn CoTestCancel() -> i32 {
    RPC_E_CALL_COMPLETE
}

/// The cancel object of `thread` (0: this one). No other thread is in a
/// call, so none has one.
fn cancel_object(thread: u32, iid: &Guid) -> Result<Com, i32> {
    // SAFETY: a plain call.
    let own = thread == 0 || thread == unsafe { GetCurrentThreadId() };
    let object = known().filter(|_| own).and_then(|t| t.cancel.borrow().clone());
    object.ok_or(RPC_E_NO_CONTEXT)?.query(iid)
}

/// CoGetCancelObject.
///
/// # Safety
/// `iid` points to a GUID; `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoGetCancelObject(thread: u32, iid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's contract.
    match cancel_object(thread, unsafe { &*iid }) {
        Ok(object) => {
            // SAFETY: as above.
            unsafe { out.write(object.give()) };
            S_OK
        }
        Err(status) => status,
    }
}

/// CoSetCancelObject.
///
/// # Safety
/// `object` is null or an interface pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CoSetCancelObject(object: *mut c_void) -> i32 {
    let new = if object.is_null() {
        None
    } else {
        // SAFETY: the caller's contract.
        match unsafe { Com::ask(object, &IID_ICANCELMETHODCALLS) } {
            Ok(object) => Some(Rc::new(object)),
            Err(status) => return status,
        }
    };
    drop(thread().cancel.replace(new));
    S_OK
}

#[unsafe(no_mangle)]
pub extern "system" fn CoCancelCall(thread: u32, seconds: u32) -> i32 {
    match cancel_object(thread, &IID_ICANCELMETHODCALLS) {
        // SAFETY: ICancelMethodCalls's own function.
        Ok(object) => unsafe { (object.table::<CancelTable>().cancel)(object.raw(), seconds) },
        Err(status) => status,
    }
}
