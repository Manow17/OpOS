//! The desktop's kernel half (win32k's role on Windows). So far: the
//! display device and its frame clock, and the raw input queue. Windows,
//! message queues and input routing come with the later pieces of Phase 5
//! (see docs/ROADMAP.md).

pub mod display;
pub mod input;
