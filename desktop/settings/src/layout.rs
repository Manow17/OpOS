//! Settings' layout, in client coordinates (the window opens at
//! [`CLIENT`] and is not resized).
//!
//! The compositor's test scene includes this file too (`#[path]`): it
//! clicks the wallpapers, the accents, the animations box and Restore
//! defaults, and blanks the up time in its screenshots.

pub const CLIENT: (i32, i32) = (640, 500);
pub const MARGIN: i32 = 20;
/// A section's title.
pub const TITLE_HEIGHT: i32 = 26;

/// "Wallpaper": the wallpapers as buttons, a picture of each with its
/// name below.
pub const WALLPAPER_TITLE: i32 = 14;
pub const PREVIEW: (i32, i32) = (132, 82);
pub const PREVIEW_GAP: i32 = 16;
pub const PREVIEW_NAME: i32 = 22;

/// Wallpaper `i`'s button.
pub const fn wallpaper(i: usize) -> [i32; 4] {
    let x = MARGIN + i as i32 * (PREVIEW.0 + PREVIEW_GAP);
    let y = WALLPAPER_TITLE + TITLE_HEIGHT + 6;
    [x, y, x + PREVIEW.0, y + PREVIEW.1 + PREVIEW_NAME]
}

/// "Accent colour": round swatches, the chosen one's name after them.
pub const ACCENT_TITLE: i32 = 168;
pub const SWATCH: i32 = 36;
pub const SWATCH_GAP: i32 = 12;

/// Accent `i`'s button.
pub const fn accent(i: usize) -> [i32; 4] {
    let x = MARGIN + i as i32 * (SWATCH + SWATCH_GAP);
    let y = ACCENT_TITLE + TITLE_HEIGHT + 6;
    [x, y, x + SWATCH, y + SWATCH]
}

/// "Mode": light or dark, two radio buttons right of the accents (the
/// title on the accents' title's line).
pub const MODE_X: i32 = 420;
pub const MODE_LIGHT: [i32; 4] = [MODE_X, ACCENT_TITLE + TITLE_HEIGHT + 12, MODE_X + 80, ACCENT_TITLE + TITLE_HEIGHT + 36];
pub const MODE_DARK: [i32; 4] = [MODE_X + 90, ACCENT_TITLE + TITLE_HEIGHT + 12, MODE_X + 170, ACCENT_TITLE + TITLE_HEIGHT + 36];

/// "Animations": a check box.
pub const ANIMATIONS: [i32; 4] = [MARGIN, 252, MARGIN + 360, 276];

/// "Display": its size and colours (read-only).
pub const DISPLAY_TITLE: i32 = 292;
/// "System": what OpOS runs on.
pub const SYSTEM_TITLE: i32 = 360;
/// A line of text in the Display and System sections.
pub const LINE: i32 = 22;
/// Where the System section's values start.
pub const VALUE_X: i32 = 140;

/// The System section's up time (it changes: the test scene blanks it).
pub const UP_TIME: [i32; 4] = [VALUE_X, SYSTEM_TITLE + TITLE_HEIGHT + 3 * LINE, VALUE_X + 200, SYSTEM_TITLE + TITLE_HEIGHT + 4 * LINE];

/// Restore defaults.
pub const RESTORE: [i32; 4] = [CLIENT.0 - MARGIN - 150, CLIENT.1 - MARGIN - 30, CLIENT.0 - MARGIN, CLIENT.1 - MARGIN];
