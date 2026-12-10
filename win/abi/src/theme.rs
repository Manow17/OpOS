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
/// The accent (the icon's bar, selections, progress), unless the
/// desktop's settings choose another (`user::DS_ACCENT`).
pub const ACCENT: u32 = 0xFF4C_8DFF;
/// The accents Settings offers (0xRRGGBB), the theme's own first.
pub const ACCENTS: [(&str, u32); 6] = [("Blue", 0x4C_8DFF), ("Teal", 0x1F_A8A0), ("Green", 0x3F_A858), ("Amber", 0xD8_8A1F), ("Rose", 0xD8_4F7A), ("Violet", 0x8E_5FD8)];

/// Where the desktop's settings are kept, under HKEY_CURRENT_USER:
/// [`WALLPAPER_VALUE`], [`ACCENT_VALUE`] and [`ANIMATIONS_VALUE`]
/// (REG_DWORD each). Settings writes them; the shell reads them when it
/// starts and on WM_SETTINGCHANGE, and gives the accent and the
/// animations to the kernel (NtUserShell `SH_DESKTOP`), where the
/// compositor and user32's controls find them.
pub const SETTINGS_KEY: &str = "Software\\OpOS\\Desktop";
/// The wallpaper: an index into `opos_gfx::wallpaper::ALL` (0, the
/// default, when missing).
pub const WALLPAPER_VALUE: &str = "Wallpaper";
/// The accent colour, 0xRRGGBB (0 or missing: [`ACCENT`]).
pub const ACCENT_VALUE: &str = "AccentColor";
/// Whether windows and the shell's panels animate (0: no; missing: yes).
pub const ANIMATIONS_VALUE: &str = "Animations";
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
/// centred this far above the bottom of the screen, unless the shell's
/// dock says where their icons are (`user::SH_SET_MIN_RECT`).
pub const MINIMIZED_SIZE: (i32, i32) = (96, 60);
pub const MINIMIZED_FROM_BOTTOM: i32 = 40;

/// The desktop shell (`opshell.exe`). The dock: a glass bar of icons
/// centred at the bottom of the screen, this far above it.
pub const DOCK_HEIGHT: i32 = 60;
pub const DOCK_BOTTOM: i32 = 8;
pub const DOCK_RADIUS: u32 = 16;
/// Icons in the dock (square), the room around them and between them.
pub const DOCK_ICON: i32 = 40;
pub const DOCK_PAD: i32 = 10;
pub const DOCK_GAP: i32 = 8;
/// The band at the bottom of the screen that the dock keeps for itself:
/// the work area (where windows are maximized and snapped) ends above it.
pub const DOCK_RESERVE: i32 = DOCK_HEIGHT + 2 * DOCK_BOTTOM;
/// Glass tints of the shell's panels (straight alpha; the blurred
/// backdrop shows through).
pub const DOCK_TINT: u32 = 0x9818_1C26;
pub const PANEL_TINT: u32 = 0xC418_1C26;
/// An item under the cursor, and the selected one.
pub const ITEM_HOVER: u32 = 0x24FF_FFFF;
pub const ITEM_SELECTED: u32 = 0x664C_8DFF;
/// Corner radius of the launcher, toasts and the notification panel.
pub const PANEL_RADIUS: u32 = 12;
/// The launcher: this wide, centred above the dock.
pub const LAUNCHER_WIDTH: i32 = 560;
/// Toasts: this big, this far from the screen's top-right corner, shown
/// for this long.
pub const TOAST_SIZE: (i32, i32) = (340, 84);
pub const TOAST_MARGIN: i32 = 16;
pub const TOAST_MS: u32 = 4000;
/// The notification panel: this wide, along the right edge.
pub const PANEL_WIDTH: i32 = 360;
/// Text of the shell: Op Sans at these sizes (pixels per em).
pub const SHELL_PPEM: u32 = 13;
pub const SHELL_TITLE_PPEM: u32 = 15;
pub const SEARCH_PPEM: u32 = 18;

/// Transitions of the shell's windows (frames of the frame clock): the
/// dock rising into place, a panel popping in and out, a toast sliding
/// in and out.
pub const RISE_FRAMES: u32 = 18;
pub const POP_IN_FRAMES: u32 = 10;
pub const POP_OUT_FRAMES: u32 = 8;
pub const SLIDE_IN_FRAMES: u32 = 14;
pub const SLIDE_OUT_FRAMES: u32 = 12;
/// How far a panel rises as it pops in (pixels).
pub const POP_RISE: i32 = 12;
/// A popping panel grows from this scale (16.16 fixed point: 97 %).
pub const POP_SCALE: u32 = 63_570;
/// The snap preview: a glass rectangle in the accent colour where the
/// window would go, growing out of the window and fading in over this
/// many frames.
pub const PREVIEW_TINT: u32 = 0x404C_8DFF;
pub const PREVIEW_FRAMES: u32 = 8;
