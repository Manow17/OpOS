//! The system keyboard and mouse: a thread with a hidden window that takes
//! raw input for as long as one of them is acquired, as Windows's own
//! DirectInput does. (So a program that registers raw input for the same
//! device itself takes it away from DirectInput, there and here.)

use crate::abi::*;
use crate::device::{Shared, next_sequence};
use crate::source::{Caps, Instance, Source};
use crate::sync::Lock;
use crate::sys::{self, RawDevice, RawInput, WindowClass};
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use opos_com::Guid;
use opos_dinput::object::Object;
use opos_dinput::{keyboard, mouse};

#[derive(Clone, Copy, PartialEq)]
pub enum Which {
    Mouse,
    Keyboard,
}

/// DI8DEVTYPE_MOUSE of an unknown kind, DI8DEVTYPE_KEYBOARD with 101 keys.
const MOUSE_TYPE: u32 = 0x112;
const KEYBOARD_TYPE: u32 = 0x413;
const DIDC_EMULATED: u32 = 0x4;
const DIDC_ALIAS: u32 = 0x1_0000;

pub struct System {
    which: Which,
    instance: Instance,
    objects: Vec<Object>,
}

/// The two devices, each with its two other names (GUID_SysMouseEm and so
/// on, which Windows lists as aliases).
const NAMES: [(Guid, Which, bool); 6] = [
    (SYS_MOUSE, Which::Mouse, false),
    (Guid { a: 0x6F1D_2B80, ..SYS_MOUSE }, Which::Mouse, true),
    (Guid { a: 0x6F1D_2B81, ..SYS_MOUSE }, Which::Mouse, true),
    (SYS_KEYBOARD, Which::Keyboard, false),
    (Guid { a: 0x6F1D_2B82, ..SYS_MOUSE }, Which::Keyboard, true),
    (Guid { a: 0x6F1D_2B83, ..SYS_MOUSE }, Which::Keyboard, true),
];

/// The mouse and the keyboard in EnumDevices's order, and whether each is
/// an alias.
pub fn names() -> impl Iterator<Item = (Instance, bool)> {
    NAMES.iter().map(|&(guid, which, alias)| (instance(guid, which), alias))
}

fn instance(guid: Guid, which: Which) -> Instance {
    let (product, dev_type, name) = match which {
        Which::Mouse => (SYS_MOUSE, MOUSE_TYPE, "Mouse"),
        Which::Keyboard => (SYS_KEYBOARD, KEYBOARD_TYPE, "Keyboard"),
    };
    Instance { instance: guid, product, dev_type, instance_name: name.into(), product_name: name.into(), ff_driver: NO_GUID, usage_page: 0, usage: 0 }
}

pub fn open(guid: &Guid) -> Option<Arc<dyn Source>> {
    let &(guid, which, _) = NAMES.iter().find(|(g, ..)| g == guid)?;
    let objects = match which {
        Which::Mouse => mouse::objects(),
        Which::Keyboard => keyboard::objects(),
    };
    Some(Arc::new(System { which, instance: instance(guid, which), objects }))
}

impl Source for System {
    fn instance(&self) -> &Instance {
        &self.instance
    }
    fn caps(&self) -> Caps {
        let alias = if self.instance.instance == self.instance.product { 0 } else { DIDC_ALIAS };
        Caps { flags: DIDC_EMULATED | alias, ..Caps::default() }
    }
    fn objects(&self) -> &[Object] {
        &self.objects
    }
    fn attached(&self) -> bool {
        true
    }
    fn system(&self) -> Option<Which> {
        Some(self.which)
    }

    fn acquire(&self, device: &Arc<Shared>, _watch: bool) -> Result<Option<Vec<i32>>, i32> {
        WORKER.lock().devices.push((self.which, device.clone()));
        if exclusive_mouse(self.which, device) {
            hold_cursor(device.window());
        }
        refresh().map(|()| None)
    }

    fn release(&self, device: &Arc<Shared>) {
        WORKER.lock().devices.retain(|(_, d)| !Arc::ptr_eq(d, device));
        if exclusive_mouse(self.which, device) {
            let_cursor_go();
        }
        let _ = refresh();
    }

    fn held(&self) -> Vec<i32> {
        let mut values = vec![0; self.objects.len()];
        // SAFETY: plain calls.
        let down = |key: i32| unsafe { sys::GetAsyncKeyState(key) } < 0;
        match self.which {
            // VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1 and 2.
            Which::Mouse => (0..).zip([1, 2, 4, 5, 6]).for_each(|(n, key)| values[mouse::AXES + n] = i32::from(down(key))),
            Which::Keyboard => {
                // Not VK_SHIFT, VK_CONTROL and VK_MENU, which are down with
                // either key of the pair and have the left one's scan code.
                for key in (8..=0xFE).filter(|&key| !(0x10..=0x12).contains(&key) && down(key)) {
                    // MAPVK_VK_TO_VSC_EX: 0xE0 in the high byte.
                    // SAFETY: a plain call.
                    let code = unsafe { sys::MapVirtualKeyW(key as u32, 4) };
                    if let Some(i) = keyboard::dik((code & 0x7F) as u16, code >> 8 == 0xE0, key as u16).and_then(keyboard::index) {
                        values[i] = 1;
                    }
                }
            }
        }
        values
    }
}

fn exclusive_mouse(which: Which, device: &Shared) -> bool {
    which == Which::Mouse && device.level() & DISCL_EXCLUSIVE != 0
}

// --------------------------------------- an exclusive mouse's cursor ----

/// The cursor while mice are exclusive: hidden in the middle of the window.
struct Held {
    mice: u32,
    middle: [i32; 2],
    /// Where it goes back to.
    before: [i32; 2],
    /// The thread that hid it, whose count of ShowCursor calls only it can
    /// change; 0: nobody.
    hidden_by: u32,
}

static CURSOR: Lock<Held> = Lock::new(Held { mice: 0, middle: [0; 2], before: [0; 2], hidden_by: 0 });

fn hold_cursor(window: usize) {
    let mut held = CURSOR.lock();
    held.mice += 1;
    if held.mice == 1 {
        let mut rect = [0; 4];
        // SAFETY: plain calls with places for what they give.
        unsafe {
            sys::GetCursorPos(&mut held.before);
            sys::GetWindowRect(window, &mut rect);
            held.middle = [(rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2];
            if held.hidden_by == 0 {
                held.hidden_by = sys::GetCurrentThreadId();
                sys::ShowCursor(0);
            }
            sys::SetCursorPos(held.middle[0], held.middle[1]);
        }
    }
}

fn let_cursor_go() {
    {
        let mut held = CURSOR.lock();
        held.mice -= 1;
        if held.mice == 0 {
            // SAFETY: a plain call.
            unsafe { sys::SetCursorPos(held.before[0], held.before[1]) };
        }
    }
    show_cursor();
}

/// Shows the cursor if nothing hides it any more and this thread did: the
/// mouse may have been lost while another one ran.
pub fn show_cursor() {
    let mut held = CURSOR.lock();
    // SAFETY: plain calls.
    unsafe {
        if held.mice == 0 && held.hidden_by == sys::GetCurrentThreadId() {
            held.hidden_by = 0;
            sys::ShowCursor(1);
        }
    }
}

/// Takes the keyboard and mouse from windows that are not in front.
pub fn check_front() {
    let devices: Vec<Arc<Shared>> = WORKER.lock().devices.iter().map(|(_, d)| d.clone()).collect();
    devices.iter().for_each(Shared::check_front);
}

/// Puts the cursor back after the mouse has moved it.
fn keep_cursor() {
    let held = CURSOR.lock();
    if held.mice != 0 {
        // SAFETY: a plain call.
        unsafe { sys::SetCursorPos(held.middle[0], held.middle[1]) };
    }
}

// --------------------------------------------------------- the thread ----

struct Worker {
    /// The devices that are acquired.
    devices: Vec<(Which, Arc<Shared>)>,
    /// The hidden window; 0: no thread.
    window: usize,
}

static WORKER: Lock<Worker> = Lock::new(Worker { devices: Vec::new(), window: 0 });
/// Held while the thread starts, registers anew or ends.
static CHANGING: Lock<()> = Lock::new(());

const CLASS: [u16; 16] = sys::wide("OpOSDirectInput");
const WM_INPUT: u32 = 0x00FF;
const WM_DESTROY: u32 = 0x0002;
/// To the hidden window: register for what the devices need now.
const WM_REFRESH: u32 = 0x0400;
/// To the hidden window: nothing is acquired any more.
const WM_END: u32 = 0x0401;

/// Makes the thread, if there must be one, take what the acquired devices
/// need. Not called from the thread itself, which `lost` can bring here:
/// see `on_thread`.
fn refresh() -> Result<(), i32> {
    if on_thread() {
        let worker = WORKER.lock();
        let message = if worker.devices.is_empty() { WM_END } else { WM_REFRESH };
        // SAFETY: a message to our own window, taken once this one is done.
        unsafe { sys::PostMessageW(worker.window, message, 0, 0) };
        return Ok(());
    }
    let _one = CHANGING.lock();
    let (window, idle) = {
        let worker = WORKER.lock();
        (worker.window, worker.devices.is_empty())
    };
    match (window, idle) {
        (0, true) => Ok(()),
        (0, false) => start(),
        (_, idle) => {
            // (SMTO_BLOCK: a message for this thread that came in between
            // could bring it here again, to wait for itself.)
            // SAFETY: a message to our own window; its thread never waits
            // for this one.
            unsafe { sys::SendMessageTimeoutW(window, if idle { WM_END } else { WM_REFRESH }, 0, 0, 1, u32::MAX, core::ptr::null_mut()) };
            Ok(())
        }
    }
}

/// The thread's id.
static THREAD: AtomicU32 = AtomicU32::new(0);

fn on_thread() -> bool {
    // SAFETY: a plain call.
    THREAD.load(Ordering::Relaxed) == unsafe { sys::GetCurrentThreadId() }
}

/// Starts the thread and waits until it takes input.
fn start() -> Result<(), i32> {
    // SAFETY: plain calls; the event outlives the thread's use of it, as
    // the thread sets it once and we wait for that.
    unsafe {
        let ready = sys::CreateEventW(0, 1, 0, core::ptr::null());
        if ready == 0 {
            return Err(E_FAIL);
        }
        let started = sys::thread(run, ready);
        if started {
            sys::WaitForSingleObject(ready, u32::MAX);
        }
        sys::CloseHandle(ready);
        if started && WORKER.lock().window != 0 { Ok(()) } else { Err(E_FAIL) }
    }
}

unsafe extern "system" fn run(ready: usize) -> u32 {
    // SAFETY: a class and a message-only window of our own; the message
    // loop of its thread.
    unsafe {
        let me = sys::GetCurrentThreadId();
        THREAD.store(me, Ordering::Relaxed);
        let module = sys::module();
        let class = WindowClass { size: size_of::<WindowClass>() as u32, procedure: procedure as *const () as usize, module, name: CLASS.as_ptr() as usize, ..WindowClass::default() };
        // (It stays: the next thread may start while this one still ends, and
        // finds it there already.)
        sys::RegisterClassExW(&class);
        let window = sys::CreateWindowExW(0, CLASS.as_ptr(), CLASS.as_ptr(), 0, 0, 0, 0, 0, sys::HWND_MESSAGE, 0, module, 0);
        WORKER.lock().window = window;
        if window != 0 {
            register(window);
        }
        sys::SetEvent(ready);
        let mut message = sys::Message::default();
        while window != 0 && sys::GetMessageW(&mut message, 0, 0, 0) > 0 {
            sys::DispatchMessageW(&message);
        }
        // (Unless the next one runs already.)
        let _ = THREAD.compare_exchange(me, 0, Ordering::Relaxed, Ordering::Relaxed);
    }
    sys::end_thread()
}

unsafe extern "system" fn procedure(window: usize, message: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: our own window's messages.
    unsafe {
        match message {
            WM_INPUT => {
                input(lparam);
                // Frees the input.
                sys::DefWindowProcW(window, message, wparam, lparam)
            }
            WM_REFRESH => {
                register(window);
                0
            }
            WM_END => {
                // Something may have been acquired since it was sent.
                register(window);
                let over = {
                    let mut worker = WORKER.lock();
                    let over = worker.devices.is_empty();
                    if over {
                        worker.window = 0;
                    }
                    over
                };
                if over {
                    sys::DestroyWindow(window);
                }
                0
            }
            WM_DESTROY => {
                sys::PostQuitMessage(0);
                0
            }
            _ => sys::DefWindowProcW(window, message, wparam, lparam),
        }
    }
}

/// Registers for raw input of the devices that are acquired, wherever the
/// keyboard's focus is, and for no other. An exclusive device's input makes
/// no other messages.
fn register(window: usize) {
    const RIDEV_REMOVE: u32 = 0x1;
    const RIDEV_NOLEGACY: u32 = 0x30;
    const RIDEV_INPUTSINK: u32 = 0x100;
    /// RIDEV_CAPTUREMOUSE for the mouse.
    const RIDEV_NOHOTKEYS: u32 = 0x200;
    let levels: Vec<(Which, u32)> = WORKER.lock().devices.iter().map(|(which, d)| (*which, d.level())).collect();
    for (which, usage) in [(Which::Mouse, 2), (Which::Keyboard, 6)] {
        let mut of = levels.iter().filter(|(w, _)| *w == which).map(|(_, level)| *level).peekable();
        let there = of.peek().is_some();
        if !there && which == Which::Mouse {
            // Where it goes while nobody has it is no motion.
            *PLACE.lock() = None;
        }
        let level = of.fold(0, |all, level| all | level);
        let mut flags = RIDEV_INPUTSINK;
        if level & DISCL_NOWINKEY != 0 {
            flags |= RIDEV_NOHOTKEYS;
        }
        if level & DISCL_EXCLUSIVE != 0 {
            flags |= RIDEV_NOLEGACY | RIDEV_NOHOTKEYS;
        }
        let device = if there { RawDevice { page: 1, usage, flags, window } } else { RawDevice { page: 1, usage, flags: RIDEV_REMOVE, window: 0 } };
        // SAFETY: one RAWINPUTDEVICE. (Removing what is not there fails.)
        unsafe { sys::RegisterRawInputDevices(&device, 1, size_of::<RawDevice>() as u32) };
    }
}

/// One WM_INPUT for all devices of its kind.
fn input(handle: isize) {
    const RID_INPUT: u32 = 0x1000_0003;
    const HEADER: u32 = 24;
    let mut raw = RawInput::default();
    let mut size = size_of::<RawInput>() as u32;
    // SAFETY: a buffer as large as a mouse's or keyboard's RAWINPUT.
    if unsafe { sys::GetRawInputData(handle, RID_INPUT, &mut raw, &mut size, HEADER) } == u32::MAX {
        return;
    }
    let (which, changes) = match raw.kind {
        0 => {
            keep_cursor();
            (Which::Mouse, moved(&raw.data))
        }
        1 => (Which::Keyboard, pressed(&raw.data)),
        _ => return,
    };
    if changes.is_empty() {
        return;
    }
    // SAFETY: a plain call.
    let time = unsafe { sys::GetMessageTime() } as u32;
    let sequence = next_sequence();
    let devices: Vec<Arc<Shared>> = WORKER.lock().devices.iter().filter(|(w, _)| *w == which).map(|(_, d)| d.clone()).collect();
    for device in devices {
        // (Without a lock: a device may be lost and come back to us.)
        device.change(time, sequence, &changes);
    }
}

/// Where a mouse that tells places, not motion, was last since it was
/// acquired (a tablet, a virtual machine's mouse).
static PLACE: Lock<Option<[i32; 2]>> = Lock::new(None);

/// RAWMOUSE as changes of the mouse's objects.
fn moved(data: &[u16; 12]) -> Vec<(usize, i32)> {
    const MOUSE_MOVE_ABSOLUTE: u16 = 1;
    const WHEEL: u16 = 0x400;
    /// Down and up of the buttons: left, right, middle, 4 and 5.
    const BUTTONS: u16 = 0x3FF;
    let long = |i: usize| (u32::from(data[i]) | u32::from(data[i + 1]) << 16) as i32;
    let (flags, buttons, wheel) = (data[0], data[2], data[3] as i16);
    let mut changes = Vec::new();
    let [x, y] = if flags & MOUSE_MOVE_ABSOLUTE == 0 {
        [long(6), long(8)]
    } else {
        // The first place is only one to start from.
        let to = [long(6), long(8)];
        let from = PLACE.lock().replace(to).unwrap_or(to);
        [to[0].wrapping_sub(from[0]), to[1].wrapping_sub(from[1])]
    };
    changes.extend([(0, x), (1, y)].into_iter().filter(|(_, by)| *by != 0));
    if buttons & WHEEL != 0 && wheel != 0 {
        changes.push((2, i32::from(wheel)));
    }
    let bits = (0..10).filter(|bit| buttons & BUTTONS & 1 << bit != 0);
    changes.extend(bits.map(|bit| (mouse::AXES + bit / 2, i32::from(bit % 2 == 0))));
    changes
}

/// RAWKEYBOARD as the change of one key.
fn pressed(data: &[u16; 12]) -> Vec<(usize, i32)> {
    const BREAK: u16 = 1;
    const E0: u16 = 2;
    let (make, flags, key) = (data[0], data[1], data[3]);
    let Some(dik) = keyboard::dik(make, flags & E0 != 0, key) else { return Vec::new() };
    keyboard::index(dik).map(|i| (i, i32::from(flags & BREAK == 0))).into_iter().collect()
}
