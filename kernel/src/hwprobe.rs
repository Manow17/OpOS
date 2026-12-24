//! `opos.probe`: a start that mounts nothing and writes to no disk (no
//! driver for one is started), reads the PCI list and the graphics chip's
//! identification and display registers, and shows them on the screen, a
//! page a key, each with a code a phone can photograph (Phase 8 piece 22).
//! The serial port gets the same pages. `cargo xtask probe` reads them.

use crate::arch::cpu;
use crate::console::{self, Surface};
use crate::drivers::pci::{self, Bar, Function};
use crate::{boot, drivers, fwcfg, input, mm, sched, time};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;
use opos_probe::registers::{self, DEVICES, GROUPS, WAKES};
use opos_probe::{screen, text};

const INTEL: u16 = 0x8086;
const DISPLAY: u8 = 0x03;
/// A page's time on the screen while no key was ever pressed: a PC may have
/// a keyboard OpOS cannot read.
const TURN_MS: u64 = 20_000;
const HINT: &str = "Space: next page   B: back";

pub fn active() -> bool {
    fwcfg::has_flag("opos.probe")
}

fn is_chip(f: &Function) -> bool {
    f.vendor == INTEL && f.class == DISPLAY
}

pub fn run() -> ! {
    let mut out = Text::default();
    machine(&mut out);
    // The other functions are only read.
    pci::size_bars(is_chip);
    let functions = pci::functions();
    for f in &functions {
        function(&mut out, f);
    }
    chip(&mut out, &functions);

    let pages = text::pages(&out.0);
    for page in &pages {
        // One print: nothing gets between a page's lines.
        kprintln!("{page}");
    }
    console::suspend();
    show(&pages, 0);
    // Only now, for USB keyboards: whatever this does on a real PC, the
    // first page is there.
    pci::size_bars(drivers::usb::is_xhci);
    drivers::usb::init();
    turn(&pages)
}

/// Shows page after page, for ever.
fn turn(pages: &[String]) -> ! {
    let mut page = 0;
    let mut alone = true;
    loop {
        let next = match key(alone.then_some(TURN_MS)) {
            None => page + 1,
            Some(back) => {
                alone = false;
                if back { page + pages.len() - 1 } else { page + 1 }
            }
        };
        page = next % pages.len();
        show(pages, page);
    }
}

/// Waits for a key that is a character (the drivers pass on no others);
/// whether it means back. `None` after `ms`.
fn key(ms: Option<u64>) -> Option<bool> {
    const POLL_MS: u64 = 20;
    let mut waited = 0;
    while ms.is_none_or(|ms| waited < ms) {
        if let Some(byte) = input::try_read_byte() {
            return Some(matches!(byte, b'b' | b'B' | 8 | 127));
        }
        sched::sleep_ms(POLL_MS);
        waited += POLL_MS;
    }
    None
}

struct Screen<'a>(&'a mut Surface);

impl screen::Canvas for Screen<'_> {
    const CHARACTER: (usize, usize) = (console::CELL_W, console::CELL_H);

    fn rect(&mut self, x: usize, y: usize, width: usize, height: usize, white: bool) {
        self.0.fill_rect(x, y, width, height, if white { 0xFF_FFFF } else { 0 });
    }

    fn text(&mut self, x: usize, y: usize, scale: usize, text: &str) {
        for (i, c) in text.chars().enumerate() {
            self.0.draw_glyph(x + i * console::CELL_W * scale, y, c, scale, 0xE0_E0E0, 0);
        }
    }
}

fn show(pages: &[String], page: usize) {
    console::with_surface(|s| {
        let size = (s.width, s.height);
        s.fill_rect(0, 0, size.0, size.1, 0);
        screen::draw(&mut Screen(s), size, &pages[page], HINT);
    });
    kprintln!("OPOS-PROBE page {}/{}", page + 1, pages.len());
}

/// The text on its way: ASCII lines of at most [`text::LINE`] characters.
#[derive(Default)]
struct Text(String);

impl Text {
    fn line(&mut self, line: &str) {
        self.0.extend(line.chars().take(text::LINE).map(|c| if c == ' ' || c.is_ascii_graphic() { c } else { '?' }));
        self.0.push('\n');
    }
}

fn machine(out: &mut Text) {
    let (bd, cpu) = (boot::data(), cpu::features());
    let id = cpu::cpuid(1, 0).eax;
    out.line(&format!("OpOS {}", env!("CARGO_PKG_VERSION")));
    out.line(&format!("cpu {id:X} {}", cpu.brand().trim()));
    out.line(&format!("firmware {} {:X}, UEFI {:X}", bd.firmware_vendor(), bd.firmware_revision, bd.uefi_revision));
    out.line(&format!("memory {} MiB", mm::pmm::stats().managed >> 20));
    match &bd.framebuffer {
        Some(f) => out.line(&format!("screen {}x{}, {} a line, format {}, at {:X}", f.width, f.height, f.stride, f.format.0, f.phys_base)),
        None => out.line("screen none"),
    }
}

/// `pci <where> <vendor>:<device> <class> <revision> <board>`, and a
/// display's memory.
fn function(out: &mut Text, f: &Function) {
    let mut line = format!("pci {} {:04X}:{:04X} {:02X}{:02X}{:02X} {:02X}", f.addr, f.vendor, f.device, f.class, f.subclass, f.prog_if, f.revision);
    if f.header & 0x7F == 0 {
        let _ = write!(line, " {:04X}:{:04X}", f.read16(0x2C), f.read16(0x2E));
    }
    out.line(&line);
    if f.class != DISPLAY {
        return;
    }
    for (i, bar) in f.bars.iter().enumerate() {
        match bar {
            Bar::Memory { base, size, .. } => out.line(&format!("bar{i} {base:X} {size:X}")),
            Bar::Io { port, size } => out.line(&format!("bar{i} port {port:X} {size:X}")),
            Bar::None => {}
        }
    }
    // Of another maker's chip only where its memory is.
    for at in if is_chip(f) { 0..0x100 } else { 0x10..0x30 }.step_by(16) {
        let [a, b, c, d] = [0, 4, 8, 12].map(|by| f.read32(at + by));
        out.line(&format!("cfg {at:02X} {a:08X} {b:08X} {c:08X} {d:08X}"));
    }
}

/// The registers of a chip, or of a made-up one for the tests.
enum Chip {
    Real(u64),
    MadeUp,
}

impl Chip {
    fn read(&self, register: u32) -> u32 {
        match self {
            // SAFETY: a register of the list, inside the mapped BAR 0.
            Chip::Real(base) => unsafe { ((base + u64::from(register)) as *const u32).read_volatile() },
            Chip::MadeUp => (register ^ 0x5A5A_0000).wrapping_mul(0x9E37_79B9),
        }
    }

    /// Asks a domain to wake or lets it sleep: the only writes to the chip.
    fn wake(&self, request: u32, on: bool) {
        if let Chip::Real(base) = self {
            // SAFETY: as above; the upper half says which bits are written.
            unsafe { ((base + u64::from(request)) as *mut u32).write_volatile(1 << 16 | u32::from(on)) };
        }
    }

    fn woke(&self, answer: u32) -> bool {
        matches!(self, Chip::MadeUp) || (0..500).any(|_| {
            let awake = self.read(answer) & 1 != 0;
            if !awake {
                time::busy_wait_us(100);
            }
            awake
        })
    }
}

/// The recording: `xe <device> <revision>` and what the registers hold.
fn chip(out: &mut Text, functions: &[Function]) {
    let display = functions.iter().find(|f| is_chip(f));
    let (chip, device, revision) = match display {
        _ if fwcfg::fakes() => (Chip::MadeUp, DEVICES[0], 4),
        None => return out.line("no Intel graphics"),
        Some(f) if !DEVICES.contains(&f.device) => return out.line(&format!("{:04X} is not on the list: no register read", f.device)),
        // Bit 1 of the command register: the chip answers to memory reads.
        Some(f) if f.read16(4) & 2 == 0 => return out.line("the chip's memory is off: no register read"),
        Some(f) => match f.map_bar(0) {
            Some((base, size)) if size >= u64::from(registers::END) => (Chip::Real(base), f.device, f.revision),
            _ => return out.line("the chip has no registers"),
        },
    };
    out.line(&format!("xe {device:X} {revision:X}"));
    if matches!(chip, Chip::MadeUp) {
        out.line("# made up, for a test");
    }
    let awake: Vec<bool> = WAKES
        .iter()
        .map(|&(request, answer)| {
            chip.wake(request, true);
            chip.woke(answer)
        })
        .collect();
    for group in GROUPS {
        out.line(&format!("# {}", group.what));
        if group.sleeps && awake.contains(&false) {
            out.line("# asleep");
            continue;
        }
        for (register, _) in group.all() {
            out.line(&format!("{register:X} {:08X}", chip.read(register)));
        }
    }
    for &(request, _) in WAKES.iter().rev() {
        chip.wake(request, false);
    }
}
