//! Threads for translating and compiling.

use alloc::boxed::Box;

/// Threads for translating and compiling, below the program's own.
#[derive(Default)]
pub struct Workers {
    _list: (),
}

impl Workers {
    /// (Until piece 12 on the caller's thread.)
    pub fn run(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}
