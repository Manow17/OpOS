//! What OpOS's own Win32 desktop programs written in Rust share (Task
//! Manager, Settings and Notepad; the shell and the Terminal predate it):
//!
//! * [`sys`]: the system's functions they call (ntdll, kernel32, user32,
//!   gdi32, advapi32, win32u), the structures that go with them, the
//!   process heap as the global allocator, logging to the kernel's log;
//! * [`gdi`]: drawing with gdi32 and user32 in plain colours
//!   (0xRRGGBB): rectangles, frames, lines, text, a device context drawn
//!   off the screen and copied at once;
//! * [`app`]: a program's state, taken by the window procedure that
//!   handles a message, and its message loop;
//! * [`reg`]: registry keys and their DWORD values;
//! * [`dlg`]: dialogs from templates written in memory.
//!
//! Like the system's own programs they are `no_std`, with their own entry
//! point and no C runtime.

#![no_std]

extern crate alloc;

pub mod app;
pub mod dlg;
pub mod gdi;
pub mod reg;
pub mod sys;
