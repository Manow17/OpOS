//! The pointer: the cursor layer, where the kernel's raw input thread put
//! the cursor.
//!
//! The kernel moves the cursor (one pixel per count of a relative device,
//! absolute positions scaled to the screen, the hot spot kept on it) and
//! routes the input to the windows; the compositor waits for the cursor
//! to change (`OpReadCursor`) and draws it there, as soon as it moves.
//! Shapes other than the arrow are drawn as the arrow for now; shape 0
//! (ShowCursor's count below zero) hides it.
//!
//! On a display with a hardware cursor plane the arrow goes there instead
//! (`display::plane_show`): the kernel moves and hides it, and the layer
//! stays hidden.

use crate::display;
use opos_gfx::{Content, Rect, Scene, cursor};
use opos_winabi::gui::CursorInfo;

pub struct Pointer {
    /// The hot spot's position on the screen.
    pub x: i32,
    pub y: i32,
    /// Buttons held (`BUTTON_*`).
    pub buttons: u32,
    /// The cursor's layer in the scene.
    pub layer: u32,
    shown: bool,
    /// The cursor plane shows the pointer (the layer stays hidden).
    plane: bool,
}

impl Pointer {
    /// Adds the cursor at (x, y) as the scene's topmost layer, or puts it
    /// on the display's cursor plane.
    pub fn new(scene: &mut Scene, x: i32, y: i32) -> Pointer {
        let arrow = cursor::arrow();
        let plane = display::plane_show(&arrow, cursor::HOT_X, cursor::HOT_Y);
        let layer = scene.add(Rect::new(x - cursor::HOT_X, y - cursor::HOT_Y, cursor::WIDTH as i32, cursor::HEIGHT as i32), Content::Image(arrow), 255, 0);
        if plane {
            scene.set_visible(layer, false);
        }
        Pointer { x, y, buttons: 0, layer, shown: !plane, plane }
    }

    /// Follows the kernel's cursor; returns true if the cursor's layer
    /// changed.
    pub fn follow(&mut self, scene: &mut Scene, c: &CursorInfo) -> bool {
        self.buttons = c.buttons;
        if self.plane {
            (self.x, self.y) = (c.x, c.y);
            return false;
        }
        let mut changed = false;
        let shown = c.shape != 0;
        if shown != self.shown {
            self.shown = shown;
            scene.set_visible(self.layer, shown);
            changed = true;
        }
        if (c.x, c.y) != (self.x, self.y) {
            self.x = c.x;
            self.y = c.y;
            scene.move_to(self.layer, c.x - cursor::HOT_X, c.y - cursor::HOT_Y);
            changed = true;
        }
        changed
    }

    /// Puts the cursor back on top after window layers were added or
    /// restacked; returns whether it had to move.
    pub fn keep_on_top(&self, scene: &mut Scene) -> bool {
        if self.plane || scene.layers().last().map(|l| l.id) == Some(self.layer) {
            return false;
        }
        scene.raise(self.layer)
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        if self.plane {
            display::plane_hide();
        }
    }
}
