//! The sound scene (the last one: Settings' default place depends on the
//! windows opened before it): the volume in the dock, on the volume keys
//! and on Settings' Sound page. With the shell started again:
//!
//! * a click on the dock's speaker opens the volume panel (`sound-panel`);
//!   its slider is dragged to 40 and the M key mutes it
//!   (`sound-panel-muted`); M again, and a click on the output opens the
//!   list of outputs (`sound-panel-outputs`); Esc closes the panel;
//! * the volume keys show the level on the screen: up from 40
//!   (`sound-level`), then muted (`sound-level-muted`); up again unmutes,
//!   and the level goes away by itself;
//! * a program plays (the harness's `volplay.exe`): the panel lists it
//!   (`sound-panel-programs`). Until the kernel knows the programs that
//!   play, the scene prints `OPOS-WAITS` instead;
//! * the light mode: the level (`sound-light-level`) and the panel
//!   (`sound-light-panel`), whose Settings button opens the Sound page
//!   (`settings-sound-light`); then dark again (`settings-sound`), its
//!   slider dragged to 70 and Mute checked (`settings-sound-muted`).
//!
//! The shell and Settings log the volumes; the harness checks them.

use crate::display::Display;
use crate::pointer::Pointer;
use crate::scenes::shot;
use crate::themescene::Run;
use crate::windows::Windows;
use crate::{say, sys};
use opos_gfx::volume::THUMB;
use opos_gfx::{Rect, Scene};
use opos_winabi::theme as t;

#[path = "../../settings/src/layout.rs"]
#[allow(dead_code)]
mod st;
#[path = "../../shell/src/volume/layout.rs"]
#[allow(dead_code)]
mod vl;

const PANEL: &str = "Volume";
const LEVEL: &str = "Level";
const SETTINGS: &str = "Settings";
const REST: (i32, i32) = (1200, 40);
/// The room Settings' sliders keep at their sides.
const PAGE_INSET: i32 = 4;

/// Where a slider in `r` has its thumb at `percent`.
fn thumb(r: [i32; 4], percent: i32) -> [i32; 4] {
    let x = r[0] + THUMB / 2 + (r[2] - r[0] - THUMB) * percent / 100;
    [x, r[1], x, r[3]]
}

impl Run<'_> {
    fn rest(&mut self) {
        self.move_to(REST.0, REST.1);
        self.settle();
    }

    /// Clicks the dock's speaker (the item before the bell, which ends
    /// the dock); frames until the panel shows.
    fn open_panel(&mut self) -> bool {
        let right = self.win.client_of("Dock").map_or(0, |d| d[2] - d[0]) - t::DOCK_PAD - t::DOCK_ICON - t::DOCK_GAP;
        self.click_in("Dock", [right - t::DOCK_ICON, t::DOCK_PAD, right, t::DOCK_PAD + t::DOCK_ICON]);
        let open = self.until("the volume panel did not open", |s| s.win.shown(PANEL));
        self.rest();
        open
    }

    fn close_panel(&mut self) {
        self.keys("key:esc", 2);
        self.until("the volume panel did not close", |s| !s.win.shown(PANEL));
        self.settle();
    }

    /// Presses in the middle of `r` of window `title` and lets go at the
    /// place of `to`.
    fn drag_in(&mut self, title: &str, r: [i32; 4], to: [i32; 4]) {
        let Some(c) = self.win.client_of(title) else {
            self.fail("no window to drag in");
            return;
        };
        let middle = |r: [i32; 4]| (c[0] + (r[0] + r[2]) / 2, c[1] + (r[1] + r[3]) / 2);
        let (from, to) = (middle(r), middle(to));
        self.move_to(from.0, from.1);
        self.button(true);
        self.move_to(to.0, to.1);
        self.button(false);
        self.settle();
    }

    /// A volume key; frames until the level shows `now` (its title says
    /// so).
    fn volume_key(&mut self, qcode: &str, now: &str) {
        self.keys(&alloc::format!("key:{qcode}"), 2);
        self.until("the volume's level did not show", |s| s.win.shown(LEVEL) && s.win.title_of(LEVEL).is_some_and(|t| t.strip_prefix("Level ") == Some(now)));
        self.settle();
    }

    fn panel_height(&self) -> i32 {
        self.win.client_size_of(PANEL).map_or(0, |s| s.1)
    }
}

pub fn sound_scene(d: &mut Display, folder: &str) -> u32 {
    let (w, h) = (d.width() as i32, d.height() as i32);
    let mut s = Scene::new(w as u32, h as u32, t::DESKTOP);
    let win = Windows::new(d.handle, Rect::new(0, 0, w, h));
    let (_, c) = d.read_cursor(0, Some(0));
    let p = Pointer::new(&mut s, c.x, c.y);
    let mut r = Run { d, s, win, p, c, failures: 0, name: "sound" };
    r.win.pointer(&mut r.s, c.x, c.y, c.buttons != 0);
    r.move_to(REST.0, REST.1);
    let shell = r.start_shell();
    if shell == 0 {
        return r.failures;
    }

    // The panel, from the dock's speaker.
    if !r.open_panel() {
        r.end_shell(shell);
        r.win.clear(&mut r.s);
        return r.failures;
    }
    shot("sound-panel");
    r.drag_in(PANEL, thumb(vl::MASTER, 90), thumb(vl::MASTER, 40));
    r.keys("type:m", 2);
    r.rest();
    shot("sound-panel-muted");
    r.keys("type:m", 2);
    let shut = r.panel_height();
    r.click_in(PANEL, vl::OUTPUTS);
    r.until("the list of outputs did not open", |s| s.panel_height() > shut);
    r.rest();
    shot("sound-panel-outputs");
    r.close_panel();

    // The volume keys.
    r.volume_key("volumeup", "42");
    shot("sound-level");
    r.volume_key("audiomute", "42 muted");
    shot("sound-level-muted");
    r.volume_key("volumeup", "44");
    r.until("the volume's level did not go", |s| !s.win.shown(LEVEL));
    r.settle();

    programs(&mut r, folder);

    // The light mode; the Sound page from the panel's button.
    r.mode(true);
    r.volume_key("volumedown", "42");
    shot("sound-light-level");
    r.until("the volume's level did not go", |s| !s.win.shown(LEVEL));
    r.open_panel();
    shot("sound-light-panel");
    r.click_in(PANEL, vl::SETTINGS);
    if r.until("the panel did not open Settings", |s| s.win.shown(SETTINGS)) {
        r.rest();
        shot("settings-sound-light");
        r.mode(false);
        shot("settings-sound");
        let slider = [st::SOUND_VOLUME[0] + PAGE_INSET, st::SOUND_VOLUME[1], st::SOUND_VOLUME[2] - PAGE_INSET, st::SOUND_VOLUME[3]];
        r.drag_in(SETTINGS, thumb(slider, 20), thumb(slider, 70));
        r.click_in(SETTINGS, st::SOUND_MUTE);
        r.rest();
        shot("settings-sound-muted");
        // As it was.
        r.click_in(SETTINGS, st::SOUND_MUTE);
        r.drag_in(SETTINGS, thumb(slider, 70), thumb(slider, 100));
        r.close(SETTINGS);
    } else {
        r.mode(false);
    }
    r.end_shell(shell);
    r.win.clear(&mut r.s);
    r.failures
}

/// The panel while the player (in `folder`) plays: a row for it.
fn programs(r: &mut Run, folder: &str) {
    r.open_panel();
    let empty = r.panel_height();
    let process = sys::spawn(&alloc::format!("{folder}\\volplay.exe 6"));
    if process == 0 {
        r.fail("cannot start the player");
        return r.close_panel();
    }
    for _ in 0..300 {
        r.frame();
        if r.panel_height() > empty || sys::exit_code(process).is_some() {
            break;
        }
    }
    if r.panel_height() > empty {
        r.settle();
        shot("sound-panel-programs");
    } else {
        say!("OPOS-WAITS: the programs that play in the volume panel (pieces 5, 6 and 15)");
    }
    r.close_panel();
    r.until("the player did not end", |_| sys::exit_code(process).is_some());
    sys::close(process);
}
