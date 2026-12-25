//! OpOS's uiautomationcore.dll: UI Automation from the side of a program
//! that shows windows.
//!
//! OpOS has no screen readers or other clients, so nobody listens: a
//! program that asks learns it, and an event raised all the same reaches
//! nobody, which is no error on Windows either. No window gets a provider
//! of the system's, for nothing would ask it.
//!
//! Measured on Windows 11 (`win/tests/c/uiacore.c`): every function refuses
//! a null provider; the reserved values are two objects that are always
//! there and that no reference counts.
//!
//! Left out: the client's side, patterns, text ranges.

#![no_std]

mod reserved;

use core::ffi::c_void;
use opos_com::{E_INVALIDARG, S_OK};
use opos_dllmem as _;
use opos_dllrt as _;

/// The window is gone.
const UIA_E_ELEMENTNOTAVAILABLE: i32 = 0x8004_0201_u32 as i32;
const UIA_E_NOTSUPPORTED: i32 = 0x8004_0204_u32 as i32;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsWindow(window: usize) -> i32;
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Nobody listens.
#[unsafe(no_mangle)]
pub extern "system" fn UiaClientsAreListening() -> i32 {
    0
}

/// UiaHostProviderFromHwnd: OpOS has no provider for a window.
///
/// # Safety
/// `out` is null or takes a pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UiaHostProviderFromHwnd(window: usize, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_INVALIDARG;
    }
    // SAFETY: the caller's place; a plain call.
    let living = unsafe {
        out.write(core::ptr::null_mut());
        IsWindow(window) != 0
    };
    match window {
        0 => E_INVALIDARG,
        _ if living => UIA_E_NOTSUPPORTED,
        _ => UIA_E_ELEMENTNOTAVAILABLE,
    }
}

/// The answer to WM_GETOBJECT: 0, no object, as when Windows has nobody to
/// give the provider to.
#[unsafe(no_mangle)]
pub extern "system" fn UiaReturnRawElementProvider(_window: usize, _w: usize, _l: isize, _provider: *mut c_void) -> isize {
    0
}

/// No window has a provider.
#[unsafe(no_mangle)]
pub extern "system" fn UiaHasServerSideProvider(_window: usize) -> i32 {
    0
}

/// Nothing is connected.
#[unsafe(no_mangle)]
pub extern "system" fn UiaDisconnectAllProviders() -> i32 {
    S_OK
}

/// What an event of `provider` comes to: it has reached everybody who
/// listens, that is nobody.
fn raised(provider: *mut c_void) -> i32 {
    if provider.is_null() { E_INVALIDARG } else { S_OK }
}

/// Functions that tell the listeners something about a provider.
macro_rules! raised {
    ($($name:ident($($argument:ty),*);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(provider: *mut c_void $(, _: $argument)*) -> i32 {
            raised(provider)
        }
    )*};
}

raised! {
    UiaDisconnectProvider();
    UiaRaiseAutomationEvent(i32);
    UiaRaiseAutomationPropertyChangedEvent(i32, *const c_void, *const c_void);
    UiaRaiseStructureChangedEvent(i32, *const i32, i32);
    UiaRaiseNotificationEvent(i32, i32, *const u16, *const u16);
    UiaRaiseAsyncContentLoadedEvent(i32, f64);
    UiaRaiseTextEditTextChangedEvent(i32, *const c_void);
    UiaRaiseChangesEvent(i32, *const c_void);
}
