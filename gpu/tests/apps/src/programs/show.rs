//! A scene in a window, picture after picture, until the window is closed.
//!
//! `<name> [left top width height]` is where the window stands. Keys: Space
//! has it stand still at picture [`STILL`], and go on again; H gives the GPU
//! work that never ends, so that the program hangs; Escape ends it.
//!
//! Every now and then it says how many pictures it has presented, and the
//! scene looks at what the GPU has made of its data.

use crate::base::*;
use crate::window::Window;
use alloc::boxed::Box;
use alloc::string::String;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};
use opos_gpu::{Chain, Device, Error, Fence, Hold, Queue};
use opos_gpu_apps::{STILL, Scene, endless, scene};
use opos_winabi::gpu::QUEUE_GRAPHICS;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetCommandLineA() -> *const u8;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn DefWindowProcW(h: usize, m: u32, wp: usize, lp: isize) -> isize;
}

const WM_SIZE: u32 = 0x5;
const WM_CLOSE: u32 = 0x10;
const WM_KEYDOWN: u32 = 0x100;
const WM_TIMER: u32 = 0x113;
const WM_ENTERSIZEMOVE: u32 = 0x231;
const WM_EXITSIZEMOVE: u32 = 0x232;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_H: usize = 0x48;

const PLACE: [i32; 4] = [80, 60, 640, 480];
const BUFFERS: u32 = 3;
/// How often the program says how far it is, and the scene looks.
const SAYS_MS: u64 = 2000;

/// What draws, on a device of its own.
struct Drawing {
    device: Device,
    queue: Queue,
    scene: Box<dyn Scene>,
    chain: Chain,
    size: (u32, u32),
    ready: Fence,
    /// Of `ready`.
    value: u64,
}

impl Drawing {
    /// On the first adapter that has a back end.
    fn new(name: &str, window: Window, size: (u32, u32)) -> Result<Drawing, Error> {
        let mut found = Err(Error::Unsupported);
        for adapter in opos_gpu::adapters() {
            found = Device::open(adapter.id);
            if !matches!(found, Err(Error::Unsupported)) {
                break;
            }
        }
        let device = found?;
        Ok(Drawing {
            queue: device.queue(QUEUE_GRAPHICS)?,
            scene: scene(name, &device)?,
            chain: device.chain(window.0, size.0, size.1, opos_gpu::Format::Bgra8Unorm, BUFFERS)?,
            size,
            ready: device.fence(0)?,
            value: 0,
            device,
        })
    }

    /// Presents picture `n` in the window's size.
    fn picture(&mut self, window: Window, size: (u32, u32), n: u64) -> Result<(), Error> {
        if self.size != size {
            self.chain = self.device.chain(window.0, size.0, size.1, opos_gpu::Format::Bgra8Unorm, BUFFERS)?;
            self.size = size;
        }
        let buffer = self.chain.next()?;
        let mut list = self.device.list(QUEUE_GRAPHICS, Hold::Everything);
        self.scene.draw(&mut list, self.chain.texture(buffer), n)?;
        self.value += 1;
        self.queue.submit(&[&list.finish()?], &[], &[(&self.ready, self.value)])?;
        self.chain.present(buffer, (&self.ready, self.value), 1)
    }

    fn hang(&self) -> Result<(), Error> {
        self.queue.submit(&[&endless(&self.device)?], &[], &[])
    }
}

struct Show {
    name: &'static str,
    window: Window,
    /// None before the first picture and after the device was lost.
    drawing: Option<Drawing>,
    /// The next picture.
    n: u64,
    shown: u64,
    still: bool,
    over: bool,
    failed: Option<String>,
}

/// The program's [`Show`], while its window's messages may use it. It is
/// taken out while it is used, so a message that comes meanwhile finds none.
static SHOW: AtomicPtr<Show> = AtomicPtr::new(ptr::null_mut());

fn with<T>(f: impl FnOnce(&mut Show) -> T) -> Option<T> {
    let show = SHOW.swap(ptr::null_mut(), Ordering::AcqRel);
    // SAFETY: whoever takes it out has it alone; it lives as long as the
    // program.
    let result = f(unsafe { show.as_mut()? });
    SHOW.store(show, Ordering::Release);
    Some(result)
}

impl Show {
    fn draw(&mut self) {
        let Some(size) = self.window.client() else {
            return sleep(20); // minimized
        };
        match self.try_draw(size) {
            Ok(()) => {}
            Err(Error::Lost) => {
                log(format_args!("{}: the device was lost; it starts anew", self.name));
                (self.drawing, self.n) = (None, 0);
            }
            Err(e) => self.failed = Some(alloc::format!("picture {}: {e:?}", self.n)),
        }
    }

    fn try_draw(&mut self, size: (u32, u32)) -> Result<(), Error> {
        let drawing = match &mut self.drawing {
            Some(d) => d,
            none => none.insert(Drawing::new(self.name, self.window, size)?),
        };
        drawing.picture(self.window, size, if self.still { STILL } else { self.n })?;
        self.n += u64::from(!self.still);
        self.shown += 1;
        Ok(())
    }

    /// Whether the scene's data is right so far.
    fn check(&mut self) {
        let Some(d) = &mut self.drawing else { return };
        let right = match d.queue.idle() {
            Ok(()) => d.scene.check(),
            Err(_) => Ok(()), // the next picture finds out
        };
        if let Err(e) = right {
            self.failed = Some(e.into());
        }
    }

    fn message(&mut self, m: u32, wp: usize) -> bool {
        match (m, wp) {
            (WM_KEYDOWN, VK_SPACE) => {
                self.still = !self.still;
                // Three, so that no older one can come after.
                (0..BUFFERS).for_each(|_| self.draw());
                if self.still {
                    log(format_args!("{}: still: {}", self.name, self.window.place()));
                }
            }
            (WM_KEYDOWN, VK_H) => {
                log(format_args!("{}: hangs: {}", self.name, self.window.place()));
                if let Some(Err(e)) = self.drawing.as_ref().map(Drawing::hang) {
                    self.failed = Some(alloc::format!("the endless work: {e:?}"));
                }
            }
            (WM_KEYDOWN, VK_ESCAPE) | (WM_CLOSE, _) => self.over = true,
            // While the user sizes the window user32 has the thread.
            (WM_ENTERSIZEMOVE, _) => self.window.ticks(true),
            (WM_EXITSIZEMOVE, _) => {
                self.window.ticks(false);
                log(format_args!("{}: sized: {}", self.name, self.window.place()));
            }
            (WM_SIZE | WM_TIMER, _) => self.draw(),
            _ => return false,
        }
        true
    }
}

unsafe extern "system" fn procedure(h: usize, m: u32, wp: usize, lp: isize) -> isize {
    if with(|show| show.message(m, wp)) == Some(true) {
        return 0;
    }
    // SAFETY: the message's own arguments.
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

/// The four numbers on the command line.
fn place() -> [i32; 4] {
    // SAFETY: the process's command line, which stays.
    let all = unsafe { core::ffi::CStr::from_ptr(GetCommandLineA().cast()) }.to_str().unwrap_or("");
    let mut numbers = all.split_whitespace().skip(1).map_while(|n| n.parse().ok());
    PLACE.map(|or| numbers.next().unwrap_or(or))
}

pub fn run(name: &'static str, title: &str) -> ! {
    let window = Window::new(name, title, place(), procedure);
    let show = Show { name, window, drawing: None, n: 0, shown: 0, still: false, over: false, failed: None };
    SHOW.store(Box::into_raw(Box::new(show)), Ordering::Release);
    let start = ms();
    let mut says = start;
    loop {
        window.pump();
        let now = ms();
        let ended = with(|show| {
            show.draw();
            if now >= says || show.over {
                says = now + SAYS_MS;
                show.check();
                log(format_args!("{name}: shown={} {}", show.shown, window.place()));
            }
            if let Some(why) = &show.failed {
                log(format_args!("{name}: FAILED: {why}"));
                return Some(1);
            }
            if !show.over {
                return None;
            }
            let took = (now - start).max(1);
            log(format_args!("OPOS-METRIC gpu_{name} pictures={} per_s={}.{}", show.shown, show.shown * 1000 / took, show.shown * 10_000 / took % 10));
            show.drawing = None;
            Some(0)
        });
        if let Some(Some(code)) = ended {
            exit(code);
        }
    }
}
