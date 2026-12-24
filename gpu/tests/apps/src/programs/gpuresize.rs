//! `gpuresize.exe`: a picture that shows its own size, for a window that
//! is sized while it draws.
//! `show.rs` has its arguments and keys.

#![no_std]
#![no_main]

extern crate alloc;

mod base;
mod show;
mod window;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    show::run("gpuresize", "Sized")
}
