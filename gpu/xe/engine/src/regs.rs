//! Xe-LP's registers, each with its place in Intel's Tiger Lake manual:
//! `2c-1 p.671` is page 671 of volume 2c, part 1, as printed there. What the
//! driver needs and no manual says stands at the end.

/// Sets or clears bits of a register whose upper half says which of the
/// lower half's bits a write changes.
pub const fn set(bits: u32) -> u32 {
    bits << 16 | bits
}
pub const fn clear(bits: u32) -> u32 {
    bits << 16
}

/// Where the global table begins, behind the registers (vol 13, "GTTMMADR").
pub const GLOBAL_TABLE: u32 = 0x80_0000;
/// Its entries: 4 GiB of pages (vol 6 p.24).
pub const GLOBAL_PAGES: u32 = 1 << 20;

// ------------------------------------------------------ power and reset --

/// Wake requests and their answers (vol 13 "Force Wake and Steering Table").
pub const WAKE_COMMON: u32 = 0xA188;
pub const WAKE_COMMON_ACK: u32 = 0x13_0044;
pub const WAKE_RENDER: u32 = 0xA278;
pub const WAKE_RENDER_ACK: u32 = 0x0D84; // 2c-1 p.671
/// The kernel's bit of the sixteen that may ask.
pub const WAKE_KERNEL: u32 = 1;

/// Resets by engine (2c-1 p.1027); a bit reads as 1 until its reset is over.
pub const RESET: u32 = 0x941C;
pub const RESET_RENDER: u32 = 1 << 1;
pub const RESET_COPY: u32 = 1 << 2;

// --------------------------------------------------------------- figures --

/// The timestamps' clock (2c-1 p.243).
pub const CONFIG0: u32 = 0x0D00;
/// Units: one bit for two of a half's (2c-2 p.81; 1: off), for each half of
/// a slice (2c-2 p.97; 1: on), for each slice (2c-2 p.98).
pub const UNITS_OFF: u32 = 0x9134;
pub const HALVES_ON: u32 = 0x913C;
pub const SLICES_ON: u32 = 0x9138;

/// How long the engines' parts of a context are (2c-1 p.252, 142).
pub const RENDER_SIZE: u32 = 0x21A8;
pub const COPY_SIZE: u32 = 0x2_21A8;

// ---------------------------------------------------------- memory kinds --

/// What the page tables' three kind bits mean (2c-2 p.645), 8 registers.
pub const PAGE_KINDS: u32 = 0x4800;
/// The 64 kinds: their last-level cache half (vol 6 p.20), and the L3 half,
/// two to a register (2c-1 p.1287).
pub const KINDS_GLOBAL: u32 = 0x4000;
pub const KINDS_L3: u32 = 0xB020;
/// The L3's split (2c-1 p.1265, 2c-2 p.1323).
pub const L3_SPLIT: u32 = 0xB134;
pub const L3_TILES: u32 = 0xB138;

// --------------------------------------------------------- address caches --

/// The global table's (2c-1 p.1013).
pub const GLOBAL_FLUSH: u32 = 0x10_1008;
/// The engines' (2c-2 p.1332, 1331, 1334): bit 0 stays 1 until it is done.
pub const DROP_RENDER: u32 = 0xCED8;
pub const DROP_COPY: u32 = 0xCEE4;
pub const DROP_COUNTERS: u32 = 0xCEEC;
/// Where an address was that had no page (2c-1 p.906): bits 47:44, and
/// whether the report is valid.
pub const FAULT_HIGH: u32 = 0xCEBC;
pub const FAULT_VALID: u32 = 1 << 5;

// ------------------------------------------------------------ interrupts --

/// The first register to look at (2c-1 p.1039).
pub const MASTER: u32 = 0x19_0010;
pub const MASTER_ON: u32 = 1 << 31;
pub const MASTER_ENGINES: u32 = 1;
/// Which engine (2c-1 p.1088); written back to clear.
pub const ENGINES: u32 = 0x19_0018;
pub const ENGINES_RENDER: u32 = 1 << 0;
pub const ENGINES_COPY: u32 = 1 << 15;
/// Asks for one engine's events (2c-1 p.1092) and gives them (2c-1 p.1091).
pub const SELECTOR: u32 = 0x19_0070;
pub const IDENTITY: u32 = 0x19_0060;
pub const IDENTITY_VALID: u32 = 1 << 31;
/// Events let through, the render engine's in the upper half and the copy
/// engine's in the lower (2c-1 p.1077); and held back, each engine's in the
/// upper half of its own (2c-1 p.1079).
pub const EVENTS_ON: u32 = 0x19_0030;
pub const EVENTS_OFF_RENDER: u32 = 0x19_0090;
pub const EVENTS_OFF_COPY: u32 = 0x19_00A0;

/// An engine's events (vol 13 "Interrupts"; 2d "Interrupt Vector").
pub const EVENT_JOB: u32 = 1 << 0;
pub const EVENT_ERROR: u32 = 1 << 3;
pub const EVENT_FAULT: u32 = 1 << 7;
pub const EVENT_SWITCH: u32 = 1 << 8;
pub const EVENT_CATASTROPHE: u32 = 1 << 15;
/// Those after which an engine stands still.
pub const EVENT_FAULTS: u32 = EVENT_FAULT | EVENT_ERROR | EVENT_CATASTROPHE;
pub const EVENTS: u32 = EVENT_JOB | EVENT_ERROR | EVENT_FAULT | EVENT_SWITCH | EVENT_CATASTROPHE;

// ------------------------------------------------- of each engine, by base

pub const RENDER: u32 = 0x2000;
pub const COPY: u32 = 0x2_2000;

/// The page of an engine's own reports (2c-1 p.1195), and which events are
/// reported there (2c-1 p.1193; 1: not).
pub const REPORTS: u32 = 0x80;
pub const REPORTS_OFF: u32 = 0x98;
/// Bit 8 stops the rings, bit 9 says that they stand (2c-2 p.123).
pub const MODE: u32 = 0x9C;
pub const MODE_STOP: u32 = 1 << 8;
pub const MODE_IDLE: u32 = 1 << 9;
/// Events held back at the engine (vol 8 "Power Context").
pub const EVENTS_OFF: u32 = 0xA8;
/// Errors, and which are held back; its upper bits must be 1 (2c-1 p.837,
/// 840).
pub const ERRORS: u32 = 0xB0;
pub const ERRORS_OFF: u32 = 0xB4;
/// Asks an engine to be ready for a reset (2c-2 p.1112).
pub const RESET_READY: u32 = 0xD0;
pub const RESET_READY_ASK: u32 = 1 << 0;
pub const RESET_READY_YES: u32 = 1 << 1;
/// Which reasons to change contexts are told, one bit each (2c-1 p.259;
/// 1: not). Bit 7: the engine has run out of contexts.
pub const SWITCHES_OFF: u32 = 0x218;
pub const SWITCH_IDLE: u32 = 1 << 7;
/// What the engine runs (2c-1 p.892).
pub const LIST_STATUS: u32 = 0x234;
pub const LIST_CONTEXT: u32 = 0x238;
/// A context runs; one or more are left or on their way.
pub const LIST_ACTIVE: u32 = 1 << 7;
pub const LIST_LEFT: u32 = 1 << 3;
/// Bit 3: submission by lists, not by the engine's own ring; bit 10: no
/// reading ahead (2c-1 p.1034).
pub const SUBMISSION: u32 = 0x29C;
pub const SUBMISSION_LISTS: u32 = 1 << 3;
pub const SUBMISSION_NO_PREFETCH: u32 = 1 << 10;
/// The next list, 8 descriptors of 64 bits (2c-1 p.896), and its start
/// (2c-1 p.889).
pub const LIST: u32 = 0x510;
pub const LIST_LENGTH: usize = 8;
pub const LIST_CONTROL: u32 = 0x550;
pub const LIST_LOAD: u32 = 1;

// ------------------------------------------------- no public source yet --
//
// To be settled on a chip (piece 27); until then the most careful choice that
// the manuals support:
//
// * The register below.
// * 20E4h[2:1], how finely the engine interrupts groups of threads (vol 9
//   p.13): no manual gives the values. It is never written and stays as a
//   reset leaves it. Vol 14 (H p.24, U p.58) asks for it when power comes
//   back, which never goes. If a reset leaves it at "inside a thread", an
//   area to save threads in is needed.
// * The bit of CTXT_SR_CTL that keeps an engine from loading a new context's
//   part of its own (vol 8 p.6 names it, not its place): bit 0, by its
//   namesake in MI_SET_CONTEXT (vol 2a p.1048). Only the driver's first
//   context of each engine needs it (`context.rs`), and the part it guards is
//   zeros, which are MI_NOOPs (vol 2a p.1025), should it be another.

/// A fault's address, bits 43:12. The manual describes only `FAULT_HIGH`, as
/// the second of a pair; this is the first, by that name's sense. A wrong
/// guess gives a wrong address in a report and nothing worse.
pub const FAULT_LOW: u32 = 0xCEB8;
