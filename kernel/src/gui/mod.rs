//! The desktop's kernel half (win32k's role on Windows): the display
//! device and its frame clock, the raw input queue, and the window
//! manager (windows, classes, atoms and message queues). Surfaces, input
//! routing and the rest come with the later pieces of Phase 5 (see
//! docs/ROADMAP.md).

pub mod atom;
pub mod display;
pub mod input;
pub mod queue;
pub mod wm;

/// Called as user thread `t` ends: its windows go, and messages sent to it
/// are answered with 0.
pub fn thread_ending(t: &crate::sched::Thread) {
    let Some(u) = t.user.as_ref() else { return };
    let q = u.queue.lock().take();
    if let Some(q) = q {
        wm::thread_ending(t.id);
        queue::thread_ending(&q);
    }
}
