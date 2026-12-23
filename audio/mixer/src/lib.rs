//! The core of `audiodg.exe`, the audio mixer: a pass over the streams'
//! rings into the device's buffer, without a system call. Phase 7 piece 6
//! fills it; the process around it is `audiodg/`.

#![no_std]
