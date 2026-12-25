//! OpOS's ntdll.dll: the lowest user-mode layer of Windows programs.
//!
//! * [`nt`]: the NT services (`NtCreateFile`, ...) over OpOS's kernel calls
//! * [`ldr`]: the loader (DLL mapping, imports, TLS, DLL initialisation)
//! * [`res`]: resources (`LdrFindResource_U`, `LdrAccessResource`, ...)
//! * [`start`]: thread start and exit
//! * [`heap`]: `RtlCreateHeap`, `RtlAllocateHeap` and friends
//! * [`crt`]: the C library functions ntdll exports
//! * [`unwind`]: stack walking (`RtlCaptureContext`, `RtlVirtualUnwind`, ...)
//! * [`dyntable`]: the same for code that a program made itself
//! * [`except`]: `RtlRaiseException`, vectored handlers, the frame search,
//!   the top-level filter
//! * [`scope`]: `__C_specific_handler` (MSVC's `__try` blocks)
//! * [`security`]: SIDs, access control lists, security descriptors
//! * [`status`]: the last status and error, `RtlNtStatusToDosError`
//! * [`strings`]: counted strings (`RtlInitUnicodeString` and friends)
//! * [`dospath`]: DOS paths and the current directory
//! * [`registry`]: `RtlQueryRegistryValues`, `RtlCheckRegistryKey`, ...
//! * [`ipstring`]: IP addresses and their text
//! * [`utf8`]: `RtlUTF8ToUnicodeN`, `RtlUnicodeToUTF8N`
//! * [`version`]: `RtlGetVersion` and the timers' resolution
//! * [`unwinding`]: `RtlUnwindEx`, `RtlUnwind`, `RtlRestoreContext`,
//!   `_local_unwind`
//! * [`jump`]: `setjmp` and `longjmp`
//! * [`apc`]: `KiUserApcDispatcher`, where user APCs run
//! * [`apiset`]: `ApiSetQueryApiSetPresence`
//! * [`absent`]: refusals for what OpOS does not have
//! * [`tp`]: the thread pool (`TpAllocWork` and friends, `RtlQueueWorkItem`)

#![no_std]

extern crate alloc;

use opos_dllrt as _;

pub mod absent;
pub mod apc;
pub mod apiset;
pub mod crt;
pub mod dospath;
pub mod dyntable;
pub mod except;
pub mod heap;
pub mod ipstring;
pub mod jump;
pub mod ldr;
pub mod nt;
pub mod registry;
pub mod res;
pub mod scope;
pub mod security;
pub mod start;
pub mod status;
pub mod strings;
pub mod sync;
pub mod tp;
mod sys;
pub mod teb;
pub mod unwind;
pub mod unwinding;
pub mod utf8;
pub mod version;

#[global_allocator]
static ALLOC: heap::ProcessHeap = heap::ProcessHeap;
