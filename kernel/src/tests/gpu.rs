//! Self-tests of the GPU in the kernel (Phase 8, piece 2).
//!
//! Most of them do not know which engine they run over: they take a
//! [`Rig`], an adapter with a table of programs in its engine's own
//! [`Commands`]. Here that is the test engine; `EVERY_ENGINE` runs over any
//! other with a table of its own (Xe-LP's: piece 20).
//!
//! Processes that never run lend their handle tables, and the tests make
//! their calls ([`rig::Program`]). What a program itself can do wrong is
//! w32gpu.exe's (win/samples), which `calls.rs` runs.

mod calls;
mod fences;
mod jobs;
mod memory;
mod pace;
mod recovery;
pub mod rig;

use super::{TestResult, Tests};
use crate::gpu::{abi, test};
use crate::mm::PAGE_SIZE;
use alloc::vec::Vec;
use rig::Rig;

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

/// An engine's programs, each appended to `p`. Words of memory are 64 bits
/// and aligned.
pub trait Commands: Sync {
    /// The kind of its adapter (`KIND_*`).
    fn kind(&self) -> u32;
    /// Puts `value` into the word at `to`.
    fn write(&self, p: &mut Vec<u32>, to: u64, value: u64);
    /// Copies the word at `from` to `to`, after all that came before.
    fn copy(&self, p: &mut Vec<u32>, to: u64, from: u64);
    /// Goes on once the word at `at` is at least `value`; both are below 2^31.
    fn wait(&self, p: &mut Vec<u32>, at: u64, value: u64);
    /// Never ends. The command itself lies at `here`.
    fn hang(&self, p: &mut Vec<u32>, here: u64);
    fn end(&self, p: &mut Vec<u32>);
    /// Whether another device's job may go by while one waits for memory.
    fn lets_by(&self) -> bool {
        false
    }
    /// The bits of a fault's address that the engine tells: its page.
    fn fault_bits(&self) -> u64 {
        !(PAGE_SIZE - 1)
    }
}

/// A test over any engine.
#[allow(dead_code)] // Xe-LP's tests (piece 20)
pub type OverEngine = fn(&Rig) -> TestResult;

#[allow(dead_code)] // as above
pub const EVERY_ENGINE: &[(&str, OverEngine)] = &[
    ("jobs_in_order", jobs::in_order),
    ("jobs_of_nothing", jobs::of_nothing),
    ("jobs_in_turns", jobs::in_turns),
    ("random_graphs", jobs::random_graphs),
    ("a_job_behind_long_ones", jobs::behind_long_ones),
    ("killed_in_each_state", recovery::killed_in_each_state),
    ("fault_loses_one_device", recovery::fault_loses_one_device),
    ("hang_loses_one_device", recovery::hang_loses_one_device),
    ("three_resets", recovery::three_resets),
    ("short_of_memory", recovery::short_of_memory),
    ("memory_let_go", memory::let_go),
    ("memory_closed_under_a_job", memory::closed_under_a_job),
];

macro_rules! over_the_test_engine {
    ($test:path) => {
        || $test(&Rig::new(&TestCommands)?)
    };
}

pub const TESTS: Tests = &[
    ("gpu_fence_calls_each_waiter_once", fences::calls_each_waiter_once),
    ("gpu_fence_waits", fences::waits),
    ("gpu_events_without_end", fences::events_without_end),
    ("gpu_software_adapter", memory::software_adapter),
    ("gpu_jobs_in_order", over_the_test_engine!(jobs::in_order)),
    ("gpu_jobs_of_nothing", over_the_test_engine!(jobs::of_nothing)),
    ("gpu_jobs_in_turns", over_the_test_engine!(jobs::in_turns)),
    ("gpu_random_graphs", over_the_test_engine!(jobs::random_graphs)),
    ("gpu_a_job_behind_long_ones", over_the_test_engine!(jobs::behind_long_ones)),
    ("gpu_higher_goes_first", over_the_test_engine!(pace::higher_goes_first)),
    ("gpu_desktop_is_not_held", over_the_test_engine!(pace::desktop_is_not_held)),
    ("gpu_waits_without_work", over_the_test_engine!(pace::waits_without_work)),
    ("gpu_starves_nobody", over_the_test_engine!(pace::starves_nobody)),
    ("gpu_many_queues_help_nobody", over_the_test_engine!(pace::many_help_nobody)),
    ("gpu_many_held_cost_little", over_the_test_engine!(pace::many_cost_little)),
    ("gpu_standings_change", over_the_test_engine!(pace::changes)),
    ("gpu_memory_let_go", over_the_test_engine!(memory::let_go)),
    ("gpu_memory_closed_under_a_job", over_the_test_engine!(memory::closed_under_a_job)),
    ("gpu_addresses_like_a_model", memory::like_a_model),
    ("gpu_memory_without_end", memory::without_end),
    ("gpu_bindings_without_end", memory::bindings_without_end),
    ("gpu_killed_in_each_state", over_the_test_engine!(recovery::killed_in_each_state)),
    ("gpu_fault_loses_one_device", over_the_test_engine!(recovery::fault_loses_one_device)),
    ("gpu_hang_loses_one_device", over_the_test_engine!(recovery::hang_loses_one_device)),
    ("gpu_three_resets", over_the_test_engine!(recovery::three_resets)),
    ("gpu_short_of_memory", over_the_test_engine!(recovery::short_of_memory)),
    ("gpu_fault_behind_a_hang", recovery::fault_behind_a_hang),
    ("gpu_fault_of_the_gone", recovery::fault_of_the_gone),
    ("gpu_time_of_each", recovery::time_of_each),
    ("gpu_engine_that_stops", recovery::engine_that_stops),
    ("gpu_adapter_given_up", recovery::adapter_given_up),
    ("gpu_pages_not_let_go", recovery::pages_not_let_go),
    ("gpu_codes_from_user_mode", calls::codes),
    ("gpu_calls_that_race", calls::races),
    ("gpu_programs_killed", calls::killed),
    ("gpu_random_calls", calls::random),
];

/// The test engine's programs (`gpu/test.rs`).
pub struct TestCommands;

fn command(p: &mut Vec<u32>, words: [u64; 4]) {
    p.extend(words.iter().flat_map(|w| [*w as u32, (w >> 32) as u32]));
}

impl Commands for TestCommands {
    fn kind(&self) -> u32 {
        abi::KIND_TEST
    }

    fn write(&self, p: &mut Vec<u32>, to: u64, value: u64) {
        command(p, [test::WRITE, to, value, 0]);
    }

    fn copy(&self, p: &mut Vec<u32>, to: u64, from: u64) {
        command(p, [test::COPY, to, from, 8]);
    }

    fn wait(&self, p: &mut Vec<u32>, at: u64, value: u64) {
        command(p, [test::WAIT, at, value, 0]);
    }

    fn hang(&self, p: &mut Vec<u32>, _here: u64) {
        command(p, [test::HANG, 0, 0, 0]);
    }

    fn end(&self, p: &mut Vec<u32>) {
        command(p, [test::END, 0, 0, 0]);
    }
}
