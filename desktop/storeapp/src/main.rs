//! helloapp.exe: the App Store's test app. The GUI test's repository
//! packages it as "Hello App" 1.0 and 1.1 (the same program; the
//! packages' manifests differ). It reads the manifest installed beside it
//! (`opos-package.txt`) and shows the version and its folder, and logs
//! them ("storeapp: version V running from FOLDER") for the harness to
//! check that the launcher started the installed version.

#![no_std]
#![no_main]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_winapp::app::{self, State};
use opos_winapp::gdi;
use opos_winapp::say;
use opos_winapp::sys::*;

#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: usize, buf: *mut u16, size: u32) -> u32;
}

const CLASS: &str = "OpOS Store Test App";

struct Hello {
    version: String,
    folder: String,
    big: usize,
}

static STATE: State<Hello> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    let mut buf = [0u16; 260];
    // SAFETY: a buffer of 260 units.
    let n = unsafe { GetModuleFileNameW(0, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    let exe = String::from_utf16_lossy(&buf[..n.min(260)]);
    let folder = exe.rsplit_once('\\').map_or(String::new(), |x| String::from(x.0));
    let manifest = opos_winapp::fs::read(&format!("{folder}\\opos-package.txt"), 16 * 1024).unwrap_or_default();
    let text = String::from_utf8_lossy(&manifest);
    let version = text.lines().find_map(|l| l.strip_prefix("version=")).unwrap_or("unknown").trim().into();
    say!("storeapp: version {version} running from {folder}");
    if !app::register(CLASS, wndproc) {
        return 1;
    }
    let main = app::create_main(CLASS, "Hello App", WS_OVERLAPPEDWINDOW, 360, 140);
    if main == 0 {
        return 1;
    }
    STATE.set(Hello { version, folder, big: gdi::bold_font(24) });
    // SAFETY: plain calls on our window.
    unsafe {
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
    }
    app::run_loop()
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_PAINT => {
            STATE.with(|s| {
                app::paint(h, |dc, _| {
                    let (w, ht) = app::client_size(h);
                    dc.fill([0, 0, w, ht], 0xFFFFFF);
                    let old = dc.font(s.big);
                    dc.text(&format!("Version {}", s.version), [16, 16, w - 16, 64], 0x1B1F26, DT_LEFT);
                    dc.font(gdi::gui_font());
                    dc.text(&s.folder, [16, 70, w - 16, 96], 0x5F6875, DT_LEFT);
                    dc.font(old);
                });
            });
            0
        }
        WM_ERASEBKGND => 1,
        WM_DESTROY => {
            // SAFETY: a plain call.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: the default procedure.
        _ => unsafe { DefWindowProcW(h, m, wp, lp) },
    }
}
