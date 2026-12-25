//! Exports that only say no.

/// Defines exports that do nothing but give one answer, which is the
/// documented error: `answer => type;`, then `Name(types);` for each.
#[macro_export]
macro_rules! refused {
    ($answer:expr => $r:ty; $($name:ident($($argument:ty),* $(,)?);)*) => {$(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name($(_: $argument),*) -> $r {
            $answer
        }
    )*};
}
