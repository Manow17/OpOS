//! Self-tests of windows' chains (Phase 8 piece 15).
//!
//! * `turns.rs`: whose picture shows and which are free again, with a clock
//!   made up by the test: `interval`, presents that are not ready, what
//!   changed, and random presents against a model.
//! * `live.rs`: chains of real windows, over fences and memory made here:
//!   presents without a compositor, a fifth that waits, a new chain in the
//!   old one's place, a compositor that holds pictures and dies, windows and
//!   devices that go, and all of it at once.
//! * `hostile.rs`: numbers no program should pass.
//! * `scan.rs`: pictures the screen shows itself, on the machine's own and on
//!   a made-up one that flips.
//! * `places.rs`: where the pictures of windows inside others go.
//! * `rig.rs`: a program that never runs, with a device and windows.

mod hostile;
mod live;
mod places;
pub(super) mod rig;
mod scan;
mod turns;

use super::{TestResult, Tests};

macro_rules! check {
    ($cond:expr) => {
        if !$cond {
            return Err(alloc::format!("check failed: {}", stringify!($cond)));
        }
    };
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(alloc::format!($($msg)+));
        }
    };
}
use check;

pub const TESTS: Tests = &[
    ("chain_turns_by_interval", turns::by_interval),
    ("chain_turns_in_order", turns::in_order),
    ("chain_what_changed", turns::what_changed),
    ("chain_turns_like_a_model", turns::like_a_model),
    ("chain_without_a_compositor", live::without_a_compositor),
    ("chain_fifth_present_waits", live::fifth_present_waits),
    ("chain_new_one_takes_the_place", live::new_one_takes_the_place),
    ("chain_compositor_holds", live::compositor_holds),
    ("chain_scene_tells", live::scene_tells),
    ("chain_ends", live::ends),
    ("chain_all_at_once", live::all_at_once),
    ("chain_goes_to_the_screen", scan::copied),
    ("chain_is_flipped_to", scan::flipped),
    ("chain_places_of_children", places::of_children),
    ("chain_places_in_pieces", places::in_pieces),
    ("chain_hostile_numbers", hostile::numbers),
    ("chain_calls_of_others", hostile::calls_of_others),
];
