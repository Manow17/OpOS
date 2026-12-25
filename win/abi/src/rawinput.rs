//! Raw input, the clipped cursor and the cursor each thread shows:
//! NtUserInput's operations after `user::IN_PASS_DOWN`. The kernel's side
//! is kernel/src/gui/rawinput.rs and router.rs, user32's
//! win/user32/src/rawinput.rs and input.rs.
//!
//! Structures that Windows defines (RAWINPUTDEVICE, RAWINPUT) cross the
//! system call in Windows's own x64 layout.

/// ClipCursor: the cursor stays inside the RECT at `a` (0: no clip) until
/// another thread comes to the front.
pub const IN_SET_CLIP: u32 = 16;
/// GetClipCursor: the clip rectangle to the RECT at `a` (the screen when
/// the cursor is free); out 1 if the cursor is clipped.
pub const IN_GET_CLIP: u32 = 17;
/// ShowCursor: adds `a` (as i32) to the thread's show count; out: the new
/// count (as i32). The cursor shows while the count of the thread it is
/// over is not negative.
pub const IN_SHOW_CURSOR: u32 = 18;
/// GetCursorInfo: out = the cursor's shape as it is shown now, whichever
/// thread chose it, | CURSOR_SHOWING << 32 (0: it is hidden).
pub const IN_CURSOR_INFO: u32 = 19;
/// RegisterRawInputDevices: `b` RAWINPUTDEVICEs at `a`, all or none. The
/// windows are checked here, the rest by user32.
pub const IN_RAW_REGISTER: u32 = 20;
/// GetRegisteredRawInputDevices: the process's registrations (by page and
/// usage), at most `b` to the RAWINPUTDEVICEs at `a`; out: how many there
/// are.
pub const IN_RAW_REGISTERED: u32 = 21;
/// The mice and keyboards there are: at most `b` to the [`RawDevice`]s
/// at `a`; out: how many there are.
pub const IN_RAW_DEVICES: u32 = 22;
/// GetRawInputData(RID_INPUT): the RAWINPUT of WM_INPUT's lParam `a` to
/// the [`RAW_MAX`] bytes at `b`; out: its size. ERROR_INVALID_HANDLE but
/// for the last message the thread took.
pub const IN_RAW_DATA: u32 = 23;
/// GetRawInputBuffer: takes the thread's waiting raw input off its queue,
/// as many whole RAWINPUTs as fit in the `b` bytes at `a`; out: how many.
/// With `a` 0 nothing is taken; out: the first one's size (0: none).
pub const IN_RAW_BUFFER: u32 = 24;

/// A program's own cursor: keeps the [`CursorImage`] at `a`; out: the
/// shape SetCursor takes for it ([`OWN_CURSOR`] and up).
pub const IN_ADD_CURSOR: u32 = 25;
/// Forgets the caller's shape `a`.
pub const IN_REMOVE_CURSOR: u32 = 26;
/// Any program's cursor of shape `a`: its size and hot spot to the
/// [`CursorImage`] at `b`, and its pixels to that one's `pixels` if there
/// is room for `c` of them; out: how many there are.
pub const IN_READ_CURSOR: u32 = 27;

/// The first shape that is a program's own cursor.
pub const OWN_CURSOR: u32 = 0x1_0000;
/// The widest and highest such a cursor may be.
pub const CURSOR_SIDE: u32 = 256;

/// A cursor's picture.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CursorImage {
    pub width: u32,
    pub height: u32,
    pub hot_x: u32,
    pub hot_y: u32,
    /// Where the pixels are: premultiplied BGRA, rows from the top.
    pub pixels: u64,
}

/// [`IN_CURSOR_INFO`]: the cursor is not hidden.
pub const CURSOR_SHOWING: u64 = 1;

/// RAWINPUTDEVICE.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RawRegistration {
    pub page: u16,
    pub usage: u16,
    /// `RIDEV_*`.
    pub flags: u32,
    /// The window WM_INPUT goes to (0: the focus window).
    pub target: u64,
}

pub const PAGE_GENERIC: u16 = 1;
pub const USAGE_MOUSE: u16 = 2;
pub const USAGE_KEYBOARD: u16 = 6;

pub const RIDEV_REMOVE: u32 = 0x1;
pub const RIDEV_EXCLUDE: u32 = 0x10;
pub const RIDEV_PAGEONLY: u32 = 0x20;
pub const RIDEV_NOLEGACY: u32 = 0x30;
pub const RIDEV_INPUTSINK: u32 = 0x100;
/// The mouse: a click does not activate another window. (The same bit is
/// RIDEV_NOHOTKEYS for the keyboard: programs' hot keys do not fire.)
pub const RIDEV_CAPTUREMOUSE: u32 = 0x200;
pub const RIDEV_NOHOTKEYS: u32 = 0x200;
pub const RIDEV_APPKEYS: u32 = 0x400;
pub const RIDEV_EXINPUTSINK: u32 = 0x1000;
pub const RIDEV_DEVNOTIFY: u32 = 0x2000;

pub const WM_INPUT_DEVICE_CHANGE: u32 = 0x00FE;
pub const WM_INPUT: u32 = 0x00FF;
/// WM_INPUT_DEVICE_CHANGE's wParam.
pub const GIDC_ARRIVAL: u64 = 1;
pub const GIDC_REMOVAL: u64 = 2;
/// WM_INPUT's wParam: for the program in front, or for a sink.
pub const RIM_INPUT: u64 = 0;
pub const RIM_INPUTSINK: u64 = 1;

/// RAWINPUTHEADER's size, and a mouse's and a keyboard's whole RAWINPUT.
pub const RAW_HEADER: usize = 24;
pub const RAW_MOUSE: usize = 48;
pub const RAW_KEYBOARD: usize = 40;
pub const RAW_MAX: usize = 48;

/// [`RawDevice::kind`]: RIM_TYPEMOUSE, RIM_TYPEKEYBOARD.
pub const TYPE_MOUSE: u32 = 0;
pub const TYPE_KEYBOARD: u32 = 1;

/// A mouse or a keyboard, as raw input lists it.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RawDevice {
    /// Its hDevice: never 0 (that is SendInput's), never used again.
    pub handle: u32,
    pub kind: u32,
    /// `gui::DEVICE_PS2` or `gui::DEVICE_USB`.
    pub bus: u32,
    /// USB: the ids of the device and the interface's number.
    pub vendor: u16,
    pub product: u16,
    pub interface: u16,
    /// A mouse's buttons.
    pub buttons: u16,
    /// A mouse with a horizontal wheel: 1.
    pub hwheel: u32,
}
