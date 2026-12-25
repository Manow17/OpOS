//! System-independent algorithms of OpOS's Windows DLLs.
//!
//! Everything here is plain computation over memory the caller provides: no
//! system calls, no globals that need initialising. That keeps it testable
//! on the host, where many tests compare the results with the real Windows
//! DLLs (`msvcrt.dll`, `ucrtbase.dll`, `kernel32.dll`, `ntdll.dll`).
//!
//! | Module | What |
//! |---|---|
//! | [`fmt`] | `printf` family engine (both msvcrt and UCRT behaviour) |
//! | [`scan`] | `scanf` family engine (both msvcrt and UCRT behaviour) |
//! | [`sort`] | `qsort` and `bsearch` (the Microsoft runtimes' algorithms) |
//! | [`num`] | string to number (`strtod`, `strtol`...), exact float to decimal |
//! | [`math`] | the C math library (`sin`, `pow`, ...) |
//! | [`heap`] | the heap allocator behind `RtlAllocateHeap` |
//! | [`locale`] | the C runtimes' locales: data and `setlocale` names |
//! | [`ip`] | IP addresses and their text (`RtlIpv6AddressToString` and friends) |
//! | [`nls`] | code pages, case mapping, character types, linguistic sort keys |
//! | [`environ`] | variables in a text (`ExpandEnvironmentStrings`) |
//! | [`error`] | NTSTATUS to Win32 error, error message texts |
//! | [`time`] | FILETIME and calendar conversion |
//! | [`path`] | DOS path rules (`RtlGetFullPathName_U` and friends) |
//! | [`pe`] | PE32+ image parsing (headers, exports, imports, TLS, `.pdata`, resources) |
//! | [`unwind`] | x64 stack unwinding (`RtlVirtualUnwind`) |
//! | [`cxxeh`] | MSVC C++ exception metadata (FH3 and FH4) |
//! | [`undname`] | readable names of MSVC-decorated types (`type_info::name`) |
//! | [`cmdline`] | command line to `argv` (the Microsoft quoting rules) |
//! | [`apiset`] | API set names (`api-ms-win-*`) to the DLLs that implement them |
//! | [`handle`] | handles that are addresses of marked blocks |
//! | [`security`] | SIDs, ACLs, security descriptors and their text |
//! | [`verinfo`] | version resources (`GetFileVersionInfo`, `VerQueryValue`) |

#![cfg_attr(not(test), no_std)]

extern crate alloc;

pub mod apiset;
pub mod cmdline;
pub mod condition;
pub mod cxxeh;
pub mod environ;
pub mod error;
pub mod fmt;
pub mod handle;
pub mod heap;
pub mod ip;
pub mod locale;
pub mod manifest;
pub mod math;
pub mod nls;
pub mod num;
pub mod path;
pub mod pathcch;
pub mod pe;
pub mod scan;
pub mod secret;
pub mod security;
pub mod sort;
pub mod time;
pub mod undname;
pub mod unwind;
pub mod verinfo;

#[cfg(test)]
mod host;
