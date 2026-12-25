//! The Sound page: the output, the master volume, a volume for each
//! program that plays, the system sounds.
//!
//! What it shows follows the system: other programs (the shell's volume
//! panel, the volume keys) change it too, and [`CHANGED`] says so. Only
//! what is different is drawn again, and while a slider is dragged the
//! page keeps what it knows, so that no row changes under the mouse.

use crate::sound::{self, Mix, Output, Playing, Sound, Volume};
use crate::{TEXT, TEXT_DIM, WINDOW, layout, slider};
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use opos_applib::volume::program_label;
use opos_sounds as sounds;
use opos_winabi::audio::{BITS_16, BITS_24, BITS_32, DEFAULT, RATES};
use opos_winapp::app;
use opos_winapp::dlg::{CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST, CBS_HASSTRINGS};
use opos_winapp::gdi::{self, Dc};
use opos_winapp::say;
use opos_winapp::sys::*;

/// Posted to the main window when the system's sound changed.
pub const CHANGED: u32 = WM_APP + 1;

const ID_OUTPUT: usize = 420;
const ID_VOLUME: usize = 421;
const ID_MUTE: usize = 422;
const ID_EVENTS: usize = 423;
/// The programs' rows (a slider and a Mute box each) and the sounds to
/// try, counted from these.
const ID_ROW: usize = 430;
const ID_ROW_MUTE: usize = 440;
const ID_ROW_MUTE_END: usize = ID_ROW_MUTE + ROWS;
const ID_TRY: usize = 450;
const ID_TRY_END: usize = ID_TRY + EVENTS.len();

pub const CBN_SELCHANGE: u32 = 1;
pub const CB_RESETCONTENT: u32 = 0x014B;
const ROWS: usize = layout::PROGRAM_ROWS;

const EVENTS: [(&str, sounds::Sound); 6] = [
    ("Default", sounds::Sound::Default),
    ("Asterisk", sounds::Sound::Asterisk),
    ("Exclamation", sounds::Sound::Exclamation),
    ("Critical stop", sounds::Sound::Hand),
    ("Question", sounds::Sound::Question),
    ("Notification", sounds::Sound::Notification),
];

pub struct SoundPage {
    main: usize,
    /// All of its controls, to show and hide.
    pub controls: Vec<usize>,
    sound: Sound,
    output: usize,
    volume: usize,
    mute: usize,
    /// Each row's slider and Mute box.
    rows: [(usize, usize); ROWS],
    events: usize,
    tries: [usize; EVENTS.len()],
    /// The first program shown.
    top: usize,
    /// What the output's list has after "Automatic", and its choice.
    offered: Vec<(u32, String)>,
    chosen: Option<u32>,
    texts: Texts,
}

/// What the page writes itself, apart from its titles.
#[derive(Default, PartialEq, Eq)]
struct Texts {
    format: [String; 2],
    number: String,
    /// "1 to 4 of 9", when not all programs fit.
    range: String,
    /// Each row's name and number.
    rows: [(String, String); ROWS],
}

impl SoundPage {
    /// Makes the page's controls in window `main`.
    pub fn new(main: usize) -> SoundPage {
        let check = |text: &str, id: usize, r: [i32; 4]| app::control(main, "BUTTON", text, BS_AUTOCHECKBOX | WS_TABSTOP, 0, id, r);
        let [x0, y0, x1, _] = layout::SOUND_OUTPUT;
        let list = [x0, y0, x1, y0 + layout::SOUND_OUTPUT_OPEN];
        let output = app::control(main, "COMBOBOX", "", CBS_DROPDOWNLIST | CBS_HASSTRINGS | WS_VSCROLL | WS_TABSTOP | WS_GROUP, 0, ID_OUTPUT, list);
        let volume = slider::create(main, ID_VOLUME, layout::SOUND_VOLUME);
        let mute = check("Mute", ID_MUTE, layout::SOUND_MUTE);
        let rows: [(usize, usize); ROWS] = core::array::from_fn(|k| {
            let slider = slider::create(main, ID_ROW + k, layout::program_volume(k));
            (slider, check("Mute", ID_ROW_MUTE + k, layout::program_mute(k)))
        });
        let events = check("Play system sounds", ID_EVENTS, layout::EVENTS);
        let tries: [usize; EVENTS.len()] = core::array::from_fn(|i| app::control(main, "BUTTON", EVENTS[i].0, BS_PUSHBUTTON | WS_TABSTOP, 0, ID_TRY + i, layout::try_event(i)));
        let mut controls = vec![output, volume, mute, events];
        controls.extend(rows.iter().flat_map(|r| [r.0, r.1]));
        controls.extend(tries);
        add(output, "Automatic");
        SoundPage { main, controls, sound: Sound::new(), output, volume, mute, rows, events, tries, top: 0, offered: Vec::new(), chosen: None, texts: Texts::default() }
    }

    /// The page shows from now on.
    pub fn open(&mut self) {
        sound::watch(self.main, CHANGED);
        self.show_events();
        self.changed();
        // SAFETY: a plain call.
        unsafe { SetFocus(self.volume) };
    }

    /// The system's sound changed: shows it as it is now.
    pub fn changed(&mut self) {
        sound::seen();
        self.refresh();
    }

    pub fn sliders(&self) -> impl Iterator<Item = usize> {
        core::iter::once(self.volume).chain(self.rows.iter().map(|r| r.0))
    }

    /// Reads the sound again, unless a slider is dragged (it is read when
    /// the slider is let go).
    fn refresh(&mut self) {
        if !self.sliders().any(slider::held) {
            self.sound.refresh();
        }
        self.update();
    }

    /// Brings the controls and the texts up to date.
    fn update(&mut self) {
        let mix = self.sound.mix.as_ref();
        let offered: Vec<(u32, String)> = mix.map_or(Vec::new(), |m| m.offered().map(|o| (o.id, o.name.clone())).collect());
        if offered != self.offered {
            // SAFETY: a plain message to our own list.
            unsafe { SendMessageW(self.output, CB_RESETCONTENT, 0, 0) };
            add(self.output, "Automatic");
            offered.iter().for_each(|o| add(self.output, &o.1));
            self.offered = offered;
            self.chosen = None;
        }
        let chosen = mix.map_or(DEFAULT, |m| m.chosen);
        if self.chosen != Some(chosen) {
            let i = self.offered.iter().position(|o| o.0 == chosen).map_or(0, |i| i + 1);
            // SAFETY: as above.
            unsafe { SendMessageW(self.output, CB_SETCURSEL, i, 0) };
            self.chosen = Some(chosen);
        }
        enable(self.output, !self.offered.is_empty());

        let on = mix.is_some_and(|m| m.current().is_some());
        show_volume((self.volume, self.mute), mix.map_or(Volume::dragged(0), |m| m.master), on);
        let playing = mix.map(|m| m.playing.as_slice()).unwrap_or_default();
        self.top = self.top.min(playing.len().saturating_sub(ROWS));
        for (k, &row) in self.rows.iter().enumerate() {
            let p = playing.get(self.top + k);
            // SAFETY: plain calls on our own controls.
            unsafe {
                ShowWindow(row.0, if p.is_some() { SW_SHOW } else { SW_HIDE });
                ShowWindow(row.1, if p.is_some() { SW_SHOW } else { SW_HIDE });
            }
            if let Some(p) = p {
                show_volume(row, p.volume, on);
            }
        }
        let texts = texts(mix, self.top);
        self.show_texts(texts);
    }

    /// Takes `new` for the page's texts, and has those that differ drawn.
    fn show_texts(&mut self, new: Texts) {
        let old = core::mem::replace(&mut self.texts, new);
        let new = &self.texts;
        let redraw = |changed: bool, r: [i32; 4]| {
            if changed {
                // SAFETY: a plain call.
                unsafe { InvalidateRect(self.main, &r, 0) };
            }
        };
        redraw(old.format != new.format, layout::SOUND_FORMAT);
        redraw(old.number != new.number, layout::SOUND_NUMBER);
        redraw(old.range != new.range, title(layout::PROGRAMS_TITLE));
        for (k, (old, new)) in old.rows.iter().zip(&new.rows).enumerate() {
            redraw(old.0 != new.0, layout::program_name(k));
            redraw(old.1 != new.1, layout::program_number(k));
        }
    }

    /// The check box of the system sounds, and the buttons that try them.
    fn show_events(&self) {
        let on = sounds::enabled();
        set_check(self.events, on);
        self.tries.iter().for_each(|&h| enable(h, on));
    }

    /// WM_COMMAND `code` from control `id`; false: not one of the page's.
    pub fn command(&mut self, id: usize, code: u32) -> bool {
        match id {
            ID_OUTPUT if code == CBN_SELCHANGE => self.choose_output(),
            ID_OUTPUT => {}
            ID_MUTE => {
                if let Some(v) = self.sound.mix.as_ref().map(|m| m.master) {
                    self.set_master(Volume { muted: checked(self.mute), ..v }, true);
                }
            }
            ID_ROW_MUTE..ID_ROW_MUTE_END => {
                let k = id - ID_ROW_MUTE;
                if let Some(v) = self.program(k).map(|p| p.volume) {
                    self.set_program(k, Volume { muted: checked(self.rows[k].1), ..v }, true);
                }
            }
            ID_EVENTS => {
                sounds::set_enabled(checked(self.events));
                say!("settings: system sounds {}", if sounds::enabled() { "on" } else { "off" });
                self.show_events();
            }
            ID_TRY..ID_TRY_END => {
                let sound = &EVENTS[id - ID_TRY].1;
                let played = sounds::play(sound);
                say!("settings: {} {}", if played { "tried" } else { "could not play" }, sounds::alias(sound));
            }
            _ => return false,
        }
        true
    }

    /// `slider::MOVED` from slider `id`.
    pub fn moved(&mut self, id: usize, percent: u32, settled: bool) {
        let v = Volume::dragged(percent);
        if id != ID_VOLUME {
            self.set_program(id - ID_ROW, v, settled);
            return;
        }
        self.set_master(v, settled);
        if settled {
            // How loud that is, as on Windows.
            sounds::play(&sounds::Sound::Default);
        }
    }

    /// The wheel turned at (x, y) of the page, up or down.
    pub fn wheel(&mut self, (x, y): (i32, i32), up: bool) {
        let r = layout::PROGRAMS;
        if (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y) {
            self.top = if up { self.top.saturating_sub(1) } else { self.top + 1 };
            self.update();
        }
    }

    /// The program in row `k`.
    fn program(&self, k: usize) -> Option<&Playing> {
        self.sound.mix.as_ref()?.playing.get(self.top + k)
    }

    fn set_master(&mut self, v: Volume, settled: bool) {
        self.sound.set_master(v);
        if let (true, Some(m)) = (settled, &self.sound.mix) {
            say!("settings: volume {}", level(m.master));
        }
        self.refresh();
    }

    fn set_program(&mut self, k: usize, v: Volume, settled: bool) {
        self.sound.set_playing(self.top + k, v);
        if let (true, Some(p)) = (settled, self.program(k)) {
            say!("settings: volume of {} {}", p.program, level(p.volume));
        }
        self.refresh();
    }

    /// The output's list has a new choice. The list is left alone while it
    /// tells so: what follows from the choice shows with [`CHANGED`].
    fn choose_output(&mut self) {
        // SAFETY: a plain message to our own list.
        let i = unsafe { SendMessageW(self.output, CB_GETCURSEL, 0, 0) };
        let (id, name) = match usize::try_from(i - 1).ok().and_then(|i| self.offered.get(i)) {
            Some(o) => (o.0, o.1.as_str()),
            None => (DEFAULT, "Automatic"),
        };
        if self.chosen == Some(id) {
            return;
        }
        self.sound.set_output(id);
        let taken = self.sound.mix.as_ref().is_some_and(|m| m.chosen == id);
        say!("settings: {} {name}", if taken { "output" } else { "cannot use output" });
        self.chosen = Some(id);
        // SAFETY: a plain call.
        unsafe { PostMessageW(self.main, CHANGED, 0, 0) };
    }

    /// Draws the page, its titles in font `bold`.
    pub fn paint(&self, d: Dc, bold: usize) {
        let (w, h) = layout::CLIENT;
        d.fill([0, 0, w, h], WINDOW);
        let old = d.font(bold);
        for (y, text) in [(layout::SOUND_TITLE, "Sound"), (layout::PROGRAMS_TITLE, "Programs"), (layout::EVENTS_TITLE, "System sounds")] {
            d.text(text, title(y), TEXT, DT_LEFT);
        }
        d.font(gdi::gui_font());
        for (r, text) in [(layout::SOUND_OUTPUT, "Output"), (layout::SOUND_VOLUME, "Volume")] {
            d.text(text, [layout::MARGIN, r[1], r[0] - 8, r[3]], TEXT, DT_LEFT);
        }
        let t = &self.texts;
        let [x0, y0, x1, _] = layout::SOUND_FORMAT;
        for (i, line) in t.format.iter().enumerate() {
            let y = y0 + i as i32 * layout::LINE;
            d.text(line, [x0, y, x1, y + layout::LINE], TEXT_DIM, DT_LEFT);
        }
        d.text(&t.number, layout::SOUND_NUMBER, TEXT, DT_RIGHT);
        d.text(&t.range, title(layout::PROGRAMS_TITLE), TEXT_DIM, DT_RIGHT);
        for (k, (name, number)) in t.rows.iter().enumerate() {
            // (No number: the line that says nothing plays.)
            d.text(name, layout::program_name(k), if number.is_empty() { TEXT_DIM } else { TEXT }, DT_LEFT);
            d.text(number, layout::program_number(k), TEXT, DT_RIGHT);
        }
        d.font(old);
    }
}

/// `settings /volume [PERCENT]`: sets the system's volume, or only says it,
/// without the window (for scripts and the tests); 0 if there is one.
pub fn command(args: &str) -> u32 {
    let mut sound = Sound::new();
    match args.trim() {
        "" => {}
        text => match text.parse() {
            Ok(percent @ 0..=100) => sound.set_master(Volume::dragged(percent)),
            _ => {
                say!("settings: usage: settings /volume [0-100]");
                return 1;
            }
        },
    }
    let Some(m) = &sound.mix else {
        say!("settings: there is no sound output");
        return 2;
    };
    say!("settings: volume {}", level(m.master));
    0
}

/// The line of a section's title at `y`.
fn title(y: i32) -> [i32; 4] {
    [layout::MARGIN, y, layout::CLIENT.0 - layout::MARGIN, y + layout::TITLE_HEIGHT]
}

/// The page's texts for `mix`, its rows from program `top` on.
fn texts(mix: Option<&Mix>, top: usize) -> Texts {
    let mut t = Texts::default();
    t.rows[0].0 = String::from("Nothing is playing");
    let Some(m) = mix else {
        t.format[0] = String::from("There is no sound output.");
        return t;
    };
    match m.current() {
        Some(o) => {
            t.format = [abilities(o), String::from("Programs are mixed at 48 kHz (32-bit float, stereo).")];
            t.number = format!("{}", m.master.percent);
        }
        None => t.format[0] = String::from("There is no sound output."),
    }
    for (row, p) in t.rows.iter_mut().zip(m.playing.iter().skip(top)) {
        *row = (name(p), format!("{}", p.volume.percent));
    }
    let n = m.playing.len();
    if n > ROWS {
        t.range = format!("{} to {} of {n}", top + 1, top + ROWS);
    }
    t
}

/// What `p` is called.
fn name(p: &Playing) -> String {
    if p.program.eq_ignore_ascii_case("opshell.exe") {
        String::from("System sounds")
    } else if p.name.is_empty() {
        program_label(&p.program)
    } else {
        p.name.clone()
    }
}

/// What output `o` can do: "Speakers: 44.1, 48 and 96 kHz, 16 and 24 bits".
fn abilities(o: &Output) -> String {
    let rates = RATES.iter().enumerate().filter(|(i, _)| o.rates >> i & 1 != 0);
    let rates = rates.map(|(_, hz)| if hz % 1000 == 0 { format!("{}", hz / 1000) } else { format!("{}.{}", hz / 1000, hz % 1000 / 100) });
    let bits = [(BITS_16, "16"), (BITS_24, "24"), (BITS_32, "32")].into_iter().filter(|b| o.bits & b.0 != 0).map(|b| String::from(b.1));
    format!("{}: {} kHz, {} bits", o.name, listed(rates.collect()), listed(bits.collect()))
}

/// `items` in words: "a, b and c".
fn listed(items: Vec<String>) -> String {
    match items.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => items.concat(),
    }
}

/// A volume in the log.
fn level(v: Volume) -> String {
    format!("{}{}", v.percent, if v.muted { " muted" } else { "" })
}

/// Shows `v` in a slider and its Mute box, for use if `on`.
fn show_volume((slider, mute): (usize, usize), v: Volume, on: bool) {
    slider::set(slider, v);
    set_check(mute, v.muted);
    enable(slider, on);
    enable(mute, on);
}

/// Adds `text` to the drop-down list `h`.
pub fn add(h: usize, text: &str) {
    let t = wide(text);
    // SAFETY: a terminated string, copied by the list.
    unsafe { SendMessageW(h, CB_ADDSTRING, 0, t.as_ptr() as isize) };
}

pub fn enable(h: usize, on: bool) {
    // SAFETY: a plain call.
    unsafe { EnableWindow(h, i32::from(on)) };
}

pub fn checked(h: usize) -> bool {
    // SAFETY: a plain message to our own check box.
    unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) == 1 }
}

pub fn set_check(h: usize, on: bool) {
    if checked(h) != on {
        // SAFETY: as above.
        unsafe { SendMessageW(h, BM_SETCHECK, usize::from(on), 0) };
    }
}
