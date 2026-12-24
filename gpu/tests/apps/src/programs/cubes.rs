//! `cubes.exe`: a thousand lit cubes with textures and shadows.
//! `show.rs` has its arguments and keys.

#![no_std]
#![no_main]

extern crate alloc;

mod base;
mod show;
mod window;

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    show::run("cubes", "Cubes")
}
