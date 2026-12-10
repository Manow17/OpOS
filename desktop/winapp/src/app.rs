//! A program's state and its message loop.
//!
//! The state lives in one place that the window procedure takes while it
//! handles a message; a message sent back to the program while a handler
//! runs (Win32 calls send some) finds it taken and goes to DefWindowProc,
//! so nothing is handled twice at once (as in the desktop shell).

use crate::sys::*;
use alloc::boxed::Box;
use core::cell::UnsafeCell;

/// A program's state, `T`.
pub struct State<T>(UnsafeCell<Option<Box<T>>>);

// SAFETY: these programs have one thread.
unsafe impl<T> Sync for State<T> {}

impl<T> State<T> {
    pub const fn new() -> State<T> {
        State(UnsafeCell::new(None))
    }

    pub fn set(&self, v: T) {
        // SAFETY: one thread; nothing has the state while it is set.
        unsafe { *self.0.get() = Some(Box::new(v)) };
    }

    /// Runs `f` with the state, unless a handler further up the stack has
    /// it, or there is none yet (None).
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        // SAFETY: one thread; the state is taken out while it is used, so
        // there is never more than one reference to it.
        let mut s = unsafe { (*self.0.get()).take() }?;
        let r = f(&mut s);
        // SAFETY: as above.
        unsafe { *self.0.get() = Some(s) };
        Some(r)
    }
}

impl<T> Default for State<T> {
    fn default() -> Self {
        State::new()
    }
}

/// Registers window class `name` with procedure `proc_` (the arrow
/// cursor, the window colour behind it).
pub fn register(name: &str, proc_: WndProc) -> bool {
    let n = wide(name);
    // SAFETY: plain calls; a WNDCLASSW whose name lives through the call.
    unsafe {
        let c = WndClass {
            style: 0,
            wndproc: proc_,
            cls_extra: 0,
            wnd_extra: 0,
            instance: GetModuleHandleW(0),
            icon: 0,
            cursor: LoadCursorW(0, IDC_ARROW),
            background: (COLOR_WINDOW + 1) as usize,
            menu_name: 0,
            class_name: n.as_ptr(),
        };
        RegisterClassW(&c) != 0
    }
}

/// A top-level window of `class` titled `title` with `style` (its
/// children clipped) whose client area is `w` by `h`, where the system
/// puts new windows.
pub fn create_main(class: &str, title: &str, style: u32, w: i32, h: i32) -> usize {
    let mut r = [0, 0, w, h];
    let (c, t) = (wide(class), wide(title));
    // SAFETY: plain calls with valid strings and rectangle.
    unsafe {
        AdjustWindowRectEx(&mut r, style, 0, 0);
        CreateWindowExW(0, c.as_ptr(), t.as_ptr(), style | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, r[2] - r[0], r[3] - r[1], 0, 0, GetModuleHandleW(0), 0)
    }
}

/// A child control of class `class` with id `id`, text `text` and
/// `style` (WS_CHILD | WS_VISIBLE added), in the GUI font.
pub fn control(parent: usize, class: &str, text: &str, style: u32, ex: u32, id: usize, r: [i32; 4]) -> usize {
    let (c, t) = (wide(class), wide(text));
    // SAFETY: plain calls with valid strings.
    unsafe {
        let h = CreateWindowExW(ex, c.as_ptr(), t.as_ptr(), WS_CHILD | WS_VISIBLE | style, r[0], r[1], r[2] - r[0], r[3] - r[1], parent, id, GetModuleHandleW(0), 0);
        if h != 0 {
            SendMessageW(h, WM_SETFONT, crate::gdi::gui_font(), 0);
        }
        h
    }
}

/// Moves window `h` to `r` (parent coordinates).
pub fn place(h: usize, r: [i32; 4]) {
    // SAFETY: a plain call.
    unsafe { MoveWindow(h, r[0], r[1], r[2] - r[0], r[3] - r[1], 1) };
}

/// Sets window `h`'s text.
pub fn set_text(h: usize, text: &str) {
    let t = wide(text);
    // SAFETY: a terminated string.
    unsafe { SetWindowTextW(h, t.as_ptr()) };
}

/// Window `h`'s client size.
pub fn client_size(h: usize) -> (i32, i32) {
    let mut r = [0; 4];
    // SAFETY: a RECT.
    unsafe { GetClientRect(h, &mut r) };
    (r[2] - r[0], r[3] - r[1])
}

/// Runs the message loop until WM_QUIT; returns its code.
pub fn run_loop() -> u32 {
    let mut msg = Msg::default();
    // SAFETY: a MSG.
    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        // SAFETY: the message just taken.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    msg.wparam as u32
}

/// Paints window `h`: `f` gets the device context and the area to paint.
pub fn paint(h: usize, f: impl FnOnce(crate::gdi::Dc, [i32; 4])) {
    let mut ps = PaintStruct::default();
    // SAFETY: a PAINTSTRUCT.
    let hdc = unsafe { BeginPaint(h, &mut ps) };
    if hdc != 0 {
        f(crate::gdi::Dc(hdc), ps.rect);
    }
    // SAFETY: the PAINTSTRUCT BeginPaint filled.
    unsafe { EndPaint(h, &ps) };
}

/// Runs the message loop until WM_QUIT, with accelerator table `accel`
/// for window `h` (its WM_COMMANDs go to `h`); keys of messages `skip`
/// says yes to are not taken as accelerators (keys typed into an edit
/// box). Returns WM_QUIT's code.
pub fn run_loop_accel(h: usize, accel: usize, skip: impl Fn(&Msg) -> bool) -> u32 {
    let mut msg = Msg::default();
    // SAFETY: a MSG.
    while unsafe { GetMessageW(&mut msg, 0, 0, 0) } > 0 {
        // SAFETY: the message just taken.
        unsafe {
            if accel != 0 && !skip(&msg) && TranslateAcceleratorW(h, accel, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    msg.wparam as u32
}

/// An accelerator table of `(flags, key, command)` (FVIRTKEY added).
pub fn accelerators(keys: &[(u8, u16, u16)]) -> usize {
    let v: alloc::vec::Vec<Accel> = keys.iter().map(|&(f, k, c)| Accel { virt: f | FVIRTKEY, key: k, cmd: c }).collect();
    // SAFETY: the table lives through the call.
    unsafe { CreateAcceleratorTableW(v.as_ptr(), v.len() as i32) }
}

/// A menu bar of popups: each a title and its items (`(text, command)`,
/// command 0 a separator); 0 on failure.
pub fn menu_bar(popups: &[(&str, &[(&str, usize)])]) -> usize {
    // SAFETY: plain calls with terminated strings.
    unsafe {
        let bar = CreateMenu();
        if bar == 0 {
            return 0;
        }
        for (title, items) in popups {
            let p = CreatePopupMenu();
            for &(text, id) in items.iter() {
                if id == 0 {
                    AppendMenuW(p, MF_SEPARATOR, 0, core::ptr::null());
                } else {
                    let t = wide(text);
                    AppendMenuW(p, MF_STRING, id, t.as_ptr());
                }
            }
            let t = wide(title);
            AppendMenuW(bar, MF_POPUP, p, t.as_ptr());
        }
        bar
    }
}
