//! Settings' layout, in client coordinates (the window opens at
//! [`CLIENT`] and is not resized).
//!
//! The compositor's test scene includes this file too (`#[path]`): it
//! clicks the wallpapers, the accents, the animations box, Restore
//! defaults and the pages' controls, and blanks the up time in its
//! screenshots.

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

/// "Display": its size and colours (its button is right of them).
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

/// The Sound page's button, above the Network page's.
pub const SOUND: [i32; 4] = [CLIENT.0 - MARGIN - 150, CLIENT.1 - MARGIN - 106, CLIENT.0 - MARGIN, CLIENT.1 - MARGIN - 76];

/// The Display page's button, above the Sound page's.
pub const DISPLAY: [i32; 4] = [CLIENT.0 - MARGIN - 150, CLIENT.1 - MARGIN - 144, CLIENT.0 - MARGIN, CLIENT.1 - MARGIN - 114];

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

/// The Sound page: its title; the output (a drop-down list) and two
/// lines about its format; the volume; a row for each program that plays;
/// the system sounds with a button to try each; Back ([`NET_BACK`]).
///
/// The volume and the programs' rows share their columns: a name, a
/// slider, its number, a Mute box.
pub const SOUND_TITLE: i32 = 14;
const SOUND_SLIDER_X: i32 = 160;
const SOUND_NUMBER_X: i32 = 430;
const SOUND_MUTE_X: i32 = 490;
/// The output's list, closed (what a click drops), and the room its
/// control has with the list open.
pub const SOUND_OUTPUT: [i32; 4] = [SOUND_SLIDER_X, 46, SOUND_SLIDER_X + 320, 70];
pub const SOUND_OUTPUT_OPEN: i32 = 180;
pub const SOUND_FORMAT: [i32; 4] = [SOUND_SLIDER_X, 74, CLIENT.0 - MARGIN, 74 + 2 * LINE];
const SOUND_VOLUME_Y: i32 = 124;
pub const SOUND_VOLUME: [i32; 4] = sound_slider(SOUND_VOLUME_Y);
pub const SOUND_NUMBER: [i32; 4] = sound_number(SOUND_VOLUME_Y);
pub const SOUND_MUTE: [i32; 4] = sound_mute(SOUND_VOLUME_Y);

const fn sound_slider(y: i32) -> [i32; 4] {
    [SOUND_SLIDER_X, y, SOUND_SLIDER_X + 260, y + 24]
}

const fn sound_number(y: i32) -> [i32; 4] {
    [SOUND_NUMBER_X, y, SOUND_NUMBER_X + 40, y + 24]
}

const fn sound_mute(y: i32) -> [i32; 4] {
    [SOUND_MUTE_X, y, SOUND_MUTE_X + 80, y + 24]
}

/// "Programs": this many rows; the wheel reaches the others.
pub const PROGRAMS_TITLE: i32 = 154;
pub const PROGRAM_ROWS: usize = 4;
/// Everything of the programs, the title's line too.
pub const PROGRAMS: [i32; 4] = [0, PROGRAMS_TITLE, CLIENT.0, program_y(PROGRAM_ROWS)];

const fn program_y(k: usize) -> i32 {
    PROGRAMS_TITLE + TITLE_HEIGHT + 2 + k as i32 * 28
}

/// The parts of the programs' row `k`.
pub const fn program_name(k: usize) -> [i32; 4] {
    [MARGIN, program_y(k), SOUND_SLIDER_X - 8, program_y(k) + 24]
}

pub const fn program_volume(k: usize) -> [i32; 4] {
    sound_slider(program_y(k))
}

pub const fn program_number(k: usize) -> [i32; 4] {
    sound_number(program_y(k))
}

pub const fn program_mute(k: usize) -> [i32; 4] {
    sound_mute(program_y(k))
}

/// "System sounds": a check box, and a button for sound `i` (of six, three
/// in a line).
pub const EVENTS_TITLE: i32 = 302;
pub const EVENTS: [i32; 4] = [MARGIN, EVENTS_TITLE + TITLE_HEIGHT, MARGIN + 240, EVENTS_TITLE + TITLE_HEIGHT + 24];

pub const fn try_event(i: usize) -> [i32; 4] {
    let (x, y) = (MARGIN + (i % 3) as i32 * 162, EVENTS[3] + 6 + (i / 3) as i32 * 36);
    [x, y, x + 150, y + 30]
}

/// The Display page: its title, the device's name, the size (a drop-down
/// list, and the room its control has with the list open), a message line,
/// Back ([`NET_BACK`]), and Apply or, for a size on trial, Keep and Go back.
pub const DISPLAY_PAGE_TITLE: i32 = 14;
pub const DISPLAY_DEVICE: [i32; 4] = [MARGIN, 44, CLIENT.0 - MARGIN, 44 + LINE];
pub const DISPLAY_SIZE: [i32; 4] = [MARGIN + 80, 80, MARGIN + 320, 104];
pub const DISPLAY_SIZE_OPEN: i32 = 260;
pub const DISPLAY_MESSAGE: [i32; 4] = [MARGIN, 120, CLIENT.0 - MARGIN, 120 + LINE];
pub const DISPLAY_APPLY: [i32; 4] = RESTORE;
pub const DISPLAY_UNDO: [i32; 4] = [RESTORE[0] - 162, RESTORE[1], RESTORE[0] - 12, RESTORE[3]];

/// "Game Mode" on the Display page: whether it is on, and the button of its
/// own page.
pub const DISPLAY_GAME_TITLE: i32 = 176;
pub const DISPLAY_GAME_TEXT: [i32; 4] = [MARGIN, DISPLAY_GAME_TITLE + TITLE_HEIGHT, CLIENT.0 - MARGIN - 162, DISPLAY_GAME_TITLE + TITLE_HEIGHT + LINE];
pub const GAME: [i32; 4] = [CLIENT.0 - MARGIN - 150, DISPLAY_GAME_TITLE + 8, CLIENT.0 - MARGIN, DISPLAY_GAME_TITLE + 38];

/// The Game Mode page: its title, the switch and what it does; the programs
/// decided on (a line about them, headings, a list) with a button that turns
/// the chosen one between Always and Never and one that takes it off the
/// list; the open programs (a drop-down list) and Add; Back ([`NET_BACK`])
/// with a message right of it.
pub const GAME_TITLE: i32 = 14;
pub const GAME_SWITCH: [i32; 4] = [MARGIN, 44, MARGIN + 240, 68];
pub const GAME_TEXT: [i32; 4] = [MARGIN, 72, CLIENT.0 - MARGIN, 72 + LINE];
pub const GAME_PROGRAMS_TITLE: i32 = 106;
pub const GAME_HINT: [i32; 4] = [MARGIN, 132, CLIENT.0 - MARGIN, 132 + LINE];
pub const GAME_HEADER: [i32; 4] = [MARGIN, 160, CLIENT.0 - MARGIN, 186];
/// A row of the list, and the list: seven rows and its border.
pub const GAME_ROW: i32 = 22;
const GAME_BORDER: i32 = 2;
pub const GAME_LIST: [i32; 4] = [MARGIN, GAME_HEADER[3], CLIENT.0 - MARGIN, GAME_HEADER[3] + 7 * GAME_ROW + 2 * GAME_BORDER];
pub const GAME_TURN: [i32; 4] = [MARGIN, GAME_LIST[3] + 10, MARGIN + 150, GAME_LIST[3] + 40];
pub const GAME_REMOVE: [i32; 4] = [GAME_TURN[2] + 12, GAME_TURN[1], GAME_TURN[2] + 162, GAME_TURN[3]];
pub const GAME_OPEN: [i32; 4] = [MARGIN + 110, GAME_TURN[3] + 15, GAME_ADD[0] - 12, GAME_TURN[3] + 39];
pub const GAME_OPEN_DROPPED: i32 = 180;
pub const GAME_ADD: [i32; 4] = [CLIENT.0 - MARGIN - 150, GAME_TURN[3] + 12, CLIENT.0 - MARGIN, GAME_TURN[3] + 42];
pub const GAME_MESSAGE: [i32; 4] = [NET_BACK[2] + 12, NET_BACK[1], CLIENT.0 - MARGIN, NET_BACK[3]];

/// Row `i` of the list while it is not scrolled (for the test scenes).
#[allow(dead_code)]
pub const fn game_row(i: usize) -> [i32; 4] {
    let y = GAME_LIST[1] + GAME_BORDER + i as i32 * GAME_ROW;
    [GAME_LIST[0] + GAME_BORDER, y, GAME_LIST[2] - GAME_BORDER, y + GAME_ROW]
}
