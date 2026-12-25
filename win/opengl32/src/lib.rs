//! OpOS's opengl32.dll: there is no OpenGL, and that is what it answers.
//!
//! A program finds no pixel format, so no context can be made for any DC.
//! Without a context OpenGL's own functions do nothing on Windows either:
//! they return 0 and leave alone what they are given to fill in. Here they
//! are all one function, `gl_nothing`, under all their names (build.rs).
//!
//! * `wgl.rs`: contexts, pixel formats, layers, fonts.
//!
//! The errors are those measured on Windows without a context.

#![no_std]

mod wgl;

use opos_dllrt as _;

/// GL_INVALID_OPERATION.
const INVALID_OPERATION: u32 = 0x502;

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// Every function of OpenGL 1.1 without a context: whatever its arguments,
/// the caller takes them away, and what some return is 0.
#[unsafe(no_mangle)]
pub extern "system" fn gl_nothing() -> usize {
    0
}

/// Without a context everything is a mistake, this too.
#[unsafe(no_mangle)]
pub extern "system" fn glGetError() -> u32 {
    INVALID_OPERATION
}
