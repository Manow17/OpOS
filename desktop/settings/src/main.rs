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
//! * Display: the screen's size and colours; a page of its own (from the
//!   Display button or `settings display`) sets another size
//!   (`displaypage.rs`);
//! * Game Mode (a page of its own, from the Display page's Game Mode button
//!   or `settings gamemode`): the switch, and the programs that are always
//!   or never games (`gamepage.rs`);
//! * System: processors, memory, OpOS's version, how long it has run;
//! * Network (a page of its own, from the Network button or
//!   `settings network`): the network adapter's state, DHCP or a static
//!   IPv4 address, and DNS servers (`network.rs`);
//! * Sound (a page of its own, from the Sound button or `settings
//!   sound`): the output, the volume, a volume for each program that
//!   plays, the system sounds (`soundpage.rs`, its sliders `slider.rs`).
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
//!
//! `settings /network dhcp` and `settings /network static ADDRESS MASK
//! [GATEWAY] [DNS,...]` apply a network configuration without the window;
//! `settings /volume [PERCENT]` sets the system's volume, or only says it.
//!
//! Tab and Shift+Tab go from control to control, on every page.

#![no_std]
#![no_main]

extern crate alloc;

mod displaypage;
mod gamepage;
mod layout;
mod network;
mod slider;
// The desktop's view of the sound (the shell uses more of it).
#[allow(dead_code)]
#[path = "../../shell/src/sound.rs"]
mod sound;
mod soundpage;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use displaypage::DisplayPage;
use gamepage::GamePage;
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
use soundpage::SoundPage;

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
const ID_NETWORK: usize = 404;
const ID_BACK: usize = 405;
const ID_AUTO: usize = 406;
const ID_MANUAL: usize = 407;
const ID_APPLY: usize = 408;
const ID_SOUND: usize = 409;
const ID_DISPLAY: usize = 414;
const ID_GAME: usize = 415;
/// The network page's fields: address, mask, gateway, DNS servers.
const ID_FIELD: usize = 410;
const TIMER: usize = 1;
const ODT_BUTTON: u32 = 4;
/// Not resizable: no thick frame, no maximize box.
const STYLE: u32 = WS_OVERLAPPEDWINDOW & !0x0004_0000 & !0x0001_0000;

const TEXT: u32 = 0x1B1F26;
const TEXT_DIM: u32 = 0x5F6875;
const LINE: u32 = 0xD8DCE2;
const WINDOW: u32 = 0xFFFFFF;
const ERROR: u32 = 0xC42B1C;

const WM_DISPLAYCHANGE: u32 = 0x007E;

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsDialogMessageW(h: usize, m: *const Msg) -> i32;
}

/// What the window shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    /// The first one: the appearance, the display, the system.
    Appearance,
    Network,
    Sound,
    Display,
    /// (Reached from the Display page, and back to it.)
    Game,
}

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
    /// The page that shows, and the first page's controls (the others'
    /// are in `net`, `sound`, `display` and `game`).
    page: Page,
    appearance: Vec<usize>,
    net: Net,
    sound: SoundPage,
    display: DisplayPage,
    game: GamePage,
}

/// The network page's controls and what it shows.
struct Net {
    controls: Vec<usize>,
    auto: usize,
    manual: usize,
    fields: [usize; 4],
    adapter: Option<network::Adapter>,
    message: String,
    error: bool,
}

static STATE: State<Settings> = State::new();

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    exit(run())
}

fn run() -> u32 {
    let args = arguments();
    if let Some(rest) = args.strip_prefix("/network") {
        return network::command(rest);
    }
    if let Some(rest) = args.strip_prefix("/volume") {
        return soundpage::command(rest);
    }
    if let Some(rest) = args.strip_prefix("/display") {
        return displaypage::command(rest);
    }
    if !app::register(CLASS, wndproc) || !slider::register() {
        say!("settings: cannot register its window classes");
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
    let network = app::control(main, "BUTTON", "Network...", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_NETWORK, layout::NETWORK);
    let sound_button = app::control(main, "BUTTON", "Sound...", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_SOUND, layout::SOUND);
    let display_button = app::control(main, "BUTTON", "Display...", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_DISPLAY, layout::DISPLAY);
    let mut sound = SoundPage::new(main);
    let mut display = DisplayPage::new(main);
    display.controls.push(app::control(main, "BUTTON", "Game Mode...", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_GAME, layout::GAME));
    let mut game = GamePage::new(main);
    let net = Net {
        controls: Vec::new(),
        auto: app::control(main, "BUTTON", "Automatic (DHCP)", BS_RADIOBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_AUTO, layout::NET_AUTO),
        manual: app::control(main, "BUTTON", "Manual", BS_RADIOBUTTON, 0, ID_MANUAL, layout::NET_MANUAL),
        fields: core::array::from_fn(|i| app::control(main, "EDIT", "", ES_AUTOHSCROLL | WS_TABSTOP | WS_GROUP, WS_EX_CLIENTEDGE, ID_FIELD + i, layout::net_field(i))),
        adapter: None,
        message: String::new(),
        error: false,
    };
    let back = app::control(main, "BUTTON", "Back", BS_PUSHBUTTON | WS_TABSTOP | WS_GROUP, 0, ID_BACK, layout::NET_BACK);
    let apply = app::control(main, "BUTTON", "Apply", BS_PUSHBUTTON | WS_TABSTOP, 0, ID_APPLY, layout::NET_APPLY);
    let mut net = net;
    net.controls = alloc::vec![net.auto, net.manual, net.fields[0], net.fields[1], net.fields[2], net.fields[3], back, apply];
    sound.controls.push(back);
    display.controls.push(back);
    game.controls.push(back);
    if wallpapers.contains(&0) || accents.contains(&0) || animations == 0 || modes.contains(&0) || restore == 0 || network == 0 || sound_button == 0 || display_button == 0 || net.controls.contains(&0) || sound.controls.contains(&0) || display.controls.contains(&0) || game.controls.contains(&0) {
        say!("settings: cannot create its controls");
        return 1;
    }
    // SAFETY: a plain message to our own check box.
    unsafe { SendMessageW(animations, BM_SETCHECK, usize::from(choices.animations), 0) };
    check_modes(&modes, &choices);
    let (pw, ph) = (layout::PREVIEW.0 as u32 - 8, layout::PREVIEW.1 as u32 - 8);
    let (total, _) = memory();
    let mut appearance: Vec<usize> = wallpapers.iter().chain(&accents).copied().collect();
    appearance.extend([animations, modes[0], modes[1], restore, network, sound_button, display_button]);
    for &h in net.controls.iter().chain(&sound.controls).chain(&display.controls).chain(&game.controls) {
        // SAFETY: a plain call on our own control.
        unsafe { ShowWindow(h, SW_HIDE) };
    }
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
        screen: screen_size(),
        page: Page::Appearance,
        appearance,
        net,
        sound,
        display,
        game,
    });
    for (name, page) in [("network", Page::Network), ("sound", Page::Sound), ("display", Page::Display), ("gamemode", Page::Game)] {
        if args.eq_ignore_ascii_case(name) {
            STATE.with(|s| s.show_page(page));
        }
    }
    // SAFETY: plain calls.
    unsafe {
        SetTimer(main, TIMER, 1000, 0);
        ShowWindow(main, SW_SHOW);
        UpdateWindow(main);
    }
    say!("settings: ready");
    run_loop(main)
}

/// The message loop: Tab goes on to the next control, as in a dialog. (Only
/// Tab: the arrows are the controls' own, as the sliders'.)
fn run_loop(main: usize) -> u32 {
    let mut msg = Msg::default();
    // SAFETY: a MSG.
    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        // SAFETY: the message just taken.
        unsafe {
            if msg.message == WM_KEYDOWN && msg.wparam as u32 == VK_TAB && IsDialogMessageW(main, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    msg.wparam as u32
}

fn screen_size() -> (i32, i32) {
    // SAFETY: plain calls.
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1)) }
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

/// The text of edit control `h`.
fn text_of(h: usize) -> String {
    let mut b = [0u16; 128];
    // SAFETY: a buffer of 128 characters.
    let n = unsafe { GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32) }.max(0) as usize;
    String::from_utf16_lossy(&b[..n.min(b.len())])
}

fn set_text(h: usize, s: &str) {
    let w = wide(s);
    // SAFETY: a terminated string.
    unsafe { SetWindowTextW(h, w.as_ptr()) };
}

impl Settings {
    /// The controls of `page`.
    fn controls(&self, page: Page) -> &[usize] {
        match page {
            Page::Appearance => &self.appearance,
            Page::Network => &self.net.controls,
            Page::Sound => &self.sound.controls,
            Page::Display => &self.display.controls,
            Page::Game => &self.game.controls,
        }
    }

    /// Shows `page` instead of the one that shows.
    fn show_page(&mut self, page: Page) {
        let old = core::mem::replace(&mut self.page, page);
        if old == Page::Display {
            self.display.leave();
        }
        // SAFETY: plain calls on our own controls.
        unsafe {
            for &h in self.controls(old) {
                ShowWindow(h, SW_HIDE);
            }
            for &h in self.controls(page) {
                ShowWindow(h, SW_SHOW);
            }
        }
        match page {
            Page::Appearance => {}
            Page::Network => self.open_network(),
            Page::Sound => self.sound.open(),
            Page::Display => self.display.open(),
            Page::Game => self.game.show(),
        }
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
    }

    /// Fills the network page with what the adapter has.
    fn open_network(&mut self) {
        self.net.adapter = network::adapter();
        self.net.message.clear();
        let (dhcp, ip, mask, gw, dns) = self.net.adapter.as_ref().map_or((true, String::new(), String::new(), String::new(), String::new()), |a| network::stored(&a.guid));
        // A static address not kept yet: the one the adapter has.
        let current = self.net.adapter.as_ref().and_then(|a| a.v4.first().copied());
        let ip = if ip.is_empty() { current.map(|c| network::v4_text(c.0)).unwrap_or_default() } else { ip };
        let mask = if mask.is_empty() { current.map(|c| network::v4_text(network::mask_of(c.1))).unwrap_or_default() } else { mask };
        for (h, t) in self.net.fields.iter().zip([ip.as_str(), mask.as_str(), gw.as_str(), dns.as_str()]) {
            set_text(*h, t);
        }
        self.choose_dhcp(dhcp);
        // SAFETY: a plain call.
        unsafe { SetFocus(if dhcp { self.net.auto } else { self.net.manual }) };
    }

    /// Checks DHCP or Manual; the address fields are for Manual.
    fn choose_dhcp(&self, dhcp: bool) {
        // SAFETY: plain calls on our own controls.
        unsafe {
            SendMessageW(self.net.auto, BM_SETCHECK, usize::from(dhcp), 0);
            SendMessageW(self.net.manual, BM_SETCHECK, usize::from(!dhcp), 0);
            for &h in &self.net.fields[..3] {
                EnableWindow(h, i32::from(!dhcp));
            }
        }
    }

    fn apply_network(&mut self) {
        // SAFETY: a plain message to our own radio button.
        let dhcp = unsafe { SendMessageW(self.net.auto, BM_GETCHECK, 0, 0) } == 1;
        let [ip, mask, gw, dns] = self.net.fields.map(text_of);
        let result = match (&self.net.adapter, network::validate(dhcp, &ip, &mask, &gw, &dns)) {
            (None, _) => Err(String::from("There is no network adapter.")),
            (_, Err(e)) => Err(String::from(e)),
            (Some(a), Ok(c)) => network::apply(a.index, &a.guid, &c).map(|()| c),
        };
        match result {
            Ok(c) => {
                self.net.error = false;
                self.net.message = if c.dhcp {
                    String::from("Saved: the adapter gets its address from DHCP.")
                } else {
                    format!("Saved: the adapter has {} now and when OpOS starts.", network::v4_text(c.address))
                };
                say!("settings: network: {}", self.net.message);
            }
            Err(e) => {
                self.net.error = true;
                say!("settings: network: {e}");
                self.net.message = e;
            }
        }
        self.net.adapter = network::adapter();
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
    }

    fn paint_network(&self, d: Dc) {
        let (w, h) = layout::CLIENT;
        let m = layout::MARGIN;
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(self.title);
        d.text("Network", [m, layout::NET_TITLE, w - m, layout::NET_TITLE + layout::TITLE_HEIGHT], TEXT, DT_LEFT);
        d.text("IP assignment", [m, layout::NET_ASSIGN_TITLE, w - m, layout::NET_ASSIGN_TITLE + layout::TITLE_HEIGHT], TEXT, DT_LEFT);
        d.font(gdi::gui_font());
        let y = layout::NET_ADAPTER;
        let Some(a) = &self.net.adapter else {
            d.text("There is no network adapter.", [m, y, w - m, y + layout::LINE], TEXT_DIM, DT_LEFT);
            d.font(old);
            return;
        };
        d.text(&format!("{} ({})", a.name, a.description), [m, y, w - m, y + layout::LINE], TEXT_DIM, DT_LEFT);
        let v4: Vec<String> = a.v4.iter().map(|(ip, p)| format!("{} / {}", network::v4_text(*ip), network::v4_text(network::mask_of(*p)))).collect();
        let v4 = if v4.is_empty() { String::from("None") } else { format!("{}{}", v4.join(", "), if a.dhcp { " (DHCP)" } else { " (manual)" }) };
        let list = |v: &[String]| if v.is_empty() { String::from("None") } else { v.join(", ") };
        let rows = [
            ("Status", String::from(if a.up { "Connected" } else { "Not connected" })),
            ("Physical address", a.mac.clone()),
            ("IPv4 address", v4),
            ("Default gateway", list(&a.gateways)),
            ("DNS servers", list(&a.dns)),
            ("IPv6 address", list(&a.v6)),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let ry = layout::NET_STATUS + i as i32 * layout::LINE;
            d.text(label, [m, ry, layout::NET_VALUE_X, ry + layout::LINE], TEXT_DIM, DT_LEFT);
            d.text(value, [layout::NET_VALUE_X, ry, w - m, ry + layout::LINE], TEXT, DT_LEFT);
        }
        for (i, label) in ["IP address", "Subnet mask", "Default gateway", "DNS servers"].iter().enumerate() {
            let r = layout::net_field(i);
            d.text(label, [m, r[1] + 4, r[0] - 8, r[3]], TEXT, DT_LEFT);
        }
        let r = layout::net_field(3);
        d.text("Commas between servers", [r[2] + 12, r[1] + 4, w - m, r[3]], TEXT_DIM, DT_LEFT);
        d.text(&self.net.message, layout::NET_MESSAGE, if self.net.error { ERROR } else { TEXT }, DT_LEFT);
        d.font(old);
    }

    fn paint(&self, d: Dc) {
        match self.page {
            Page::Appearance => self.paint_appearance(d),
            Page::Network => self.paint_network(d),
            Page::Sound => self.sound.paint(d, self.title),
            Page::Display => self.display.paint(d, self.title),
            Page::Game => self.game.paint(d, self.title),
        }
    }

    fn paint_appearance(&self, d: Dc) {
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
            WM_TIMER if wp == TIMER && self.page == Page::Network => {
                // The adapter's state, if it changed (DHCP, the link).
                let a = network::adapter();
                if a != self.net.adapter {
                    self.net.adapter = a;
                    // SAFETY: a plain call.
                    unsafe { InvalidateRect(self.main, &layout::NET_STATUS_AREA, 0) };
                }
            }
            WM_TIMER if wp == TIMER && self.page == Page::Appearance => {
                // Only the up time changes.
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.main, &layout::UP_TIME, 0) };
            }
            WM_TIMER if wp == TIMER && self.page == Page::Display => self.display.tick(),
            WM_TIMER if wp == TIMER && self.page == Page::Game => self.game.refresh(),
            WM_DISPLAYCHANGE => {
                self.screen = screen_size();
                if self.page == Page::Display {
                    self.display.changed();
                }
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
            }
            WM_DRAWITEM => {
                // SAFETY: the DRAWITEMSTRUCT of the message.
                let di = unsafe { &*(lp as *const DrawItem) };
                if wp == gamepage::ID_LIST {
                    self.game.draw_row(di);
                    return Some(1);
                }
                if di.ctl_type != ODT_BUTTON {
                    return None;
                }
                self.draw_button(di);
                return Some(1);
            }
            WM_COMMAND if self.page == Page::Sound && self.sound.command(loword(wp) as usize, hiword(wp)) => {}
            WM_COMMAND if self.page == Page::Display && self.display.command(loword(wp) as usize, hiword(wp)) => self.screen = screen_size(),
            WM_COMMAND if self.page == Page::Game && self.game.command(loword(wp) as usize, hiword(wp)) => {}
            // -2: the key is dealt with; -1: the list box does with it what it does.
            WM_VKEYTOITEM => return Some(if self.game.key(loword(wp)) { -2 } else { -1 }),
            slider::MOVED => self.sound.moved(loword(wp) as usize, lp as u32, hiword(wp) != 0),
            WM_MOUSEWHEEL if self.page == Page::Sound => {
                let mut origin = [0; 2];
                // SAFETY: a POINT.
                unsafe { ClientToScreen(self.main, &mut origin) };
                let (x, y) = point(lp);
                self.sound.wheel((x - origin[0], y - origin[1]), (hiword(wp) as i16) > 0);
            }
            soundpage::CHANGED if self.page == Page::Sound => self.sound.changed(),
            WM_COMMAND if hiword(wp) == BN_CLICKED && matches!(loword(wp) as usize, ID_NETWORK | ID_SOUND | ID_DISPLAY | ID_GAME | ID_BACK | ID_AUTO | ID_MANUAL | ID_APPLY) => match loword(wp) as usize {
                ID_NETWORK => self.show_page(Page::Network),
                ID_SOUND => self.show_page(Page::Sound),
                ID_DISPLAY => self.show_page(Page::Display),
                ID_GAME => self.show_page(Page::Game),
                ID_BACK => self.show_page(if self.page == Page::Game { Page::Display } else { Page::Appearance }),
                ID_AUTO => self.choose_dhcp(true),
                ID_MANUAL => self.choose_dhcp(false),
                _ => self.apply_network(),
            },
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
                        for h in self.wallpapers.iter().chain(&self.accents).copied().chain(self.sound.sliders()).chain([self.game.list]) {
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
        // Sent while the Game Mode page's list is made, before the state is.
        WM_MEASUREITEM if wp == gamepage::ID_LIST => {
            // SAFETY: the MEASUREITEMSTRUCT of the message (itemHeight at 16).
            unsafe { (lp as *mut u8).add(16).cast::<u32>().write_unaligned(layout::GAME_ROW as u32) };
            return 1;
        }
        // (DefWindowProc's 0 would choose the list's first row.)
        WM_CHARTOITEM => return -1,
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
