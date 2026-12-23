//! OpOS's win32u.dll: the user-mode side of the desktop's kernel services.
//!
//! On Windows, win32u.dll holds the `NtUser*` and `NtGdi*` system call
//! stubs that user32 and gdi32 call; the service numbers are private to it.
//! OpOS does the same with its GUI services (numbered from
//! `opos_winabi::gui::BASE`). The display's and the cursor's, which the
//! compositor (`opcomp.exe`) uses:
//!
//! * `OpOpenDisplay(out handle, flags, out info, info length)`
//! * `OpQueryDisplay(handle, class, out, length, out length)`
//! * `OpWaitForFrame(handle, after, out frame info, timeout)`
//! * `OpPresentDisplay(handle, source, pitch, rects, count, frame)`
//! * `OpReadCursor(handle, after, out cursor, timeout)`
//! * `OpReadScene(handle, after, out header, out windows, capacity, timeout)`
//! * `OpMapSurface(handle, hwnd, out surface)`
//! * `OpSetCursorPlane(handle, image, width, height, hot x, hot y)`
//! * `OpPresentMemory(handle, present)`
//! * `OpListModes(handle, out modes, room, out count)`
//! * `OpSetMode(handle, mode)`
//!
//! Each returns an NTSTATUS; see `opos_winabi::gui` for the arguments.

#![no_std]

use opos_dllmem as _;
use opos_dllrt as _;
use opos_winabi::gui;
use opos_winabi::sys::{ARGS_IN_BLOCK, ARGS_IN_REGS};

/// Calls GUI service `number` with `args` (argument-block convention).
///
/// # Safety
/// The arguments must be valid for the service.
#[inline]
unsafe fn call(number: u32, args: &[usize]) -> i32 {
    let status: u64;
    // SAFETY: the kernel's documented entry; it only reads `args` and the
    // memory the arguments describe. `syscall` clobbers rcx and r11.
    unsafe {
        core::arch::asm!(
            "syscall",
            inlateout("rax") u64::from(number | ARGS_IN_BLOCK | ARGS_IN_REGS) => status,
            in("rdx") args.as_ptr(),
            in("r8") args.len(),
            in("r10") args.first().copied().unwrap_or(0),
            in("r9") args.get(1).copied().unwrap_or(0),
            in("rsi") args.get(2).copied().unwrap_or(0),
            in("rdi") args.get(3).copied().unwrap_or(0),
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    status as i32
}

/// The DLL entry point.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: usize, _reason: u32, _reserved: usize) -> i32 {
    1
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_OPEN_DISPLAY`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpOpenDisplay(handle: *mut usize, flags: u32, info: *mut u8, info_len: u32) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_OPEN_DISPLAY, &[handle as usize, flags as usize, info as usize, info_len as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_QUERY_DISPLAY`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpQueryDisplay(handle: usize, class: u32, out: *mut u8, len: u32, out_len: *mut u32) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_QUERY_DISPLAY, &[handle, class as usize, out as usize, len as usize, out_len as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_WAIT_FOR_FRAME`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpWaitForFrame(handle: usize, after: u64, info: *mut u8, timeout: *const i64) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_WAIT_FOR_FRAME, &[handle, after as usize, info as usize, timeout as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_PRESENT_DISPLAY`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpPresentDisplay(handle: usize, source: *const u8, pitch: usize, rects: *const i32, count: u32, frame: u64) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_PRESENT_DISPLAY, &[handle, source as usize, pitch, rects as usize, count as usize, frame as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_READ_CURSOR`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpReadCursor(handle: usize, after: u64, cursor: *mut u8, timeout: *const i64) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_READ_CURSOR, &[handle, after as usize, cursor as usize, timeout as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_SET_CURSOR_PLANE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpSetCursorPlane(handle: usize, image: *const u32, width: u32, height: u32, hot_x: u32, hot_y: u32) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_SET_CURSOR_PLANE, &[handle, image as usize, width as usize, height as usize, hot_x as usize, hot_y as usize]) }
}

/// The window manager's stubs: each passes its arguments to the service of
/// the same name in `opos_winabi::user` (whose comments describe them).
macro_rules! stubs {
    ($($name:ident = $number:ident ($($a:ident),*);)*) => {$(
        /// # Safety
        /// Arguments as described in `opos_winabi::user`.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name($($a: usize),*) -> i32 {
            // SAFETY: passed through to the kernel, which checks them.
            unsafe { call(opos_winabi::user::$number, &[$($a),*]) }
        }
    )*};
}

stubs! {
    NtUserRegisterClass = REGISTER_CLASS(info, name, len, out);
    NtUserUnregisterClass = UNREGISTER_CLASS(name, len, instance);
    NtUserGetClassInfo = GET_CLASS_INFO(name, len, instance, out);
    NtUserClassLong = CLASS_LONG(hwnd, index, value, flags, out);
    NtUserGetClassName = GET_CLASS_NAME(hwnd, buffer, capacity, out);
    NtUserCreateWindow = CREATE_WINDOW(params);
    NtUserDestroyWindow = DESTROY_WINDOW(hwnd, stage, buffer, capacity, out);
    NtUserQueryWindow = QUERY_WINDOW(hwnd, out, len);
    NtUserWindowLong = WINDOW_LONG(hwnd, index, value, flags, out);
    NtUserGetWindow = GET_WINDOW(hwnd, command, argument, out);
    NtUserListWindows = LIST_WINDOWS(parent, thread, flags, buffer, capacity, out);
    NtUserFindWindow = FIND_WINDOW(parent, after, class, class_len, title, title_len, out);
    NtUserWindowText = WINDOW_TEXT(hwnd, op, buffer, len, out);
    NtUserProp = PROP(hwnd, op, key, data, capacity, out);
    NtUserSetWindowPos = SET_WINDOW_POS(hwnd, window, client, after, flags);
    NtUserTimer = TIMER(op, hwnd, id, elapse, proc_, out);
    NtUserPostMessage = POST_MESSAGE(hwnd, msg, wparam, lparam, flags);
    NtUserSendMessage = SEND_MESSAGE(call);
    NtUserPeekMessage = PEEK_MESSAGE(call);
    NtUserReplyMessage = REPLY_MESSAGE(result, data, len, flags);
    NtUserQueueInfo = QUEUE_INFO(query, argument, out);
    NtUserMsgWaitForMultipleObjects = MSG_WAIT(count, handles, timeout, mask, flags);
    NtUserAtom = ATOM(table, op, name, len, buffer, out);
    NtUserSetParent = SET_PARENT(hwnd, parent, out);
    NtUserSurfaceDamage = SURFACE_DAMAGE(hwnd, rects, count);
    NtUserGetDCInfo = GET_DC_INFO(hwnd, flags, info, rects, capacity);
    NtUserUpdate = UPDATE(hwnd, op, rects, count, flags, out);
    NtUserActivation = ACTIVATION(op, hwnd, out);
    NtUserInput = INPUT(op, a, b, c, out);
    NtUserSendInput = SEND_INPUT(count, inputs, size, out);
    NtUserFrameState = FRAME_STATE(hwnd, mask, value, out);
    NtUserShell = SHELL(op, hwnd, a, b, out);
    NtUserClipboard = CLIPBOARD(op, a, b, c, out);
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_WAIT_DESKTOP`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpWaitDesktop(handle: usize, cursor: u64, scene: u64, timeout: *const i64) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_WAIT_DESKTOP, &[handle, cursor as usize, scene as usize, timeout as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_READ_SCENE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpReadScene(handle: usize, after: u64, header: *mut u8, entries: *mut u8, capacity: u32, timeout: *const i64) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_READ_SCENE, &[handle, after as usize, header as usize, entries as usize, capacity as usize, timeout as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_MAP_SURFACE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpMapSurface(handle: usize, hwnd: usize, out: *mut u8) -> i32 {
    // SAFETY: as above.
    unsafe { call(gui::OP_MAP_SURFACE, &[handle, hwnd, out as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_PRESENT_MEMORY`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpPresentMemory(display: usize, present: *const gui::PresentMemory) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_PRESENT_MEMORY, &[display, present as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_LIST_MODES`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpListModes(display: usize, modes: *mut gui::Mode, room: u32, count: *mut u32) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_LIST_MODES, &[display, modes as usize, room as usize, count as usize]) }
}

/// # Safety
/// Pointers as described in `opos_winabi::gui::OP_SET_MODE`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpSetMode(display: usize, mode: *const gui::Mode) -> i32 {
    // SAFETY: passed through to the kernel, which checks every pointer.
    unsafe { call(gui::OP_SET_MODE, &[display, mode as usize]) }
}
