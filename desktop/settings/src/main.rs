//! settings.exe: Settings.
//!
//! One window of sections:
//!
//! * Wallpaper: a picture of each of the desktop's wallpapers
//!   (`opos_gfx::wallpaper`, drawn small), the chosen one ringed in the
//!   accent colour;
//! * Accent colour: the theme's accents as round swatches;
//! * Mode: light or dark, for programs and the shell at once (neither is
//!   checked when the registry gives them different modes, as Windows's
//!   "Custom");
//! * Animations: whether windows and the shell's panels animate;
//! * Display: the screen's size and colours, read-only (OpOS takes the
//!   firmware's mode when it starts);
//! * System: processors, memory, OpOS's version, how long it has run.
//!
//! A choice takes effect at once and is kept: Settings writes it to the
//! registry (`theme::SETTINGS_KEY` under HKEY_CURRENT_USER; the mode where
//! Windows keeps it, `AppsUseLightTheme` and `SystemUsesLightTheme` under
//! `theme::PERSONALIZE_KEY`), gives the accent, the animations and the
//! modes to the kernel (NtUserShell `SH_DESKTOP`, for the compositor and
//! user32's controls) and broadcasts WM_SETTINGCHANGE (with
//! "ImmersiveColorSet" when the mode changed, as Windows does): the shell
//! draws the new wallpaper, accents and mode, every program's controls
//! take the new accent, the compositor draws every frame in the new mode.
//! The shell reads the registry when it starts, so the choices outlast
//! it. Restore defaults puts everything back (dark, OpOS's default).

#![no_std]
#![no_main]

extern crate alloc;

mod layout;

use alloc::format;
use alloc::vec::Vec;
use opos_dllmem as _;
use opos_dllrt as _;
use opos_gfx::{Image, wallpaper};
use opos_winabi::theme as t;
use opos_winabi::user as ua;
use opos_winapp::app::{self, State};
use opos_winapp::gdi::{self, Dc};
use opos_winapp::reg::{HKEY_CURRENT_USER, Key};
use opos_winapp::say;
use opos_winapp::sys::*;

/// The personality routine that the prebuilt `compiler_builtins` names in
/// the unwind data of its 128-bit division (it was built for unwinding).
/// Settings is built with panic=abort, so nothing ever unwinds and this is
/// never called (as in the compositor).
#[unsafe(no_mangle)]
pub extern "C" fn __CxxFrameHandler3() -> i32 {
    1 // ExceptionContinueSearch
}

const CLASS: &str = "OpOS Settings";
const ID_WALLPAPER: usize = 200;
const ID_ACCENT: usize = 300;
const ID_ANIMATIONS: usize = 400;
const ID_RESTORE: usize = 401;
const ID_LIGHT: usize = 402;
const ID_DARK: usize = 403;
const TIMER: usize = 1;
const ODT_BUTTON: u32 = 4;
/// Not resizable: no thick frame, no maximize box.
const STYLE: u32 = WS_OVERLAPPEDWINDOW & !0x0004_0000 & !0x0001_0000;

const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x5F6875;
const LINE: u32 = 0xD8DCE2;
const WINDOW: u32 = 0xFFFFFF;

/// The choices.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Choices {
    wallpaper: usize,
    /// 0xRRGGBB; 0 is the theme's own.
    accent: u32,
    animations: bool,
    /// The light mode for programs (`AppsUseLightTheme`) and for the
    /// shell (`SystemUsesLightTheme`).
    light_apps: bool,
    light_system: bool,
}

impl Choices {
    const DEFAULT: Choices = Choices { wallpaper: 0, accent: 0, animations: true, light_apps: false, light_system: false };

    /// The choices kept in the registry (the defaults for those missing).
    fn read() -> Choices {
        let k = Key::open(HKEY_CURRENT_USER, t::SETTINGS_KEY);
        let get = |name: &str| k.as_ref().and_then(|k| k.dword(name));
        let p = Key::open(HKEY_CURRENT_USER, t::PERSONALIZE_KEY);
        let light = |name: &str| p.as_ref().and_then(|k| k.dword(name)).is_some_and(|v| v != 0);
        Choices {
            wallpaper: get(t::WALLPAPER_VALUE).map_or(0, |v| (v as usize).min(wallpaper::ALL.len() - 1)),
            accent: get(t::ACCENT_VALUE).unwrap_or(0) & ua::DS_ACCENT,
            animations: get(t::ANIMATIONS_VALUE) != Some(0),
            light_apps: light(t::APPS_LIGHT_VALUE),
            light_system: light(t::SYSTEM_LIGHT_VALUE),
        }
    }

    /// What the kernel keeps of them (`DS_*`).
    fn desktop(&self) -> u32 {
        let mut ds = self.accent | if self.animations { 0 } else { ua::DS_NO_ANIMATIONS };
        if self.light_apps {
            ds |= ua::DS_LIGHT_APPS;
        }
        if self.light_system {
            ds |= ua::DS_LIGHT_SYSTEM;
        }
        ds
    }

    /// Light or dark for both (None: each its own, "Custom").
    fn mode(&self) -> Option<bool> {
        (self.light_apps == self.light_system).then_some(self.light_apps)
    }

    /// The accent colour they choose (0xRRGGBB).
    fn accent_rgb(&self) -> u32 {
        ua::accent_of(self.accent)
    }

    /// Keeps them and makes them take effect: the registry, the kernel,
    /// WM_SETTINGCHANGE to every top-level window ("ImmersiveColorSet"
    /// if the mode changed from `old`'s).
    fn apply(&self, old: &Choices) {
        match Key::create(HKEY_CURRENT_USER, t::SETTINGS_KEY) {
            Some(k) => {
                let ok = k.set_dword(t::WALLPAPER_VALUE, self.wallpaper as u32) && k.set_dword(t::ACCENT_VALUE, self.accent) && k.set_dword(t::ANIMATIONS_VALUE, u32::from(self.animations));
                if !ok {
                    say!("settings: cannot write the settings to the registry");
                }
            }
            None => say!("settings: cannot open HKEY_CURRENT_USER\\{}", t::SETTINGS_KEY),
        }
        let mode_changed = (self.light_apps, self.light_system) != (old.light_apps, old.light_system);
        if mode_changed {
            let ok = Key::create(HKEY_CURRENT_USER, t::PERSONALIZE_KEY).is_some_and(|k| k.set_dword(t::APPS_LIGHT_VALUE, u32::from(self.light_apps)) && k.set_dword(t::SYSTEM_LIGHT_VALUE, u32::from(self.light_system)));
            if !ok {
                say!("settings: cannot write the mode to HKEY_CURRENT_USER\\{}", t::PERSONALIZE_KEY);
            }
        }
        if let Err(s) = shell(ua::SH_DESKTOP, 0, self.desktop() as usize, 1) {
            say!("settings: SH_DESKTOP failed: {:#010x}", s as u32);
        }
        // Sent, not posted: WM_SETTINGCHANGE cannot be posted (measured:
        // ERROR_MESSAGE_SYNC_ONLY, as for any message whose lParam may
        // point at a string). A hung window is not waited for.
        const SMTO_ABORTIFHUNG: u32 = 2;
        let what = wide(t::COLOR_SET_CHANGE);
        let lp = if mode_changed { what.as_ptr() as isize } else { 0 };
        // SAFETY: a plain call; the string lives through it.
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, lp, SMTO_ABORTIFHUNG, 1000, core::ptr::null_mut()) };
        say!(
            "settings: wallpaper {}, accent {:06x}, animations {}, mode {}",
            wallpaper::ALL[self.wallpaper].name,
            self.accent_rgb(),
            if self.animations { "on" } else { "off" },
            match self.mode() {
                Some(true) => "light",
                Some(false) => "dark",
                None => "custom",
            }
        );
    }
}

struct Settings {
    main: usize,
    wallpapers: Vec<usize>,
    accents: Vec<usize>,
    animations: usize,
    /// The mode's radio buttons: Light, Dark.
    modes: [usize; 2],
    choices: Choices,
    previews: Vec<Image>,
    bold: usize,
    title: usize,
    cpus: u32,
    memory: u64,
    screen: (i32, i32),
}

static STATE: State<Settings> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    if !app::register(CLASS, wndproc) {
        say!("settings: cannot register its window class");
        return 1;
    }
    let main = app::create_main(CLASS, "Settings", STYLE, layout::CLIENT.0, layout::CLIENT.1);
    if main == 0 {
        say!("settings: cannot create its window");
        return 1;
    }
    let choices = Choices::read();
    let wallpapers: Vec<usize> = (0..wallpaper::ALL.len()).map(|i| app::control(main, "BUTTON", wallpaper::ALL[i].name, BS_OWNERDRAW | WS_TABSTOP, 0, ID_WALLPAPER + i, layout::wallpaper(i))).collect();
    let accents: Vec<usize> = (0..t::ACCENTS.len()).map(|i| app::control(main, "BUTTON", t::ACCENTS[i].0, BS_OWNERDRAW | WS_TABSTOP, 0, ID_ACCENT + i, layout::accent(i))).collect();
    let animations = app::control(main, "BUTTON", "Animate windows and the shell's panels", BS_AUTOCHECKBOX | WS_TABSTOP, 0, ID_ANIMATIONS, layout::ANIMATIONS);
    let modes = [
        app::control(main, "BUTTON", "Light", BS_RADIOBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_LIGHT, layout::MODE_LIGHT),
        app::control(main, "BUTTON", "Dark", BS_RADIOBUTTON, 0, ID_DARK, layout::MODE_DARK),
    ];
    let restore = app::control(main, "BUTTON", "Restore defaults", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_RESTORE, layout::RESTORE);
    if wallpapers.contains(&0) || accents.contains(&0) || animations == 0 || modes.contains(&0) || restore == 0 {
        say!("settings: cannot create its controls");
        return 1;
    }
    // SAFETY: a plain message to our own check box.
    unsafe { SendMessageW(animations, BM_SETCHECK, usize::from(choices.animations), 0) };
    check_modes(&modes, &choices);
    let (pw, ph) = (layout::PREVIEW.0 as u32 - 8, layout::PREVIEW.1 as u32 - 8);
    let (total, _) = memory();
    // SAFETY: plain calls.
    let screen = unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) };
    STATE.set(Settings {
        main,
        wallpapers,
        accents,
        animations,
        modes,
        choices,
        previews: (0..wallpaper::ALL.len()).map(|i| wallpaper::draw(i, pw, ph)).collect(),
        bold: gdi::bold_font(13),
        title: gdi::bold_font(16),
        cpus: processors(),
        memory: total,
        screen,
    });
    // SAFETY: plain calls.
    unsafe {
        SetTimer(main, TIMER, 1000, 0);
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
    }
    say!("settings: ready");
    app::run_loop()
}

/// Checks the radio button of `c`'s mode (neither when the two modes
/// differ).
fn check_modes(modes: &[usize; 2], c: &Choices) {
    let mode = c.mode();
    for (h, light) in [(modes[0], true), (modes[1], false)] {
        // SAFETY: a plain message to our own radio button.
        unsafe { SendMessageW(h, BM_SETCHECK, usize::from(mode == Some(light)), 0) };
    }
}

/// Copies `img` to `hdc` at (x, y).
fn blit(hdc: usize, img: &Image, x: i32, y: i32) {
    // BITMAPINFOHEADER: 32 bits per pixel, top-down.
    let mut bmi = [0u8; 40];
    bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
    bmi[4..8].copy_from_slice(&(img.width as i32).to_le_bytes());
    bmi[8..12].copy_from_slice(&(-(img.height as i32)).to_le_bytes());
    bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
    bmi[14..16].copy_from_slice(&32u16.to_le_bytes());
    // SAFETY: the image's pixels (width x height u32s) and the header.
    unsafe { SetDIBitsToDevice(hdc, x, y, img.width, img.height, 0, 0, 0, img.height, img.pixels.as_ptr().cast(), bmi.as_ptr(), 0) };
}

impl Settings {
    fn paint(&self, d: Dc) {
        let (w, h) = layout::CLIENT;
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(self.title);
        let m = layout::MARGIN;
        for (x, y, title) in [
            (m, layout::WALLPAPER_TITLE, "Wallpaper"),
            (m, layout::ACCENT_TITLE, "Accent colour"),
            (layout::MODE_X, layout::ACCENT_TITLE, "Mode"),
            (m, layout::DISPLAY_TITLE, "Display"),
            (m, layout::SYSTEM_TITLE, "System"),
        ] {
            let right = if x == m && y == layout::ACCENT_TITLE { layout::MODE_X - 12 } else { w - m };
            d.text(title, [x, y, right, y + layout::TITLE_HEIGHT], TEXT, DT_LEFT);
        }
        d.font(gdi::gui_font());
        // The chosen accent's name, after the swatches.
        let last = layout::accent(t::ACCENTS.len() - 1);
        let name = t::ACCENTS.iter().find(|a| a.1 == self.choices.accent_rgb()).map_or("Custom", |a| a.0);
        d.text(name, [last[2] + 16, last[1], layout::MODE_X - 12, last[3]], TEXT_DIM, DT_LEFT);
        // Display.
        let y = layout::DISPLAY_TITLE + layout::TITLE_HEIGHT;
        let (sw, sh) = self.screen;
        d.text(&format!("{sw} x {sh} pixels, 32-bit colour"), [m, y, w - m, y + layout::LINE], TEXT, DT_LEFT);
        d.text("The display keeps the mode the firmware set when OpOS started.", [m, y + layout::LINE, w - m, y + 2 * layout::LINE], TEXT_DIM, DT_LEFT);
        // System.
        let y = layout::SYSTEM_TITLE + layout::TITLE_HEIGHT;
        let rows = [
            ("Processors", format!("{}", self.cpus)),
            ("Memory", format!("{} MB", grouped(self.memory >> 20))),
            ("Version", format!("OpOS {}", env!("CARGO_PKG_VERSION"))),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = y + i as i32 * layout::LINE;
            d.text(label, [m, ry, layout::VALUE_X, ry + layout::LINE], TEXT_DIM, DT_LEFT);
            d.text(value, [layout::VALUE_X, ry, w - m, ry + layout::LINE], TEXT, DT_LEFT);
        }
        let ry = y + 3 * layout::LINE;
        d.text("Up time", [m, ry, layout::VALUE_X, ry + layout::LINE], TEXT_DIM, DT_LEFT);
        self.paint_up_time(d);
        d.font(old);
    }

    fn paint_up_time(&self, d: Dc) {
        let r = layout::UP_TIME;
        d.fill(r, WINDOW);
        // SAFETY: a plain call.
        let s = unsafe { GetTickCount64() } / 1000;
        d.text(&format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60), r, TEXT, DT_LEFT);
    }

    /// WM_DRAWITEM for a wallpaper's or an accent's button.
    fn draw_button(&self, di: &DrawItem) {
        let d = Dc(di.hdc);
        let r = di.rect;
        d.fill(r, WINDOW);
        let accent = self.choices.accent_rgb();
        let id = di.ctl_id as usize;
        if (ID_WALLPAPER..ID_WALLPAPER + wallpaper::ALL.len()).contains(&id) {
            let i = id - ID_WALLPAPER;
            let chosen = self.choices.wallpaper == i;
            let p = [r[0], r[1], r[0] + layout::PREVIEW.0, r[1] + layout::PREVIEW.1];
            if chosen {
                d.round(p, 8, Some(accent), None);
            } else {
                d.round([p[0] + 2, p[1] + 2, p[2] - 2, p[3] - 2], 6, Some(LINE), None);
            }
            blit(di.hdc, &self.previews[i], p[0] + 4, p[1] + 4);
            let old = d.font(if chosen { self.bold } else { gdi::gui_font() });
            d.text(wallpaper::ALL[i].name, [r[0], p[3], r[2], r[3]], if chosen { TEXT } else { TEXT_DIM }, DT_CENTER);
            d.font(old);
        } else if (ID_ACCENT..ID_ACCENT + t::ACCENTS.len()).contains(&id) {
            let (_, rgb) = t::ACCENTS[id - ID_ACCENT];
            if rgb == accent {
                // The chosen one: ringed in its own colour.
                d.disc(r, rgb);
                d.disc([r[0] + 3, r[1] + 3, r[2] - 3, r[3] - 3], WINDOW);
            }
            d.disc([r[0] + 5, r[1] + 5, r[2] - 5, r[3] - 5], rgb);
        }
    }

    fn choose(&mut self, c: Choices) {
        if c == self.choices {
            return;
        }
        let old = core::mem::replace(&mut self.choices, c);
        c.apply(&old);
        check_modes(&self.modes, &c);
        // SAFETY: plain calls.
        unsafe {
            SendMessageW(self.animations, BM_SETCHECK, usize::from(c.animations), 0);
            for &h in self.wallpapers.iter().chain(&self.accents) {
                InvalidateRect(h, core::ptr::null(), 0);
            }
            InvalidateRect(self.main, core::ptr::null(), 0);
        }
    }

    fn handle(&mut self, h: usize, m: u32, wp: usize, lp: isize) -> Option<isize> {
        match m {
            WM_PAINT => app::paint(h, |dc, _| self.paint(dc)),
            WM_TIMER if wp == TIMER => {
                // Only the up time changes.
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.main, &layout::UP_TIME, 0) };
            }
            WM_DRAWITEM => {
                // SAFETY: the DRAWITEMSTRUCT of the message.
                let di = unsafe { &*(lp as *const DrawItem) };
                if di.ctl_type != ODT_BUTTON {
                    return None;
                }
                self.draw_button(di);
                return Some(1);
            }
            WM_COMMAND if hiword(wp) == BN_CLICKED => {
                let id = loword(wp) as usize;
                let mut c = self.choices;
                if (ID_WALLPAPER..ID_WALLPAPER + wallpaper::ALL.len()).contains(&id) {
                    c.wallpaper = id - ID_WALLPAPER;
                } else if (ID_ACCENT..ID_ACCENT + t::ACCENTS.len()).contains(&id) {
                    let rgb = t::ACCENTS[id - ID_ACCENT].1;
                    // The theme's own accent is kept as 0 (the default).
                    c.accent = if rgb == t::ACCENT & 0xFF_FFFF { 0 } else { rgb };
                } else if id == ID_ANIMATIONS {
                    // SAFETY: a plain message to our own check box.
                    c.animations = unsafe { SendMessageW(self.animations, BM_GETCHECK, 0, 0) } == 1;
                } else if id == ID_LIGHT || id == ID_DARK {
                    c.light_apps = id == ID_LIGHT;
                    c.light_system = id == ID_LIGHT;
                } else if id == ID_RESTORE {
                    c = Choices::DEFAULT;
                } else {
                    return None;
                }
                self.choose(c);
            }
            WM_SETTINGCHANGE => {
                // Another Settings, or the registry changed under us.
                let c = Choices::read();
                if c != self.choices {
                    self.choices = c;
                    check_modes(&self.modes, &c);
                    // SAFETY: plain calls.
                    unsafe {
                        SendMessageW(self.animations, BM_SETCHECK, usize::from(c.animations), 0);
                        for &h in self.wallpapers.iter().chain(&self.accents) {
                            InvalidateRect(h, core::ptr::null(), 0);
                        }
                        InvalidateRect(self.main, core::ptr::null(), 0);
                    }
                }
                return None;
            }
            WM_DESTROY => {
                // SAFETY: plain calls.
                unsafe {
                    KillTimer(h, TIMER);
                    PostQuitMessage(0);
                }
            }
            _ => return None,
        }
        Some(0)
    }
}

unsafe extern "system" fn wndproc(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        WM_ERASEBKGND => return 1,
        // The check box on the window's white (also while the state is
        // out, as when a choice checks or unchecks it).
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            // SAFETY: the control's device context; a stock brush.
            unsafe {
                SetBkMode(wp, TRANSPARENT);
                return GetStockObject(WHITE_BRUSH) as isize;
            }
        }
        _ => {}
    }
    if let Some(Some(r)) = STATE.with(|s| s.handle(h, m, wp, lp)) {
        return r;
    }
    // SAFETY: forwarded.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}
