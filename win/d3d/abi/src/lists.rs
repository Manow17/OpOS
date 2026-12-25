//! The macros that hold an API's interfaces, structures and numbers. Each
//! also keeps a list of what it holds, from which `table.rs` makes the text
//! that is compared with the SDK's headers.

use crate::{Guid, Passed, Slot};

/// An interface, as `interfaces!` lists it.
pub struct Interface {
    pub name: &'static str,
    pub base: &'static str,
    pub iid: Guid,
    pub slots: &'static [Slot],
    /// Of each of its own methods: its result, then its arguments.
    pub passed: &'static [&'static [Passed]],
}

/// A structure or a union, as `structures!` lists it.
pub struct Structure {
    pub name: &'static str,
    pub size: usize,
    pub align: usize,
    pub fields: &'static [Field],
}

pub struct Field {
    pub name: &'static str,
    pub ty: &'static str,
    pub offset: usize,
    pub size: usize,
}

/// Some interfaces, each as [`interface!`] takes it.
macro_rules! interfaces {
    ($( $name:ident : $base:ident = $iid:expr; $methods:tt )*) => {
        $( $crate::interface! { $name: $base = $iid; $methods } )*
        pub(crate) const INTERFACES: &[$crate::lists::Interface] = &[ $( $crate::lists::Interface {
            name: stringify!($name),
            base: stringify!($base),
            iid: $name::IIDS[0],
            slots: $name::SLOTS,
            passed: $name::PASSED,
        } ),* ];
    };
}

/// Structures and unions as C lays them out. A union without a name in the
/// headers is a field `u` of the type `..._UNION`; one whose members are all
/// of one type is its first member. `Default` is all zeros.
macro_rules! structures {
    ($( $kind:tt $name:ident { $( $field:ident : $ty:ty ),* $(,)? } )*) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub $kind $name { $( pub $field: $ty ),* }
            impl Default for $name {
                fn default() -> $name {
                    // SAFETY: numbers and pointers, of which 0 is one.
                    unsafe { core::mem::zeroed() }
                }
            }
        )*
        pub(crate) const STRUCTURES: &[$crate::lists::Structure] = &[ $( $crate::lists::Structure {
            name: stringify!($name),
            size: size_of::<$name>(),
            align: align_of::<$name>(),
            fields: &[ $( $crate::lists::Field { name: stringify!($field), ty: stringify!($ty), offset: core::mem::offset_of!($name, $field), size: size_of::<$ty>() } ),* ],
        } ),* ];
    };
}

/// Enumerations: a u32 with a name, and its values.
macro_rules! enumerations {
    ($( $name:ident { $( $number:ident = $value:expr ),* $(,)? } )*) => {
        $( pub type $name = u32; $( pub const $number: u32 = $value; )* )*
        pub(crate) const ENUMERATIONS: &[(&str, u64)] = &[ $( $( (stringify!($number), $number as u64) ),* ),* ];
    };
}

/// Numbers that are `#define`s in the headers.
macro_rules! constants {
    ($( $ty:ident { $( $number:ident = $value:expr ),* $(,)? } )*) => {
        $( $( pub const $number: $ty = $value; )* )*
        // An i32's low half: what a u32 of the same bits is.
        pub(crate) const CONSTANTS: &[(&str, u64)] = &[ $( $( (stringify!($number), $number as u64 & (u64::MAX >> (64 - 8 * size_of::<$ty>()))) ),* ),* ];
    };
}
