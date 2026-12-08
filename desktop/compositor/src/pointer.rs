//! The pointer: the cursor layer, moved by the raw input queue's mouse
//! events.
//!
//! Relative motion moves the cursor one pixel per count (Windows's
//! default speed without "enhance pointer precision"); the hot spot stays
//! on the screen (`0..width`, `0..height`), as Windows clamps it. Absolute
//! positions (0-65535) are scaled to the screen.

use opos_gfx::{Content, Rect, Scene, cursor};
use opos_winabi::gui::{self as abi, InputEvent};

pub struct Pointer {
    /// The hot spot's position on the screen.
    pub x: i32,
    pub y: i32,
    /// Buttons held (`BUTTON_*`).
    pub buttons: u32,
    /// The cursor's layer in the scene.
    pub layer: u32,
    width: i32,
    height: i32,
}

impl Pointer {
    /// Adds the cursor at (x, y) as the scene's topmost layer.
    pub fn new(scene: &mut Scene, x: i32, y: i32) -> Pointer {
        let b = scene.bounds();
        let layer = scene.add(Rect::new(x - cursor::HOT_X, y - cursor::HOT_Y, cursor::WIDTH as i32, cursor::HEIGHT as i32), Content::Image(cursor::arrow()), 255, 0);
        Pointer { x, y, buttons: 0, layer, width: b.x1, height: b.y1 }
    }

    /// Applies a mouse event; returns true if the cursor moved.
    pub fn apply(&mut self, scene: &mut Scene, e: &InputEvent) -> bool {
        if e.kind != abi::INPUT_MOUSE {
            return false;
        }
        self.buttons = e.buttons;
        let (x, y) = if e.flags & abi::MOUSE_MOVE_ABSOLUTE != 0 {
            let scale = |v: i32, n: i32| (i64::from(v.clamp(0, 65535)) * i64::from(n - 1) / 65535) as i32;
            (scale(e.x, self.width), scale(e.y, self.height))
        } else {
            (self.x.saturating_add(e.x), self.y.saturating_add(e.y))
        };
        let (x, y) = (x.clamp(0, self.width - 1), y.clamp(0, self.height - 1));
        if (x, y) == (self.x, self.y) {
            return false;
        }
        self.x = x;
        self.y = y;
        scene.move_to(self.layer, x - cursor::HOT_X, y - cursor::HOT_Y);
        true
    }
}
