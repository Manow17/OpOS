//! OpOS's dark glass theme: its colours, its sizes and its animations.
//!
//! The compositor draws window frames, captions, caption buttons, rounded
//! corners, shadows and the blur behind glass with these; the desktop
//! shell and user32's controls use the same palette so that everything
//! looks like one system. Colours are straight (not premultiplied)
//! `0xAARRGGBB`; the compositor premultiplies them.
//!
//! Where the theme's sizes are Windows's (the frame and caption metrics
//! programs see), they live in [`crate::frame`]; what is here is OpOS's own
//! look, which deliberately differs from Windows (see ARCHITECTURE.md,
//! "Theme").

/// Corner radius of top-level windows (not maximized).
pub const WINDOW_RADIUS: u32 = 8;
/// Corner radius of a caption button's hover and pressed fill.
pub const BUTTON_RADIUS: u32 = 4;

/// The caption bar: dark glass over the blurred backdrop.
pub const CAPTION_ACTIVE: u32 = 0xA818_1C26;
pub const CAPTION_INACTIVE: u32 = 0x9024_2832;
/// Frames wider than the 1-pixel border (dialog frames of old programs):
/// not glass.
pub const FRAME_ACTIVE: u32 = 0xF01C_2029;
pub const FRAME_INACTIVE: u32 = 0xF024_2832;
/// The 1-pixel border around a window: a light rim.
pub const BORDER_ACTIVE: u32 = 0x40FF_FFFF;
pub const BORDER_INACTIVE: u32 = 0x24FF_FFFF;
/// Caption text.
pub const TEXT_ACTIVE: u32 = 0xFFF0_F3F8;
pub const TEXT_INACTIVE: u32 = 0xFF96_9CA8;
/// Caption button glyphs (a disabled one at half its alpha).
pub const GLYPH_ACTIVE: u32 = 0xFFE6_E9F0;
pub const GLYPH_INACTIVE: u32 = 0xFF8C_929E;
/// Caption buttons under the cursor and held down.
pub const BUTTON_HOVER: u32 = 0x24FF_FFFF;
pub const BUTTON_PRESSED: u32 = 0x14FF_FFFF;
pub const CLOSE_HOVER: u32 = 0xFFC4_2B1C;
pub const CLOSE_PRESSED: u32 = 0xFFA0_2418;
/// The accent (the icon's bar, selections, progress).
pub const ACCENT: u32 = 0xFF4C_8DFF;
/// Window and control backgrounds and text of the dark theme (for the
/// shell's windows and piece 11's controls).
pub const SURFACE: u32 = 0xFF1E_2430;
pub const SURFACE_RAISED: u32 = 0xFF26_2E3C;
pub const SURFACE_TEXT: u32 = 0xFFE6_E9F0;
pub const SURFACE_TEXT_DIM: u32 = 0xFF8B_95A7;
/// The desktop behind every window (until the shell draws a wallpaper).
pub const DESKTOP: u32 = 0xFF20_3040;

/// Caption text: Op Sans at 12 pixels per em (Segoe UI 9 pt, Windows
/// 11's caption font), its baseline this far below the caption buttons'
/// top.
pub const CAPTION_PPEM: u32 = 12;
pub const CAPTION_BASELINE: i32 = 15;
/// The icon in the system-menu button: a window glyph this big, and the
/// title starting this far right of the frame's inner edge.
pub const ICON_SIZE: i32 = 16;
pub const TITLE_LEFT: i32 = 26;
/// Caption glyphs: 10 pixels square.
pub const GLYPH_SIZE: i32 = 10;

/// Shadows: (box radius of each of the three blur passes, how far down
/// the shadow falls, darkest alpha).
pub const SHADOW_ACTIVE: (u32, i32, u8) = (7, 6, 120);
pub const SHADOW_INACTIVE: (u32, i32, u8) = (5, 3, 72);

/// The backdrop blur's box radius (half pixels; three passes: about an
/// 11-pixel Gaussian).
pub const BLUR_RADIUS: u32 = 5;

/// Animations, in frames of the 60 Hz frame clock.
pub const OPEN_FRAMES: u32 = 10;
pub const CLOSE_FRAMES: u32 = 8;
pub const MINIMIZE_FRAMES: u32 = 14;
pub const RESTORE_FRAMES: u32 = 14;
/// Windows open from this scale (16.16: 94 %) and close to it.
pub const OPEN_SCALE: u32 = 61_604;
/// Minimized windows go to (and come back from) a rectangle this big,
/// centred this far above the bottom of the screen (where the dock is).
pub const MINIMIZED_SIZE: (i32, i32) = (96, 60);
pub const MINIMIZED_FROM_BOTTOM: i32 = 40;
