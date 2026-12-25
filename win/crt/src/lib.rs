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
//! | [`widestream`] | wide characters on streams: `fwprintf`, `fputws`, `fgetws` ... |
//! | [`format`] | `printf` formats read first: the `_s` and `_p` forms |
//! | [`scan`] | the `scanf` family on streams and strings |
//! | [`string`] | `<string.h>` and the wide string functions |
//! | [`strsafe`] | the `_s` string and memory functions |
//! | [`ctype`] | `<ctype.h>` and `<wctype.h>` |
//! | [`fopen`] | opening streams: `fopen_s`, `freopen`, `tmpfile` ... |
//! | [`fdops`] | `_sopen_s`, `_dup`, `_pipe`, `_chsize` ... |
//! | [`files`] | files by name: `_stat64`, `_access`, `rename` ... |
//! | [`paths`] | `_splitpath`, `_fullpath`, `_getcwd`, `tmpnam` ... |
//! | [`text`] | strings between programs and the file functions |
//! | [`collate`] | `strcoll`, `strxfrm` and their kin |
//! | [`convert`] | string to number and number to string |
//! | [`cvt`] | `_ecvt`, `_fcvt`, `_gcvt` |
//! | [`environment`] | `getenv`, `_putenv` ... and `_environ` |
//! | [`stdlib`] | `qsort`, `rand`, `div` ... |
//! | [`startup`] | `argv`, the command line, `_initterm` |
//! | [`exit`] | `atexit`/`_onexit` tables, `exit`, `abort` |
//! | [`signal`] | `signal` and `raise` |
//! | [`math`] | `<math.h>` with `errno` |
//! | [`fpcontrol`] | `_controlfp`, `_statusfp`, `_fpreset` ... |
//! | [`locale`] | `setlocale`, `localeconv`, `_create_locale` |
//! | [`strerror`] | the messages of `errno` |
//! | [`misc`] | `errno`, invalid-parameter handling, exception stubs |
//! | [`multibyte`] | `mbtowc`, `wcstombs`, `mbrtowc` ... in the locale's code page |
//! | [`mbstring`] | `_mbscmp`, `_mbschr` ...: strings in the multibyte code page |
//! | [`time`] | the clock, the calendar and the time zone |
//! | [`strftime`] | dates and times as text |
//! | [`process`] | `_spawnv`, `_execv`, `system` ...: starting programs |
//! | [`popen`] | `_popen`, `_pclose` |
//! | [`inherit`] | the descriptors a program gets from the one that starts it |
//! | [`conio`] | `_getch`, `_kbhit`, `_cputs` ...: the console itself |
//! | [`thread`] | `_beginthreadex`, `_endthreadex` |

#![no_std]

extern crate alloc;

use opos_dllrt as _;

pub mod collate;
pub mod conio;
pub mod convert;
pub mod ctype;
pub mod cvt;
pub mod environment;
pub mod exit;
pub mod fdops;
pub mod fdtable;
pub mod files;
pub mod fopen;
pub mod format;
pub mod fpcontrol;
pub mod heap;
pub mod inherit;
pub mod locale;
pub mod lowio;
pub mod math;
pub mod mbstring;
pub mod misc;
pub mod msvcp;
pub mod multibyte;
pub mod paths;
pub mod popen;
pub mod print;
pub mod process;
pub mod scan;
pub mod signal;
pub mod startup;
pub mod state;
pub mod stdio;
pub mod stdlib;
pub mod strerror;
pub mod strftime;
pub mod string;
pub mod strsafe;
pub mod sys;
pub mod text;
pub mod thread;
pub mod time;
pub mod widestream;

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
