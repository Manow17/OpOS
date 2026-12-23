//! Where the volume panel's fixed parts are (panel coordinates: x0, y0,
//! x1, y1). The compositor's sound scene includes this file too, to know
//! where to click.

pub const WIDTH: i32 = 340;
pub const MARGIN: i32 = 16;
/// Where the master's row starts, and how high it is.
pub const TOP: i32 = 54;
pub const MASTER_ROW: i32 = 40;
pub const SLIDER_HEIGHT: i32 = 24;
/// The room of a percentage, right of the sliders.
pub const NUMBER: i32 = 34;
/// A line of the open output list.
pub const LINE: i32 = 34;

pub const SETTINGS: [i32; 4] = [WIDTH - MARGIN - 66, 16, WIDTH - MARGIN, 42];
pub const MUTE: [i32; 4] = [MARGIN, TOP + 2, MARGIN + 36, TOP + 38];
pub const MASTER: [i32; 4] = [MARGIN + 48, TOP + (MASTER_ROW - SLIDER_HEIGHT) / 2, WIDTH - MARGIN - NUMBER, TOP + (MASTER_ROW + SLIDER_HEIGHT) / 2];
/// The output's card, which opens the list under it.
pub const OUTPUTS: [i32; 4] = [MARGIN, TOP + MASTER_ROW + 10, WIDTH - MARGIN, TOP + MASTER_ROW + 50];
