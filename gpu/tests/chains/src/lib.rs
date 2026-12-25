//! What `gpuchain.exe`, `gpugame.exe` and `gpuload.exe` share: windows, chains
//! over the graphics layer or with the kernel's own calls, a sound.

#![no_std]

extern crate alloc;

pub mod picture;
pub mod raw;
pub mod sound;
pub mod sys;
