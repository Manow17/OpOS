//! OpOS's shell32.dll: the shell's folders, starting programs and documents,
//! dropped files.
//!
//! * `args.rs`: CommandLineToArgvW;
//! * `folders.rs`: where the known folders are, `known.rs` their table;
//! * `idlist.rs`: item lists (PIDLs);
//! * `files.rs`: making folders, SHFileOperation;
//! * `execute.rs`: ShellExecute and its relatives;
//! * `dropped.rs`: files dropped on a window;
//! * `info.rs`: what the shell shows of files, icons;
//! * `items.rs`: the shell's COM objects, which OpOS has not;
//! * `session.rs`: the notification area, the taskbar, changes;
//! * `sys.rs`: imports, errors and paths.
//!
//! The exports have Windows's ordinals (build.rs), by which old programs
//! import some of them. The process's AppUserModelID is shcore's.

#![no_std]

extern crate alloc;

mod args;
mod dropped;
mod execute;
mod files;
mod folders;
mod idlist;
mod info;
mod items;
mod known;
mod session;
mod sys;

use opos_dllmem as _;
use opos_dllrt as _;

#[global_allocator]
static ALLOC: opos_dllmem::ProcessHeap = opos_dllmem::ProcessHeap;

opos_dllmem::no_unwinding!();

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}
