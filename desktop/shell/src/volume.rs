//! The volume panel (the dock's speaker opens it) and the on-screen level
//! (the volume keys show it): where their parts are, what a press or a
//! key on one asks for, and how they are drawn. Nothing here calls the
//! system; `shell.rs` owns the windows and carries out the [`Ask`]s.

mod layout;

use crate::paint::{self, Painter};
use crate::sound::{self, Mix, Playing, Volume};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
pub use layout::WIDTH;
use layout::{LINE, MARGIN, NUMBER, SLIDER_HEIGHT as SLIDER};
use opos_applib::volume::{moved_to, waves};
use opos_gfx::volume::{self as draw, SliderLook};
use opos_gfx::{Image, Rect};
use opos_winabi::audio::DEFAULT;
use opos_winabi::theme as t;

/// A program's row.
const ROW: i32 = 54;
/// Most programs shown at once; the wheel reaches the others.
const ROWS: usize = 5;

/// What plays now, over a slider's filled part.
const METER: u32 = 0xA0FF_FFFF;

/// The on-screen level.
pub const LEVEL: (i32, i32) = (248, 48);
/// How long it stays after the last key.
pub const LEVEL_MS: u32 = 1600;

/// A part of the panel that can be pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Settings,
    Mute,
    Master,
    /// The output's card, which opens the list; a line of it.
    Outputs,
    Output(u32),
    /// A program's speaker and slider (its place in the mix).
    MuteProgram(usize),
    Program(usize),
}

/// What a press or a key asks the shell to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Master(Volume),
    Program(usize, Volume),
    Output(u32),
    /// Opens Settings' Sound page.
    Settings,
    /// The panel looks or measures different.
    Redraw,
}

/// The panel's own state.
#[derive(Default)]
pub struct Panel {
    /// The output list is open.
    open: bool,
    /// The first program shown.
    first: usize,
    parts: Vec<(Part, Rect)>,
    height: i32,
    hover: Option<Part>,
    /// The part held down (a slider follows the cursor meanwhile). It and
    /// `focus` stay with their program ([`follow`](Self::follow)).
    held: Option<Part>,
    /// The part the keys act on, once keys are used.
    focus: Option<Part>,
}

/// What `name` says of program `file`: the caller's name for it, or its
/// file's.
pub type Names<'a> = &'a dyn Fn(&str) -> Option<String>;

fn rect(r: [i32; 4]) -> Rect {
    Rect::from_edges(r[0], r[1], r[2], r[3])
}

impl Panel {
    /// The panel as it opens: the list shut, nothing pressed.
    pub fn reset(&mut self) {
        *self = Panel::default();
    }

    /// The sound was read again and `old` became `new`: what is held and
    /// what the keys act on stay with their program, whose place may be
    /// another now. One that no longer plays is let go.
    pub fn follow(&mut self, old: Option<&Mix>, new: Option<&Mix>) {
        fn playing(m: Option<&Mix>) -> &[Playing] {
            match m {
                Some(m) => &m.playing,
                None => &[],
            }
        }
        let now = |i: usize| moved_to(playing(old), playing(new), i, |p| (p.id, p.process));
        for part in [&mut self.held, &mut self.focus] {
            *part = match *part {
                Some(Part::Program(i)) => now(i).map(Part::Program),
                Some(Part::MuteProgram(i)) => now(i).map(Part::MuteProgram),
                other => other,
            };
        }
    }

    /// Places the parts for `mix`; the panel's height.
    pub fn layout(&mut self, mix: Option<&Mix>) -> i32 {
        self.parts.clear();
        self.parts.push((Part::Settings, rect(layout::SETTINGS)));
        let Some(m) = mix else {
            self.height = layout::TOP + 44;
            return self.height;
        };
        let right = WIDTH - MARGIN;
        self.parts.push((Part::Mute, rect(layout::MUTE)));
        self.parts.push((Part::Master, rect(layout::MASTER)));
        self.parts.push((Part::Outputs, rect(layout::OUTPUTS)));
        let mut y = layout::OUTPUTS[3];
        if self.open {
            for id in core::iter::once(DEFAULT).chain(m.offered().map(|o| o.id)) {
                self.parts.push((Part::Output(id), Rect::new(MARGIN + 4, y, WIDTH - 2 * MARGIN - 8, LINE)));
                y += LINE;
            }
            y += 4;
        }
        // "Programs", then a row for each.
        y += 34;
        self.first = self.first.min(m.playing.len().saturating_sub(ROWS));
        for i in (self.first..m.playing.len()).take(ROWS) {
            let slider = Rect::from_edges(MARGIN + 40, y + 25, right - NUMBER - 34, y + 25 + SLIDER);
            self.parts.push((Part::MuteProgram(i), Rect::new(right - NUMBER - 28, y + 23, 28, 28)));
            self.parts.push((Part::Program(i), slider));
            y += ROW;
        }
        if m.playing.is_empty() {
            y += 26;
        }
        self.height = y + 12;
        self.height
    }

    fn rect(&self, part: Part) -> Rect {
        self.parts.iter().find(|p| p.0 == part).map_or(Rect::EMPTY, |p| p.1)
    }

    fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        self.parts.iter().find(|(_, r)| r.contains_point(x, y)).map(|p| p.0)
    }

    /// The cursor moved to (x, y): a held slider follows it.
    pub fn pointed(&mut self, mix: Option<&Mix>, x: i32, y: i32) -> Option<Ask> {
        if let Some(part @ (Part::Master | Part::Program(_))) = self.held {
            return slide(mix?, part, Volume::dragged(draw::slider_at(self.rect(part), x)));
        }
        let at = self.part_at(x, y);
        (at != core::mem::replace(&mut self.hover, at)).then_some(Ask::Redraw)
    }

    /// The cursor left the panel.
    pub fn left(&mut self) -> Option<Ask> {
        self.hover.take().map(|_| Ask::Redraw)
    }

    pub fn pressed(&mut self, mix: Option<&Mix>, x: i32, y: i32) -> Option<Ask> {
        self.held = self.part_at(x, y);
        self.focus = None;
        self.pointed(mix, x, y).or(Some(Ask::Redraw))
    }

    /// The button went up: the part pressed is chosen if the cursor is
    /// still on it. Also says which slider was let go.
    pub fn released(&mut self, mix: Option<&Mix>, x: i32, y: i32) -> (Option<Ask>, Option<Part>) {
        let held = self.held.take();
        match held {
            Some(Part::Master | Part::Program(_)) => (Some(Ask::Redraw), held),
            Some(part) if self.part_at(x, y) == held => (self.choose(mix, part), None),
            _ => (Some(Ask::Redraw), None),
        }
    }

    /// The button's hold was taken away (another window has the mouse).
    pub fn cancelled(&mut self) {
        self.held = None;
    }

    fn choose(&mut self, mix: Option<&Mix>, part: Part) -> Option<Ask> {
        let m = mix;
        Some(match part {
            Part::Settings => Ask::Settings,
            Part::Mute => Ask::Master(m?.master.toggled()),
            Part::MuteProgram(i) => Ask::Program(i, m?.playing.get(i)?.volume.toggled()),
            Part::Outputs => {
                self.open = !self.open;
                Ask::Redraw
            }
            Part::Output(id) => {
                self.open = false;
                self.focus = self.focus.map(|_| Part::Outputs);
                Ask::Output(id)
            }
            Part::Master | Part::Program(_) => return None,
        })
    }

    /// The wheel turned by `notches` (up is positive) at (x, y): over a
    /// slider's row its volume, else over the programs the list.
    pub fn wheeled(&mut self, mix: Option<&Mix>, x: i32, y: i32, notches: i32) -> Option<Ask> {
        let m = mix?;
        let part = match self.part_at(x, y) {
            Some(Part::Mute | Part::Master) => Part::Master,
            Some(Part::MuteProgram(i) | Part::Program(i)) => Part::Program(i),
            _ => {
                let last = m.playing.len().saturating_sub(ROWS) as i32;
                let first = (self.first as i32 - notches).clamp(0, last) as usize;
                return (first != core::mem::replace(&mut self.first, first)).then_some(Ask::Redraw);
            }
        };
        let mut v = volume_of(m, part)?;
        for _ in 0..notches.abs().min(50) {
            v = v.stepped(notches > 0);
        }
        slide(m, part, v)
    }

    /// Key `vk` (Esc, which closes the panel, is the shell's).
    pub fn key(&mut self, mix: Option<&Mix>, vk: usize, shift: bool) -> Option<Ask> {
        const TAB: usize = 0x09;
        const ENTER: usize = 0x0D;
        const SPACE: usize = 0x20;
        const M: usize = 0x4D;
        if vk == M {
            return Some(Ask::Master(mix?.master.toggled()));
        }
        let focus = self.focus.filter(|f| self.parts.iter().any(|p| p.0 == *f));
        let slider = focus.filter(|f| matches!(f, Part::Master | Part::Program(_)));
        let v = volume_of(mix?, slider.unwrap_or(Part::Master))?;
        let set = |percent: u32| slide(mix?, slider.unwrap_or(Part::Master), Volume::dragged(percent));
        match vk {
            0x25 => slide(mix?, slider.unwrap_or(Part::Master), v.stepped(false)), // Left
            0x27 => slide(mix?, slider.unwrap_or(Part::Master), v.stepped(true)),  // Right
            0x21 => set((v.percent + 10).min(100)),                              // Page Up
            0x22 => set(v.percent.saturating_sub(10)),                           // Page Down
            0x24 => set(0),                                                      // Home
            0x23 => set(100),                                                    // End
            0x26 | 0x28 | TAB => {
                let back = vk == 0x26 || (vk == TAB && shift);
                self.focus = self.next(mix?, focus, back);
                Some(Ask::Redraw)
            }
            ENTER | SPACE => self.choose(mix, focus?),
            _ => None,
        }
    }

    /// The part after (or before) `from` that the keys go to; the
    /// programs scroll into view.
    fn next(&mut self, m: &Mix, from: Option<Part>, back: bool) -> Option<Part> {
        match from {
            Some(Part::Program(i)) if !back && i + 1 == self.first + ROWS && i + 1 < m.playing.len() => {
                self.first += 1;
                return Some(Part::MuteProgram(i + 1));
            }
            Some(Part::MuteProgram(i)) if back && i == self.first && i > 0 => {
                self.first -= 1;
                return Some(Part::Program(i - 1));
            }
            _ => {}
        }
        // Settings comes last, though it is drawn first.
        let order = || self.parts.iter().skip(1).chain(self.parts.first()).map(|p| p.0);
        let n = self.parts.len();
        let at = order().position(|p| Some(p) == from);
        let to = match (at, back) {
            (None, false) => 1.min(n - 1),
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        order().nth(to)
    }

    /// Draws the panel [`layout`](Self::layout) measured.
    pub fn draw(&self, p: &mut Painter, look: &t::Palette, accent: u32, mix: Option<&Mix>, names: Names) -> Image {
        let mut img = Image::new(WIDTH as u32, self.height.max(1) as u32, 0);
        paint::clear(&mut img, look.panel_tint);
        let all = Rect::new(0, 0, WIDTH, self.height);
        p.rim(&mut img, all, t::PANEL_RADIUS, look.rim);
        p.text(&mut img, "Sound", MARGIN + 4, 35, t::SHELL_TITLE_PPEM + 1, true, look.shell_text, all);
        let r = self.rect(Part::Settings);
        self.face(p, &mut img, Part::Settings, r, 6, look.clear, look);
        let w = p.width("Settings", t::SHELL_PPEM, false);
        p.text(&mut img, "Settings", r.x0 + (r.width() - w) / 2, r.y0 + 18, t::SHELL_PPEM, false, look.shell_text, r);
        match mix {
            Some(m) => {
                self.draw_master(p, &mut img, look, accent, m);
                self.draw_outputs(p, &mut img, look, accent, m);
                self.draw_programs(p, &mut img, look, accent, m, names);
            }
            None => {
                p.text(&mut img, "There is no sound output", MARGIN + 4, 74, t::SHELL_PPEM, false, look.shell_dim, all);
            }
        }
        if let Some(f) = self.focus {
            let r = self.rect(f);
            if !r.is_empty() {
                p.rim(&mut img, r.inflate(2), 8, accent);
            }
        }
        img
    }

    /// The face of a button, lighter under the cursor and held down.
    #[allow(clippy::too_many_arguments)]
    fn face(&self, p: &mut Painter, img: &mut Image, part: Part, r: Rect, radius: u32, plain: u32, look: &t::Palette) {
        p.round(img, r, radius, plain);
        if self.held == Some(part) {
            p.round(img, r, radius, look.item_pressed);
        } else if self.hover == Some(part) {
            p.round(img, r, radius, look.item_hover);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_slider(&self, p: &mut Painter, img: &mut Image, part: Part, v: Volume, peak: u32, look: &t::Palette, accent: u32) {
        let r = self.rect(part);
        let hot = self.held == Some(part) || self.hover == Some(part);
        draw::slider(img, r, v.percent, hot, &slider_look(look, accent, v.muted));
        // What plays now, in the groove (under the thumb's left edge).
        let reach = (r.width() - draw::THUMB) * v.percent as i32 / 100;
        let w = if v.muted { 0 } else { reach * peak.min(100) as i32 / 100 };
        let mid = r.y0 + r.height() / 2;
        paint::fill(img, Rect::new(r.x0 + 1, mid - 1, w, 2), METER);
        let text = format!("{}", v.percent);
        let color = if v.muted { look.shell_dim } else { look.shell_text };
        let right = WIDTH - MARGIN;
        let w = p.width(&text, t::SHELL_PPEM, false);
        p.text(img, &text, right - 4 - w, mid + 5, t::SHELL_PPEM, false, color, Rect::from_edges(right - NUMBER, r.y0, right, r.y1));
    }

    fn draw_master(&self, p: &mut Painter, img: &mut Image, look: &t::Palette, accent: u32, m: &Mix) {
        let r = self.rect(Part::Mute);
        self.face(p, img, Part::Mute, r, 10, look.button, look);
        p.rim(img, r, 10, look.button_rim);
        draw::speaker(img, r.x0 + 7, r.y0 + 7, 22, waves(m.master.percent), m.master.muted, look.button_glyph);
        self.draw_slider(p, img, Part::Master, m.master, m.peak, look, accent);
    }

    fn draw_outputs(&self, p: &mut Painter, img: &mut Image, look: &t::Palette, accent: u32, m: &Mix) {
        let card = self.rect(Part::Outputs);
        let lines = self.parts.iter().filter(|q| matches!(q.0, Part::Output(_))).count() as i32;
        let whole = Rect::from_edges(card.x0, card.y0, card.x1, card.y1 + if lines > 0 { lines * LINE + 4 } else { 0 });
        p.round(img, whole, 10, look.card);
        self.face(p, img, Part::Outputs, card, 10, 0, look);
        let base = card.y0 + 25;
        let name = m.current().map_or("No output", |o| o.name.as_str());
        let label = p.width("Output", t::SHELL_PPEM, false);
        p.text(img, "Output", card.x0 + 12, base, t::SHELL_PPEM, false, look.shell_dim, card);
        let clip = Rect::from_edges(card.x0 + 24 + label, card.y0, card.x1 - 34, card.y1);
        p.text(img, name, clip.x0, base, t::SHELL_PPEM, false, look.shell_text, clip);
        paint::chevron_glyph(img, card.x1 - 26, card.y0 + 13, 14, self.open, look.shell_dim);
        for &(part, r) in &self.parts {
            let Part::Output(id) = part else { continue };
            self.face(p, img, part, r, 8, 0, look);
            if id == m.chosen {
                paint::check_glyph(img, r.x0 + 9, r.y0 + 10, 14, accent);
            }
            let name = if sound::automatic(id) { "Automatic" } else { m.outputs.iter().find(|o| o.id == id).map_or("", |o| o.name.as_str()) };
            let clip = Rect::from_edges(r.x0 + 32, r.y0, r.x1 - 10, r.y1);
            p.text(img, name, clip.x0, r.y0 + 22, t::SHELL_PPEM, false, look.shell_text, clip);
        }
    }

    fn draw_programs(&self, p: &mut Painter, img: &mut Image, look: &t::Palette, accent: u32, m: &Mix, names: Names) {
        let above = self.parts.iter().filter(|q| matches!(q.0, Part::Outputs | Part::Output(_))).map(|q| q.1.y1).max().unwrap_or(0);
        let top = above + if self.open { 4 } else { 0 };
        let all = Rect::new(0, 0, WIDTH, self.height);
        p.text(img, "Programs", MARGIN + 4, top + 24, t::SHELL_PPEM, true, look.shell_text, all);
        if m.playing.is_empty() {
            p.text(img, "Nothing is playing", MARGIN + 4, top + 48, t::SHELL_PPEM, false, look.shell_dim, all);
        }
        let hidden = m.playing.len().saturating_sub(ROWS);
        if hidden > 0 {
            let text = format!("{} to {} of {}", self.first + 1, self.first + ROWS, m.playing.len());
            let w = p.width(&text, t::SHELL_PPEM, false);
            p.text(img, &text, WIDTH - MARGIN - 4 - w, top + 24, t::SHELL_PPEM, false, look.shell_dim, all);
        }
        for (i, s) in m.playing.iter().enumerate().skip(self.first).take(ROWS) {
            let slider = self.rect(Part::Program(i));
            let name = names(&s.program).filter(|_| s.name.is_empty()).unwrap_or_else(|| {
                if s.name.is_empty() { opos_applib::volume::program_label(&s.program) } else { s.name.clone() }
            });
            paint::tile(p, img, Rect::new(MARGIN + 4, slider.y0 - 14, 28, 28), &name);
            let clip = Rect::from_edges(slider.x0, slider.y0 - 25, WIDTH - MARGIN - 4, slider.y0);
            p.text(img, &name, slider.x0, slider.y0 - 6, t::SHELL_PPEM, false, look.shell_text, clip);
            let r = self.rect(Part::MuteProgram(i));
            self.face(p, img, Part::MuteProgram(i), r, 8, 0, look);
            draw::speaker(img, r.x0 + 6, r.y0 + 6, 16, waves(s.volume.percent), s.volume.muted, look.shell_dim);
            self.draw_slider(p, img, Part::Program(i), s.volume, s.peak, look, accent);
        }
    }
}

fn volume_of(m: &Mix, slider: Part) -> Option<Volume> {
    match slider {
        Part::Program(i) => m.playing.get(i).map(|p| p.volume),
        _ => Some(m.master),
    }
}

/// Slider `part` set to `v` (None: it is there already).
fn slide(m: &Mix, part: Part, v: Volume) -> Option<Ask> {
    if volume_of(m, part)? == v {
        return None;
    }
    Some(match part {
        Part::Program(i) => Ask::Program(i, v),
        _ => Ask::Master(v),
    })
}

fn slider_look(look: &t::Palette, accent: u32, muted: bool) -> SliderLook {
    let dim = |alpha: u32| (look.shell_dim & 0xFF_FFFF) | alpha << 24;
    let fill = if muted { dim(0xA0) } else { accent };
    SliderLook { groove: dim(0x50), fill, thumb: 0xFF00_0000 | look.icon_face, thumb_rim: dim(0x70), dot: if muted { look.shell_dim } else { accent } }
}

/// Draws the on-screen level.
pub fn draw_level(p: &mut Painter, look: &t::Palette, accent: u32, v: Volume) -> Image {
    let (w, h) = LEVEL;
    let mut img = Image::new(w as u32, h as u32, 0);
    paint::clear(&mut img, look.panel_tint);
    let all = Rect::new(0, 0, w, h);
    p.rim(&mut img, all, t::PANEL_RADIUS, look.rim);
    draw::speaker(&mut img, 16, 13, 22, waves(v.percent), v.muted, look.shell_text);
    let colors = slider_look(look, accent, v.muted);
    let bar = Rect::new(52, h / 2 - 3, w - 52 - 52, 6);
    p.round(&mut img, bar, 3, colors.groove);
    p.round(&mut img, Rect::new(bar.x0, bar.y0, bar.width() * v.percent as i32 / 100, 6), 3, colors.fill);
    let text = format!("{}", v.percent);
    let tw = p.width(&text, t::SHELL_TITLE_PPEM, true);
    p.text(&mut img, &text, w - 16 - tw, h / 2 + 5, t::SHELL_TITLE_PPEM, true, if v.muted { look.shell_dim } else { look.shell_text }, all);
    img
}
