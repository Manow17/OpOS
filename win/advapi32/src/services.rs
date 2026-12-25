//! The service control manager. OpOS runs no services: the manager opens and
//! lists none, a service that is asked for does not exist, and none can be
//! installed (ERROR_ACCESS_DENIED, as for who may not). So there is no
//! handle of a service, and the functions that take one say so.
//!
//! Errors as measured on Windows.

use crate::text::{astr, wstr};
use crate::{fail, server_is_here};
use opos_rtl::handle::{self, Object};

const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_INVALID_HANDLE: u32 = 6;
const ERROR_INVALID_NAME: u32 = 123;
const ERROR_INVALID_ADDRESS: u32 = 487;
const ERROR_SERVICE_DOES_NOT_EXIST: u32 = 1060;
const ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: u32 = 1063;
const ERROR_DATABASE_DOES_NOT_EXIST: u32 = 1065;
const ERROR_INVALID_SERVICE_LOCK: u32 = 1071;
const ERROR_SERVICE_NOT_IN_EXE: u32 = 1083;
const RPC_S_SERVER_UNAVAILABLE: u32 = 1722;

/// SC_MANAGER_ENUMERATE_SERVICE, or a general right that has it.
const ENUMERATE: u32 = 0x4 | 0x8000_0000 | 0x1000_0000 | 0x0200_0000;
/// The longest name of a service.
const MAX_NAME: usize = 256;

/// An open service control manager.
struct Manager {
    access: u32,
}

impl Object for Manager {
    const MARK: u32 = u32::from_le_bytes(*b"ScMa");
}

fn is_name(name: &[u16], ascii: &str) -> bool {
    name.len() == ascii.len() && name.iter().zip(ascii.bytes()).all(|(&a, b)| u8::try_from(a).is_ok_and(|a| a.eq_ignore_ascii_case(&b)))
}

fn open_manager(machine: &[u16], database: &[u16], access: u32) -> usize {
    let error = if !server_is_here(machine) {
        RPC_S_SERVER_UNAVAILABLE
    } else if database.is_empty() || is_name(database, "ServicesActive") {
        return handle::open(Manager { access });
    } else if is_name(database, "ServicesFailed") {
        ERROR_DATABASE_DOES_NOT_EXIST
    } else {
        ERROR_INVALID_NAME
    };
    fail(error) as usize
}

/// # Safety
/// The names are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenSCManagerW(machine: *const u16, database: *const u16, access: u32) -> usize {
    // SAFETY: the caller's strings.
    unsafe { open_manager(wstr(machine), wstr(database), access) }
}

/// # Safety
/// The names are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenSCManagerA(machine: *const u8, database: *const u8, access: u32) -> usize {
    // SAFETY: the caller's strings.
    unsafe { open_manager(&astr(machine), &astr(database), access) }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseServiceHandle(h: usize) -> i32 {
    if handle::close::<Manager>(h) { 1 } else { fail(ERROR_INVALID_HANDLE) }
}

/// The error for a service of a name (none: a null pointer).
fn missing(manager: usize, name: Option<&[u16]>) -> u32 {
    let separator = |c: &u16| [u16::from(b'/'), u16::from(b'\\')].contains(c);
    match name {
        _ if handle::get::<Manager>(manager).is_none() => ERROR_INVALID_HANDLE,
        None => ERROR_INVALID_ADDRESS,
        Some(name) if name.is_empty() || name.len() > MAX_NAME || name.iter().any(separator) => ERROR_INVALID_NAME,
        Some(_) => ERROR_SERVICE_DOES_NOT_EXIST,
    }
}

/// # Safety
/// `name` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenServiceW(manager: usize, name: *const u16, _access: u32) -> usize {
    // SAFETY: the caller's string.
    fail(missing(manager, (!name.is_null()).then(|| unsafe { wstr(name) }))) as usize
}

/// # Safety
/// `name` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenServiceA(manager: usize, name: *const u8, _access: u32) -> usize {
    // SAFETY: the caller's string.
    let name = (!name.is_null()).then(|| unsafe { astr(name) });
    fail(missing(manager, name.as_deref())) as usize
}

/// No service can be installed.
fn install(manager: usize) -> usize {
    fail(if handle::get::<Manager>(manager).is_some() { ERROR_ACCESS_DENIED } else { ERROR_INVALID_HANDLE }) as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateServiceW(
    manager: usize,
    _name: *const u16,
    _display: *const u16,
    _access: u32,
    _kind: u32,
    _start: u32,
    _error: u32,
    _path: *const u16,
    _group: *const u16,
    _tag: *mut u32,
    _dependencies: *const u16,
    _account: *const u16,
    _password: *const u16,
) -> usize {
    install(manager)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateServiceA(
    manager: usize,
    _name: *const u8,
    _display: *const u8,
    _access: u32,
    _kind: u32,
    _start: u32,
    _error: u32,
    _path: *const u8,
    _group: *const u8,
    _tag: *mut u32,
    _dependencies: *const u8,
    _account: *const u8,
    _password: *const u8,
) -> usize {
    install(manager)
}

/// The list of services: empty, for a handle that may ask.
///
/// # Safety
/// `needed`, `returned` and `resume` are null or writable.
unsafe fn list(manager: usize, needed: *mut u32, returned: *mut u32, resume: *mut u32) -> i32 {
    for out in [needed, returned, resume] {
        if !out.is_null() {
            // SAFETY: the caller's variables.
            unsafe { *out = 0 };
        }
    }
    match handle::get::<Manager>(manager) {
        None => fail(ERROR_INVALID_HANDLE),
        Some(m) if m.access & ENUMERATE == 0 => fail(ERROR_ACCESS_DENIED),
        Some(_) => 1,
    }
}

/// # Safety
/// `needed`, `returned` and `resume` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusExW(
    manager: usize,
    _level: u32,
    _kind: u32,
    _state: u32,
    _out: *mut u8,
    _size: u32,
    needed: *mut u32,
    returned: *mut u32,
    resume: *mut u32,
    _group: *const u16,
) -> i32 {
    // SAFETY: the caller's variables.
    unsafe { list(manager, needed, returned, resume) }
}

/// # Safety
/// `needed`, `returned` and `resume` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusExA(
    manager: usize,
    _level: u32,
    _kind: u32,
    _state: u32,
    _out: *mut u8,
    _size: u32,
    needed: *mut u32,
    returned: *mut u32,
    resume: *mut u32,
    _group: *const u8,
) -> i32 {
    // SAFETY: the caller's variables.
    unsafe { list(manager, needed, returned, resume) }
}

/// # Safety
/// `needed`, `returned` and `resume` are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumServicesStatusW(manager: usize, _kind: u32, _state: u32, _out: *mut u8, _size: u32, needed: *mut u32, returned: *mut u32, resume: *mut u32) -> i32 {
    // SAFETY: the caller's variables.
    unsafe { list(manager, needed, returned, resume) }
}

// --------------------------------------------- what takes a service ----

/// Functions of a service's handle, which none is.
macro_rules! of_a_service {
    ($($name:ident($($argument:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_service: usize $(, _: $argument)*) -> i32 {
            fail(ERROR_INVALID_HANDLE)
        }
    )*};
}

of_a_service! {
    QueryServiceStatus(*mut u8);
    QueryServiceStatusEx(u32, *mut u8, u32, *mut u32);
    QueryServiceConfigW(*mut u8, u32, *mut u32);
    QueryServiceConfigA(*mut u8, u32, *mut u32);
    QueryServiceConfig2W(u32, *mut u8, u32, *mut u32);
    QueryServiceConfig2A(u32, *mut u8, u32, *mut u32);
    ChangeServiceConfigW(u32, u32, u32, *const u16, *const u16, *mut u32, *const u16, *const u16, *const u16, *const u16);
    ChangeServiceConfigA(u32, u32, u32, *const u8, *const u8, *mut u32, *const u8, *const u8, *const u8, *const u8);
    ChangeServiceConfig2W(u32, *mut u8);
    ChangeServiceConfig2A(u32, *mut u8);
    QueryServiceObjectSecurity(u32, *mut u8, u32, *mut u32);
    SetServiceObjectSecurity(u32, *const u8);
    StartServiceW(u32, *const *const u16);
    StartServiceA(u32, *const *const u8);
    ControlService(u32, *mut u8);
    DeleteService();
    SetServiceStatus(*const u8);
}

/// Gives back its error instead of leaving it.
#[unsafe(no_mangle)]
pub extern "system" fn NotifyServiceStatusChangeW(_service: usize, _mask: u32, _buffer: *mut u8) -> u32 {
    ERROR_INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn UnlockServiceDatabase(_lock: usize) -> i32 {
    fail(ERROR_INVALID_SERVICE_LOCK)
}

// ------------------------------------------- programs that are services ----

/// No program is started as a service, so none can connect as one: a
/// program that is both sees that it was started by a user.
#[unsafe(no_mangle)]
pub extern "system" fn StartServiceCtrlDispatcherW(_table: *const u8) -> i32 {
    fail(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT)
}

#[unsafe(no_mangle)]
pub extern "system" fn StartServiceCtrlDispatcherA(_table: *const u8) -> i32 {
    fail(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT)
}

/// Handlers belong to the services of a dispatcher, of which there is none.
macro_rules! handlers {
    ($($name:ident($($argument:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $argument),*) -> usize {
            fail(ERROR_SERVICE_NOT_IN_EXE) as usize
        }
    )*};
}

handlers! {
    RegisterServiceCtrlHandlerW(*const u16, usize);
    RegisterServiceCtrlHandlerA(*const u8, usize);
    RegisterServiceCtrlHandlerExW(*const u16, usize, usize);
    RegisterServiceCtrlHandlerExA(*const u8, usize, usize);
}
