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

/// The Network page's button, above Restore defaults.
pub const NETWORK: [i32; 4] = [CLIENT.0 - MARGIN - 150, CLIENT.1 - MARGIN - 68, CLIENT.0 - MARGIN, CLIENT.1 - MARGIN - 38];

/// The Network page: its title, the adapter's name, its state (label and
/// value rows from [`NET_STATUS`]), "IP assignment" with DHCP and Manual,
/// the fields, a message line, Back and Apply.
pub const NET_TITLE: i32 = 14;
pub const NET_ADAPTER: i32 = 44;
pub const NET_STATUS: i32 = 72;
pub const NET_VALUE_X: i32 = 160;
/// What the state's rows cover (redrawn when the state changes).
pub const NET_STATUS_AREA: [i32; 4] = [0, NET_STATUS, CLIENT.0, NET_STATUS + 6 * LINE];
pub const NET_ASSIGN_TITLE: i32 = 214;
pub const NET_AUTO: [i32; 4] = [MARGIN, 244, MARGIN + 170, 268];
pub const NET_MANUAL: [i32; 4] = [MARGIN + 180, 244, MARGIN + 300, 268];

/// Field `i` (address, mask, gateway, DNS servers); its label is left of
/// it.
pub const fn net_field(i: usize) -> [i32; 4] {
    let y = 280 + i as i32 * 32;
    [NET_VALUE_X, y, NET_VALUE_X + 200, y + 24]
}

pub const NET_MESSAGE: [i32; 4] = [MARGIN, 412, CLIENT.0 - MARGIN, 434];
pub const NET_BACK: [i32; 4] = [MARGIN, CLIENT.1 - MARGIN - 30, MARGIN + 150, CLIENT.1 - MARGIN];
pub const NET_APPLY: [i32; 4] = RESTORE;
