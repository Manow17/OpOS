//! Alt+Enter: DXGI watches the messages of the windows it has chains for and
//! turns full screen on and off, unless the program told it not to.

use crate::screen::Screen;
use crate::sys::{self, *};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use opos_d3d_abi::dxgi::{DXGI_MWA_NO_ALT_ENTER, DXGI_MWA_NO_WINDOW_CHANGES};
use opos_d3d_common::Lock;

/// What a factory was told about windows.
#[derive(Default)]
pub struct Windows(Lock<Vec<(usize, u32)>>);

impl Windows {
    /// The newest word counts; no window: all are forgotten.
    pub fn associate(&self, window: usize, flags: u32) {
        let mut all = self.0.lock();
        all.retain(|&(w, _)| w != window && window != 0);
        if window != 0 && flags != 0 {
            all.push((window, flags));
        }
    }

    fn flags(&self, window: usize) -> u32 {
        self.0.lock().iter().find(|w| w.0 == window).map_or(0, |w| w.1)
    }
}

/// The hook of a thread with windows that have chains.
struct Thread {
    id: u32,
    hook: usize,
    windows: Vec<(Weak<Screen>, Arc<Windows>)>,
}

static THREADS: Lock<Vec<Thread>> = Lock::new(Vec::new());

/// Watches a chain's window until [`forget`].
pub fn watch(screen: &Arc<Screen>, windows: &Arc<Windows>) {
    const WH_GETMESSAGE: i32 = 3;
    let Some(id) = sys::thread_of(screen.window) else { return };
    let entry = (Arc::downgrade(screen), windows.clone());
    let mut threads = THREADS.lock();
    if let Some(thread) = threads.iter_mut().find(|t| t.id == id) {
        return thread.windows.push(entry);
    }
    // SAFETY: `message` is a hook of this kind; one of a thread of this
    // process needs no module.
    let hook = unsafe { SetWindowsHookExW(WH_GETMESSAGE, message, 0, id) };
    threads.push(Thread { id, hook, windows: alloc::vec![entry] });
}

/// The chain goes; with a thread's last one its hook does.
pub fn forget(screen: &Arc<Screen>) {
    let mut threads = THREADS.lock();
    for thread in &mut *threads {
        thread.windows.retain(|(s, _)| s.as_ptr() != Arc::as_ptr(screen) && s.strong_count() > 0);
    }
    threads.retain(|thread| {
        if thread.windows.is_empty() {
            // SAFETY: ours; a thread that ended took it along.
            unsafe { UnhookWindowsHookEx(thread.hook) };
        }
        !thread.windows.is_empty()
    });
}

/// The chain of a window that Alt+Enter is for.
fn asked_for(window: usize) -> Option<Arc<Screen>> {
    let threads = THREADS.lock();
    let all = threads.iter().filter(|t| t.id == sys::GetCurrentThreadId()).flat_map(|t| &t.windows);
    let quiet = DXGI_MWA_NO_WINDOW_CHANGES | DXGI_MWA_NO_ALT_ENTER;
    all.filter(|(_, windows)| windows.flags(window) & quiet == 0).filter_map(|(screen, _)| screen.upgrade()).find(|s| s.window == window)
}

unsafe extern "system" fn message(code: i32, how: usize, message: isize) -> isize {
    const REMOVED: usize = 1;
    const WM_NULL: u32 = 0;
    const WM_SYSKEYDOWN: u32 = 0x104;
    const VK_RETURN: usize = 0xD;
    const HELD_BEFORE: isize = 1 << 30;
    if code >= 0 && how == REMOVED {
        // SAFETY: a hook of this kind gets a message.
        let message = unsafe { &mut *(message as *mut Message) };
        if message.message == WM_SYSKEYDOWN && message.wparam == VK_RETURN && message.lparam & HELD_BEFORE == 0 {
            if let Some(screen) = asked_for(message.window) {
                message.message = WM_NULL;
                screen.toggle();
            }
        }
    }
    // SAFETY: what we were given goes on.
    unsafe { CallNextHookEx(0, code, how, message) }
}
