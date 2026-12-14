//! Windows consoles.
//!
//! A console is a kernel object (as the window manager is: its state must
//! outlive any one process, and every process attached to it reaches it
//! through handles). It holds an input queue, the input mode and code
//! pages, a title, its screen buffers and the ids of the processes
//! attached to it. A handle refers to one side of it (an [`Endpoint`]):
//! the input queue, one screen buffer, or the host side a Terminal uses.
//!
//! * The system console is the one programs the kernel starts are
//!   attached to. What is written to its first screen buffer also goes to
//!   the framebuffer console and the serial port, as before Phase 5.
//! * A console of its own is made for a console program started with
//!   CREATE_NEW_CONSOLE (or CREATE_NO_WINDOW), or by a process with no
//!   console, and for AllocConsole. It starts without a host; kernel32
//!   starts a Terminal (`terminal.exe --console <id>`) that becomes its
//!   host by opening `\Device\Console\Host\<id>`, draws the active screen
//!   buffer (HOST_SNAPSHOT) and feeds typed keys into the input queue.
//!   The Terminal waits on its host handle, signaled when something it
//!   shows changed.
//! * Screen buffers are `opos_console::Screen`s (the rules Windows follows,
//!   measured with probe programs; see that crate). CreateConsoleScreenBuffer
//!   makes more of them; SetConsoleActiveScreenBuffer picks the one shown;
//!   when the last handle to the shown one (other than the first) is
//!   closed, the first one is shown again.
//! * Processes are attached when they are created (see `proc::create`),
//!   by AllocConsole and AttachConsole, and detached by FreeConsole and at
//!   exit. Control events (Ctrl+C, Ctrl+Break, closing the Terminal) go to
//!   the processes attached, filtered by process group.
//!
//! Input is a queue of INPUT_RECORDs (see [`input`]).

mod host;
mod input;
mod output;

pub use input::InputRecord;

use crate::io::FileIo;
use crate::ntstatus::*;
use crate::proc::Process;
use crate::proc::dispatcher::{DCell, Header};
use crate::proc::event::Event;
use crate::sched::{self, WaitQueue};
use crate::sync::SpinLock;
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use opos_console::Screen;
use opos_winabi::console as C;

/// Input mode a new console starts with (processed, line and echo input,
/// insert mode, quick edit, extended flags, auto position).
const DEFAULT_INPUT_MODE: u32 = 0x1F7;
/// Attribute a new console's text starts in (light grey on black).
const DEFAULT_ATTRIBUTE: u16 = 0x07;
/// Size of a console of its own: 120 columns, and the rows kept.
const COLUMNS: i16 = 120;
const ROWS: i16 = 1000;
/// Rows its window shows until a Terminal says otherwise.
const WINDOW_ROWS: i16 = 30;
/// Longest title (in UTF-16 units; Windows takes at least 39999).
const MAX_TITLE: usize = 65535;

/// Control events.
pub const CTRL_C_EVENT: u32 = 0;
pub const CTRL_BREAK_EVENT: u32 = 1;
pub const CTRL_CLOSE_EVENT: u32 = 2;

/// Access an endpoint was opened with.
pub const READ: u32 = 1;
pub const WRITE: u32 = 2;

/// A screen buffer.
pub struct Buffer {
    pub screen: sched::Mutex<Screen>,
}

impl Buffer {
    fn new(screen: Screen) -> Arc<Self> {
        Arc::new(Self { screen: sched::Mutex::new(screen) })
    }
}

struct State {
    input_mode: u32,
    input_cp: u32,
    output_cp: u32,
    title: Vec<u16>,
    original_title: Vec<u16>,
    title_serial: u32,
    /// Bytes of an unfinished UTF-8 sequence from the last write.
    pending: Vec<u8>,
    /// The screen buffer shown.
    active: Arc<Buffer>,
    /// Bumped whenever another buffer becomes the one shown.
    switches: u64,
    /// Ids of the processes attached, the newest first.
    processes: Vec<u64>,
    had_processes: bool,
    /// A Terminal hosts the console.
    hosted: bool,
    /// The Terminal's window (GetConsoleWindow).
    window: u64,
    /// BEL was written since the host last looked.
    bell: bool,
}

pub struct Console {
    pub id: u64,
    /// The system console: its first buffer is mirrored to the framebuffer.
    system: bool,
    state: SpinLock<State>,
    input: SpinLock<input::Input>,
    /// Readers waiting for input.
    readers: WaitQueue,
    /// Changed by every Ctrl+C: pending line reads end.
    cancels: AtomicU64,
    /// Dispatcher state of the input handle: signaled while records are
    /// queued.
    pub input_signal: DCell<Header>,
    /// Signaled when something the host shows changed (manual reset; a
    /// snapshot clears it). The host's handle waits on it.
    pub host_event: Arc<Event>,
    /// The first screen buffer.
    main: Arc<Buffer>,
}

/// What a handle refers to.
pub enum Side {
    Input,
    Output(Arc<Buffer>),
    Host,
}

/// One side of a console, as a handle refers to it.
pub struct Endpoint {
    pub console: Arc<Console>,
    pub side: Side,
    /// [`READ`] and [`WRITE`].
    pub access: u32,
    /// The handle's I/O state (output handles are waitable through it).
    pub io: FileIo,
}

impl Endpoint {
    /// The input side, or the active screen buffer, with full access.
    pub fn new(console: Arc<Console>, input: bool) -> Self {
        let side = if input { Side::Input } else { Side::Output(console.active()) };
        Self::with(console, side, READ | WRITE)
    }

    fn with(console: Arc<Console>, side: Side, access: u32) -> Self {
        Self { console, side, access, io: FileIo::new(true) }
    }

    pub fn is_input(&self) -> bool {
        matches!(self.side, Side::Input)
    }

    pub fn is_host(&self) -> bool {
        matches!(self.side, Side::Host)
    }

    /// Writes bytes in the console's output code page (WriteFile).
    pub fn write_bytes(&self, bytes: &[u8]) -> Result<(), NtStatus> {
        let Side::Output(b) = &self.side else { return Err(INVALID_HANDLE) };
        if self.access & WRITE == 0 {
            return Err(ACCESS_DENIED);
        }
        self.console.write_bytes(b, bytes);
        Ok(())
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        match &self.side {
            Side::Output(b) => self.console.buffer_closed(b),
            Side::Host => self.console.state.lock().hosted = false,
            Side::Input => {}
        }
    }
}

/// The rights in an NtCreateFile access mask.
pub fn rights(access: u32) -> u32 {
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    let all = access & (GENERIC_ALL | MAXIMUM_ALLOWED) != 0;
    let read = all || access & (GENERIC_READ | 0x1) != 0;
    let write = all || access & (GENERIC_WRITE | 0x2 | 0x4) != 0;
    u32::from(read) * READ | u32::from(write) * WRITE
}

static SYSTEM: SpinLock<Option<Arc<Console>>> = SpinLock::new(None);
/// Every console, to find one by id.
static CONSOLES: SpinLock<Vec<Weak<Console>>> = SpinLock::new(Vec::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The system console: as wide as the framebuffer console (40 to 250
/// columns), its window as tall.
pub fn system() -> Arc<Console> {
    if let Some(c) = SYSTEM.lock().as_ref() {
        return c.clone();
    }
    let (cols, rows) = crate::console::geometry().map_or((COLUMNS, WINDOW_ROWS), |(c, r, _)| ((c as i16).clamp(40, 250), (r as i16).clamp(10, 100)));
    let made = make(true, (cols, ROWS), (cols, rows), &[]).expect("no memory for the system console");
    SYSTEM.lock().get_or_insert(made).clone()
}

/// A console in its initial state, without a host (consoles of their own,
/// and the self-tests' own).
pub fn new_console() -> Arc<Console> {
    create(&[]).expect("no memory for a console")
}

/// A console of its own, titled `title`.
pub fn create(title: &[u16]) -> Result<Arc<Console>, NtStatus> {
    make(false, (COLUMNS, ROWS), (COLUMNS, WINDOW_ROWS), title)
}

fn make(system: bool, size: (i16, i16), window: (i16, i16), title: &[u16]) -> Result<Arc<Console>, NtStatus> {
    let screen = Screen::new(size.0, size.1, window, DEFAULT_ATTRIBUTE).map_err(|_| NO_MEMORY)?;
    let main = Buffer::new(screen);
    let title: Vec<u16> = title.iter().copied().take(MAX_TITLE).collect();
    let c = Arc::new(Console {
        id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
        system,
        state: SpinLock::new(State {
            input_mode: DEFAULT_INPUT_MODE,
            input_cp: 437,
            output_cp: 437,
            original_title: title.clone(),
            title,
            title_serial: 1,
            pending: Vec::new(),
            active: main.clone(),
            switches: 0,
            processes: Vec::new(),
            had_processes: false,
            hosted: false,
            window: 0,
            bell: false,
        }),
        input: SpinLock::new(input::Input::new()),
        readers: WaitQueue::new(),
        cancels: AtomicU64::new(0),
        input_signal: DCell::new(Header::new(0)),
        host_event: Arc::new(Event::new(true, false)),
        main,
    });
    let mut all = CONSOLES.lock();
    all.retain(|w| w.strong_count() > 0);
    all.push(Arc::downgrade(&c));
    Ok(c)
}

/// The window of the Terminal that shows `p`'s console (what
/// GetConsoleWindow answers), 0 if it has none.
pub fn window_of(p: &Process) -> u64 {
    of(p).map_or(0, |c| c.state.lock().window)
}

/// The console with id `id`, if it still exists.
pub fn find(id: u64) -> Option<Arc<Console>> {
    CONSOLES.lock().iter().filter_map(Weak::upgrade).find(|c| c.id == id)
}

/// The process the kernel shell runs in the foreground: Ctrl+C ends it if
/// it has no control routine (a boot program). 0 = none.
static FOREGROUND: AtomicU64 = AtomicU64::new(0);

pub fn set_foreground(pid: u64) {
    FOREGROUND.store(pid, Ordering::Release);
}

// ------------------------------------------------- processes attached ----

/// The console process `p` is attached to.
pub fn of(p: &Process) -> Option<Arc<Console>> {
    p.console.lock().clone()
}

/// Attaches `p` to `c` (it must have no console).
pub fn attach(p: &Process, c: &Arc<Console>) -> Result<(), NtStatus> {
    let mut slot = p.console.lock();
    if slot.is_some() {
        return Err(ACCESS_DENIED);
    }
    c.add_process(p.pid);
    *slot = Some(c.clone());
    Ok(())
}

/// Detaches `p` from its console; false if it had none.
pub fn detach(p: &Process) -> bool {
    let c = p.console.lock().take();
    match c {
        Some(c) => {
            c.remove_process(p.pid);
            true
        }
        None => false,
    }
}

impl Console {
    /// The screen buffer shown.
    pub fn active(&self) -> Arc<Buffer> {
        self.state.lock().active.clone()
    }

    fn add_process(&self, pid: u64) {
        {
            let mut s = self.state.lock();
            s.processes.insert(0, pid);
            s.had_processes = true;
        }
        self.changed();
    }

    fn remove_process(&self, pid: u64) {
        self.state.lock().processes.retain(|&p| p != pid);
        self.changed();
    }

    /// Ids of the processes attached, the newest first.
    pub fn processes(&self) -> Vec<u64> {
        self.state.lock().processes.clone()
    }

    /// Tells the host that something it shows changed.
    fn changed(&self) {
        self.host_event.set();
    }

    /// An output handle to `b` was closed: if it was the last one to the
    /// buffer shown (other than the first), the first is shown again.
    fn buffer_closed(&self, b: &Arc<Buffer>) {
        let switched = {
            let mut s = self.state.lock();
            // This endpoint's reference and the console's.
            if !Arc::ptr_eq(b, &self.main) && Arc::ptr_eq(b, &s.active) && Arc::strong_count(b) <= 2 {
                s.active = self.main.clone();
                s.switches += 1;
                true
            } else {
                false
            }
        };
        if switched {
            self.changed();
        }
    }

    fn set_title(&self, t: &[u16]) {
        {
            let mut s = self.state.lock();
            s.title = t.iter().copied().take(MAX_TITLE).collect();
            s.title_serial = s.title_serial.wrapping_add(1);
        }
        self.changed();
    }
}

// ------------------------------------------------------ control events ----

impl Console {
    /// Sends control event `event` to the processes attached (those of
    /// process group `group`, or all of them for 0): each one that
    /// registered a control routine (every process with kernel32) runs it
    /// in a new thread, as on Windows. A process without one is ended
    /// when the Terminal closes, or with Ctrl+C if it is the kernel shell's
    /// foreground program. As on Windows, CTRL_C_EVENT is not delivered to
    /// a group (GenerateConsoleCtrlEvent succeeds and nothing happens).
    pub fn ctrl_event(&self, event: u32, group: u64) {
        if event == CTRL_C_EVENT && group != 0 {
            return;
        }
        let foreground = FOREGROUND.load(Ordering::Acquire);
        for pid in self.processes() {
            let Some(p) = crate::proc::find(pid) else { continue };
            if group != 0 && p.group.load(Ordering::Acquire) != group {
                continue;
            }
            let routine = p.ctrl_routine.load(Ordering::Acquire);
            if routine != 0 && p.thread_entry != 0 {
                if let Err(e) = crate::proc::create_thread(&p, p.thread_entry, routine, u64::from(event), 0) {
                    kprintln!("console: no control thread for process {}: {:#010x}", p.pid, e as u32);
                }
            } else if event == CTRL_CLOSE_EVENT || (self.system && group == 0 && p.pid == foreground) {
                crate::proc::terminate(&p, CONTROL_C_EXIT);
            }
        }
    }

    /// Ends every process attached (the Terminal was closed and they did
    /// not exit).
    fn end_processes(&self) {
        for pid in self.processes() {
            if let Some(p) = crate::proc::find(pid) {
                crate::proc::terminate(&p, CONTROL_C_EXIT);
            }
        }
    }
}

// ------------------------------------------------------------ devices ----

/// Opens console device `name` (NtCreateFile) for process `p`: None if it
/// is not one.
pub fn open(p: &Arc<Process>, name: &str, access: u32) -> Option<Result<Endpoint, NtStatus>> {
    let rights = rights(access);
    let own = || of(p).ok_or(INVALID_HANDLE);
    if let Some(dev) = name.strip_prefix("\\??\\").or_else(|| name.strip_prefix("\\DosDevices\\")) {
        // GENERIC_WRITE or FILE_WRITE_DATA / FILE_APPEND_DATA: CON is the
        // output side when opened for writing.
        let input = if dev.eq_ignore_ascii_case("CONIN$") {
            true
        } else if dev.eq_ignore_ascii_case("CONOUT$") {
            false
        } else if dev.eq_ignore_ascii_case("CON") {
            rights & WRITE == 0
        } else {
            return None;
        };
        return Some(own().map(|c| {
            let side = if input { Side::Input } else { Side::Output(c.active()) };
            Endpoint::with(c, side, rights)
        }));
    }
    let rest = name.strip_prefix("\\Device\\Console\\")?;
    Some(if rest.eq_ignore_ascii_case("Alloc") {
        alloc_console(p)
    } else if rest.eq_ignore_ascii_case("ScreenBuffer") {
        own().and_then(|c| {
            let (cols, rows) = {
                let active = c.active();
                let w = active.screen.lock().window;
                (w.width(), w.height())
            };
            let screen = Screen::new(cols, rows, (cols, rows), DEFAULT_ATTRIBUTE).map_err(|_| NO_MEMORY)?;
            Ok(Endpoint::with(c, Side::Output(Buffer::new(screen)), rights))
        })
    } else if let Some(target) = rest.strip_prefix("Attach\\") {
        attach_console(p, target)
    } else if let Some(id) = rest.strip_prefix("Host\\") {
        let c = id.parse().ok().and_then(find);
        match c {
            Some(c) => {
                let mut s = c.state.lock();
                if s.hosted || c.system {
                    Err(ACCESS_DENIED)
                } else {
                    s.hosted = true;
                    drop(s);
                    c.changed();
                    Ok(Endpoint::with(c, Side::Host, READ | WRITE))
                }
            }
            None => Err(OBJECT_NAME_NOT_FOUND),
        }
    } else {
        Err(OBJECT_NAME_NOT_FOUND)
    })
}

/// AllocConsole: a console of its own for `p`, titled with its program.
fn alloc_console(p: &Arc<Process>) -> Result<Endpoint, NtStatus> {
    if of(p).is_some() {
        return Err(ACCESS_DENIED);
    }
    let title: Vec<u16> = p.image.name.encode_utf16().collect();
    let c = create(&title)?;
    attach(p, &c)?;
    Ok(Endpoint::with(c, Side::Input, READ | WRITE))
}

/// AttachConsole: `target` is a process id or `parent`.
fn attach_console(p: &Arc<Process>, target: &str) -> Result<Endpoint, NtStatus> {
    if of(p).is_some() {
        return Err(ACCESS_DENIED);
    }
    let pid = if target.eq_ignore_ascii_case("parent") { p.parent } else { target.parse().map_err(|_| INVALID_PARAMETER)? };
    let other = crate::proc::find(pid).filter(|q| !q.has_exited()).ok_or(INVALID_PARAMETER)?;
    let c = of(&other).ok_or(INVALID_HANDLE)?;
    attach(p, &c)?;
    Ok(Endpoint::with(c, Side::Input, READ | WRITE))
}

// ------------------------------------------------------- device requests ----

fn u32_at(data: &[u8], at: usize) -> Result<u32, NtStatus> {
    data.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or(INVALID_PARAMETER)
}

fn put(out: &mut [u8], bytes: &[u8]) -> Result<usize, NtStatus> {
    out.get_mut(..bytes.len()).ok_or(BUFFER_TOO_SMALL)?.copy_from_slice(bytes);
    Ok(bytes.len())
}

fn put_u32(out: &mut [u8], v: u32) -> Result<usize, NtStatus> {
    put(out, &v.to_le_bytes())
}

/// A plain repr(C) value as bytes.
fn bytes_of<T: Copy>(v: &T) -> &[u8] {
    // SAFETY: T is a repr(C) struct of integers (the ABI's types).
    unsafe { core::slice::from_raw_parts(v as *const T as *const u8, size_of::<T>()) }
}

/// A plain repr(C) value from the start of `data`.
fn read_struct<T: Copy + Default>(data: &[u8]) -> Result<T, NtStatus> {
    if data.len() < size_of::<T>() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: enough bytes; T is a repr(C) struct of integers.
    Ok(unsafe { (data.as_ptr() as *const T).read_unaligned() })
}

fn units(data: &[u8]) -> Vec<u16> {
    data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

fn put_units(out: &mut [u8], v: &[u16]) -> usize {
    let n = v.len().min(out.len() / 2);
    for (i, c) in v.iter().take(n).enumerate() {
        out[2 * i..2 * i + 2].copy_from_slice(&c.to_le_bytes());
    }
    n * 2
}

/// Handles a console device request from process `p` on endpoint `e`;
/// returns the bytes written to `out`.
pub fn ioctl(e: &Endpoint, p: &Arc<Process>, code: u32, data: &[u8], out: &mut [u8]) -> Result<usize, NtStatus> {
    let c = &e.console;
    match code {
        // The control routine belongs to the calling process.
        C::SET_CTRL_ROUTINE => {
            let routine = data.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap())).ok_or(INVALID_PARAMETER)?;
            p.ctrl_routine.store(routine, Ordering::Release);
            Ok(0)
        }
        C::FREE_CONSOLE => {
            if detach(p) {
                Ok(0)
            } else {
                Err(INVALID_PARAMETER)
            }
        }
        C::GET_INPUT_CP => put_u32(out, c.state.lock().input_cp),
        C::GET_OUTPUT_CP => put_u32(out, c.state.lock().output_cp),
        C::SET_INPUT_CP | C::SET_OUTPUT_CP => {
            let cp = u32_at(data, 0)?;
            if !opos_rtl::nls::supported(cp) {
                return Err(INVALID_PARAMETER);
            }
            let mut s = c.state.lock();
            if code == C::SET_INPUT_CP {
                s.input_cp = cp;
            } else {
                s.output_cp = cp;
                s.pending.clear();
            }
            Ok(0)
        }
        C::SET_TITLE => {
            c.set_title(&units(data));
            Ok(0)
        }
        C::GET_TITLE | C::GET_ORIGINAL_TITLE => {
            let s = c.state.lock();
            let t = if code == C::GET_TITLE { &s.title } else { &s.original_title };
            put_u32(out, t.len() as u32)?;
            Ok(4 + put_units(&mut out[4..], t))
        }
        C::GET_PROCESS_LIST => {
            let pids = c.processes();
            put_u32(out, pids.len() as u32)?;
            let fit = (out.len() - 4) / 4;
            for (i, pid) in pids.iter().take(fit).enumerate() {
                out[4 + 4 * i..8 + 4 * i].copy_from_slice(&(*pid as u32).to_le_bytes());
            }
            Ok(4 + 4 * pids.len().min(fit))
        }
        C::GET_WINDOW => put(out, &c.state.lock().window.to_le_bytes()),
        C::GET_CONSOLE_ID => put(out, &c.id.to_le_bytes()),
        C::GENERATE_CTRL_EVENT => {
            let event = u32_at(data, 0)?;
            let group = data.get(4..12).map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap()));
            if event > CTRL_BREAK_EVENT {
                return Err(INVALID_PARAMETER);
            }
            c.ctrl_event(event, group);
            Ok(0)
        }
        _ => match &e.side {
            Side::Input => c.input_ioctl(code, data, out),
            Side::Output(b) => c.output_ioctl(b, e.access, code, data, out),
            Side::Host => c.host_ioctl(code, data, out),
        },
    }
}
