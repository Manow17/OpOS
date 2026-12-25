//! `interface!`: one entry for each interface, with its base, its IID and its
//! methods in order.
//!
//! ```text
//! interface! { ID3D11Buffer: ID3D11Resource = guid("48570b85-d1ee-4fcd-a250-eb350722b037"); {
//!     fn GetDesc(out: *mut D3D11_BUFFER_DESC);
//! } }
//! ```
//!
//! makes a module `ID3D11Buffer` with
//!
//! * `Table`, the table as programs see it, the base's first;
//! * `Methods`, what a class writes: what it leaves out says its name once in
//!   the debug output and gives back [`Stub::VALUE`];
//! * `Of::<T>::TABLE`, the table of the class `T`;
//! * `IIDS`, its own IID and its bases'; `SLOTS`, its own methods' places.
//!
//! `fn GetDesc() => D3D12_RESOURCE_DESC;` is a method that returns a structure:
//! programs pass a pointer for it after `this`, and get it back, whatever its
//! size. The class just returns it; one nobody wrote is all zeros.

use crate::{Face, Object};
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering};
use opos_com::Guid;

/// What a method nobody wrote gives back: E_NOTIMPL, 0, null or nothing.
pub trait Stub {
    const VALUE: Self;
}
impl Stub for () {
    const VALUE: () = ();
}
impl Stub for i32 {
    const VALUE: i32 = opos_com::E_NOTIMPL; // an HRESULT: a BOOL has its own type
}
impl Stub for u32 {
    const VALUE: u32 = 0;
}
impl Stub for u64 {
    const VALUE: u64 = 0;
}
impl Stub for usize {
    const VALUE: usize = 0;
}
impl Stub for f32 {
    const VALUE: f32 = 0.0;
}
impl<T> Stub for *mut T {
    const VALUE: *mut T = core::ptr::null_mut();
}
impl<T> Stub for *const T {
    const VALUE: *const T = core::ptr::null();
}

/// Names said already.
static SAID: Said = Said { taken: AtomicBool::new(false), names: core::cell::UnsafeCell::new(Vec::new()) };

struct Said {
    taken: AtomicBool,
    names: core::cell::UnsafeCell<Vec<&'static str>>,
}

// SAFETY: `names` is only touched by who set `taken`.
unsafe impl Sync for Said {}

/// One line in the debug output, once for each name.
pub fn stub(name: &'static str) {
    // Two at once: one of them says its name the next time.
    if SAID.taken.swap(true, Ordering::Acquire) {
        return;
    }
    // SAFETY: `taken` was free and is ours.
    let names = unsafe { &mut *SAID.names.get() };
    let new = !names.contains(&name);
    if new {
        names.push(name);
    }
    SAID.taken.store(false, Ordering::Release);
    if new {
        let mut line = Vec::with_capacity(name.len() + 32);
        line.extend_from_slice(b"Direct3D: not written yet: ");
        line.extend_from_slice(name.as_bytes());
        line.extend_from_slice(b"\n\0");
        // SAFETY: a text that ends in zero.
        unsafe { OutputDebugStringA(line.as_ptr()) };
    }
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OutputDebugStringA(text: *const u8);
}

/// A method and its place in the table, compared with the SDK's headers.
pub struct Slot {
    pub name: &'static str,
    pub slot: usize,
}

/// A method's result or argument: floats go through registers of their own.
pub struct Passed {
    pub bytes: usize,
    pub float: bool,
}

/// The object whose face `this` is.
///
/// # Safety
/// `this` is a face of a living `T`.
#[doc(hidden)]
pub unsafe fn object<'a, T>(this: *mut c_void) -> &'a T {
    // SAFETY: every face has the object's address behind its table.
    unsafe { &*(*(this as *const Face<c_void>)).object.cast::<T>() }
}

/// The base of every interface; its methods are the same for every class.
#[allow(non_snake_case)]
pub mod IUnknown {
    use super::*;

    #[repr(C)]
    pub struct Table {
        pub QueryInterface: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
        pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
        pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    pub trait Methods: Object {}
    impl<T: Object> Methods for T {}
    pub const IIDS: &[Guid] = &[opos_com::IID_IUNKNOWN];
    pub const SLOTS: &[Slot] = &[Slot { name: "QueryInterface", slot: 0 }, Slot { name: "AddRef", slot: 1 }, Slot { name: "Release", slot: 2 }];

    unsafe extern "system" fn query<T: Object>(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> i32 {
        if out.is_null() {
            return opos_com::E_POINTER;
        }
        // SAFETY: the program's pointers, checked for null, and a face of ours.
        unsafe { crate::objects::answer(object::<T>(this), iid.as_ref(), out) }
    }
    unsafe extern "system" fn add<T: Object>(this: *mut c_void) -> u32 {
        // SAFETY: a face of a living object.
        unsafe { crate::objects::take(object::<T>(this)) }
    }
    unsafe extern "system" fn release<T: Object>(this: *mut c_void) -> u32 {
        // SAFETY: as above; the program gives up one of its counts.
        unsafe { crate::objects::give_up(object::<T>(this)) }
    }

    pub struct Of<T>(T);
    impl<T: Object> Of<T> {
        pub const TABLE: Table = Table { QueryInterface: query::<T>, AddRef: add::<T>, Release: release::<T> };
    }
}

/// In place of a base, for interfaces that are not even IUnknown: the parts
/// of a shader's reflection. They have no counts a program could change.
#[allow(non_snake_case)]
pub mod Nothing {
    use super::*;

    #[repr(C)]
    pub struct Table {}
    pub trait Methods: Object {}
    impl<T: Object> Methods for T {}
    pub const IIDS: &[Guid] = &[];

    pub struct Of<T>(T);
    impl<T: Object> Of<T> {
        pub const TABLE: Table = Table {};
    }
}

/// Functions a DLL exports and nobody has written yet: each says its name
/// once and gives back its value, whatever it is called with.
///
/// `refuses! { D3D11On12CreateDevice -> i32 = E_NOTIMPL; }`
#[macro_export]
macro_rules! refuses {
    ($( $name:ident $( -> $ret:ty = $value:expr )? ; )*) => { $(
        #[doc = concat!(stringify!($name), ": not written yet.")]
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() $( -> $ret )? {
            $crate::stub(stringify!($name));
            $( $value )?
        }
    )* };
}

#[macro_export]
macro_rules! interface {
    ($(#[$note:meta])* $name:ident : $base:ident = $iid:expr; { $( fn $method:ident ( $( $arg:ident : $ty:ty ),* $(,)? ) $( -> $ret:ty )? $( => $by:ty )? ; )* }) => {
        $(#[$note])*
        #[allow(non_snake_case, unused_imports, clippy::too_many_arguments, dead_code)]
        pub mod $name {
            use super::*;
            use core::ffi::c_void;

            /// The table as programs see it: the base's first.
            #[repr(C)]
            pub struct Table {
                pub base: $base::Table,
                $( pub $method: $crate::interface!(@slot ($($ty),*) ($($ret)?) ($($by)?)), )*
            }
            /// What a class writes; what it leaves out says so and refuses.
            pub trait Methods: $base::Methods {
                $( $crate::interface!(@method $name $method ($($arg: $ty),*) ($($ret)?) ($($by)?)); )*
            }
            /// Its own, then its bases'.
            pub const IIDS: &[$crate::Guid] = &{
                let mut all = [$iid; $base::IIDS.len() + 1];
                let mut i = 0;
                while i < $base::IIDS.len() {
                    all[i + 1] = $base::IIDS[i];
                    i += 1;
                }
                all
            };
            /// What each of its own methods gives back and takes.
            pub const PASSED: &[&[$crate::Passed]] = &[ $( &[$crate::interface!(@passed ($($ret)?) ($($by)?)) $(, $crate::interface!(@passed ($ty) ()))*] ),* ];
            /// Its own methods.
            pub const SLOTS: &[$crate::Slot] = &[ $( $crate::Slot { name: stringify!($method), slot: core::mem::offset_of!(Table, $method) / 8 } ),* ];

            mod entry {
                use super::*;
                $( $crate::interface!(@entry $method ($($arg: $ty),*) ($($ret)?) ($($by)?)); )*
            }
            pub struct Of<T>(T);
            impl<T: Methods> Of<T> {
                pub const TABLE: Table = Table { base: $base::Of::<T>::TABLE, $( $method: entry::$method::<T>, )* };
            }
        }
    };
    (@passed () ()) => { $crate::interface!(@passed (()) ()) };
    (@passed ($ty:ty) ()) => { $crate::Passed { bytes: size_of::<$ty>(), float: matches!(stringify!($ty).as_bytes(), b"f32" | b"f64") } };
    (@passed () ($by:ty)) => { $crate::interface!(@passed ($by) ()) };
    (@slot ($($ty:ty),*) () ()) => { unsafe extern "system" fn(*mut c_void $(, $ty)*) };
    (@slot ($($ty:ty),*) ($ret:ty) ()) => { unsafe extern "system" fn(*mut c_void $(, $ty)*) -> $ret };
    (@slot ($($ty:ty),*) () ($by:ty)) => { unsafe extern "system" fn(*mut c_void, *mut $by $(, $ty)*) -> *mut $by };
    (@method $name:ident $method:ident ($($arg:ident: $ty:ty),*) () ($by:ty)) => {
        /// # Safety
        /// The program's pointers are what Direct3D's documentation asks for.
        unsafe fn $method(&self $(, $arg: $ty)*) -> $by {
            $( let _ = $arg; )*
            $crate::stub(concat!(stringify!($name), "::", stringify!($method)));
            // SAFETY: Direct3D's structures are numbers, of which 0 is one.
            unsafe { core::mem::zeroed() }
        }
    };
    (@method $name:ident $method:ident ($($arg:ident: $ty:ty),*) ($($ret:ty)?) ()) => {
        /// # Safety
        /// The program's pointers are what Direct3D's documentation asks for.
        unsafe fn $method(&self $(, $arg: $ty)*) $( -> $ret )? {
            $( let _ = $arg; )*
            $crate::stub(concat!(stringify!($name), "::", stringify!($method)));
            $crate::Stub::VALUE
        }
    };
    (@entry $method:ident ($($arg:ident: $ty:ty),*) () ($by:ty)) => {
        pub unsafe extern "system" fn $method<T: Methods>(this: *mut c_void, out: *mut $by $(, $arg: $ty)*) -> *mut $by {
            // SAFETY: the program calls a method of a living object, with room for what it returns.
            unsafe { out.write(T::$method($crate::object::<T>(this) $(, $arg)*)) };
            out
        }
    };
    (@entry $method:ident ($($arg:ident: $ty:ty),*) ($($ret:ty)?) ()) => {
        pub unsafe extern "system" fn $method<T: Methods>(this: *mut c_void $(, $arg: $ty)*) $( -> $ret )? {
            // SAFETY: the program calls a method of a living object.
            unsafe { T::$method($crate::object::<T>(this) $(, $arg)*) }
        }
    };
}
