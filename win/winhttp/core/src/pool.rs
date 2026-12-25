//! Work on a thread of the pool. The DLL stays loaded until the work is
//! done, also when the program frees it as soon as it was told the end.

/// The work: its instance, and what was given along.
pub type Work = extern "system" fn(instance: usize, context: usize);

/// TP_CALLBACK_ENVIRON, version 3.
#[repr(C)]
struct Environment {
    version: u32,
    pool: usize,
    group: usize,
    cancel: usize,
    /// The DLL the work is in.
    library: usize,
    activation: usize,
    finish: usize,
    flags: u32,
    priority: u32,
    size: u32,
}

/// TP_CALLBACK_PRIORITY_NORMAL.
const NORMAL: u32 = 1;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn TrySubmitThreadpoolCallback(work: Work, context: usize, environment: *const Environment) -> i32;
    fn CallbackMayRunLong(instance: usize) -> i32;
}

unsafe extern "C" {
    /// The start of the DLL this is linked into: its module handle.
    static __ImageBase: u8;
}

/// Runs `work` on a thread of the pool; false if there is none.
pub fn submit(work: Work, context: usize) -> bool {
    let library = &raw const __ImageBase as usize;
    let environment = Environment { version: 3, pool: 0, group: 0, cancel: 0, library, activation: 0, finish: 0, flags: 0, priority: NORMAL, size: size_of::<Environment>() as u32 };
    // SAFETY: the pool copies the environment; the work is in this DLL.
    unsafe { TrySubmitThreadpoolCallback(work, context, &environment) != 0 }
}

/// The work of this instance will wait, for a server for example.
pub fn will_wait(instance: usize) {
    // SAFETY: the pool's word about the call that is running.
    unsafe { CallbackMayRunLong(instance) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Sender, channel};
    use std::time::Duration;

    extern "system" fn say(instance: usize, context: usize) {
        will_wait(instance);
        // SAFETY: from the test below.
        let to = unsafe { Box::from_raw(context as *mut Sender<u32>) };
        to.send(7).unwrap();
    }

    #[test]
    fn work_is_done() {
        let (to, from) = channel();
        assert!(submit(say, Box::into_raw(Box::new(to)) as usize));
        assert_eq!(from.recv_timeout(Duration::from_secs(10)), Ok(7));
    }
}
