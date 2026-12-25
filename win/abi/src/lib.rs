//! Interfaces shared by the OpOS kernel and its Windows system DLLs.
//!
//! * [`sys`]: kernel service numbers and argument conventions (see
//!   [`sys::ARGS_IN_BLOCK`]). Every service returns an NTSTATUS. Argument
//!   lists are those of the NT function of the same name unless the doc
//!   comment says otherwise (`Op*` services are OpOS's own).
//! * [`teb`], [`peb`], [`params`], [`context`], [`exception`]: byte offsets
//!   of the Windows x64 structures that programs, CRTs and OpOS's DLLs read.
//!   They match Windows exactly.
//! * [`console`]: the console IOCTLs between kernel32 and the kernel.
//! * [`dll`]: preferred bases of the system DLLs.
//! * [`gui`]: the desktop's services (numbered from 0x1000, called through
//!   win32u.dll) and their structures.
//! * [`frame`]: window frames' widths and caption buttons, shared by
//!   user32 and the compositor.
//! * [`theme`]: the dark glass theme's colours, sizes and animations.
//! * [`snap`]: snap tiling's zones and keys, shared by user32's move loop
//!   and the desktop shell.
//! * [`find`]: WIN32_FIND_DATAW, filled by kernel32 and read by comdlg32
//!   and OpOS's programs.
//! * [`afd`]: sockets: the AFD control codes between ws2_32 and the
//!   kernel, and the table of their statuses' Winsock errors.
//! * [`audio`]: the audio devices' control codes between the kernel, the
//!   mixer and the audio DLLs.
//! * [`pads`]: game controllers' control codes.
//! * [`gpu`]: the GPU device's control codes between the kernel, the
//!   graphics layer and the compositor.
//! * [`plain`]: these devices' structures as the bytes that cross.
//! * [`rawinput`]: raw input, the clipped cursor and each thread's own.

#![no_std]

pub mod afd;
pub mod audio;
pub mod find;
pub mod frame;
pub mod gpu;
pub mod pads;
pub mod plain;
pub mod rawinput;
pub mod snap;
pub mod sounds;
pub mod theme;
/// The desktop's kernel services, numbered from [`gui::BASE`] in a table of
/// their own (Windows numbers win32k's services from 0x1000 the same way).
/// Only win32u.dll calls them, with the argument-block convention
/// ([`sys::ARGS_IN_BLOCK`]).
pub mod kbd;

pub mod gui {
    pub const BASE: u32 = 0x1000;
    /// OpOpenDisplay(out handle*, flags ([`ACQUIRE`]), out [`DisplayInfo`]*
    /// or 0, info length): opens the display. With ACQUIRE the caller's
    /// process becomes its owner (only one process can be:
    /// STATUS_SHARING_VIOLATION otherwise) and the kernel console stops
    /// drawing until the owner's handle is closed. STATUS_NO_SUCH_DEVICE
    /// without a framebuffer.
    pub const OP_OPEN_DISPLAY: u32 = 0x1000;
    /// OpQueryDisplay(handle, class ([`INFO`] or [`STATS`]), out, length,
    /// out length* or 0).
    pub const OP_QUERY_DISPLAY: u32 = 0x1001;
    /// OpWaitForFrame(handle, after, out [`FrameInfo`]*, timeout* or 0):
    /// returns once frame `after + 1` has begun (at once if it has).
    /// `after` = u64::MAX waits for the next frame from now. The timeout
    /// is an NT interval (negative: relative, in 100 ns units);
    /// STATUS_TIMEOUT if it passes first.
    pub const OP_WAIT_FOR_FRAME: u32 = 0x1002;
    /// OpPresentDisplay(handle, source, pitch, rects*, count, frame):
    /// copies each rectangle (a Windows RECT: left, top, right, bottom as
    /// i32, clipped to the screen) of the source to the display. The
    /// source is laid out like the screen: pixel (x, y) at `source + y *
    /// pitch + 4 * x`, in the display's format. At most
    /// [`MAX_PRESENT_RECTS`] rectangles; `frame` is the frame the content
    /// was made for (a present after that frame ended counts as late).
    /// The handle must have been opened with ACQUIRE (else
    /// STATUS_ACCESS_DENIED).
    pub const OP_PRESENT_DISPLAY: u32 = 0x1003;
    /// OpReadCursor(handle, after (a cursor serial), out [`CursorInfo`]*,
    /// timeout* or 0): waits until the cursor's serial passes `after`
    /// (the raw input thread moved it, a button changed, the wheel turned
    /// or a program set its shape or position), then says where it is.
    /// Without a timeout it waits for ever, else for the NT interval it
    /// points to (0 = do not wait): STATUS_TIMEOUT, with the cursor as it
    /// is, if nothing changed. The display's owner only
    /// (STATUS_ACCESS_DENIED for other handles).
    pub const OP_READ_CURSOR: u32 = 0x1004;
    /// OpReadScene(handle, after (a scene serial), out [`SceneHeader`]*,
    /// out [`SceneWindow`]s, capacity, timeout* or 0): waits until the
    /// scene's serial passes `after` (or the timeout passes: STATUS_TIMEOUT
    /// with the scene as it is), then lists the visible top-level windows
    /// that have a surface, bottom first, each with the damage reported
    /// for it since the last call (taken). STATUS_BUFFER_TOO_SMALL (and
    /// the count needed) if they do not fit. The display's owner only.
    pub const OP_READ_SCENE: u32 = 0x1021;
    /// OpMapSurface(handle, hwnd, out [`SceneSurface`]*): maps the
    /// window's current surface read-only into the caller (the display's
    /// owner) and says where. The caller unmaps it (NtUnmapViewOfSection)
    /// when it no longer shows that generation.
    pub const OP_MAP_SURFACE: u32 = 0x1022;
    /// OpWaitDesktop(handle, cursor serial, scene serial, timeout* or 0):
    /// waits until the cursor's serial passes the first or the scene's
    /// passes the second, whichever comes first (the caller then reads
    /// both without waiting): STATUS_SUCCESS, or STATUS_TIMEOUT if the
    /// timeout (an NT interval; none: for ever) passes first. The
    /// display's owner only. The desktop's compositor sleeps here while
    /// nothing moves.
    pub const OP_WAIT_DESKTOP: u32 = 0x1027;
    /// OpSetCursorPlane(handle, image* or 0, width, height, hot x, hot
    /// y): with an image (premultiplied BGRA, `width` x `height` pixels of
    /// at most 64x64, rows `4 * width` bytes apart), the display's
    /// hardware cursor shows it with the hot spot at the cursor's position,
    /// and from then on the kernel moves it wherever the raw input thread
    /// puts the cursor and hides it while the cursor's shape is 0; with 0,
    /// the plane is hidden. The owner's handle going hides it too.
    /// STATUS_NOT_SUPPORTED if the display has no cursor plane (no
    /// [`CURSOR_PLANE`] in its flags). The display's owner only.
    pub const OP_SET_CURSOR_PLANE: u32 = 0x1028;
    /// [`OpPresentMemory`]: shows a section made with `gpu::MEMORY_SCREEN`
    /// once `ready` is reached and signals `gone` when the screen no longer
    /// reads it. Returns at once; one present may wait, a second blocks. The
    /// display's owner only.
    pub const OP_PRESENT_MEMORY: u32 = 0x102B;
    /// [`OpListModes`]: the sizes the screen offers, the preferred one
    /// first; STATUS_BUFFER_TOO_SMALL (and how many there are) if they do
    /// not fit in `room`.
    pub const OP_LIST_MODES: u32 = 0x102C;
    /// [`OpSetMode`]: changes the screen's size.
    pub const OP_SET_MODE: u32 = 0x102D;
    /// One past the highest GUI service number.
    pub const END: u32 = super::user::END;

    /// OpOpenDisplay flag: become the display's owner.
    pub const ACQUIRE: u32 = 1;

    /// What OpReadScene reports about the whole scene.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct SceneHeader {
        pub serial: u64,
        pub count: u32,
        /// The desktop's settings (`user::DS_*`, NtUserShell
        /// SH_DESKTOP).
        pub desktop: u32,
    }

    /// Most damage rectangles a scene entry carries (more become their
    /// bounding box).
    pub const SCENE_DAMAGE: usize = 8;

    /// A top-level window in the scene.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct SceneWindow {
        pub hwnd: u64,
        /// Its window rectangle on the screen.
        pub rect: [i32; 4],
        /// The surface's generation (a new one after each resize).
        pub generation: u32,
        /// `SCENE_*`.
        pub flags: u32,
        pub damage_count: u32,
        /// The chain its client area shows (`gpu::SHOWN` has its picture);
        /// 0: none.
        pub chain: u32,
        /// Surface coordinates.
        pub damage: [[i32; 4]; SCENE_DAMAGE],
        /// Its client rectangle on the screen.
        pub client: [i32; 4],
        /// WS_* and WS_EX_*.
        pub style: u32,
        pub ex_style: u32,
        /// Changes whenever the window's text does (the compositor reads
        /// the caption again with NtUserWindowText).
        pub text_serial: u32,
        /// What its frame shows (`user::FRAME_*`: drawn active, a caption
        /// button held down).
        pub frame: u32,
        /// How the compositor shows it (`user::CA_*`, with the corner
        /// radius and the transition in their fields; 0: as a window).
        pub compose: u32,
        pub reserved2: u32,
        /// Where it minimizes to and is restored from (screen; empty: the
        /// default place), as the shell's dock set it.
        pub min_rect: [i32; 4],
        /// Where a drag would snap it if the button went up now (screen,
        /// what is seen of the window; empty: nowhere).
        pub preview: [i32; 4],
    }
    /// The window's surface has been drawn into at least once.
    pub const SCENE_DRAWN: u32 = 1;
    /// The window is the foreground window.
    pub const SCENE_ACTIVE: u32 = 2;
    /// The window has the frames of programs made before Windows Vista
    /// (`user::LEGACY_FRAME`).
    pub const SCENE_LEGACY: u32 = 4;

    /// Where OpMapSurface mapped a surface.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct SceneSurface {
        pub base: u64,
        pub width: i32,
        pub height: i32,
        pub stride: i32,
        pub generation: u32,
    }
    pub const MAX_PRESENT_RECTS: usize = 256;

    /// OpQueryDisplay classes.
    pub const INFO: u32 = 0;
    pub const STATS: u32 = 1;
    /// The cursor plane ([`PlaneInfo`]), as the device has it.
    pub const PLANE: u32 = 2;

    /// Pixel formats ([`DisplayInfo::format`]); pixels are 32 bits.
    pub const FORMAT_BGRX: u32 = 0;
    pub const FORMAT_RGBX: u32 = 1;
    /// Channel positions given by the masks.
    pub const FORMAT_MASKS: u32 = 2;

    /// [`DisplayInfo::flags`]: some process owns the display.
    pub const OWNED: u32 = 1;
    /// [`DisplayInfo::flags`]: the handle queried is the owner's.
    pub const OWNER: u32 = 2;
    /// [`DisplayInfo::flags`]: the display has a hardware cursor plane
    /// ([`OP_SET_CURSOR_PLANE`]).
    pub const CURSOR_PLANE: u32 = 4;
    /// [`DisplayInfo::flags`]: the screen can show memory without a copy
    /// ([`OP_PRESENT_MEMORY`]).
    pub const FLIP: u32 = 8;
    /// [`DisplayInfo::flags`]: the frame clock is the screen's own vertical
    /// blank.
    pub const VBLANK: u32 = 16;
    /// [`DisplayInfo::flags`]: the screen's size can be changed
    /// ([`OP_SET_MODE`]).
    pub const MODES: u32 = 32;

    /// [`PlaneInfo::flags`]: the device shows the cursor plane.
    pub const PLANE_SHOWN: u32 = 1;
    /// [`PlaneInfo::flags`]: the owner has given an image.
    pub const PLANE_ENABLED: u32 = 2;

    /// What OpQueryDisplay(PLANE) returns (88 bytes): the cursor plane as
    /// the device was last told (the cursor's latest position is applied
    /// first).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct PlaneInfo {
        /// `PLANE_*`.
        pub flags: u32,
        /// Where the hot spot is on the screen.
        pub x: i32,
        pub y: i32,
        pub hot_x: u32,
        pub hot_y: u32,
        /// The image's size.
        pub width: u32,
        pub height: u32,
        pub reserved: u32,
        /// FNV-1a (64 bits) of the image's pixels as given, as
        /// little-endian bytes row by row.
        pub image_hash: u64,
        /// UPDATE_CURSOR and MOVE_CURSOR commands sent.
        pub updates: u64,
        pub moves: u64,
        /// Moves timed from the raw input event to the device having them:
        /// total and longest (µs), and how many.
        pub move_us_total: u64,
        pub move_us_max: u64,
        pub move_count: u64,
    }

    /// What OpOpenDisplay and OpQueryDisplay(INFO) return (64 bytes).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct DisplayInfo {
        pub width: u32,
        pub height: u32,
        /// Pixels per row of the framebuffer.
        pub stride: u32,
        pub format: u32,
        pub red_mask: u32,
        pub green_mask: u32,
        pub blue_mask: u32,
        /// Frames per 1000 seconds (60000 for 60 Hz).
        pub refresh_mhz: u32,
        /// Length of a frame in performance-counter ticks.
        pub frame_period: u64,
        /// Performance-counter ticks per second.
        pub frequency: u64,
        /// The frame now under way.
        pub frame: u64,
        pub flags: u32,
        /// Grows with every change of the mode: the owner then asks for all
        /// this again and draws everything.
        pub mode_serial: u32,
    }

    #[repr(C)] #[derive(Clone, Copy)]
    pub struct PresentMemory {
        pub memory: u64, // a section made with MEMORY_SCREEN
        pub offset: u64,
        pub stride: u32,
        pub format: u32, // DXGI's 87 or 88
        pub ready: super::gpu::FencePoint, // shown once it is reached
        pub gone: super::gpu::FencePoint, // signalled when the screen no longer reads it
        pub frame: u64, // the frame it was composed for
        pub count: u32, // 0: everything
        pub reserved: u32,
        pub rects: [[i32; 4]; 16],
    }
    #[repr(C)] #[derive(Clone, Copy)]
    pub struct Mode { pub width: u32, pub height: u32, pub refresh_mhz: u32, pub flags: u32 } // 1: preferred, 2: current, 8: comes back when a loan ends
    pub type OpPresentMemory = extern "system" fn(display: usize, present: *const PresentMemory) -> i32;
    pub type OpListModes = extern "system" fn(display: usize, modes: *mut Mode, room: u32, count: *mut u32) -> i32;
    pub type OpSetMode = extern "system" fn(display: usize, mode: *const Mode) -> i32; // any process; the owner hears of it

    /// What OpWaitForFrame returns (32 bytes).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct FrameInfo {
        /// The frame now under way (at least `after + 1`).
        pub frame: u64,
        /// When it began (performance counter).
        pub start: u64,
        /// Frames that began and ended after `after` without the caller
        /// seeing them.
        pub skipped: u64,
        /// The performance counter when the call returned.
        pub now: u64,
    }

    /// What OpQueryDisplay(STATS) returns (64 bytes): counts since boot.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct DisplayStats {
        pub presents: u64,
        pub rects: u64,
        /// Pixels copied (overlapping rectangles count twice).
        pub pixels: u64,
        /// Presents made after the frame they were for had ended.
        pub late: u64,
        pub frame_waits: u64,
        /// Times the display was acquired.
        pub acquisitions: u64,
        /// Frame of the last present.
        pub last_frame: u64,
        pub reserved: u64,
    }

    /// What OpReadCursor reports (88 bytes): the cursor as the raw input
    /// thread left it, and counts that let a reader tell that the input
    /// it waits for has been routed (key events change the serial too).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct CursorInfo {
        /// Counts the changes since boot.
        pub serial: u64,
        /// The hot spot on the screen (kept on it).
        pub x: i32,
        pub y: i32,
        /// `BUTTON_*` held.
        pub buttons: u32,
        /// The shape a program set (a `CURSOR_*` number; 0: hidden).
        pub shape: u32,
        /// Performance counter (TSC) of the raw event behind the last
        /// change, and when the raw input thread applied it.
        pub time: u64,
        pub routed: u64,
        /// Relative motion of all pointer events so far (device counts,
        /// before the screen's edges stop the cursor), and wheel units.
        pub motion_x: i64,
        pub motion_y: i64,
        pub wheel: i64,
        /// Pointer events the raw input thread has applied.
        pub events: u64,
        /// Key events it has routed.
        pub keys: u64,
    }

    /// [`CursorInfo::shape`]: the system cursors (Windows's IDC_*
    /// numbers).
    pub const CURSOR_ARROW: u32 = 32512;
    pub const CURSOR_IBEAM: u32 = 32513;
    pub const CURSOR_WAIT: u32 = 32514;
    pub const CURSOR_CROSS: u32 = 32515;
    pub const CURSOR_UPARROW: u32 = 32516;
    pub const CURSOR_SIZENWSE: u32 = 32642;
    pub const CURSOR_SIZENESW: u32 = 32643;
    pub const CURSOR_SIZEWE: u32 = 32644;
    pub const CURSOR_SIZENS: u32 = 32645;
    pub const CURSOR_SIZEALL: u32 = 32646;
    pub const CURSOR_NO: u32 = 32648;
    pub const CURSOR_HAND: u32 = 32649;
    pub const CURSOR_APPSTARTING: u32 = 32650;
    pub const CURSOR_HELP: u32 = 32651;

    /// [`InputEvent::kind`]: a key went down or up.
    pub const INPUT_KEYBOARD: u8 = 1;
    /// [`InputEvent::kind`]: the pointer moved, a button changed or the
    /// wheel turned.
    pub const INPUT_MOUSE: u8 = 2;
    /// [`InputEvent::kind`]: a mouse or keyboard came (or went, with
    /// [`KEY_BREAK`] in `flags`); `instance` names it.
    pub const INPUT_DEVICE: u8 = 3;

    /// [`InputEvent::device`]: the PS/2 keyboard or mouse (i8042).
    pub const DEVICE_PS2: u8 = 1;
    /// [`InputEvent::device`]: a USB HID keyboard, mouse or tablet.
    pub const DEVICE_USB: u8 = 2;
    /// [`InputEvent::device`]: a program's SendInput.
    pub const DEVICE_INJECTED: u8 = 3;

    /// Keyboard [`InputEvent::flags`] (Windows's RI_KEY_* values): the key
    /// went up.
    pub const KEY_BREAK: u16 = 1;
    /// The scan code came after an E0 prefix.
    pub const KEY_E0: u16 = 2;
    /// The scan code came after an E1 prefix (Pause).
    pub const KEY_E1: u16 = 4;
    /// SendInput: `x` holds the virtual key (the scan code may be 0).
    pub const KEY_VK: u16 = 0x100;
    /// SendInput with KEYEVENTF_UNICODE: `y` holds the character.
    pub const KEY_UNICODE: u16 = 0x200;

    /// Mouse [`InputEvent::flags`] (Windows's MOUSE_MOVE_* values): `x`
    /// and `y` are a relative motion (0) or an absolute position scaled
    /// to 0-65535.
    pub const MOUSE_MOVE_RELATIVE: u16 = 0;
    pub const MOUSE_MOVE_ABSOLUTE: u16 = 1;
    /// SendInput with MOUSEEVENTF_VIRTUALDESK (OpOS has one monitor, so the
    /// position means the same).
    pub const MOUSE_VIRTUAL_DESKTOP: u16 = 2;
    /// SendInput: the event moves the pointer (MOUSEEVENTF_MOVE); without
    /// it, `x` and `y` are ignored.
    pub const MOUSE_MOVED: u16 = 0x100;
    /// SendInput: MOUSEEVENTF_MOVE_NOCOALESCE.
    pub const MOUSE_NOCOALESCE: u16 = 0x200;
    /// SendInput: the wheel is the horizontal one (MOUSEEVENTF_HWHEEL).
    pub const MOUSE_HWHEEL: u16 = 0x400;

    /// Mouse [`InputEvent::code`] bits: button transitions in this event
    /// (Windows's RI_MOUSE_* values).
    pub const MOUSE_LEFT_DOWN: u16 = 0x0001;
    pub const MOUSE_LEFT_UP: u16 = 0x0002;
    pub const MOUSE_RIGHT_DOWN: u16 = 0x0004;
    pub const MOUSE_RIGHT_UP: u16 = 0x0008;
    pub const MOUSE_MIDDLE_DOWN: u16 = 0x0010;
    pub const MOUSE_MIDDLE_UP: u16 = 0x0020;
    pub const MOUSE_BUTTON_4_DOWN: u16 = 0x0040;
    pub const MOUSE_BUTTON_4_UP: u16 = 0x0080;
    pub const MOUSE_BUTTON_5_DOWN: u16 = 0x0100;
    pub const MOUSE_BUTTON_5_UP: u16 = 0x0200;
    /// The wheel turned: [`InputEvent::wheel`] says how far.
    pub const MOUSE_WHEEL: u16 = 0x0400;

    /// [`InputEvent::buttons`] bits: the buttons held after the event.
    pub const BUTTON_LEFT: u32 = 1;
    pub const BUTTON_RIGHT: u32 = 2;
    pub const BUTTON_MIDDLE: u32 = 4;
    pub const BUTTON_4: u32 = 8;
    pub const BUTTON_5: u32 = 16;

    /// Wheel units per notch (Windows's WHEEL_DELTA).
    pub const WHEEL_DELTA: i16 = 120;

    /// One event of the raw input queue (40 bytes), as the device driver
    /// put it there.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct InputEvent {
        /// Performance counter (TSC) when the driver took the event.
        pub time: u64,
        /// Counts the events since boot (wrapping); a gap between two
        /// events read means events were lost in between.
        pub sequence: u32,
        /// [`INPUT_KEYBOARD`] or [`INPUT_MOUSE`].
        pub kind: u8,
        /// Where it came from ([`DEVICE_PS2`]).
        pub device: u8,
        /// Keyboard: `KEY_*` flags. Mouse: `MOUSE_MOVE_*`.
        pub flags: u16,
        /// Keyboard: the scan code (set 1, without the break bit). Mouse:
        /// `MOUSE_*` button transitions.
        pub code: u16,
        /// Mouse: wheel motion, [`WHEEL_DELTA`] per notch, positive away
        /// from the user (as Windows reports it).
        pub wheel: i16,
        /// Mouse: `BUTTON_*` bits held after this event.
        pub buttons: u32,
        /// Mouse: motion (relative: positive to the right and down, in the
        /// device's counts) or position (absolute).
        pub x: i32,
        pub y: i32,
        /// The device's raw input handle (`rawinput::RawDevice::handle`);
        /// 0 for SendInput's events.
        pub instance: u32,
        /// SendInput's dwExtraInfo (its low half).
        pub extra: u32,
    }
}

/// The window manager's services (the kernel half of user32, win32k's
/// role on Windows), numbered after the display's in the GUI table and
/// called through win32u.dll's `NtUser*` stubs. Every service returns an
/// NTSTATUS; failures that Windows reports with a Win32 error code come
/// back as [`win32_error`] statuses, which user32 turns into the last
/// error. Unless a comment says otherwise, a value a service produces goes
/// to its last argument, a `u64` out pointer (0 when the caller does not
/// want it).
///
/// HWNDs are 32-bit values (index in the low 16 bits, a generation count
/// in the high 16 bits), valid in every process. Strings are UTF-16 with a
/// length in units, no terminator needed; a "name" argument whose pointer
/// is below 0x10000 is an atom instead (MAKEINTATOM). Rectangles are
/// `[left, top, right, bottom]` in screen coordinates.
pub mod user {
    /// NtUserRegisterClass(info: *mut [`ClassInfo`], name, name length,
    /// out atom).
    pub const REGISTER_CLASS: u32 = 0x1005;
    /// NtUserUnregisterClass(name, name length, instance, 0).
    pub const UNREGISTER_CLASS: u32 = 0x1006;
    /// NtUserGetClassInfo(name, name length, instance, out [`ClassInfo`]*):
    /// the class the name finds for `instance` (0: the system classes only).
    pub const GET_CLASS_INFO: u32 = 0x1007;
    /// NtUserClassLong(hwnd, index, value, [`LONG_SET`] | size in bytes
    /// (2, 4 or 8), out old value): GetClassLong/SetClassLong and friends
    /// (GCL_*/GCLP_* indices, or byte offsets into the class's extra bytes).
    pub const CLASS_LONG: u32 = 0x1008;
    /// NtUserGetClassName(hwnd, buffer, capacity in units, out length):
    /// the class's name, cut to the capacity (no terminator written).
    pub const GET_CLASS_NAME: u32 = 0x1009;
    /// NtUserCreateWindow(params: *mut [`CreateParams`]): makes the window
    /// object (no message is sent; user32 sends WM_NCCREATE and the rest)
    /// and fills in the out fields.
    pub const CREATE_WINDOW: u32 = 0x100A;
    /// NtUserDestroyWindow(hwnd, stage, buffer of HWNDs (u64), capacity,
    /// out count). [`DESTROY_BEGIN`]: checks that the caller's thread owns
    /// the window, marks it as being destroyed and lists the windows it
    /// owns (same thread, top first); [`DESTROY_TREE`]: lists the window and
    /// its descendants, parents before children; [`DESTROY_FREE`]: frees the
    /// window and its descendants (their timers, posted messages and
    /// properties go with them).
    pub const DESTROY_WINDOW: u32 = 0x100B;
    /// NtUserQueryWindow(hwnd, out [`WindowInfo`]*, length).
    pub const QUERY_WINDOW: u32 = 0x100C;
    /// NtUserWindowLong(hwnd, index, value, [`LONG_SET`] | size in bytes,
    /// out old value): GetWindowLong/SetWindowLong and friends (GWL_*/GWLP_*
    /// indices or byte offsets into the window's extra bytes). Setting
    /// GWL_STYLE or GWL_EXSTYLE here only stores the value: user32 sends
    /// WM_STYLECHANGING/WM_STYLECHANGED around it. [`GWLP_MENU`] is
    /// OpOS's own index: a top-level window's menu (SetMenu), which GWLP_ID
    /// refuses to set.
    pub const WINDOW_LONG: u32 = 0x100D;
    /// The index of a top-level window's menu for [`WINDOW_LONG`] (it is
    /// kept where a child keeps its id).
    pub const GWLP_MENU: i32 = -0x4D45_4E55;
    /// NtUserGetWindow(hwnd, command, argument, out hwnd): GW_* commands
    /// (0-6) and the `REL_*` ones below.
    pub const GET_WINDOW: u32 = 0x100E;
    /// NtUserListWindows(parent (0: top-level windows), thread id (0: any),
    /// [`LIST_RECURSIVE`], buffer of HWNDs (u64), capacity, out count): a
    /// snapshot in z-order (and parents before children). The count is the
    /// number of windows even when it exceeds the capacity.
    pub const LIST_WINDOWS: u32 = 0x100F;
    /// NtUserFindWindow(parent (0: top-level, [`MESSAGE_PARENT`]: the
    /// message-only windows), child after (0: from the first), class name
    /// or atom (0: any), class name length, title (0: any), title length
    /// (with [`TITLE_GIVEN`] set for an empty title that must match), out
    /// hwnd).
    pub const FIND_WINDOW: u32 = 0x1010;
    /// NtUserWindowText(hwnd, [`TEXT_SET`] or 0, buffer, length or
    /// capacity in units, out length): the window's own text. Getting
    /// copies at most `capacity` units and returns the full length.
    pub const WINDOW_TEXT: u32 = 0x1011;
    /// NtUserProp(hwnd, `PROP_*` operation, key (an atom), data or buffer,
    /// capacity, out): SetProp, GetProp, RemoveProp; PROP_LIST writes
    /// (key, data) pairs of u64 into the buffer, in Windows's order, and
    /// returns their count.
    pub const PROP: u32 = 0x1012;
    /// NtUserSetWindowPos(hwnd, window rectangle*, client rectangle*,
    /// insert after, `SWP_*` flags): stores the rectangles (unless
    /// SWP_NOMOVE and SWP_NOSIZE) and moves the window in the z-order of
    /// its siblings (unless SWP_NOZORDER; HWND_TOP 0, HWND_BOTTOM 1, or a
    /// sibling). No message is sent.
    pub const SET_WINDOW_POS: u32 = 0x1013;
    /// NtUserTimer(`TIMER_*` operation, hwnd, id, elapse (ms), procedure,
    /// out id).
    pub const TIMER: u32 = 0x1014;
    /// NtUserPostMessage(hwnd or thread id, message, wParam, lParam,
    /// `POST_*` flags).
    pub const POST_MESSAGE: u32 = 0x1015;
    /// NtUserSendMessage(call: *mut [`MsgCall`]).
    pub const SEND_MESSAGE: u32 = 0x1016;
    /// NtUserPeekMessage(call: *mut [`MsgCall`]).
    pub const PEEK_MESSAGE: u32 = 0x1017;
    /// NtUserReplyMessage(result, data, length, `REPLY_*` flags): the
    /// answer to the sent message the thread is handling (the one the last
    /// [`MSG_SENT`] gave it). With [`REPLY_EARLY`] (ReplyMessage) the
    /// sender is released but the message stays the thread's current one;
    /// STATUS_UNSUCCESSFUL if there is none or it was answered already.
    pub const REPLY_MESSAGE: u32 = 0x1018;
    /// NtUserQueueInfo(`QUEUE_*` query, argument, out).
    pub const QUEUE_INFO: u32 = 0x1019;
    /// NtUserMsgWaitForMultipleObjects(count, handles*, timeout* (NT
    /// interval) or 0, wake mask, MWMO_* flags): STATUS_WAIT_0 + index,
    /// + count for input, STATUS_ABANDONED_WAIT_0 + index, STATUS_TIMEOUT
    /// or STATUS_USER_APC.
    pub const MSG_WAIT: u32 = 0x101A;
    /// NtUserAtom(table ([`ATOM_USER`] or [`ATOM_GLOBAL`]), `ATOM_*`
    /// operation, name or atom, name length or buffer capacity, buffer,
    /// out): add (or reference), find, delete, or get a name (the length
    /// goes to `out`).
    pub const ATOM: u32 = 0x101B;
    /// NtUserSetParent(hwnd, new parent (0: the desktop), out old parent):
    /// moves the window to the top of its new siblings, keeping its
    /// position relative to the parent's client area. No message is sent.
    pub const SET_PARENT: u32 = 0x101C;
    /// NtUserSurfaceDamage(hwnd, rects* (RECTs), count): rectangles of a
    /// top-level window's surface (surface coordinates) that gdi32 drew
    /// into. They reach the compositor with the scene ([`super::gui::
    /// OP_READ_SCENE`]); at most [`MAX_DAMAGE`] per call.
    pub const SURFACE_DAMAGE: u32 = 0x101D;
    /// NtUserGetDCInfo(hwnd (0: the screen), `DCX_*` flags, in/out
    /// [`DcInfo`]*, rects* (RECTs), capacity): where a DC on the window
    /// draws: its top-level window's surface (mapped into the caller's
    /// process; only the window's own process gets one) and the visible
    /// part, as rectangles in DC coordinates (at most `capacity`; the
    /// count needed goes to `count`, STATUS_BUFFER_TOO_SMALL if more).
    /// With DCX_INTERSECTRGN the rectangles passed in (`count` of them,
    /// DC coordinates) limit what is visible.
    pub const GET_DC_INFO: u32 = 0x101E;
    /// NtUserUpdate(hwnd, `UPD_*` operation, rects* (RECTs, client
    /// coordinates), count, RDW_* flags, out [`UpdateInfo`]*): the
    /// window's update region (InvalidateRect and friends, BeginPaint).
    pub const UPDATE: u32 = 0x101F;
    /// NtUserActivation(`ACT_*` operation, hwnd, out old*): the thread's
    /// active and focus windows and the foreground window.
    pub const ACTIVATION: u32 = 0x1020;
    /// NtUserInput(op, a, b, c, out): the keyboard's and the mouse's state
    /// and the input APIs that read or set it (`IN_*`).
    pub const INPUT: u32 = 0x1023;
    /// NtUserSendInput(count, inputs* (Windows's INPUT records), record
    /// size, out count): puts keyboard and mouse events into the raw
    /// input queue, in order, after the events there.
    pub const SEND_INPUT: u32 = 0x1024;
    /// NtUserFrameState(hwnd, mask, value, out old*): what the window's
    /// frame shows, `(old & !mask) | (value & mask)` (`FRAME_*`); the
    /// compositor draws it. The window's own process only.
    pub const FRAME_STATE: u32 = 0x1025;
    /// NtUserShell(`SH_*` operation, hwnd, a, b, out): what the desktop
    /// shell and the move loop need besides windows and messages: how the
    /// compositor shows a window, where it minimizes to, the snap preview,
    /// the work area, hot keys and the shell hook.
    pub const SHELL: u32 = 0x1026;
    /// NtUserClipboard(`CB_*` operation, a, b, c, out): the clipboard,
    /// which the window manager keeps (one for the desktop): who has it
    /// open and who owns it, its formats in order with their data (copied
    /// into the kernel), delayed and synthesized formats, the sequence
    /// number, the format listeners and the viewer chain.
    pub const CLIPBOARD: u32 = 0x1029;
    /// One past the last service (the compositor's scene services follow
    /// SET_PARENT's neighbours in `gui`, OP_WAIT_DESKTOP follows SHELL,
    /// OP_SET_CURSOR_PLANE follows it and CLIPBOARD comes last).
    pub const END: u32 = 0x102E;

    /// SHELL: how the compositor shows window `hwnd` (a top-level window
    /// of the caller's process): `a` = `CA_*` flags | radius <<
    /// [`CA_RADIUS_SHIFT`] | transition << [`CA_TRANSITION_SHIFT`].
    pub const SH_SET_COMPOSE: u32 = 1;
    /// SHELL: where `hwnd` (any process's top-level window) minimizes to
    /// and is restored from: `a` = RECT* (screen), 0 for the default
    /// place. The dock tells the compositor where each window's icon is.
    pub const SH_SET_MIN_RECT: u32 = 2;
    /// SHELL: the snap preview of `hwnd` (the caller's own window, while
    /// its move loop drags it): `a` = RECT* (screen, what will be seen of
    /// the window), 0 for none.
    pub const SH_SET_PREVIEW: u32 = 3;
    /// SHELL: the work area (where windows are maximized and snapped):
    /// `a` = RECT*; `b` = 1 sets it (clipped to the screen; an empty one
    /// is the whole screen again), 0 reads it.
    pub const SH_WORK_AREA: u32 = 4;
    /// SHELL: RegisterHotKey(hwnd (0: the calling thread), `a` = id, `b` =
    /// `MOD_*` | virtual key << 16). The window must be the caller
    /// thread's.
    pub const SH_REGISTER_HOTKEY: u32 = 5;
    /// SHELL: UnregisterHotKey(hwnd, `a` = id).
    pub const SH_UNREGISTER_HOTKEY: u32 = 6;
    /// SHELL: RegisterShellHookWindow (`a` = 1) or
    /// DeregisterShellHookWindow (`a` = 0) of the caller's window `hwnd`;
    /// `out` gets the hook's message ("SHELLHOOK"'s registered number).
    pub const SH_SHELL_HOOK: u32 = 7;
    /// SHELL: reads `hwnd`'s compose value (SH_SET_COMPOSE's `a`) into
    /// `out`.
    pub const SH_GET_COMPOSE: u32 = 8;
    /// SHELL: the desktop's settings (`DS_*`): `b` = 1 sets them to `a`
    /// (any process may: Settings does, and the shell when it starts,
    /// from the registry), 0 reads them; `out` gets them as they were.
    /// The compositor finds them in each SceneHeader, user32's controls
    /// read them when they first draw and again on WM_SETTINGCHANGE.
    pub const SH_DESKTOP: u32 = 9;
    /// SHELL: the caret blink time in milliseconds (0xFFFFFFFF: a steady
    /// caret), one for the desktop as on Windows: `b` = 1 sets it to `a`
    /// (any process may: SetCaretBlinkTime), 0 reads it; `out` gets it as
    /// it was. User32 reads it when a caret's timer starts and at each
    /// blink, so a change reaches every process's caret.
    pub const SH_CARET_BLINK: u32 = 10;
    /// SHELL: MessageBeep: `a` = its argument (`MB_*`; 0xFFFFFFFF the
    /// simple beep), `hwnd` and `b` are 0. The kernel plays nothing: it
    /// posts "SHELLHOOK" with [`HSHELL_OPOS_SOUND`] and `a` to the shell
    /// hook's windows, and the shell plays the sound.
    pub const SH_SOUND: u32 = 11;
    /// The caret blink time before anyone sets it (Windows's default).
    pub const DEFAULT_CARET_BLINK: u32 = 530;
    /// Desktop settings: the accent colour (0xRRGGBB; 0 is the theme's
    /// own, [`theme::ACCENT`](crate::theme::ACCENT)).
    pub const DS_ACCENT: u32 = 0x00FF_FFFF;
    /// Desktop settings: windows and the shell's panels appear, close,
    /// minimize and restore at once, without animations.
    pub const DS_NO_ANIMATIONS: u32 = 1 << 24;
    /// Desktop settings: programs' windows are in the light mode
    /// (`AppsUseLightTheme`): the compositor's frames and captions,
    /// user32's theme-coloured parts, OpOS's own apps.
    pub const DS_LIGHT_APPS: u32 = 1 << 25;
    /// Desktop settings: the shell is in the light mode
    /// (`SystemUsesLightTheme`): the dock, the launcher, toasts, the
    /// notification panel.
    pub const DS_LIGHT_SYSTEM: u32 = 1 << 26;
    /// Every desktop setting there is (SH_DESKTOP refuses others).
    pub const DS_ALL: u32 = DS_ACCENT | DS_NO_ANIMATIONS | DS_LIGHT_APPS | DS_LIGHT_SYSTEM;
    /// The accent colour (0xRRGGBB) of desktop settings `ds`.
    pub const fn accent_of(ds: u32) -> u32 {
        if ds & DS_ACCENT == 0 { crate::theme::ACCENT & 0xFF_FFFF } else { ds & DS_ACCENT }
    }
    /// The palette of programs' windows under desktop settings `ds`.
    pub const fn apps_palette(ds: u32) -> &'static crate::theme::Palette {
        crate::theme::palette(ds & DS_LIGHT_APPS != 0)
    }
    /// The palette of the shell under desktop settings `ds`.
    pub const fn system_palette(ds: u32) -> &'static crate::theme::Palette {
        crate::theme::palette(ds & DS_LIGHT_SYSTEM != 0)
    }

    /// CLIPBOARD: OpenClipboard(`a` = hwnd, 0 for none): the calling
    /// thread opens it (again, with the same window: `out` gets 2, else
    /// 1).
    pub const CB_OPEN: u32 = 1;
    /// CLIPBOARD: CloseClipboard; `a` = the LCID a synthesized CF_LOCALE
    /// gets. If the clipboard changed while open, the missing text
    /// formats are synthesized, the listeners get WM_CLIPBOARDUPDATE, and
    /// `out` (a [`ClipState`]) says so (`changed`) with the viewer that
    /// is to get WM_DRAWCLIPBOARD.
    pub const CB_CLOSE: u32 = 2;
    /// CLIPBOARD: EmptyClipboard, first step: `out` gets the owner, which
    /// the caller sends WM_DESTROYCLIPBOARD before the second step.
    pub const CB_EMPTY_BEGIN: u32 = 3;
    /// CLIPBOARD: EmptyClipboard: every format goes and the window that
    /// opened the clipboard becomes its owner.
    pub const CB_EMPTY: u32 = 4;
    /// CLIPBOARD: SetClipboardData (`a` = [`ClipSet`]*); `out` gets the
    /// item's id. The clipboard must be open (by any thread, so that an
    /// owner rendering a format for another process can set it).
    pub const CB_SET: u32 = 5;
    /// CLIPBOARD: what format `a` holds now (`out` = [`ClipItem`]*): the
    /// caller must have the clipboard open.
    pub const CB_GET: u32 = 6;
    /// CLIPBOARD: copies item `a`'s data (`b` = buffer, `c` = its size).
    pub const CB_READ: u32 = 7;
    /// CLIPBOARD: a delayed format is being rendered (`a` = 1 begins,
    /// with `b` = the format; 0 ends): sets made meanwhile do not change
    /// the sequence number. `out` gets the owner.
    pub const CB_RENDER: u32 = 8;
    /// CLIPBOARD: EnumClipboardFormats(`a`): the format after `a` (0: the
    /// first); the caller must have the clipboard open.
    pub const CB_ENUM: u32 = 9;
    /// CLIPBOARD: the formats in order with their item ids (`a` = buffer
    /// of [`ClipEntry`], `b` = capacity); `out` gets the count.
    pub const CB_LIST: u32 = 10;
    /// CLIPBOARD: the owner, the open window, the sequence number and the
    /// viewer (`out` = [`ClipState`]*).
    pub const CB_STATE: u32 = 11;
    /// CLIPBOARD: Add (`b` = 1) or RemoveClipboardFormatListener(`a` =
    /// hwnd).
    pub const CB_LISTENER: u32 = 12;
    /// CLIPBOARD: SetClipboardViewer(`a` = hwnd): `out` gets the viewer
    /// before; the listeners get WM_CLIPBOARDUPDATE.
    pub const CB_SET_VIEWER: u32 = 13;
    /// CLIPBOARD: ChangeClipboardChain(`a` = the window going, `b` = the
    /// next one): `out` gets 0 if `a` was the head (now `b`), else the
    /// head, which the caller sends WM_CHANGECBCHAIN.
    pub const CB_CHAIN: u32 = 14;
    /// CLIPBOARD: window `a` is about to be destroyed (after its
    /// WM_RENDERALLFORMATS): if it owns the clipboard its delayed formats
    /// go (and those synthesized from them) and it owns it no more; if it
    /// had it open, it is closed. `out` (a [`ClipState`]) says whether the
    /// viewer is to get WM_DRAWCLIPBOARD.
    pub const CB_DISOWN: u32 = 15;

    /// What a clipboard item holds ([`ClipItem::kind`], [`ClipSet::kind`]).
    pub const CK_DATA: u32 = 1;
    /// Delayed: the owner renders it on WM_RENDERFORMAT.
    pub const CK_DELAYED: u32 = 2;
    /// Synthesized from [`ClipItem::source`] (text formats).
    pub const CK_SYNTH: u32 = 3;
    /// A handle value, not memory (GDI objects, private formats).
    pub const CK_RAW: u32 = 4;

    /// CB_SET's argument.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ClipSet {
        pub format: u32,
        pub kind: u32,
        /// The handle the caller gave (its own process's).
        pub handle: u64,
        /// The data (CK_DATA) and its size.
        pub data: u64,
        pub len: u64,
    }

    /// CB_GET's answer.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ClipItem {
        pub id: u64,
        pub kind: u32,
        /// For CK_SYNTH: the format to convert from.
        pub source: u32,
        pub len: u64,
        /// The process that set it and its handle there (CK_RAW: the value).
        pub pid: u64,
        pub handle: u64,
        /// The owner (who renders a delayed format).
        pub owner: u64,
    }

    /// CB_LIST's entries.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ClipEntry {
        pub format: u32,
        pub kind: u32,
        pub id: u64,
    }

    /// CB_STATE's (and CB_CLOSE's, CB_DISOWN's) answer.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ClipState {
        pub owner: u64,
        pub open: u64,
        /// The thread that has it open (0: closed).
        pub open_tid: u64,
        pub viewer: u64,
        pub sequence: u32,
        /// CB_CLOSE, CB_DISOWN: the clipboard changed (the viewer is to
        /// get WM_DRAWCLIPBOARD with `owner`).
        pub changed: u32,
    }

    /// Compose flags. The window's pixels carry their own alpha
    /// (premultiplied BGRA), as a layered window's do; without it they
    /// are made opaque.
    pub const CA_ALPHA: u32 = 1;
    /// What lies behind the window is blurred (glass, as Windows's
    /// acrylic backdrop).
    pub const CA_GLASS: u32 = 2;
    /// The window casts a soft shadow (with its corner radius).
    pub const CA_SHADOW: u32 = 4;
    /// The corner radius in pixels, in bits 8-15 (0: square).
    pub const CA_RADIUS_SHIFT: u32 = 8;
    /// How the window appears and goes, in bits 16-23 (`TRANSITION_*`).
    pub const CA_TRANSITION_SHIFT: u32 = 16;
    /// Grows from 94 % and fades in; shrinks and fades out (a window's).
    pub const TRANSITION_WINDOW: u32 = 0;
    /// Appears and goes at once.
    pub const TRANSITION_NONE: u32 = 1;
    /// Rises from below the screen's bottom edge, and sinks back (the
    /// dock).
    pub const TRANSITION_RISE: u32 = 2;
    /// Slides in from the right and fades in; slides out to the right
    /// (toasts).
    pub const TRANSITION_SLIDE: u32 = 3;
    /// Fades in rising a little; fades out sinking a little (the
    /// launcher, panels).
    pub const TRANSITION_POP: u32 = 4;

    /// RegisterHotKey's modifiers.
    pub const MOD_ALT: u32 = 1;
    pub const MOD_CONTROL: u32 = 2;
    pub const MOD_SHIFT: u32 = 4;
    pub const MOD_WIN: u32 = 8;
    pub const MOD_NOREPEAT: u32 = 0x4000;
    /// WM_HOTKEY.
    pub const WM_HOTKEY: u32 = 0x0312;
    /// The shell hook's codes (wParam of the "SHELLHOOK" message).
    pub const HSHELL_WINDOWCREATED: u64 = 1;
    pub const HSHELL_WINDOWDESTROYED: u64 = 2;
    pub const HSHELL_WINDOWACTIVATED: u64 = 4;
    pub const HSHELL_REDRAW: u64 = 6;
    /// OpOS's own: a program called MessageBeep; its argument (SH_SOUND's
    /// `a`) is in lParam, where the others have a window.
    pub const HSHELL_OPOS_SOUND: u64 = 0x4F53;
    /// OpOS's own: the window in front covers the whole screen (it is in
    /// lParam), or none does any more (0). The dock makes room.
    pub const HSHELL_OPOS_FULLSCREEN: u64 = 0x4F46;

    /// FRAME_STATE: the frame is drawn active (DefWindowProc's
    /// WM_NCACTIVATE).
    pub const FRAME_ACTIVE: u32 = 1;
    /// FRAME_STATE: the hit-test code (HTMINBUTTON, HTMAXBUTTON, HTCLOSE)
    /// of the caption button held down, in these bits (0: none).
    pub const FRAME_BUTTON: u32 = 0xFF00;
    pub const FRAME_BUTTON_SHIFT: u32 = 8;
    /// FRAME_STATE: the held button is drawn pressed (the cursor is over
    /// it).
    pub const FRAME_PRESSED: u32 = 0x1_0000;

    /// INPUT operations.
    /// GetKeyState(a): the thread's state of virtual key `a` (bit 0x80
    /// down, bit 1 toggled), as of the input messages it took.
    pub const IN_KEY_STATE: u32 = 1;
    /// GetAsyncKeyState(a): bit 0x80 down now, bit 1 pressed since the
    /// last call.
    pub const IN_ASYNC_KEY_STATE: u32 = 2;
    /// GetKeyboardState: the thread's 256 states to buffer `a`.
    pub const IN_GET_KEYBOARD: u32 = 3;
    /// SetKeyboardState: the thread's 256 states from buffer `a`.
    pub const IN_SET_KEYBOARD: u32 = 4;
    /// GetCursorPos: x in the low 32 bits, y in the high 32 bits.
    pub const IN_CURSOR_POS: u32 = 5;
    /// SetCursorPos(a, b): moves the cursor (a mouse move for the window
    /// there follows).
    pub const IN_SET_CURSOR_POS: u32 = 6;
    /// SetCapture(a) (0: ReleaseCapture): the thread's capture window;
    /// out: the one before.
    pub const IN_SET_CAPTURE: u32 = 7;
    /// GetCapture: the thread's capture window.
    pub const IN_CAPTURE: u32 = 8;
    /// SetCursor(a): the cursor's shape (a `gui::CURSOR_*` number, 0:
    /// hidden); out: the one before.
    pub const IN_SET_CURSOR: u32 = 9;
    pub const IN_CURSOR: u32 = 10;
    /// TrackMouseEvent(a = hwnd, b = TME_* flags, c = hover time in ms):
    /// leave and hover reports for a window of the thread.
    pub const IN_TRACK: u32 = 11;
    /// TrackMouseEvent's TME_QUERY: out = hwnd | flags << 32; the hover
    /// time goes to `a`'s u32 if `a` is not 0.
    pub const IN_TRACK_QUERY: u32 = 12;
    /// The window at point (a, b) (screen): `c` = 0 for the deepest
    /// visible, enabled window (WindowFromPoint), else a parent window
    /// whose child is asked for, CWP_* flags in out's input u64.
    pub const IN_WINDOW_AT: u32 = 13;
    /// GetLastInputInfo: the tick count of the last input event.
    pub const IN_LAST_INPUT: u32 = 14;
    /// The input message the thread is handling is given to the window
    /// below `a` at its point (HTTRANSPARENT): out 1 if there is one.
    pub const IN_PASS_DOWN: u32 = 15;

    /// TrackMouseEvent flags (TME_*).
    pub const TME_HOVER: u32 = 1;
    pub const TME_LEAVE: u32 = 2;
    pub const TME_NONCLIENT: u32 = 0x10;
    pub const TME_CANCEL: u32 = 0x8000_0000;

    /// [`MsgCall::out_flags`] of an [`MSG_INPUT`] message: a mouse
    /// message (the point is in the message's `pt`), else a key.
    pub const INPUT_MOUSE: u32 = 0x1;
    /// A mouse message for the window that has captured the mouse (no hit
    /// test, client coordinates).
    pub const INPUT_CAPTURED: u32 = 0x2;
    /// The message was taken off the queue (PM_REMOVE).
    pub const INPUT_REMOVED: u32 = 0x4;

    /// SendInput's record (Windows's INPUT on x64: 40 bytes).
    pub const INPUT_RECORD_SIZE: usize = 40;

    /// Most rectangles one SURFACE_DAMAGE call takes.
    pub const MAX_DAMAGE: usize = 64;

    /// GET_DC_INFO flags (Windows's DCX_* values).
    pub const DCX_WINDOW: u32 = 0x1;
    pub const DCX_CLIPCHILDREN: u32 = 0x8;
    pub const DCX_CLIPSIBLINGS: u32 = 0x10;
    pub const DCX_INTERSECTRGN: u32 = 0x80;
    /// OpOS's own: the window's children stay in its visible area even
    /// if it has WS_CLIPCHILDREN (the parent's area a CS_PARENTDC or
    /// DCX_PARENTCLIP DC of a child gets; measured: the parent's
    /// WS_CLIPCHILDREN does not take the children out of it).
    pub const DCX_KEEP_CHILDREN: u32 = 0x8000_0000;
    /// OpOS's own: only the flags given clip, not the window's
    /// WS_CLIPCHILDREN and WS_CLIPSIBLINGS (GetDCEx without DCX_USESTYLE;
    /// measured: a child with WS_CLIPSIBLINGS then keeps its siblings).
    pub const DCX_NO_STYLE: u32 = 0x4000_0000;

    /// What GET_DC_INFO says about a DC.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct DcInfo {
        /// The top-level window whose surface the DC draws into.
        pub top: u64,
        /// The surface's first byte in the caller's process (0: none).
        pub bits: u64,
        pub width: i32,
        pub height: i32,
        /// Bytes from one row to the next.
        pub stride: i32,
        /// Where the DC's (0, 0) is in the surface and on the screen.
        pub org_x: i32,
        pub org_y: i32,
        pub screen_x: i32,
        pub screen_y: i32,
        /// Visible rectangles: in (DCX_INTERSECTRGN), out.
        pub count: u32,
    }

    /// UPDATE operations.
    /// Adds rects (none: the client area) to the update region; RDW_*
    /// flags: RDW_ERASE, RDW_FRAME, RDW_INTERNALPAINT, RDW_ALLCHILDREN,
    /// RDW_NOCHILDREN.
    pub const UPD_INVALIDATE: u32 = 1;
    /// Takes rects (none: all) out of the update region; RDW_NOERASE,
    /// RDW_NOFRAME, RDW_NOINTERNALPAINT clear those flags too.
    pub const UPD_VALIDATE: u32 = 2;
    /// The update region: its bounds, flags and up to `count` rects.
    pub const UPD_GET: u32 = 3;
    /// BeginPaint's part: the region and flags as UPD_GET, then the region
    /// is emptied and the erase and internal-paint flags cleared.
    pub const UPD_BEGIN: u32 = 4;
    /// Takes the erase and frame flags (for WM_NCPAINT and WM_ERASEBKGND
    /// sent at once): `flags` says which were set.
    pub const UPD_TAKE_NC: u32 = 5;
    /// Lists the windows of the tree under hwnd (parents first) that need
    /// painting, erasing or their frame drawn: HWNDs (u64) into rects*,
    /// at most `count`; the number goes to `count`.
    pub const UPD_PENDING: u32 = 6;

    /// What UPDATE reports.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct UpdateInfo {
        pub bounds: [i32; 4],
        pub count: u32,
        /// `UPDATE_*`.
        pub flags: u32,
    }
    pub const UPDATE_ERASE: u32 = 1;
    pub const UPDATE_FRAME: u32 = 2;
    pub const UPDATE_INTERNAL: u32 = 4;
    /// The region is not empty.
    pub const UPDATE_REGION: u32 = 8;
    /// The region is the whole client area, made so by one invalidation
    /// that covered all of it (measured: BeginPaint then clips a
    /// CS_PARENTDC child to its parent's area; rectangles that only
    /// together cover the client area do not count, and validating any
    /// part ends it).
    pub const UPDATE_WHOLE: u32 = 16;

    /// RedrawWindow flags the kernel looks at.
    pub const RDW_INVALIDATE: u32 = 0x1;
    pub const RDW_INTERNALPAINT: u32 = 0x2;
    pub const RDW_ERASE: u32 = 0x4;
    pub const RDW_VALIDATE: u32 = 0x8;
    pub const RDW_NOINTERNALPAINT: u32 = 0x10;
    pub const RDW_NOERASE: u32 = 0x20;
    pub const RDW_NOCHILDREN: u32 = 0x40;
    pub const RDW_ALLCHILDREN: u32 = 0x80;
    pub const RDW_FRAME: u32 = 0x400;
    pub const RDW_NOFRAME: u32 = 0x800;

    /// ACTIVATION operations.
    pub const ACT_GET_ACTIVE: u32 = 1;
    pub const ACT_GET_FOCUS: u32 = 2;
    pub const ACT_GET_FOREGROUND: u32 = 3;
    /// Makes hwnd (0: none) the calling thread's active window (and the
    /// foreground window when the thread has the foreground or nobody
    /// has); out: the old active window. No message is sent.
    pub const ACT_SET_ACTIVE: u32 = 4;
    /// Makes hwnd (0: none) the thread's focus window; out: the old one.
    pub const ACT_SET_FOCUS: u32 = 5;
    /// Gives the foreground to hwnd's thread with hwnd its active window;
    /// out: the old foreground window. ACT_FOREGROUND_THREAD in `out`'s
    /// high half reports the old foreground thread.
    pub const ACT_SET_FOREGROUND: u32 = 6;
    /// The thread that has the foreground (0: none).
    pub const ACT_FOREGROUND_THREAD: u32 = 7;
    /// Activation by a click: hwnd becomes the calling thread's active
    /// window and the foreground window, whoever had it; out: the old
    /// active window. The thread that had the foreground gets
    /// [`EV_DEACTIVATE`].
    pub const ACT_TAKE_FOREGROUND: u32 = 8;

    /// [`MSG_EVENT`] kinds (in `msg.message`). The foreground went to
    /// thread `msg.wparam`: the thread's active window is deactivated.
    pub const EV_DEACTIVATE: u32 = 1;
    /// Another thread gave this one the foreground (SetForegroundWindow):
    /// `msg.hwnd` is to be activated; `msg.wparam` had the foreground.
    pub const EV_ACTIVATE: u32 = 2;

    /// A status carrying Win32 error `e` (FACILITY_WIN32 with the error
    /// severity, as HRESULT_FROM_WIN32 does for HRESULTs).
    pub const fn win32_error(e: u32) -> i32 {
        (0xC007_0000 | (e & 0xFFFF)) as i32
    }
    /// The Win32 error a status carries, if it is a [`win32_error`].
    pub const fn error_of(s: i32) -> Option<u32> {
        if s as u32 & 0xFFFF_0000 == 0xC007_0000 { Some(s as u32 & 0xFFFF) } else { None }
    }

    /// `*_LONG` flags: set rather than get (the size goes in the low bits).
    pub const LONG_SET: u32 = 0x100;
    /// `*_LONG`: the caller is an ANSI function (a window procedure read
    /// or written is the ANSI one).
    pub const LONG_ANSI: u32 = 0x200;

    /// [`ClassInfo::flags`], [`WindowInfo::flags`]: the window procedure
    /// takes Unicode messages.
    pub const UNICODE: u32 = 1;
    /// [`ClassInfo::flags`] when registering: one of user32's own classes
    /// (BUTTON, EDIT and the rest), which every module of the process finds
    /// after its own classes.
    pub const SYSTEM_CLASS: u32 = 4;
    /// [`CreateParams::flags`] (in): CreateWindowExA makes the window (a
    /// system class's window then gets its ANSI procedure).
    pub const CREATE_ANSI: u32 = 0x40;
    /// [`WindowInfo::flags`]: DestroyWindow has begun on the window.
    pub const DESTROYING: u32 = 2;
    /// [`WindowInfo::flags`]: the window is a message-only window.
    pub const MESSAGE_ONLY: u32 = 4;
    /// [`WindowInfo::flags`]: the window has not been sized and moved for
    /// the first time (an overlapped window, until it is shown).
    pub const NEED_SIZE: u32 = 0x10;
    /// [`CreateParams::flags`] (in), [`WindowInfo::flags`]: the window has
    /// the frames of programs made before Windows Vista (their subsystem
    /// version is below 6.0): a caption brings no sizing frame.
    pub const LEGACY_FRAME: u32 = 0x20;

    /// DESTROY_WINDOW stages.
    pub const DESTROY_BEGIN: u32 = 0;
    pub const DESTROY_TREE: u32 = 1;
    pub const DESTROY_FREE: u32 = 2;
    /// The window and its descendants, children before parents.
    pub const DESTROY_TREE_POST: u32 = 3;

    /// WINDOW_LONG index of the window's [`WindowInfo::flags`]; setting it
    /// changes only NEED_SIZE.
    pub const INDEX_FLAGS: i32 = -0x1000;

    /// GET_WINDOW commands beyond GW_* (0-6).
    pub const REL_PARENT: u32 = 0x100;
    pub const REL_ROOT: u32 = 0x101;
    pub const REL_ROOT_OWNER: u32 = 0x102;
    /// GetParent: the parent of a child window, the owner of a popup.
    pub const REL_GET_PARENT: u32 = 0x103;
    pub const REL_DESKTOP: u32 = 0x104;
    pub const REL_MESSAGE_ROOT: u32 = 0x105;
    /// 1 if the argument is a descendant of the window.
    pub const REL_IS_CHILD: u32 = 0x106;
    /// The child with the control id in the argument.
    pub const REL_DLG_ITEM: u32 = 0x107;

    /// LIST_WINDOWS: all descendants, not just children.
    pub const LIST_RECURSIVE: u32 = 1;
    /// LIST_WINDOWS, FIND_WINDOW: the parent of message-only windows.
    pub const MESSAGE_PARENT: u64 = u64::MAX - 2;
    /// FIND_WINDOW: the title is given even if empty.
    pub const TITLE_GIVEN: u32 = 0x8000_0000;

    pub const TEXT_SET: u32 = 1;

    pub const PROP_SET: u32 = 0;
    pub const PROP_GET: u32 = 1;
    pub const PROP_REMOVE: u32 = 2;
    pub const PROP_LIST: u32 = 3;
    /// PROP_SET: the key's atom was added for this call (the property keeps
    /// that reference, or drops it if the property existed).
    pub const PROP_OWNED: u32 = 0x100;

    pub const TIMER_SET: u32 = 0;
    pub const TIMER_KILL: u32 = 1;
    /// A system timer (WM_SYSTIMER), apart from the program's timers.
    pub const TIMER_SET_SYSTEM: u32 = 2;
    pub const TIMER_KILL_SYSTEM: u32 = 3;

    /// POST_MESSAGE: the first argument is a thread id.
    pub const POST_THREAD: u32 = 1;
    /// POST_MESSAGE: PostQuitMessage (wParam is the exit code).
    pub const POST_QUIT: u32 = 2;

    pub const REPLY_EARLY: u32 = 1;

    /// QUEUE_INFO queries.
    /// GetQueueStatus(flags): current types << 16 | new types.
    pub const QUEUE_STATUS: u32 = 0;
    /// InSendMessageEx: ISMEX_* of the message being handled.
    pub const QUEUE_IN_SEND: u32 = 1;
    /// The time (ms) of the last message GetMessage/PeekMessage returned.
    pub const QUEUE_MESSAGE_TIME: u32 = 2;
    /// Its point (x in the low 32 bits, y in the high 32 bits).
    pub const QUEUE_MESSAGE_POS: u32 = 3;
    /// Makes sure the thread has a queue.
    pub const QUEUE_CREATE: u32 = 4;
    /// The thread's id and its process's id of a thread id (argument): 1 if
    /// it has a message queue.
    pub const QUEUE_THREAD_HAS_QUEUE: u32 = 5;
    /// WaitForInputIdle: whether a thread of process `argument` has waited
    /// for its messages since it began.
    pub const QUEUE_PROCESS_IDLE: u32 = 6;
    /// Whether thread `argument` is one of the caller's process.
    pub const QUEUE_OWN_THREAD: u32 = 7;

    pub const ATOM_USER: u32 = 0;
    pub const ATOM_GLOBAL: u32 = 1;
    pub const ATOM_ADD: u32 = 0;
    pub const ATOM_FIND: u32 = 1;
    pub const ATOM_DELETE: u32 = 2;
    pub const ATOM_NAME: u32 = 3;

    /// [`MsgCall::flags`] for SEND_MESSAGE.
    /// SendNotifyMessage: do not wait for the answer.
    pub const SEND_NOTIFY: u32 = 1;
    /// SendMessageCallback: the answer goes to `callback` in the sender's
    /// queue.
    pub const SEND_CALLBACK: u32 = 2;
    /// SendMessageTimeout: give up after `timeout` ms.
    pub const SEND_TIMEOUT: u32 = 4;
    /// SMTO_BLOCK: handle no sent message while waiting.
    pub const SEND_BLOCK: u32 = 8;
    /// SMTO_ABORTIFHUNG: fail at once if the receiver seems hung.
    pub const SEND_ABORT_IF_HUNG: u32 = 0x10;
    /// SMTO_NOTIMEOUTIFNOTHUNG.
    pub const SEND_NO_TIMEOUT_IF_NOT_HUNG: u32 = 0x20;
    /// The message's text is ANSI (single bytes), from an *A function.
    pub const SEND_ANSI: u32 = 0x40;
    /// Go on waiting for the answer to the message this thread sent last
    /// (after handling a message that arrived meanwhile).
    pub const SEND_CONTINUE: u32 = 0x80;

    /// [`MsgCall::flags`] for PEEK_MESSAGE: PM_REMOVE.
    pub const PEEK_REMOVE: u32 = 1;
    /// Wait until a message comes (GetMessage, WaitMessage).
    pub const PEEK_WAIT: u32 = 2;
    /// Only wait for new input (WaitMessage): return [`MSG_NONE`] then.
    pub const PEEK_WAIT_ONLY: u32 = 4;
    /// The `PM_QS_*` bits (QS_* << 16) restrict the kinds looked at.
    pub const PEEK_QS_SHIFT: u32 = 16;

    /// [`MsgCall::kind`]: nothing (PeekMessage found no message).
    pub const MSG_NONE: u32 = 0;
    /// A posted message, a timer's or WM_QUIT, in `msg`.
    pub const MSG_POSTED: u32 = 1;
    /// A message sent by another thread, to be handed to `proc` and then
    /// answered with REPLY_MESSAGE; with [`MSG_MARSHALED`] in `flags`, its
    /// data (from another process) is in the buffer, `out_len` bytes.
    pub const MSG_SENT: u32 = 2;
    /// A SendMessageCallback answer: call `proc`(hwnd, message,
    /// `callback_data`, `result`).
    pub const MSG_CALLBACK: u32 = 3;
    /// SEND_MESSAGE: the window is the caller's thread's: call `proc`.
    pub const MSG_SAME_THREAD: u32 = 4;
    /// SEND_MESSAGE: answered: the result is in `result`.
    pub const MSG_DONE: u32 = 5;
    /// An input message from the raw input thread, in `msg`: a key message
    /// as it is to be delivered, or a mouse message for user32 to hit-test
    /// (`out_flags`: `INPUT_*`): `msg.message` is the client message
    /// (WM_MOUSEMOVE ... WM_MOUSEHWHEEL), `msg.hwnd` the window under the
    /// point (or the capture window), `msg.wparam` the MK_* keys (with the
    /// wheel's delta in the high word), the point in `msg.pt_*`.
    pub const MSG_INPUT: u32 = 6;
    /// An activation event (`EV_*` in `msg.message`) for user32 to act
    /// on; it is never the program's message.
    pub const MSG_EVENT: u32 = 7;
    /// The message's data came from another process.
    pub const MSG_MARSHALED: u32 = 0x1000;

    /// ISMEX_* (InSendMessageEx).
    pub const ISMEX_SEND: u32 = 1;
    pub const ISMEX_NOTIFY: u32 = 2;
    pub const ISMEX_CALLBACK: u32 = 4;
    pub const ISMEX_REPLIED: u32 = 8;

    /// QS_* wake bits.
    pub const QS_KEY: u32 = 0x1;
    pub const QS_MOUSEMOVE: u32 = 0x2;
    pub const QS_MOUSEBUTTON: u32 = 0x4;
    pub const QS_POSTMESSAGE: u32 = 0x8;
    pub const QS_TIMER: u32 = 0x10;
    pub const QS_PAINT: u32 = 0x20;
    pub const QS_SENDMESSAGE: u32 = 0x40;
    pub const QS_HOTKEY: u32 = 0x80;
    pub const QS_ALLPOSTMESSAGE: u32 = 0x100;
    pub const QS_RAWINPUT: u32 = 0x400;
    pub const QS_TOUCH: u32 = 0x800;
    pub const QS_POINTER: u32 = 0x1000;
    /// Every QS_* bit a mask may name.
    pub const QS_VALID: u32 = 0x1DFF;

    /// MWMO_* flags.
    pub const MWMO_WAITALL: u32 = 1;
    pub const MWMO_ALERTABLE: u32 = 2;
    pub const MWMO_INPUTAVAILABLE: u32 = 4;

    /// What NtUserRegisterClass takes and NtUserGetClassInfo returns (the
    /// fields of WNDCLASSEX that are not the name).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ClassInfo {
        pub style: u32,
        /// [`UNICODE`].
        pub flags: u32,
        pub wndproc: u64,
        pub cls_extra: i32,
        pub wnd_extra: i32,
        pub instance: u64,
        pub icon: u64,
        pub cursor: u64,
        pub background: u64,
        /// The menu name as the program gave it (a pointer in its memory,
        /// or a resource number).
        pub menu_name: u64,
        pub icon_small: u64,
        pub atom: u32,
        pub reserved: u32,
        /// For a [`SYSTEM_CLASS`]: the procedure windows made by an ANSI
        /// CreateWindowEx get (0: the one procedure).
        pub wndproc_ansi: u64,
    }

    /// NtUserCreateWindow's parameters (in) and results (out).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CreateParams {
        pub ex_style: u32,
        pub style: u32,
        /// Class name or atom, and the name's length.
        pub class: u64,
        pub class_len: u32,
        pub reserved: u32,
        pub x: i32,
        pub y: i32,
        pub cx: i32,
        pub cy: i32,
        /// Parent or owner as the program gave it (0, a window, or
        /// [`MESSAGE_PARENT`]).
        pub parent: u64,
        pub menu: u64,
        pub instance: u64,
        // Out.
        pub hwnd: u64,
        pub wndproc: u64,
        /// [`UNICODE`].
        pub flags: u32,
        /// WS_* and WS_EX_* the window got.
        pub out_style: u32,
        pub out_ex_style: u32,
        /// The extended style CREATESTRUCT gives.
        pub cs_ex_style: u32,
        /// The parent CREATESTRUCT names (the message-only windows' parent
        /// for [`MESSAGE_PARENT`]).
        pub cs_parent: u64,
        /// The position and size CREATESTRUCT gives.
        pub cs: [i32; 4],
        /// The window's rectangle.
        pub window: [i32; 4],
    }

    /// What NtUserQueryWindow returns.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct WindowInfo {
        pub hwnd: u64,
        pub wndproc: u64,
        pub thread: u32,
        pub process: u32,
        pub style: u32,
        pub ex_style: u32,
        /// [`UNICODE`], [`DESTROYING`], [`MESSAGE_ONLY`],
        /// [`NEED_SIZE`].
        pub flags: u32,
        pub atom: u32,
        /// Parent (0 for top-level windows) and owner.
        pub parent: u64,
        pub owner: u64,
        pub instance: u64,
        /// Control id (child windows) or menu.
        pub id: u64,
        pub user_data: u64,
        pub window: [i32; 4],
        pub client: [i32; 4],
        /// The parent's client area's top-left corner (screen).
        pub origin: [i32; 2],
        pub wnd_extra: u32,
        pub reserved: u32,
    }

    /// A message as the queue functions hand it over (MSG's fields).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct Message {
        pub hwnd: u64,
        pub message: u32,
        pub time: u32,
        pub wparam: u64,
        pub lparam: u64,
        pub pt_x: i32,
        pub pt_y: i32,
    }

    /// The in/out block of NtUserSendMessage and NtUserPeekMessage.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct MsgCall {
        // In (SEND: the message; PEEK: the filter in hwnd, min, max).
        pub hwnd: u64,
        pub message: u32,
        /// `SEND_*` or `PEEK_*` flags.
        pub flags: u32,
        pub wparam: u64,
        pub lparam: u64,
        pub min: u32,
        pub max: u32,
        /// SEND_TIMEOUT: milliseconds.
        pub timeout: u32,
        pub buffer_cap: u32,
        /// Where the data of a marshaled message goes (`buffer_cap` bytes).
        pub buffer: u64,
        /// SEND_CALLBACK: the callback and its data.
        pub callback: u64,
        pub callback_data: u64,
        // Out.
        /// `MSG_*`.
        pub kind: u32,
        /// [`UNICODE`]: `proc` takes Unicode; [`MSG_MARSHALED`]; and for a
        /// sent message [`SEND_ANSI`] if its text is ANSI.
        pub out_flags: u32,
        pub result: i64,
        pub proc: u64,
        /// Bytes of marshaled data (or the size needed, with
        /// STATUS_BUFFER_TOO_SMALL).
        pub out_len: u64,
        pub msg: Message,
    }
}

/// System call numbers. Must match the stubs in `win/ntdll` and
/// `user/src/lib.rs`, and the dispatcher in `kernel/src/syscall.rs`.
pub mod sys {
    // ------------------------------------------------- Phase 2 and 3 ----
    pub const NT_TERMINATE_PROCESS: u32 = 0;
    pub const NT_TERMINATE_THREAD: u32 = 1;
    pub const NT_CLOSE: u32 = 2;
    pub const NT_YIELD_EXECUTION: u32 = 3;
    pub const NT_DELAY_EXECUTION: u32 = 4;
    pub const NT_ALLOCATE_VIRTUAL_MEMORY: u32 = 5;
    pub const NT_FREE_VIRTUAL_MEMORY: u32 = 6;
    pub const NT_PROTECT_VIRTUAL_MEMORY: u32 = 7;
    /// NtCreateEvent(out handle, access, object attributes (may name it),
    /// type (0 notification, 1 synchronization), initial state).
    pub const NT_CREATE_EVENT: u32 = 8;
    pub const NT_SET_EVENT: u32 = 9;
    pub const NT_RESET_EVENT: u32 = 10;
    /// NtWaitForSingleObject(handle, alertable, timeout*): any waitable
    /// object (event, mutant, semaphore, process, thread, timer).
    pub const NT_WAIT_FOR_SINGLE_OBJECT: u32 = 11;
    /// OpCreateThread(out handle, start, arg1, arg2, stack reserve): a
    /// thread entering user mode at `start(arg1, arg2)` with no ntdll
    /// involvement (boot programs).
    pub const OP_CREATE_THREAD: u32 = 12;
    pub const NT_QUERY_PERFORMANCE_COUNTER: u32 = 13;
    /// OpDebugPrint(text, length): one line per `\n` to the kernel log.
    pub const OP_DEBUG_PRINT: u32 = 14;
    pub const NT_GET_CURRENT_PROCESSOR_NUMBER: u32 = 15;
    /// OpCreateProcess(out handle, name, name length, argument): starts a
    /// boot program from the initrd or an `X:\path.exe` (Phase 2 style).
    pub const OP_CREATE_PROCESS: u32 = 16;
    /// OpQueryExitStatus(handle, out status) for a process or thread.
    pub const OP_QUERY_EXIT_STATUS: u32 = 17;
    pub const NT_CREATE_FILE: u32 = 18;
    pub const NT_READ_FILE: u32 = 19;
    pub const NT_WRITE_FILE: u32 = 20;
    pub const NT_QUERY_INFORMATION_FILE: u32 = 21;
    pub const NT_SET_INFORMATION_FILE: u32 = 22;
    pub const NT_QUERY_DIRECTORY_FILE: u32 = 23;
    pub const NT_FLUSH_BUFFERS_FILE: u32 = 24;

    // ------------------------------------------------ memory, sections ----
    // Every service below that takes a process handle accepts only the
    // caller's own process (-1 or a handle to itself), except where noted:
    // no process can read, write, map into or start threads in another.

    /// NtQueryVirtualMemory(process, base, class, out, length, out length).
    /// Classes: 0 MemoryBasicInformation, 2 MemoryMappedFilenameInformation
    /// (images only).
    pub const NT_QUERY_VIRTUAL_MEMORY: u32 = 25;
    /// NtCreateSection(out handle, access, object attributes (a name in
    /// `\BaseNamedObjects`), maximum size* or 0, page protection,
    /// allocation attributes (SEC_IMAGE, SEC_COMMIT, SEC_RESERVE), file
    /// handle or 0 for memory).
    pub const NT_CREATE_SECTION: u32 = 26;
    /// NtOpenSection(out handle, access, object attributes): named sections
    /// and `\KnownDlls\<name>` (system DLL images from the initrd).
    pub const NT_OPEN_SECTION: u32 = 27;
    /// NtMapViewOfSection(section, process, base* (in/out; 0 = anywhere,
    /// else 64 KiB aligned), zero bits, commit size, section offset* or 0
    /// (64 KiB aligned), view size* (in/out; 0 = to the end), inherit
    /// disposition, allocation type, protection). Returns
    /// STATUS_IMAGE_NOT_AT_BASE when an image was mapped (and relocated)
    /// elsewhere than its preferred base.
    pub const NT_MAP_VIEW_OF_SECTION: u32 = 28;
    /// NtUnmapViewOfSection(process, any address in the view).
    pub const NT_UNMAP_VIEW_OF_SECTION: u32 = 29;
    /// NtFlushInstructionCache(process, base, size).
    pub const NT_FLUSH_INSTRUCTION_CACHE: u32 = 30;

    // ------------------------------------------ processes and threads ----
    /// OpCreateUserProcess(out process handle, out thread handle, image path
    /// (UNICODE_STRING*, an NT path such as `\??\C:\dir\app.exe`), process
    /// parameters (RTL_USER_PROCESS_PARAMETERS*, normalized or not), flags
    /// ([`CREATE_SUSPENDED`], [`CREATE_INHERIT_HANDLES`]), out CLIENT_ID* or
    /// 0, what [`CREATE_FAMILY`] says). The child gets its own copy of the
    /// parameters and environment.
    pub const OP_CREATE_USER_PROCESS: u32 = 31;
    /// NtCreateThreadEx(out handle, access, object attributes, process,
    /// start routine, argument, flags ([`CREATE_SUSPENDED`]), zero bits,
    /// stack commit, stack reserve, attribute list (ignored)). In a process
    /// with ntdll the thread enters `LdrInitializeThunk(start, argument)`.
    pub const NT_CREATE_THREAD_EX: u32 = 32;
    /// NtResumeThread(thread, out previous suspend count* or 0): lowers
    /// the suspend count of a thread of the caller's process; the thread
    /// goes on (or starts, if it was created suspended) at 0. Of another
    /// process's threads only one created suspended that has not started
    /// yet (the first thread of a child process) can be resumed.
    pub const NT_RESUME_THREAD: u32 = 33;
    /// NtContinue(CONTEXT*, test alert): the calling thread resumes the
    /// context (as selected by ContextFlags). Does not return on success.
    /// With test alert, the APCs queued to the thread run first.
    pub const NT_CONTINUE: u32 = 34;
    /// NtRaiseException(EXCEPTION_RECORD*, CONTEXT*, first chance). With
    /// first chance FALSE (no handler took it) the process exits with the
    /// exception code.
    pub const NT_RAISE_EXCEPTION: u32 = 35;
    /// NtQueryInformationProcess(process, class, out, length, out length):
    /// the caller's own process or a child it holds a handle to.
    pub const NT_QUERY_INFORMATION_PROCESS: u32 = 36;
    /// NtSetInformationProcess(process, class, in, length).
    pub const NT_SET_INFORMATION_PROCESS: u32 = 37;
    /// NtQueryInformationThread(thread, class, out, length, out length).
    pub const NT_QUERY_INFORMATION_THREAD: u32 = 38;
    /// NtSetInformationThread(thread, class, in, length).
    pub const NT_SET_INFORMATION_THREAD: u32 = 39;

    // ------------------------------------------------------- objects ----
    /// NtDuplicateObject(source process, source handle, target process,
    /// out target handle* or 0, access, handle attributes, options
    /// (DUPLICATE_CLOSE_SOURCE 1, DUPLICATE_SAME_ACCESS 2)), within the
    /// caller's own handle table.
    pub const NT_DUPLICATE_OBJECT: u32 = 40;
    /// NtQueryObject(handle, class (0 basic, 2 type, 4 handle flags), out,
    /// length, out length).
    pub const NT_QUERY_OBJECT: u32 = 41;
    /// NtSetInformationObject(handle, class (4 = ObjectHandleFlagInformation
    /// {inherit: u8, protect from close: u8}), in, length).
    pub const NT_SET_INFORMATION_OBJECT: u32 = 42;

    // ----------------------------------------------- synchronisation ----
    /// NtOpenEvent(out handle, access, object attributes).
    pub const NT_OPEN_EVENT: u32 = 43;
    /// NtPulseEvent(event, out previous state* or 0).
    pub const NT_PULSE_EVENT: u32 = 44;
    /// NtCreateMutant(out handle, access, object attributes, initial owner).
    pub const NT_CREATE_MUTANT: u32 = 45;
    /// NtOpenMutant(out handle, access, object attributes).
    pub const NT_OPEN_MUTANT: u32 = 46;
    /// NtReleaseMutant(mutant, out previous count* or 0).
    pub const NT_RELEASE_MUTANT: u32 = 47;
    /// NtCreateSemaphore(out handle, access, object attributes, initial,
    /// maximum).
    pub const NT_CREATE_SEMAPHORE: u32 = 48;
    /// NtOpenSemaphore(out handle, access, object attributes).
    pub const NT_OPEN_SEMAPHORE: u32 = 49;
    /// NtReleaseSemaphore(semaphore, count, out previous count* or 0).
    pub const NT_RELEASE_SEMAPHORE: u32 = 50;
    /// NtWaitForMultipleObjects(count (<= 64), handles*, wait type (0 all,
    /// 1 any), alertable, timeout*). Returns STATUS_WAIT_0 + index for
    /// wait-any, STATUS_ABANDONED_WAIT_0 + index for an abandoned mutant.
    pub const NT_WAIT_FOR_MULTIPLE_OBJECTS: u32 = 51;
    /// NtSignalAndWaitForSingleObject(signal, wait, alertable, timeout*).
    pub const NT_SIGNAL_AND_WAIT_FOR_SINGLE_OBJECT: u32 = 52;
    /// NtWaitForAlertByThreadId(address hint, timeout*): returns
    /// STATUS_ALERTED when alerted, STATUS_TIMEOUT on timeout. An alert sent
    /// before the wait makes the next wait return at once.
    pub const NT_WAIT_FOR_ALERT_BY_THREAD_ID: u32 = 53;
    /// NtAlertThreadByThreadId(thread id): a thread of the caller's process.
    pub const NT_ALERT_THREAD_BY_THREAD_ID: u32 = 54;
    /// NtCreateTimer(out handle, access, object attributes, type (0
    /// notification, 1 synchronization)).
    pub const NT_CREATE_TIMER: u32 = 55;
    /// Flag in NtCreateTimer's type (OpOS's own): a high-resolution timer.
    pub const TIMER_HIGH_RESOLUTION: u32 = 0x8000_0000;
    /// NtOpenTimer(out handle, access, object attributes).
    pub const NT_OPEN_TIMER: u32 = 56;
    /// NtSetTimer(timer, due time*, APC routine or 0, APC context, resume,
    /// period (ms), out previous state* or 0). With a routine, each
    /// expiry queues it as an APC to the calling thread:
    /// `routine(context, low 32 bits, high 32 bits of the expiry time)`.
    pub const NT_SET_TIMER: u32 = 57;
    /// NtCancelTimer(timer, out current state* or 0).
    pub const NT_CANCEL_TIMER: u32 = 58;

    // ------------------------------------------------- time and system ----
    /// NtQuerySystemTime(out FILETIME*): UTC.
    pub const NT_QUERY_SYSTEM_TIME: u32 = 59;
    /// NtQuerySystemInformation(class, out, length, out length).
    pub const NT_QUERY_SYSTEM_INFORMATION: u32 = 60;
    /// NtFlushProcessWriteBuffers().
    pub const NT_FLUSH_PROCESS_WRITE_BUFFERS: u32 = 61;

    // ------------------------------------------- files and devices ----
    /// NtQueryVolumeInformationFile(handle, IO_STATUS_BLOCK*, out, length,
    /// class).
    pub const NT_QUERY_VOLUME_INFORMATION_FILE: u32 = 62;
    /// NtDeviceIoControlFile(handle, event, APC routine (must be 0), APC
    /// context, IO_STATUS_BLOCK*, code, in, in length, out, out length).
    pub const NT_DEVICE_IO_CONTROL_FILE: u32 = 63;
    /// NtFsControlFile: same arguments as NtDeviceIoControlFile.
    pub const NT_FS_CONTROL_FILE: u32 = 64;
    /// NtQueryAttributesFile(object attributes, out FILE_BASIC_INFORMATION*).
    pub const NT_QUERY_ATTRIBUTES_FILE: u32 = 65;
    /// NtQueryFullAttributesFile(object attributes, out
    /// FILE_NETWORK_OPEN_INFORMATION*).
    pub const NT_QUERY_FULL_ATTRIBUTES_FILE: u32 = 66;
    /// OpCreatePipe(out read handle, out write handle, buffer size (0 =
    /// default), handle attributes (OBJ_INHERIT 2 applies to both)).
    pub const OP_CREATE_PIPE: u32 = 67;

    // ----------------------------------------------------- registry ----
    /// NtCreateKey(out handle, access, object attributes, title index,
    /// class*, options, out disposition* or 0).
    pub const NT_CREATE_KEY: u32 = 68;
    /// NtOpenKey(out handle, access, object attributes).
    pub const NT_OPEN_KEY: u32 = 69;
    /// NtDeleteKey(key).
    pub const NT_DELETE_KEY: u32 = 70;
    /// NtSetValueKey(key, name*, title index, type, data, size).
    pub const NT_SET_VALUE_KEY: u32 = 71;
    /// NtQueryValueKey(key, name*, class, out, length, out length).
    pub const NT_QUERY_VALUE_KEY: u32 = 72;
    /// NtDeleteValueKey(key, name*).
    pub const NT_DELETE_VALUE_KEY: u32 = 73;
    /// NtEnumerateKey(key, index, class, out, length, out length).
    pub const NT_ENUMERATE_KEY: u32 = 74;
    /// NtEnumerateValueKey(key, index, class, out, length, out length).
    pub const NT_ENUMERATE_VALUE_KEY: u32 = 75;
    /// NtQueryKey(key, class, out, length, out length).
    pub const NT_QUERY_KEY: u32 = 76;
    /// NtFlushKey(key).
    pub const NT_FLUSH_KEY: u32 = 77;

    // ------------------------------------------- APCs and suspension ----
    /// NtQueueApcThread(thread, routine, argument 1, argument 2, argument
    /// 3): a thread of the caller's own process. The routine runs in that
    /// thread, in user mode, as `routine(argument 1, argument 2, argument
    /// 3, CONTEXT*)`, when it next waits alertably (its wait then returns
    /// STATUS_USER_APC) or calls NtTestAlert.
    pub const NT_QUEUE_APC_THREAD: u32 = 78;
    /// NtTestAlert(): runs the APCs queued to the caller now.
    pub const NT_TEST_ALERT: u32 = 79;
    /// NtSuspendThread(thread, out previous suspend count* or 0): a thread
    /// of the caller's own process (the caller itself too).
    pub const NT_SUSPEND_THREAD: u32 = 80;

    // ------------------------------------- named pipes, completion ports ----
    /// NtCreateNamedPipeFile(out handle, access, object attributes,
    /// IO_STATUS_BLOCK*, share, disposition (FILE_CREATE: first instance
    /// only; FILE_OPEN_IF), create options, type (1 message), read mode (1
    /// message), completion mode (1 non-blocking), maximum instances
    /// (u32::MAX unlimited), inbound quota, outbound quota, default
    /// timeout*). The name is `\??\pipe\name`.
    pub const NT_CREATE_NAMED_PIPE_FILE: u32 = 81;
    /// NtCreateIoCompletion(out handle, access, object attributes or 0,
    /// concurrency).
    pub const NT_CREATE_IO_COMPLETION: u32 = 82;
    /// NtSetIoCompletion(port, key, context, status, information).
    pub const NT_SET_IO_COMPLETION: u32 = 83;
    /// NtRemoveIoCompletion(port, out key*, out context*, out
    /// IO_STATUS_BLOCK*, timeout* or 0).
    pub const NT_REMOVE_IO_COMPLETION: u32 = 84;
    /// NtRemoveIoCompletionEx(port, out entries (key, context, status,
    /// information: 32 bytes each), count, out removed*, timeout* or 0,
    /// alertable).
    pub const NT_REMOVE_IO_COMPLETION_EX: u32 = 85;
    /// NtCancelIoFile(file, IO_STATUS_BLOCK*).
    pub const NT_CANCEL_IO_FILE: u32 = 86;
    /// NtCancelIoFileEx(file, request IO_STATUS_BLOCK* or 0, IO_STATUS_BLOCK*).
    pub const NT_CANCEL_IO_FILE_EX: u32 = 87;
    /// NtFlushVirtualMemory(process, base* (in/out), size* (in/out),
    /// IO_STATUS_BLOCK*): writes the pages views of a file wrote in the
    /// range back to the file (FlushViewOfFile).
    pub const NT_FLUSH_VIRTUAL_MEMORY: u32 = 88;
    /// NtOpenProcess(out handle, access, object attributes* or 0 (only
    /// OBJ_INHERIT is looked at), CLIENT_ID*): a process by its id, with
    /// the access asked for (generic rights mapped, MAXIMUM_ALLOWED gives
    /// all). The idle process (0) and an id no process has are
    /// STATUS_INVALID_CID, the System process (4) STATUS_ACCESS_DENIED. A
    /// process that has exited can be opened while handles to it remain.
    pub const NT_OPEN_PROCESS: u32 = 89;
    /// OpGenRandom(buffer, length): fills the caller's buffer with bytes
    /// from the kernel's ChaCha20 generator (`RtlGenRandom`, `rand_s`).
    /// STATUS_ACCESS_VIOLATION if the buffer is not writable (bytes before
    /// the bad page may have been written).
    pub const OP_GEN_RANDOM: u32 = 90;

    /// OpOS's own allocation type for NtAllocateVirtualMemory, only with
    /// MEM_RESERVE and PAGE_READWRITE: a stack, whose pages are committed
    /// when they are touched and whose lowest one is its guard (fibers).
    pub const MEM_STACK: u32 = 0x0400_0000;

    /// NtReadVirtualMemory(process, base, buffer, size, out copied* or 0).
    pub const NT_READ_VIRTUAL_MEMORY: u32 = 91;
    /// NtWriteVirtualMemory(process, base, buffer, size, out copied* or 0).
    pub const NT_WRITE_VIRTUAL_MEMORY: u32 = 92;
    /// NtOpenThread(out handle, access, object attributes*, CLIENT_ID*).
    pub const NT_OPEN_THREAD: u32 = 93;

    /// NtLockFile(file, event, APC routine, APC context, IO_STATUS_BLOCK*,
    /// offset*, length*, key, fail immediately, exclusive).
    pub const NT_LOCK_FILE: u32 = 94;
    /// NtUnlockFile(file, IO_STATUS_BLOCK*, offset*, length*, key).
    pub const NT_UNLOCK_FILE: u32 = 95;
    /// NtCancelSynchronousIoFile(thread, request IO_STATUS_BLOCK* or 0,
    /// IO_STATUS_BLOCK*).
    pub const NT_CANCEL_SYNCHRONOUS_IO_FILE: u32 = 96;
    /// NtNotifyChangeDirectoryFile(file, event, APC routine, APC context,
    /// IO_STATUS_BLOCK*, buffer*, length, filter, with subdirectories).
    pub const NT_NOTIFY_CHANGE_DIRECTORY_FILE: u32 = 97;
    /// NtLockVirtualMemory(process, base*, size*, kind).
    pub const NT_LOCK_VIRTUAL_MEMORY: u32 = 98;
    /// NtUnlockVirtualMemory(process, base*, size*, kind).
    pub const NT_UNLOCK_VIRTUAL_MEMORY: u32 = 99;
    /// NtCreateJobObject(out handle, access, object attributes).
    pub const NT_CREATE_JOB_OBJECT: u32 = 100;
    /// NtOpenJobObject(out handle, access, object attributes).
    pub const NT_OPEN_JOB_OBJECT: u32 = 101;
    /// NtAssignProcessToJobObject(job, process).
    pub const NT_ASSIGN_PROCESS_TO_JOB_OBJECT: u32 = 102;
    /// NtTerminateJobObject(job, exit status).
    pub const NT_TERMINATE_JOB_OBJECT: u32 = 103;
    /// NtIsProcessInJob(process, job or 0 for any).
    pub const NT_IS_PROCESS_IN_JOB: u32 = 104;
    /// NtQueryInformationJobObject(job or 0 for the caller's, class,
    /// buffer*, length, out length*).
    pub const NT_QUERY_INFORMATION_JOB_OBJECT: u32 = 105;
    /// NtSetInformationJobObject(job, class, buffer*, length).
    pub const NT_SET_INFORMATION_JOB_OBJECT: u32 = 106;
    /// NtNotifyChangeKey(key, event, APC routine, APC context,
    /// IO_STATUS_BLOCK*, filter, with subkeys, buffer*, length,
    /// asynchronous).
    pub const NT_NOTIFY_CHANGE_KEY: u32 = 107;
    /// NtGetContextThread(thread, CONTEXT*).
    pub const NT_GET_CONTEXT_THREAD: u32 = 108;
    /// NtSetContextThread(thread, CONTEXT*).
    pub const NT_SET_CONTEXT_THREAD: u32 = 109;
    /// NtQueryEvent(event, class 0, buffer*, length, out length* or 0).
    pub const NT_QUERY_EVENT: u32 = 110;
    /// NtQueryMutant(mutant, class 0, buffer*, length, out length* or 0).
    pub const NT_QUERY_MUTANT: u32 = 111;
    /// NtQuerySemaphore(semaphore, class 0, buffer*, length, out length* or 0).
    pub const NT_QUERY_SEMAPHORE: u32 = 112;
    /// NtQueryTimer(timer, class 0, buffer*, length, out length* or 0).
    pub const NT_QUERY_TIMER: u32 = 113;
    /// NtAllocateLocallyUniqueId(LUID*).
    pub const NT_ALLOCATE_LOCALLY_UNIQUE_ID: u32 = 114;
    /// NtOpenDirectoryObject(out handle, access, object attributes*).
    pub const NT_OPEN_DIRECTORY_OBJECT: u32 = 115;
    /// NtQueryDirectoryObject(directory, buffer*, length, one only,
    /// from the start, position*, out length* or 0).
    pub const NT_QUERY_DIRECTORY_OBJECT: u32 = 116;
    /// NtOpenSymbolicLinkObject(out handle, access, object attributes*).
    pub const NT_OPEN_SYMBOLIC_LINK_OBJECT: u32 = 117;
    /// NtQuerySymbolicLinkObject(link, UNICODE_STRING*, out length*
    /// or 0).
    pub const NT_QUERY_SYMBOLIC_LINK_OBJECT: u32 = 118;

    /// One past the highest system call number.
    pub const COUNT: u32 = 119;

    /// Set in `eax` together with the service number when the arguments
    /// are passed as a block: `rdx` points at an array of 64-bit values and
    /// `r8` holds their count (at most [`MAX_ARGS`]). ntdll always calls
    /// this way; the boot programs use the register-and-stack convention.
    pub const ARGS_IN_BLOCK: u32 = 0x8000_0000;
    /// Set with [`ARGS_IN_BLOCK`]: the first four arguments are also in
    /// `r10`, `r9`, `rsi` and `rdi`, so the kernel reads only the rest from
    /// the block (each read of user memory costs about 70 ns under QEMU's
    /// TCG, a register nothing).
    pub const ARGS_IN_REGS: u32 = 0x4000_0000;
    /// Most arguments a service takes.
    pub const MAX_ARGS: usize = 16;

    /// Flags of OpCreateUserProcess and NtCreateThreadEx.
    pub const CREATE_SUSPENDED: u32 = 1;
    pub const CREATE_INHERIT_HANDLES: u32 = 2;
    /// OpCreateUserProcess: the parameters' standard handles are the
    /// parent's, to be copied into the child (CreateProcess without
    /// STARTF_USESTDHANDLES), not values the child inherits.
    pub const CREATE_COPY_STD_HANDLES: u32 = 4;
    /// OpCreateUserProcess: a console of its own for a console program
    /// (CREATE_NEW_CONSOLE, CREATE_NO_WINDOW).
    pub const CREATE_NEW_CONSOLE: u32 = 8;
    /// OpCreateUserProcess: no console (DETACHED_PROCESS).
    pub const CREATE_NO_CONSOLE: u32 = 0x10;
    /// OpCreateUserProcess: a new process group, Ctrl+C ignored
    /// (CREATE_NEW_PROCESS_GROUP).
    pub const CREATE_NEW_GROUP: u32 = 0x20;
    /// OpCreateUserProcess: write the id of the console made for the child
    /// (0 if none was) after the CLIENT_ID, as a third u64.
    pub const CREATE_CONSOLE_ID: u32 = 0x40;
    /// OpCreateUserProcess: the child starts with the default error mode,
    /// not its parent's (CREATE_DEFAULT_ERROR_MODE).
    pub const CREATE_DEFAULT_ERROR_MODE: u32 = 0x80;
    /// OpCreateUserProcess: the child's PROCESS_PRIORITY_CLASS number in
    /// bits 8-10; 0: what its parent's class gives.
    pub const CREATE_CLASS_SHIFT: u32 = 8;
    /// OpCreateUserProcess: a seventh argument points at five u64: the parent
    /// process's handle (0: the caller), the address and number of the
    /// handles to inherit (address 0: all inheritable ones), and the address
    /// and number of handles to jobs to put the child in.
    pub const CREATE_FAMILY: u32 = 0x800;
    /// OpCreateUserProcess: the child leaves its parent's jobs
    /// (CREATE_BREAKAWAY_FROM_JOB).
    pub const CREATE_BREAKAWAY: u32 = 0x1000;

    /// NtFsControlFile's code of OpOS's own for either end of a pipe: writes
    /// the ids of the processes at the client's end (0: no client has
    /// connected) and at the server's, two u64.
    pub const FSCTL_PIPE_PROCESSES: u32 = 0x0011_2400;

    /// NtSetInformationThread's classes of OpOS's own; both take a u32.
    ///
    /// avrt's: the thread's priority as a multimedia thread, 16 to 23, for
    /// a bounded share of each processor; 0: an ordinary thread again. The
    /// mixer alone may ask for 24, for its own threads and with no such
    /// bound (STATUS_ACCESS_DENIED for others).
    pub const THREAD_MULTIMEDIA_PRIORITY: u32 = 0x4F01;
    /// SetThreadPriority's background mode, for the calling thread: 1
    /// begins it, 0 ends it (STATUS_UNSUCCESSFUL if that is so already).
    pub const THREAD_BACKGROUND_MODE: u32 = 0x4F02;

    /// Query classes of OpOS's own. NtQueryInformationThread's and
    /// NtQueryInformationProcess's: the time-stamp counter's ticks spent in
    /// the thread, or in all of the process's (a u64).
    pub const THREAD_CYCLES: u32 = 0x4F03;
    pub const PROCESS_CYCLES: u32 = 0x4F04;
    /// NtQuerySystemInformation's: the ticks each processor was idle (u64s).
    pub const SYSTEM_IDLE_CYCLES: u32 = 0x4F06;
    /// NtQueryVirtualMemory's: the kernel's path of the file that the image
    /// or the view at an address is from, a UNICODE_STRING with its text.
    pub const MEMORY_FILE_PATH: u64 = 0x4F05;
}

/// Byte offsets in the x64 TEB (0x1838 bytes; OpOS maps two pages).
pub mod teb {
    pub const EXCEPTION_LIST: usize = 0x000;
    pub const STACK_BASE: usize = 0x008;
    pub const STACK_LIMIT: usize = 0x010;
    pub const FIBER_DATA: usize = 0x020;
    /// FiberData of a thread that never was a fiber (NT_TIB.Version, 30.0).
    pub const NO_FIBER: u64 = 0x1E00;
    pub const ARBITRARY_USER_POINTER: usize = 0x028;
    pub const SELF: usize = 0x030;
    pub const ENVIRONMENT_POINTER: usize = 0x038;
    pub const CLIENT_ID_PROCESS: usize = 0x040;
    pub const CLIENT_ID_THREAD: usize = 0x048;
    pub const THREAD_LOCAL_STORAGE_POINTER: usize = 0x058;
    pub const PEB: usize = 0x060;
    pub const LAST_ERROR_VALUE: usize = 0x068;
    pub const COUNT_OF_OWNED_CRITICAL_SECTIONS: usize = 0x06C;
    pub const CURRENT_LOCALE: usize = 0x108;
    pub const EXCEPTION_CODE: usize = 0x2C0;
    pub const ACTIVATION_CONTEXT_STACK_POINTER: usize = 0x2C8;
    pub const LAST_STATUS_VALUE: usize = 0x1250;
    pub const STATIC_UNICODE_STRING: usize = 0x1258;
    pub const STATIC_UNICODE_BUFFER: usize = 0x1268;
    /// WCHARs in the static Unicode buffer (MAX_PATH + 1).
    pub const STATIC_UNICODE_BUFFER_LEN: usize = 261;
    pub const DEALLOCATION_STACK: usize = 0x1478;
    pub const TLS_SLOTS: usize = 0x1480;
    pub const TLS_SLOT_COUNT: usize = 64;
    pub const TLS_LINKS: usize = 0x1680;
    pub const HARD_ERROR_MODE: usize = 0x16B0;
    /// WinSockData: ws2_32's per-thread state (OpOS: the thread's event
    /// for blocking socket calls).
    pub const WINSOCK_DATA: usize = 0x1738;
    pub const GUARANTEED_STACK_BYTES: usize = 0x1748;
    /// ReservedForPerf: kernel32 keeps the thread's execution state there
    /// (OpOS).
    pub const EXECUTION_STATE: usize = 0x1750;
    pub const WAITING_ON_LOADER_LOCK: usize = 0x1760;
    pub const TLS_EXPANSION_SLOTS: usize = 0x1780;
    pub const TLS_EXPANSION_SLOT_COUNT: usize = 1024;
    pub const FLS_DATA: usize = 0x17C8;
    pub const SAME_TEB_FLAGS: usize = 0x17EE;
    pub const RESERVED_FOR_CRT: usize = 0x1820;
    pub const SIZE: usize = 0x1838;
    /// Bytes OpOS maps for a TEB.
    pub const MAPPED: usize = 0x2000;
}

/// Byte offsets in the x64 PEB (OpOS maps one page).
pub mod peb {
    pub const BEING_DEBUGGED: usize = 0x002;
    pub const IMAGE_BASE_ADDRESS: usize = 0x010;
    pub const LDR: usize = 0x018;
    pub const PROCESS_PARAMETERS: usize = 0x020;
    pub const PROCESS_HEAP: usize = 0x030;
    pub const FAST_PEB_LOCK: usize = 0x038;
    pub const API_SET_MAP: usize = 0x068;
    pub const TLS_EXPANSION_COUNTER: usize = 0x070;
    pub const TLS_BITMAP: usize = 0x078;
    pub const TLS_BITMAP_BITS: usize = 0x080;
    pub const NUMBER_OF_PROCESSORS: usize = 0x0B8;
    pub const NT_GLOBAL_FLAG: usize = 0x0BC;
    pub const HEAP_SEGMENT_RESERVE: usize = 0x0C8;
    pub const HEAP_SEGMENT_COMMIT: usize = 0x0D0;
    pub const NUMBER_OF_HEAPS: usize = 0x0E8;
    pub const MAXIMUM_NUMBER_OF_HEAPS: usize = 0x0EC;
    pub const PROCESS_HEAPS: usize = 0x0F0;
    pub const LOADER_LOCK: usize = 0x110;
    pub const OS_MAJOR_VERSION: usize = 0x118;
    pub const OS_MINOR_VERSION: usize = 0x11C;
    pub const OS_BUILD_NUMBER: usize = 0x120;
    pub const OS_CSD_VERSION: usize = 0x122;
    pub const OS_PLATFORM_ID: usize = 0x124;
    pub const IMAGE_SUBSYSTEM: usize = 0x128;
    pub const IMAGE_SUBSYSTEM_MAJOR_VERSION: usize = 0x12C;
    pub const IMAGE_SUBSYSTEM_MINOR_VERSION: usize = 0x130;
    pub const ACTIVE_PROCESS_AFFINITY_MASK: usize = 0x138;
    pub const TLS_EXPANSION_BITMAP: usize = 0x238;
    pub const TLS_EXPANSION_BITMAP_BITS: usize = 0x240;
    pub const SESSION_ID: usize = 0x2C0;
    pub const CSD_VERSION: usize = 0x2E8;
    pub const MINIMUM_STACK_COMMIT: usize = 0x318;
    pub const SIZE: usize = 0x7C8;

    /// The Windows version OpOS reports: Windows 10 22H2.
    pub const OS_MAJOR: u32 = 10;
    pub const OS_MINOR: u32 = 0;
    pub const OS_BUILD: u16 = 19045;
    pub const VER_PLATFORM_WIN32_NT: u32 = 2;
}

/// Byte offsets in RTL_USER_PROCESS_PARAMETERS (x64).
pub mod params {
    pub const MAXIMUM_LENGTH: usize = 0x000;
    pub const LENGTH: usize = 0x004;
    pub const FLAGS: usize = 0x008;
    pub const DEBUG_FLAGS: usize = 0x00C;
    pub const CONSOLE_HANDLE: usize = 0x010;
    pub const CONSOLE_FLAGS: usize = 0x018;
    pub const STANDARD_INPUT: usize = 0x020;
    pub const STANDARD_OUTPUT: usize = 0x028;
    pub const STANDARD_ERROR: usize = 0x030;
    /// CURDIR { UNICODE_STRING DosPath; HANDLE Handle; }
    pub const CURRENT_DIRECTORY: usize = 0x038;
    pub const CURRENT_DIRECTORY_HANDLE: usize = 0x048;
    pub const DLL_PATH: usize = 0x050;
    pub const IMAGE_PATH_NAME: usize = 0x060;
    pub const COMMAND_LINE: usize = 0x070;
    pub const ENVIRONMENT: usize = 0x080;
    pub const STARTING_X: usize = 0x088;
    pub const STARTING_Y: usize = 0x08C;
    pub const COUNT_X: usize = 0x090;
    pub const COUNT_Y: usize = 0x094;
    pub const COUNT_CHARS_X: usize = 0x098;
    pub const COUNT_CHARS_Y: usize = 0x09C;
    pub const FILL_ATTRIBUTE: usize = 0x0A0;
    pub const WINDOW_FLAGS: usize = 0x0A4;
    pub const SHOW_WINDOW_FLAGS: usize = 0x0A8;
    pub const WINDOW_TITLE: usize = 0x0B0;
    pub const DESKTOP_INFO: usize = 0x0C0;
    pub const SHELL_INFO: usize = 0x0D0;
    /// STARTUPINFO.cbReserved2/lpReserved2 travel here (the C runtimes pass
    /// their inherited file descriptors this way).
    pub const RUNTIME_DATA: usize = 0x0E0;
    pub const CURRENT_DIRECTORIES: usize = 0x0F0;
    pub const ENVIRONMENT_SIZE: usize = 0x3F0;
    pub const ENVIRONMENT_VERSION: usize = 0x3F8;
    pub const SIZE: usize = 0x440;

    /// The block holds absolute pointers (else offsets from its start).
    pub const FLAG_NORMALIZED: u32 = 0x01;
}

/// The x64 CONTEXT record (0x4D0 bytes, 16-byte aligned).
pub mod context {
    pub const P1_HOME: usize = 0x00;
    pub const CONTEXT_FLAGS: usize = 0x30;
    pub const MX_CSR: usize = 0x34;
    pub const SEG_CS: usize = 0x38;
    pub const SEG_DS: usize = 0x3A;
    pub const SEG_ES: usize = 0x3C;
    pub const SEG_FS: usize = 0x3E;
    pub const SEG_GS: usize = 0x40;
    pub const SEG_SS: usize = 0x42;
    pub const EFLAGS: usize = 0x44;
    pub const DR0: usize = 0x48;
    pub const DR7: usize = 0x70;
    pub const RAX: usize = 0x78;
    pub const RCX: usize = 0x80;
    pub const RDX: usize = 0x88;
    pub const RBX: usize = 0x90;
    pub const RSP: usize = 0x98;
    pub const RBP: usize = 0xA0;
    pub const RSI: usize = 0xA8;
    pub const RDI: usize = 0xB0;
    pub const R8: usize = 0xB8;
    pub const R9: usize = 0xC0;
    pub const R10: usize = 0xC8;
    pub const R11: usize = 0xD0;
    pub const R12: usize = 0xD8;
    pub const R13: usize = 0xE0;
    pub const R14: usize = 0xE8;
    pub const R15: usize = 0xF0;
    pub const RIP: usize = 0xF8;
    /// XMM_SAVE_AREA32 (the FXSAVE layout, 512 bytes).
    pub const FLT_SAVE: usize = 0x100;
    pub const XMM0: usize = 0x1A0;
    pub const VECTOR_REGISTER: usize = 0x300;
    pub const VECTOR_CONTROL: usize = 0x4A0;
    pub const DEBUG_CONTROL: usize = 0x4A8;
    pub const SIZE: usize = 0x4D0;

    pub const CONTEXT_AMD64: u32 = 0x0010_0000;
    pub const CONTEXT_CONTROL: u32 = CONTEXT_AMD64 | 0x01;
    pub const CONTEXT_INTEGER: u32 = CONTEXT_AMD64 | 0x02;
    pub const CONTEXT_SEGMENTS: u32 = CONTEXT_AMD64 | 0x04;
    pub const CONTEXT_FLOATING_POINT: u32 = CONTEXT_AMD64 | 0x08;
    pub const CONTEXT_DEBUG_REGISTERS: u32 = CONTEXT_AMD64 | 0x10;
    pub const CONTEXT_FULL: u32 = CONTEXT_CONTROL | CONTEXT_INTEGER | CONTEXT_FLOATING_POINT;
    pub const CONTEXT_ALL: u32 = CONTEXT_FULL | CONTEXT_SEGMENTS | CONTEXT_DEBUG_REGISTERS;
}

/// EXCEPTION_RECORD (x64, 0x98 bytes) and the dispatcher frame.
pub mod exception {
    pub const CODE: usize = 0x00;
    pub const FLAGS: usize = 0x04;
    pub const RECORD: usize = 0x08;
    pub const ADDRESS: usize = 0x10;
    pub const NUMBER_PARAMETERS: usize = 0x18;
    pub const INFORMATION: usize = 0x20;
    pub const MAXIMUM_PARAMETERS: usize = 15;
    pub const SIZE: usize = 0x98;

    pub const NONCONTINUABLE: u32 = 0x01;
    pub const UNWINDING: u32 = 0x02;
    pub const EXIT_UNWIND: u32 = 0x04;
    pub const STACK_INVALID: u32 = 0x08;
    pub const NESTED_CALL: u32 = 0x10;
    pub const TARGET_UNWIND: u32 = 0x20;
    pub const COLLIDED_UNWIND: u32 = 0x40;
    /// Set by `RtlRaiseException` (EXCEPTION_SOFTWARE_ORIGINATE).
    pub const SOFTWARE_ORIGINATE: u32 = 0x80;

    /// Handler and filter answers (EXCEPTION_CONTINUE_EXECUTION, ...).
    pub const CONTINUE_EXECUTION: i32 = -1;
    pub const CONTINUE_SEARCH: i32 = 0;
    pub const EXECUTE_HANDLER: i32 = 1;

    /// What a frame's language handler returns (EXCEPTION_DISPOSITION):
    /// ExceptionContinueExecution, ExceptionContinueSearch, ...
    pub const DISPOSITION_CONTINUE_EXECUTION: i32 = 0;
    pub const DISPOSITION_CONTINUE_SEARCH: i32 = 1;
    pub const DISPOSITION_NESTED_EXCEPTION: i32 = 2;
    pub const DISPOSITION_COLLIDED_UNWIND: i32 = 3;

    /// The record of an unwind started without one (STATUS_UNWIND).
    pub const STATUS_UNWIND: u32 = 0xC000_0027;
    /// A frame of an unwind is not in the thread's stack.
    pub const STATUS_BAD_STACK: u32 = 0xC000_0028;
    /// An unwind went past its target frame.
    pub const STATUS_INVALID_UNWIND_TARGET: u32 = 0xC000_0029;
    /// `longjmp`'s unwind: ExceptionInformation[0] is the jump buffer.
    pub const STATUS_LONGJUMP: u32 = 0x8000_0026;
    /// An unwind that ends by calling ExceptionInformation[0] (C++ uses
    /// it to run `catch` blocks).
    pub const STATUS_UNWIND_CONSOLIDATE: u32 = 0x8000_0029;

    /// EXCEPTION_RECORD.
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    pub struct Record {
        pub code: u32,
        pub flags: u32,
        /// The exception this one was raised while handling, or null.
        pub record: *mut Record,
        pub address: usize,
        pub number_parameters: u32,
        pub information: [usize; MAXIMUM_PARAMETERS],
    }

    const _: () = {
        assert!(core::mem::size_of::<Record>() == SIZE);
        assert!(core::mem::offset_of!(Record, flags) == FLAGS);
        assert!(core::mem::offset_of!(Record, record) == RECORD);
        assert!(core::mem::offset_of!(Record, address) == ADDRESS);
        assert!(core::mem::offset_of!(Record, number_parameters) == NUMBER_PARAMETERS);
        assert!(core::mem::offset_of!(Record, information) == INFORMATION);
    };

    impl Record {
        pub const fn new(code: u32, flags: u32) -> Record {
            Record { code, flags, record: core::ptr::null_mut(), address: 0, number_parameters: 0, information: [0; MAXIMUM_PARAMETERS] }
        }
    }

    /// What the kernel pushes on the user stack before entering
    /// `KiUserExceptionDispatcher` (offsets from the new rsp, which is
    /// 16-byte aligned): CONTEXT, EXCEPTION_RECORD, machine frame.
    pub const FRAME_CONTEXT: usize = 0x000;
    pub const FRAME_RECORD: usize = 0x4F0;
    /// MACHINE_FRAME { rip, cs, rflags, rsp, ss } (what UWOP_PUSH_MACHFRAME
    /// unwinds).
    pub const FRAME_MACHINE: usize = 0x590;
    pub const FRAME_SIZE: usize = 0x5C0;
}

/// What the kernel pushes on the user stack before entering
/// `KiUserApcDispatcher` (offsets from the new rsp, which is 16-byte
/// aligned): the thread's CONTEXT, then a machine frame, as Windows 10
/// does. The CONTEXT's home area carries the APC: P1Home..P3Home its three
/// arguments, P4Home its routine.
pub mod apc {
    pub const FRAME_CONTEXT: usize = 0x000;
    /// MACHINE_FRAME { rip, cs, rflags, rsp, ss }.
    pub const FRAME_MACHINE: usize = 0x4D0;
    pub const FRAME_SIZE: usize = 0x500;
    pub const ARGUMENT_1: usize = 0x00;
    pub const ARGUMENT_2: usize = 0x08;
    pub const ARGUMENT_3: usize = 0x10;
    pub const ROUTINE: usize = 0x18;
}

/// Console IOCTLs (`NtDeviceIoControlFile` on a console handle). Each takes
/// and returns the fixed structures documented at its code; strings are
/// UTF-16. Codes are OpOS's own (FILE_DEVICE_CONSOLE = 0x50, method
/// neither, any access).
pub mod console {
    const fn code(function: u32) -> u32 {
        (0x50 << 16) | (function << 2) | 3
    }
    /// out: u32 mode.
    pub const GET_MODE: u32 = code(1);
    /// in: u32 mode.
    pub const SET_MODE: u32 = code(2);
    /// in: UTF-16 text. out: u32 characters written.
    pub const WRITE_CONSOLE_W: u32 = code(3);
    /// in: [`ReadControl`]. out: UTF-16 text (length = output length).
    pub const READ_CONSOLE_W: u32 = code(4);
    /// out: [`ScreenBufferInfo`].
    pub const GET_SCREEN_BUFFER_INFO: u32 = code(5);
    /// in: u16 attribute.
    pub const SET_TEXT_ATTRIBUTE: u32 = code(6);
    /// in: [`Coord`].
    pub const SET_CURSOR_POSITION: u32 = code(7);
    /// out: [`CursorInfo`].
    pub const GET_CURSOR_INFO: u32 = code(8);
    /// in: [`CursorInfo`].
    pub const SET_CURSOR_INFO: u32 = code(9);
    /// in: [`FillRequest`] (character fill). out: u32 cells written.
    pub const FILL_OUTPUT_CHARACTER: u32 = code(10);
    /// in: [`FillRequest`] (attribute fill). out: u32 cells written.
    pub const FILL_OUTPUT_ATTRIBUTE: u32 = code(11);
    /// in: [`OutputRegion`], then the caller's CHAR_INFO cells from
    /// `buffer_coord` on: min(region width, array width - x) columns by
    /// min(region height, array height - y) rows (none if the coordinate
    /// is outside the array). out: [`OutputReply`].
    pub const WRITE_OUTPUT: u32 = code(12);
    /// in: [`OutputRegion`]. out: [`OutputReply`], then the CHAR_INFO
    /// cells of its rectangle, row after row.
    pub const READ_OUTPUT: u32 = code(13);
    /// in: [`ScrollRequest`].
    pub const SCROLL: u32 = code(14);
    /// in: u32 flags (1 = remove). out: INPUT_RECORDs (20 bytes each).
    pub const READ_INPUT: u32 = code(15);
    /// out: u32 pending input events.
    pub const GET_NUMBER_OF_INPUT_EVENTS: u32 = code(16);
    pub const FLUSH_INPUT: u32 = code(17);
    /// in: UTF-16 title.
    pub const SET_TITLE: u32 = code(18);
    /// out: u32 length of the title, then as much of it (UTF-16) as fits.
    pub const GET_TITLE: u32 = code(19);
    /// out: u32 code page. in for SET: u32 code page.
    pub const GET_INPUT_CP: u32 = code(20);
    pub const SET_INPUT_CP: u32 = code(21);
    pub const GET_OUTPUT_CP: u32 = code(22);
    pub const SET_OUTPUT_CP: u32 = code(23);
    /// in: u64 address of the process's control routine (kernel32's
    /// `CtrlRoutine(u32 event)`), started in a new thread on Ctrl+C.
    pub const SET_CTRL_ROUTINE: u32 = code(24);
    /// in: [`Coord`] new screen buffer size.
    pub const SET_SCREEN_BUFFER_SIZE: u32 = code(25);
    /// in: INPUT_RECORDs. out: u32 written.
    pub const WRITE_INPUT: u32 = code(26);
    /// in: u32 event (CTRL_C_EVENT 0, CTRL_BREAK_EVENT 1), u64 process
    /// group (0 = every process on the console).
    pub const GENERATE_CTRL_EVENT: u32 = code(27);
    /// in: [`CellsRequest`], then the UTF-16 characters or attributes.
    /// out: u32 cells written.
    pub const WRITE_OUTPUT_CELLS: u32 = code(28);
    /// in: [`CellsRequest`]. out: the characters or attributes (u16 each).
    pub const READ_OUTPUT_CELLS: u32 = code(29);
    /// in: [`WindowRequest`].
    pub const SET_WINDOW_INFO: u32 = code(30);
    /// out: [`Coord`].
    pub const GET_LARGEST_WINDOW_SIZE: u32 = code(31);
    /// out: [`ScreenBufferInfoEx`].
    pub const GET_SCREEN_BUFFER_INFO_EX: u32 = code(32);
    /// in: [`ScreenBufferInfoEx`].
    pub const SET_SCREEN_BUFFER_INFO_EX: u32 = code(33);
    /// On an output handle: its screen buffer becomes the one shown.
    pub const SET_ACTIVE_SCREEN_BUFFER: u32 = code(34);
    /// out: the title the console started with, as GET_TITLE.
    pub const GET_ORIGINAL_TITLE: u32 = code(35);
    /// out: u32 number of processes attached, then their ids (u32, the
    /// newest first) as many as fit.
    pub const GET_PROCESS_LIST: u32 = code(36);
    /// out: u64 window handle of the console's Terminal (0 if none).
    pub const GET_WINDOW: u32 = code(37);
    /// out: u64 console id (for `\Device\Console\Host\<id>`).
    pub const GET_CONSOLE_ID: u32 = code(38);
    /// Detaches the calling process from its console (FreeConsole).
    pub const FREE_CONSOLE: u32 = code(39);
    /// On a host handle. in: [`HostRequest`]. out: [`HostState`], then the
    /// CHAR_INFO cells of the rows asked for. Resets the host's event.
    pub const HOST_SNAPSHOT: u32 = code(40);
    /// On a host handle. in: INPUT_RECORDs typed in the Terminal (Ctrl+C
    /// and Ctrl+Break become control events).
    pub const HOST_WRITE_INPUT: u32 = code(41);
    /// On a host handle. in: [`Coord`] columns and rows the Terminal shows.
    pub const HOST_RESIZE: u32 = code(42);
    /// On a host handle. in: u64 the Terminal's window (GetConsoleWindow).
    pub const HOST_SET_WINDOW: u32 = code(43);
    /// On a host handle. in: u32 0 to send CTRL_CLOSE_EVENT to the
    /// attached processes, 1 to end them.
    pub const HOST_CLOSE: u32 = code(44);

    // Device names (`NtCreateFile`) besides `\??\CONIN$`, `CONOUT$` and
    // `CON`, which are the caller's console.

    /// A new console for the caller, which is attached to it
    /// (AllocConsole); the handle is its input side.
    pub const DEVICE_ALLOC: &str = "\\Device\\Console\\Alloc";
    /// `...\Attach\<pid>`: attaches the caller to the console of process
    /// `pid` (AttachConsole; `parent` for ATTACH_PARENT_PROCESS); the
    /// handle is its input side.
    pub const DEVICE_ATTACH: &str = "\\Device\\Console\\Attach\\";
    /// A new screen buffer of the caller's console (CreateConsoleScreenBuffer).
    pub const DEVICE_SCREEN_BUFFER: &str = "\\Device\\Console\\ScreenBuffer";
    /// `...\Host\<id>`: the caller becomes the host (the Terminal) of
    /// console `id`, which must have none.
    pub const DEVICE_HOST: &str = "\\Device\\Console\\Host\\";

    /// HostState flags.
    pub const HOST_BELL: u32 = 1;
    pub const HOST_ALTERNATE: u32 = 2;
    /// The console has had processes attached (once none are left, the
    /// Terminal closes).
    pub const HOST_HAD_PROCESSES: u32 = 4;

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct Coord {
        pub x: i16,
        pub y: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
    pub struct SmallRect {
        pub left: i16,
        pub top: i16,
        pub right: i16,
        pub bottom: i16,
    }

    /// CONSOLE_SCREEN_BUFFER_INFO.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ScreenBufferInfo {
        pub size: Coord,
        pub cursor: Coord,
        pub attributes: u16,
        pub window: SmallRect,
        pub maximum_window_size: Coord,
    }

    /// CONSOLE_CURSOR_INFO.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CursorInfo {
        pub size: u32,
        pub visible: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct FillRequest {
        /// The character (UTF-16) or attribute.
        pub value: u16,
        pub _pad: u16,
        pub length: u32,
        pub start: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct OutputRegion {
        pub buffer_size: Coord,
        pub buffer_coord: Coord,
        pub region: SmallRect,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ScrollRequest {
        pub scroll: SmallRect,
        pub has_clip: u32,
        pub clip: SmallRect,
        pub destination: Coord,
        /// CHAR_INFO fill: character and attribute.
        pub fill_char: u16,
        pub fill_attr: u16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct OutputReply {
        /// 0, or the Win32 error the call fails with.
        pub error: u32,
        /// The rectangle of the buffer read or written (on an error, the
        /// one the caller's region becomes).
        pub rect: SmallRect,
        /// Where in the caller's array the rectangle's top left is.
        pub at: Coord,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct CellsRequest {
        /// 0: characters, 1: attributes.
        pub attributes: u32,
        pub start: Coord,
        /// READ_OUTPUT_CELLS: how many.
        pub length: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct WindowRequest {
        pub absolute: u32,
        pub window: SmallRect,
    }

    /// CONSOLE_SCREEN_BUFFER_INFOEX (96 bytes).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ScreenBufferInfoEx {
        pub size_of: u32,
        pub size: Coord,
        pub cursor: Coord,
        pub attributes: u16,
        pub window: SmallRect,
        pub maximum_window_size: Coord,
        pub popup_attributes: u16,
        pub fullscreen_supported: i32,
        pub colors: [u32; 16],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct HostRequest {
        /// The first row to copy, counted from the window's top (negative:
        /// rows above it), and how many.
        pub first_row: i16,
        pub rows: i16,
        /// The first column to copy, counted from the window's left edge,
        /// and how many: only these columns of each row are sent, so a
        /// very wide buffer still gives every row asked for.
        pub first_col: i16,
        pub cols: i16,
        /// HOST_ABSOLUTE: `first_row` and `first_col` are buffer
        /// coordinates, not counted from the window.
        pub flags: u32,
    }

    /// HostRequest's flags.
    pub const HOST_ABSOLUTE: u32 = 1;

    /// What a Terminal draws: the active screen buffer's state.
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct HostState {
        /// Changes whenever anything below does.
        pub serial: u64,
        /// Processes attached now.
        pub processes: u32,
        /// HOST_BELL (since the last snapshot), HOST_ALTERNATE,
        /// HOST_HAD_PROCESSES.
        pub flags: u32,
        pub size: Coord,
        pub cursor: Coord,
        pub window: SmallRect,
        pub cursor_size: u32,
        pub cursor_visible: u32,
        pub attributes: u16,
        /// The rows whose cells follow (the first one's buffer row), each
        /// `cols` cells from buffer column `first_col` on.
        pub first_row: i16,
        pub rows: i16,
        pub first_col: i16,
        /// Changes with the title.
        pub title_serial: u32,
        pub colors: [u32; 16],
        pub cols: i16,
        /// (Named, so that no byte of the struct is padding.)
        pub _pad: u16,
    }

    /// READ_CONSOLE_W control (CONSOLE_READCONSOLE_CONTROL).
    #[repr(C)]
    #[derive(Clone, Copy, Default, Debug)]
    pub struct ReadControl {
        pub length: u32,
        pub initial_chars: u32,
        pub ctrl_wakeup_mask: u32,
        pub control_key_state: u32,
    }
}

/// Preferred bases of the system DLLs (each gets a 256 MiB slot).
pub mod dll {
    pub const NTDLL: u64 = 0x7FFA_0000_0000;
    pub const KERNEL32: u64 = 0x7FFA_1000_0000;
    pub const ADVAPI32: u64 = 0x7FFA_2000_0000;
    pub const MSVCRT: u64 = 0x7FFA_3000_0000;
    pub const UCRTBASE: u64 = 0x7FFA_4000_0000;
    pub const VCRUNTIME140: u64 = 0x7FFA_5000_0000;
    pub const VCRUNTIME140_1: u64 = 0x7FFA_6000_0000;
    pub const USER32: u64 = 0x7FFA_7000_0000;
    pub const VERSION: u64 = 0x7FFA_8000_0000;
    pub const WIN32U: u64 = 0x7FFA_9000_0000;
    pub const GDI32: u64 = 0x7FFA_A000_0000;
    pub const PSAPI: u64 = 0x7FFA_B000_0000;
    pub const COMDLG32: u64 = 0x7FFA_C000_0000;
    pub const BCRYPT: u64 = 0x7FFA_D000_0000;
    pub const WS2_32: u64 = 0x7FFA_E000_0000;
    pub const WSOCK32: u64 = 0x7FFA_F000_0000;
    pub const MSWSOCK: u64 = 0x7FFB_0000_0000;
    pub const DNSAPI: u64 = 0x7FFB_1000_0000;
    pub const IPHLPAPI: u64 = 0x7FFB_2000_0000;
    pub const AVRT: u64 = 0x7FFB_3000_0000;
    pub const OLE32: u64 = 0x7FFB_4000_0000;
    pub const WINMM: u64 = 0x7FFB_5000_0000;
    pub const MMDEVAPI: u64 = 0x7FFB_6000_0000;
    pub const AUDIOSES: u64 = 0x7FFB_7000_0000;
    pub const DSOUND: u64 = 0x7FFB_8000_0000;
    pub const XAUDIO2_9: u64 = 0x7FFB_9000_0000;
    pub const XAUDIO2_8: u64 = 0x7FFB_A000_0000;
    pub const XAUDIO2_7: u64 = 0x7FFB_B000_0000;
    pub const X3DAUDIO1_7: u64 = 0x7FFB_C000_0000;
    pub const XINPUT1_4: u64 = 0x7FFB_D000_0000;
    pub const XINPUT1_3: u64 = 0x7FFB_E000_0000;
    pub const XINPUT9_1_0: u64 = 0x7FFB_F000_0000;
    pub const DINPUT8: u64 = 0x7FFC_0000_0000;
    pub const HID: u64 = 0x7FFC_1000_0000;
    // Direct3D (Phase 9); 0x7FFC_B000_0000 to 0x7FFC_E000_0000 are free.
    pub const OPD3D: u64 = 0x7FFC_2000_0000;
    pub const DXGI: u64 = 0x7FFC_3000_0000;
    pub const D3D11: u64 = 0x7FFC_4000_0000;
    pub const D3D12: u64 = 0x7FFC_5000_0000;
    pub const D3D9: u64 = 0x7FFC_6000_0000;
    pub const D3D10: u64 = 0x7FFC_7000_0000;
    pub const D3D10_1: u64 = 0x7FFC_8000_0000;
    pub const D3D10CORE: u64 = 0x7FFC_9000_0000;
    pub const D3DCOMPILER_47: u64 = 0x7FFC_A000_0000;
    pub const SHELL32: u64 = 0x7FFD_0000_0000;
    pub const SHLWAPI: u64 = 0x7FFD_1000_0000;
    pub const SHCORE: u64 = 0x7FFD_2000_0000;
    pub const IMM32: u64 = 0x7FFD_3000_0000;
    pub const DWMAPI: u64 = 0x7FFD_4000_0000;
    pub const OLEAUT32: u64 = 0x7FFD_5000_0000;
    pub const SETUPAPI: u64 = 0x7FFD_6000_0000;
    pub const CFGMGR32: u64 = 0x7FFD_7000_0000;
    pub const DBGHELP: u64 = 0x7FFD_8000_0000;
    pub const CRYPT32: u64 = 0x7FFD_9000_0000;
    pub const WININET: u64 = 0x7FFD_A000_0000;
    pub const WINHTTP: u64 = 0x7FFD_B000_0000;
    pub const OPENGL32: u64 = 0x7FFD_C000_0000;
    pub const UXTHEME: u64 = 0x7FFD_D000_0000;
    pub const RPCRT4: u64 = 0x7FFD_E000_0000;
    pub const USERENV: u64 = 0x7FFD_F000_0000;
    pub const GAMEMODE: u64 = 0x7FFC_F000_0000;
    pub const GAMECONFIGHELPER: u64 = 0x7FF8_F000_0000;
    pub const UIAUTOMATIONCORE: u64 = 0x7FF9_0000_0000;
    pub const SECUR32: u64 = 0x7FF9_1000_0000;
    pub const SSPICLI: u64 = 0x7FF9_2000_0000;
    pub const NCRYPT: u64 = 0x7FF9_3000_0000;
    pub const BCRYPTPRIMITIVES: u64 = 0x7FF9_4000_0000;
    pub const POWRPROF: u64 = 0x7FF9_5000_0000;
    pub const WTSAPI32: u64 = 0x7FF9_6000_0000;
    pub const NETAPI32: u64 = 0x7FF9_7000_0000;
    pub const MPR: u64 = 0x7FF9_8000_0000;
    pub const PDH: u64 = 0x7FF9_9000_0000;
    pub const TBS: u64 = 0x7FF9_A000_0000;
    pub const AVICAP32: u64 = 0x7FF9_B000_0000;
    pub const FAULTREP: u64 = 0x7FF9_C000_0000;
    pub const PROPSYS: u64 = 0x7FF9_D000_0000;
    pub const WINTRUST: u64 = 0x7FF9_E000_0000;
    pub const COMCTL32: u64 = 0x7FF9_F000_0000;
    pub const MSIMG32: u64 = 0x7FFA_B800_0000;

    /// The system DLLs, by file name (lower case), as packed in the initrd.
    pub const KNOWN: &[(&str, u64)] = &[
        ("ntdll.dll", NTDLL),
        ("kernel32.dll", KERNEL32),
        ("advapi32.dll", ADVAPI32),
        ("msvcrt.dll", MSVCRT),
        ("ucrtbase.dll", UCRTBASE),
        ("vcruntime140.dll", VCRUNTIME140),
        ("vcruntime140_1.dll", VCRUNTIME140_1),
        ("user32.dll", USER32),
        ("version.dll", VERSION),
        ("win32u.dll", WIN32U),
        ("gdi32.dll", GDI32),
        ("psapi.dll", PSAPI),
        ("comdlg32.dll", COMDLG32),
        ("bcrypt.dll", BCRYPT),
        ("ws2_32.dll", WS2_32),
        ("wsock32.dll", WSOCK32),
        ("dnsapi.dll", DNSAPI),
        ("mswsock.dll", MSWSOCK),
        ("iphlpapi.dll", IPHLPAPI),
        ("avrt.dll", AVRT),
        ("ole32.dll", OLE32),
        ("winmm.dll", WINMM),
        ("mmdevapi.dll", MMDEVAPI),
        ("audioses.dll", AUDIOSES),
        ("dsound.dll", DSOUND),
        ("xaudio2_9.dll", XAUDIO2_9),
        ("xaudio2_8.dll", XAUDIO2_8),
        ("xaudio2_7.dll", XAUDIO2_7),
        ("x3daudio1_7.dll", X3DAUDIO1_7),
        ("xinput1_4.dll", XINPUT1_4),
        ("xinput1_3.dll", XINPUT1_3),
        ("xinput9_1_0.dll", XINPUT9_1_0),
        ("dinput8.dll", DINPUT8),
        ("hid.dll", HID),
        ("shell32.dll", SHELL32),
        ("shlwapi.dll", SHLWAPI),
        ("shcore.dll", SHCORE),
        ("imm32.dll", IMM32),
        ("dwmapi.dll", DWMAPI),
        ("oleaut32.dll", OLEAUT32),
        ("setupapi.dll", SETUPAPI),
        ("cfgmgr32.dll", CFGMGR32),
        ("dbghelp.dll", DBGHELP),
        ("crypt32.dll", CRYPT32),
        ("wininet.dll", WININET),
        ("winhttp.dll", WINHTTP),
        ("opengl32.dll", OPENGL32),
        ("uxtheme.dll", UXTHEME),
        ("rpcrt4.dll", RPCRT4),
        ("userenv.dll", USERENV),
        ("gamemode.dll", GAMEMODE),
        ("gameconfighelper.dll", GAMECONFIGHELPER),
        ("uiautomationcore.dll", UIAUTOMATIONCORE),
        ("secur32.dll", SECUR32),
        ("sspicli.dll", SSPICLI),
        ("ncrypt.dll", NCRYPT),
        ("bcryptprimitives.dll", BCRYPTPRIMITIVES),
        ("powrprof.dll", POWRPROF),
        ("wtsapi32.dll", WTSAPI32),
        ("netapi32.dll", NETAPI32),
        ("mpr.dll", MPR),
        ("pdh.dll", PDH),
        ("tbs.dll", TBS),
        ("avicap32.dll", AVICAP32),
        ("faultrep.dll", FAULTREP),
        ("propsys.dll", PROPSYS),
        ("wintrust.dll", WINTRUST),
        ("comctl32.dll", COMCTL32),
        ("msimg32.dll", MSIMG32),
        ("opd3d.dll", OPD3D),
        ("dxgi.dll", DXGI),
        ("d3d11.dll", D3D11),
        ("d3d12.dll", D3D12),
        ("d3d9.dll", D3D9),
        ("d3d10.dll", D3D10),
        ("d3d10_1.dll", D3D10_1),
        ("d3d10core.dll", D3D10CORE),
        ("d3dcompiler_47.dll", D3DCOMPILER_47),
    ];
}

/// NTSTATUS values used across the interface (the kernel and DLLs have
/// fuller tables).
pub mod status {
    pub const SUCCESS: i32 = 0;
    pub const WAIT_0: i32 = 0;
    pub const ABANDONED_WAIT_0: i32 = 0x80;
    pub const ALERTED: i32 = 0x101;
    pub const TIMEOUT: i32 = 0x102;
    pub const PENDING: i32 = 0x103;
    pub const IMAGE_NOT_AT_BASE: i32 = 0x4000_0003;
    pub const NOT_IMPLEMENTED: i32 = 0xC000_0002u32 as i32;
    pub const ACCESS_VIOLATION: i32 = 0xC000_0005u32 as i32;
    pub const STACK_BUFFER_OVERRUN: i32 = 0xC000_0409u32 as i32;
    pub const ASSERTION_FAILURE: i32 = 0xC000_0420u32 as i32;
}

#[cfg(test)]
mod tests {
    use super::console::*;
    use core::mem::size_of;

    /// The kernel copies a HostState to user memory whole: it must have no
    /// padding, whose bytes would be whatever was on the kernel's stack.
    #[test]
    fn host_state_has_no_padding() {
        let fields = 8 + 4 + 4 + size_of::<Coord>() * 2 + size_of::<SmallRect>() + 4 + 4 + 2 * 4 + 4 + 4 * 16 + 2 * 2;
        let tail = size_of::<HostState>() - fields;
        assert_eq!(tail, 0, "{tail} bytes of padding");
    }
}
