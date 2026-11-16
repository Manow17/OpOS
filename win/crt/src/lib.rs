//! The C runtime shared by OpOS's `msvcrt.dll` and `ucrtbase.dll`.
//!
//! Both DLLs link this crate and export its `#[no_mangle]` functions; each
//! adds the few exports only it has (startup entry points, the FILE table
//! accessors, msvcrt's variadic functions). Where the two runtimes behave
//! differently in ways programs can see, the code asks [`state::ucrt`].
//!
//! | Module | What |
//! |---|---|
//! | [`sys`] | the kernel32 imports, a self-initialising lock |
//! | [`state`] | flavour, per-thread data, `errno` |
//! | [`heap`] | `malloc` and friends |
//! | [`lowio`] | file descriptors (`_open`, `_read`, `_write`) |
//! | [`stdio`] | `FILE` streams |
//! | [`print`] | the `printf` family on streams and buffers |
//! | [`scan`] | the `scanf` family on streams and strings |
//! | [`string`] | `<string.h>` and the wide string functions |
//! | [`ctype`] | `<ctype.h>` and `<wctype.h>` |
//! | [`collate`] | `strcoll`, `strxfrm` and their kin |
//! | [`convert`] | string to number and number to string |
//! | [`stdlib`] | `qsort`, `rand`, `div`, `getenv` ... |
//! | [`startup`] | `argv`, the environment arrays, `_initterm` |
//! | [`exit`] | `atexit`/`_onexit` tables, `exit`, `abort` |
//! | [`signal`] | `signal` and `raise` |
//! | [`math`] | `<math.h>` with `errno` |
//! | [`locale`] | `setlocale`, `localeconv`, `_create_locale` |
//! | [`misc`] | errors, invalid-parameter handling, exception stubs |
//! | [`multibyte`] | `mbtowc`, `wcstombs`, `mbrtowc` ... in the locale's code page |
//! | [`thread`] | `_beginthreadex`, `_endthreadex` |

#![no_std]

extern crate alloc;

use opos_dllrt as _;

pub mod collate;
pub mod convert;
pub mod ctype;
pub mod exit;
pub mod heap;
pub mod locale;
pub mod lowio;
pub mod math;
pub mod misc;
pub mod msvcp;
pub mod multibyte;
pub mod print;
pub mod scan;
pub mod signal;
pub mod startup;
pub mod state;
pub mod stdio;
pub mod stdlib;
pub mod string;
pub mod sys;
pub mod thread;

#[global_allocator]
static ALLOC: heap::ProcessHeap = heap::ProcessHeap;

/// The DLL entry point's work, shared by both runtimes.
pub fn dll_main(reason: u32, reserved: usize, ucrt: bool) -> i32 {
    match reason {
        // DLL_PROCESS_ATTACH
        1 => state::init(ucrt),
        // DLL_THREAD_DETACH
        3 => state::thread_detach(),
        // DLL_PROCESS_DETACH: when the process ends without `exit` (a direct
        // ExitProcess), buffered output is still written.
        0 => {
            if reserved != 0 {
                exit::flush_at_exit();
            }
        }
        _ => {}
    }
    1
}
