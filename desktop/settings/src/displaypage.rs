//! The Display page: the screen's size, and the way to the Game Mode page.
//!
//! Apply shows the chosen size for [`TRIAL_MS`]: unless Keep is clicked
//! within them, the size before comes back, so that nobody is left with a
//! screen that shows nothing. Until then the size is only lent
//! (CDS_FULLSCREEN): it goes back as well should Settings end. Keep stores
//! it in the registry, from where the desktop takes it when it starts.

use crate::soundpage::{CB_RESETCONTENT, CBN_SELCHANGE, add, enable};
use crate::{TEXT, TEXT_DIM, WINDOW, gamepage, layout};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_winapp::app;
use opos_winapp::dlg::{CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST, CBS_HASSTRINGS};
use opos_winapp::gdi::{self, Dc};
use opos_winapp::say;
use opos_winapp::sys::*;

const ID_SIZE: usize = 460;
const ID_APPLY: usize = 461;
const ID_KEEP: usize = 462;
const ID_UNDO: usize = 463;

const TRIAL_MS: u64 = 15_000;

const ENUM_CURRENT_SETTINGS: u32 = u32::MAX;
const CDS_UPDATEREGISTRY: u32 = 1;
const CDS_FULLSCREEN: u32 = 4;

/// DEVMODEW.
#[repr(C)]
#[derive(Clone, Copy)]
struct DevMode {
    name: [u16; 32],
    versions: [u16; 2],
    size: u16,
    extra: u16,
    fields: u32,
    place: [u32; 4],
    printer: [u16; 5],
    form: [u16; 32],
    log_pixels: u16,
    bits: u32,
    width: u32,
    height: u32,
    flags: u32,
    hertz: u32,
    rest: [u32; 8],
}

/// DISPLAY_DEVICEW.
#[repr(C)]
struct DisplayDevice {
    size: u32,
    name: [u16; 32],
    text: [u16; 128],
    state: u32,
    id: [u16; 128],
    key: [u16; 128],
}

const _: () = assert!(size_of::<DevMode>() == 220 && size_of::<DisplayDevice>() == 840);

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn EnumDisplaySettingsW(device: *const u16, number: u32, out: *mut DevMode) -> i32;
    fn ChangeDisplaySettingsW(mode: *const DevMode, flags: u32) -> i32;
    fn EnumDisplayDevicesW(device: *const u16, number: u32, out: *mut DisplayDevice, flags: u32) -> i32;
}

impl DevMode {
    /// Mode `number` of the screen.
    fn get(number: u32) -> Option<DevMode> {
        // SAFETY: a structure of plain numbers.
        let mut m: DevMode = unsafe { core::mem::zeroed() };
        // SAFETY: a DEVMODEW; no name is the first device.
        (unsafe { EnumDisplaySettingsW(core::ptr::null(), number, &mut m) } != 0).then_some(m)
    }

    fn same(&self, o: &DevMode) -> bool {
        (self.width, self.height, self.hertz) == (o.width, o.height, o.hertz)
    }

    /// "1920 x 1080, 60 Hz" (a screen may not say how often it draws).
    fn text(&self) -> String {
        let hertz = if self.hertz > 1 { format!(", {} Hz", self.hertz) } else { String::new() };
        format!("{} x {}{hertz}", self.width, self.height)
    }

    fn set(&self, flags: u32) -> bool {
        // SAFETY: a DEVMODEW.
        unsafe { ChangeDisplaySettingsW(self, flags) == 0 }
    }
}

/// What device `number` of `of` (none: the adapters) is called: its name
/// and in words.
fn device(of: Option<&[u16; 32]>) -> Option<([u16; 32], String)> {
    // SAFETY: a structure of plain numbers.
    let mut d: DisplayDevice = unsafe { core::mem::zeroed() };
    d.size = size_of::<DisplayDevice>() as u32;
    // SAFETY: a DISPLAY_DEVICEW; a terminated name or none.
    if unsafe { EnumDisplayDevicesW(of.map_or(core::ptr::null(), |n| n.as_ptr()), 0, &mut d, 0) } == 0 {
        return None;
    }
    let end = d.text.iter().position(|&c| c == 0).unwrap_or(d.text.len());
    Some((d.name, String::from_utf16_lossy(&d.text[..end])))
}

/// A size on trial.
struct Trial {
    before: DevMode,
    now: DevMode,
    /// When it goes back (GetTickCount64).
    end: u64,
}

pub struct DisplayPage {
    main: usize,
    /// The controls that show whenever the page does; Apply, or Keep and
    /// Go back, come with them.
    pub controls: Vec<usize>,
    size: usize,
    apply: usize,
    keep: usize,
    undo: usize,
    device: String,
    modes: Vec<DevMode>,
    current: Option<DevMode>,
    trial: Option<Trial>,
    message: String,
    game_mode: bool,
}

impl DisplayPage {
    /// Makes the page's controls in window `main`.
    pub fn new(main: usize) -> DisplayPage {
        let button = |text: &str, id: usize, r: [i32; 4]| app::control(main, "BUTTON", text, BS_PUSHBUTTON | WS_TABSTOP, 0, id, r);
        let [x0, y0, x1, _] = layout::DISPLAY_SIZE;
        let list = [x0, y0, x1, y0 + layout::DISPLAY_SIZE_OPEN];
        let size = app::control(main, "COMBOBOX", "", CBS_DROPDOWNLIST | CBS_HASSTRINGS | WS_VSCROLL | WS_TABSTOP | WS_GROUP, 0, ID_SIZE, list);
        let (apply, keep, undo) = (button("Apply", ID_APPLY, layout::DISPLAY_APPLY), button("Keep", ID_KEEP, layout::DISPLAY_APPLY), button("Go back", ID_UNDO, layout::DISPLAY_UNDO));
        DisplayPage { main, controls: vec![size, apply, keep, undo], size, apply, keep, undo, device: String::new(), modes: Vec::new(), current: None, trial: None, message: String::new(), game_mode: true }
    }

    /// The page shows from now on.
    pub fn open(&mut self) {
        let adapter = device(None);
        let monitor = adapter.as_ref().and_then(|(name, _)| device(Some(name)));
        self.device = [adapter, monitor].into_iter().flatten().map(|d| d.1).collect::<Vec<_>>().join(", ");
        self.message.clear();
        self.game_mode = gamepage::switched_on();
        self.changed();
        // SAFETY: a plain call.
        unsafe { SetFocus(self.size) };
    }

    /// Another page shows: a size on trial goes back.
    pub fn leave(&mut self) {
        self.go_back();
    }

    /// The screen's size or its modes changed: shows them as they are now.
    pub fn changed(&mut self) {
        self.current = DevMode::get(ENUM_CURRENT_SETTINGS);
        self.modes = (0..).map_while(DevMode::get).collect();
        // SAFETY: plain messages to our own list.
        unsafe { SendMessageW(self.size, CB_RESETCONTENT, 0, 0) };
        self.modes.iter().for_each(|m| add(self.size, &m.text()));
        if let Some(i) = self.current.and_then(|c| self.modes.iter().position(|m| m.same(&c))) {
            // SAFETY: as above.
            unsafe { SendMessageW(self.size, CB_SETCURSEL, i, 0) };
        }
        self.update();
    }

    /// The mode chosen in the list, if it is not the one in use.
    fn chosen(&self) -> Option<DevMode> {
        // SAFETY: a plain message to our own list.
        let i = unsafe { SendMessageW(self.size, CB_GETCURSEL, 0, 0) };
        let m = self.modes.get(usize::try_from(i).ok()?)?;
        (!self.current.is_some_and(|c| c.same(m))).then_some(*m)
    }

    /// Which buttons show, and what can be used.
    fn update(&self) {
        let trial = self.trial.is_some();
        for (h, on) in [(self.apply, !trial), (self.keep, trial), (self.undo, trial)] {
            // SAFETY: a plain call on our own control.
            unsafe { ShowWindow(h, if on { SW_SHOW } else { SW_HIDE }) };
        }
        enable(self.size, !trial && self.modes.len() > 1);
        enable(self.apply, self.chosen().is_some());
        // SAFETY: a plain call.
        unsafe { InvalidateRect(self.main, core::ptr::null(), 0) };
    }

    /// WM_COMMAND `code` from control `id`; false: not one of the page's.
    pub fn command(&mut self, id: usize, code: u32) -> bool {
        match id {
            ID_SIZE if code == CBN_SELCHANGE => enable(self.apply, self.chosen().is_some()),
            ID_SIZE => {}
            ID_APPLY => self.try_size(),
            ID_KEEP => self.keep_size(),
            ID_UNDO => self.go_back(),
            _ => return false,
        }
        true
    }

    fn try_size(&mut self) {
        let (Some(now), Some(before)) = (self.chosen(), self.current) else { return };
        if now.set(CDS_FULLSCREEN) {
            say!("settings: trying {}", now.text());
            // SAFETY: a plain call.
            self.trial = Some(Trial { before, now, end: unsafe { GetTickCount64() } + TRIAL_MS });
            self.message.clear();
        } else {
            say!("settings: {} was refused", now.text());
            self.message = format!("The screen does not take {}.", now.text());
        }
        self.changed();
    }

    fn keep_size(&mut self) {
        let Some(t) = self.trial.take() else { return };
        let kept = t.now.set(CDS_UPDATEREGISTRY);
        say!("settings: {} {}", if kept { "keeping" } else { "cannot keep" }, t.now.text());
        self.message = String::from(if kept { "Saved: the screen has this size when OpOS starts, too." } else { "The size could not be saved." });
        self.changed();
    }

    fn go_back(&mut self) {
        let Some(t) = self.trial.take() else { return };
        let back = t.before.set(0);
        say!("settings: {} {}", if back { "back to" } else { "cannot go back to" }, t.before.text());
        self.changed();
    }

    /// Once a second: the trial's time runs.
    pub fn tick(&mut self) {
        match &self.trial {
            // SAFETY: a plain call.
            Some(t) if unsafe { GetTickCount64() } >= t.end => self.go_back(),
            // SAFETY: a plain call.
            Some(_) => unsafe {
                InvalidateRect(self.main, &layout::DISPLAY_MESSAGE, 0);
            },
            None => {}
        }
    }

    /// Draws the page, its title in font `bold`.
    pub fn paint(&self, d: Dc, bold: usize) {
        let ((w, h), m) = (layout::CLIENT, layout::MARGIN);
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(bold);
        for (y, text) in [(layout::DISPLAY_PAGE_TITLE, "Display"), (layout::DISPLAY_GAME_TITLE, "Game Mode")] {
            d.text(text, [m, y, w - m, y + layout::TITLE_HEIGHT], TEXT, DT_LEFT);
        }
        d.font(gdi::gui_font());
        d.text(&self.device, layout::DISPLAY_DEVICE, TEXT_DIM, DT_LEFT);
        let r = layout::DISPLAY_SIZE;
        d.text("Size", [m, r[1], r[0] - 8, r[3]], TEXT, DT_LEFT);
        let message = match &self.trial {
            Some(t) => {
                // SAFETY: a plain call.
                let left = t.end.saturating_sub(unsafe { GetTickCount64() }).div_ceil(1000);
                format!("Keep this size? It goes back to {} x {} in {left} seconds.", t.before.width, t.before.height)
            }
            None if self.modes.len() < 2 && self.message.is_empty() => String::from("This display has only the size its firmware set."),
            None => self.message.clone(),
        };
        d.text(&message, layout::DISPLAY_MESSAGE, TEXT, DT_LEFT);
        d.text(if self.game_mode { "On: a game that fills the screen goes first." } else { "Off" }, layout::DISPLAY_GAME_TEXT, TEXT_DIM, DT_LEFT);
        d.font(old);
    }
}

/// `settings /display [WIDTHxHEIGHT]`: sets the screen's size for good, or
/// only says it, without the window (for scripts and the tests); 0 if that
/// worked.
pub fn command(args: &str) -> u32 {
    let args = args.trim();
    if !args.is_empty() {
        let size = args.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        let Some((w, h)) = size else {
            say!("settings: usage: settings /display [WIDTHxHEIGHT]");
            return 1;
        };
        let mode = (0..).map_while(DevMode::get).filter(|m: &DevMode| (m.width, m.height) == (w, h)).last();
        if !mode.is_some_and(|m| m.set(CDS_UPDATEREGISTRY)) {
            say!("settings: the screen does not take {w} x {h}");
            return 1;
        }
    }
    let Some(m) = DevMode::get(ENUM_CURRENT_SETTINGS) else {
        say!("settings: there is no screen");
        return 2;
    };
    say!("settings: display {}", m.text());
    0
}
