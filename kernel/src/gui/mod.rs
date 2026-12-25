//! The desktop's kernel half (win32k's role on Windows): the display
//! device and its frame clock, the raw input queue, and the window
//! manager (windows, classes, atoms and message queues), surfaces and
//! the raw input thread that routes input to the windows. The rest comes
//! with the later pieces of Phase 5 (see docs/ROADMAP.md).

pub mod atom;
pub mod clipboard;
pub mod cursors;
pub mod display;
pub mod gamemode;
pub mod input;
pub mod paint;
pub mod queue;
pub mod rawinput;
pub mod resize;
pub mod router;
pub mod screen;
pub mod wm;

/// Called as user thread `t` ends: its windows go, and messages sent to it
/// are answered with 0. A thread without a queue may still have had the
/// clipboard open, or been rendering a format: no more.
pub fn thread_ending(t: &crate::sched::Thread) {
    let Some(u) = t.user.as_ref() else { return };
    if let Some(q) = u.queue.get() {
        wm::thread_ending(t.id);
        queue::thread_ending(q);
    } else {
        wm::WM.lock().clip.thread_gone(t.id);
    }
}
